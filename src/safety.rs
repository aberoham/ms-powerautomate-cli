//! Plan, approve, send once, read back (`docs/SPEC.md` section 7.2).
//!
//! A command that changes something looks first, with reads only, and builds a
//! `WritePlan`. `run` shows the plan or has it approved, makes it again from
//! new reads, and sends it only if both are the same. Only this module can
//! make an `ApprovedWrite`, and only an `ApprovedWrite` can be sent
//! (`http::Transport::send`), once. What it did is decided by the read after
//! it, and never by the answer alone.
//!
//! Adapted from `ms-spo-cli` (`src/safety.rs`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::cli::Outcome;
use crate::commands::{Options, Session};
use crate::credential::Credential;
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::ids::RunId;
use crate::output::{error_value, sanitize, Completeness, OutputFormat, OutputOptions, Reason};
use crate::redact::Redactor;
use crate::routes::{Shown, WriteRequest};

/// In every digest, so that one of another version never fits.
const FORMAT: &str = "paflow.plan/1";
/// How long a change may take to show.
const DEADLINE: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_secs(3);

/// Refused before anything is asked of a service. `--no-write` lets a dry run
/// through, which sends no change, so that nobody has to lift it for a plan.
pub fn allowed(
    options: &Options,
    credential: &Credential,
    administrator: bool,
    dry_run: bool,
) -> Result<()> {
    if options.no_write && !dry_run {
        return Err(PaflowError::NotSent(
            "--no-write, or PAFLOW_NO_WRITE, forbids it".to_owned(),
        ));
    }
    if credential.is_application() {
        return Err(PaflowError::NotSent(
            "it needs a signed-in person. An application only reads".to_owned(),
        ));
    }
    let access = credential.access;
    if administrator && !(access.writes() && credential.administers()) {
        return Err(PaflowError::NotSent(format!(
            "this command needs a new sign-in with 'paflow auth login --access admin-write', and this \
             one has the level {}. It takes an app registration made with --with-writes and --with-admin",
            access.as_str()
        )));
    }
    if !access.writes() {
        return Err(PaflowError::NotSent(format!(
            "this sign-in has the access level {}. 'paflow auth login --access write' raises it, \
             with an app registration that has the write permissions",
            access.as_str()
        )));
    }
    Ok(())
}

/// A file that a plan names beside its target. The digest covers what is in it,
/// and not where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    pub path: PathBuf,
    pub sha256: String,
    pub read_at: String,
}

/// What a command gives to build its plan.
pub struct PlanInput {
    /// The command as typed after `paflow`.
    pub command: &'static str,
    pub request: WriteRequest,
    /// Which thing it changes, by its identifiers and where it is.
    pub target: Vec<(&'static str, String)>,
    /// Of the state that the plan was made from.
    pub fingerprint: String,
    /// What it changes, as plain sentences.
    pub effects: Vec<String>,
    pub warnings: Vec<String>,
    pub consequence: Consequence,
    pub saved_definition: Option<SavedFile>,
}

/// What it takes to approve a change (section 7.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Consequence {
    /// It can be undone and starts nothing: `y`, or `--yes`.
    Reversible,
    /// It can start work or cannot be undone: a person types which one, and
    /// `--yes` counts only for a digest that somebody has read.
    Typed {
        /// What to type, and what that is.
        typed: String,
        part: &'static str,
        /// Nothing guards it against a change at the last moment, and
        /// `--accept-unconditional` was not given.
        unguarded: bool,
    },
}

impl Consequence {
    /// Eight characters, so that nobody approves by habit.
    fn typed(typed: String, part: &'static str, unguarded: bool) -> Result<Self> {
        if typed.chars().count() < 8 {
            return Err(PaflowError::NotSent(
                "the id is too short to be typed as an approval".to_owned(),
            ));
        }
        Ok(Self::Typed {
            typed,
            part,
            unguarded,
        })
    }

    pub fn of_flow(id: &str, unguarded: bool) -> Result<Self> {
        let typed = id.chars().take(8).collect();
        Self::typed(typed, "the start of the flow's id", unguarded)
    }

    /// Something that several flows use, by its id.
    pub fn of_shared(id: &str, part: &'static str) -> Result<Self> {
        Self::typed(id.chars().take(8).collect(), part, false)
    }

    /// The runs of one flow differ at the end. The service refuses a run that
    /// has ended, so nothing else has to guard the request.
    pub fn of_run(id: &RunId) -> Result<Self> {
        let id = id.as_str();
        let from = id.char_indices().rev().nth(7).map_or(0, |(at, _)| at);
        Self::typed(id[from..].to_owned(), "the end of the run's id", false)
    }
}

/// One change as it will be sent.
#[derive(Debug)]
pub struct WritePlan {
    command: &'static str,
    account: String,
    tenant: String,
    request: WriteRequest,
    target: Vec<(&'static str, String)>,
    fingerprint: String,
    digest: String,
    effects: Vec<String>,
    warnings: Vec<String>,
    consequence: Consequence,
    saved_definition: Option<SavedFile>,
}

impl WritePlan {
    pub fn new(session: &Session, input: PlanInput) -> Self {
        let who = &session.credential;
        let request = &input.request;
        let route = &request.route.at;
        let mut fields: Vec<&[u8]> = vec![
            FORMAT.as_bytes(),
            input.command.as_bytes(),
            who.cloud.as_bytes(),
            who.tenant_id.as_str().as_bytes(),
            who.client_id.as_str().as_bytes(),
            // An address can pass to another person, and an object id cannot.
            who.oid.as_str().as_bytes(),
            who.access.as_str().as_bytes(),
            route.name.as_bytes(),
            route.api_version.unwrap_or_default().as_bytes(),
            request.route.method.as_str().as_bytes(),
            request.url().as_str().as_bytes(),
            &request.body,
            request.if_match.as_deref().unwrap_or_default().as_bytes(),
            input.fingerprint.as_bytes(),
        ];
        for (name, value) in &input.target {
            fields.extend([name.as_bytes(), value.as_bytes()]);
        }
        if let Some(file) = &input.saved_definition {
            fields.extend([&b"saved definition"[..], file.sha256.as_bytes()]);
        }
        Self {
            account: who.account.clone(),
            tenant: who.tenant_id.as_str().to_owned(),
            digest: digest(&fields),
            command: input.command,
            request: input.request,
            target: input.target,
            fingerprint: input.fingerprint,
            effects: input.effects,
            warnings: input.warnings,
            consequence: input.consequence,
            saved_definition: input.saved_definition,
        }
    }

    /// Shows more of the target than the digest covers. Only for what an
    /// option hides or shows, and what the fingerprint or the body holds.
    pub fn telling(mut self, more: impl IntoIterator<Item = (&'static str, String)>) -> Self {
        self.target.extend(more);
        self
    }

    pub fn change(&self) -> &WriteRequest {
        &self.request
    }

    /// The command and what it changes, in a few words.
    fn subject(&self) -> String {
        let of = |wanted| {
            let mut found = self.target.iter().filter(|(name, _)| *name == wanted);
            found.next().map(|(_, value)| value.as_str())
        };
        let id = of("run")
            .or(of("flow"))
            .or(of("variable"))
            .or(of("reference"));
        let id = id.unwrap_or_default();
        match of("name") {
            Some(name) => format!("{} of \"{name}\" ({id})", self.command),
            None => format!("{} of {id}", self.command),
        }
    }

    fn body(&self) -> Value {
        let body = &self.request.body;
        match self.request.shown {
            Shown::Whole => return serde_json::from_slice(body).unwrap_or_default(),
            Shown::Sized => {}
            Shown::Not => return json!({ "withheld": true }),
        }
        let hash = Sha256::digest(body);
        let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        json!({ "withheld": true, "bytes": body.len(), "sha256": hash })
    }

    fn document(&self) -> Value {
        let target: serde_json::Map<String, Value> = self
            .target
            .iter()
            .map(|(name, value)| ((*name).to_owned(), json!(value)))
            .collect();
        let request = &self.request;
        let mut document = json!({
            "command": self.command,
            "account": self.account,
            "tenant": self.tenant,
            "target": target,
            "route": request.route.at.name,
            "method": request.route.method.as_str(),
            "url": request.url().as_str(),
            "body": self.body(),
            "if_match": request.if_match,
            "fingerprint": self.fingerprint,
            "digest": self.digest,
            "effects": self.effects,
            "warnings": self.warnings,
        });
        if let Some(file) = &self.saved_definition {
            document["saved_definition"] = json!({
                "path": file.path.to_string_lossy(),
                "sha256": file.sha256,
                "read_at": file.read_at,
            });
        }
        document
    }

    /// The plan for a person.
    fn write_text(&self, out: &mut dyn Write, redactor: &Redactor) -> Result<()> {
        let clean = |text: &str| clean(redactor, text);
        writeln!(out, "Plan: paflow {}", self.command)?;
        for effect in &self.effects {
            writeln!(out, "  {}", clean(effect))?;
        }
        let request = &self.request;
        let mut lines = vec![
            ("account", self.account.clone()),
            ("tenant", self.tenant.clone()),
        ];
        lines.extend(self.target.iter().cloned());
        lines.push((
            "request",
            format!("{} {}", request.route.method.as_str(), request.url()),
        ));
        if !request.body.is_empty() {
            let body = match request.shown {
                Shown::Whole => String::from_utf8_lossy(&request.body).into_owned(),
                _ => self.body().to_string(),
            };
            lines.push(("body", body));
        }
        if let Some(tag) = &request.if_match {
            lines.push(("if-match", tag.clone()));
        }
        if let Some(file) = &self.saved_definition {
            lines.push(("saved file", file.path.to_string_lossy().into_owned()));
            lines.push(("its sha-256", file.sha256.clone()));
        }
        lines.push(("digest", self.digest.clone()));
        for (name, value) in lines {
            writeln!(out, "  {:<13} {}", format!("{name}:"), clean(&value))?;
        }
        for warning in &self.warnings {
            writeln!(out, "  warning: {}", clean(warning))?;
        }
        Ok(())
    }
}

/// SHA-256 of the fields in order, each after its length as eight bytes, so
/// that no two lists of fields share an encoding.
pub fn digest(fields: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for field in fields {
        hasher.update((field.len() as u64).to_be_bytes());
        hasher.update(field);
    }
    let whole = hasher.finalize();
    whole.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The value of `--expect-digest`: 64 hexadecimal digits, in any case. The
/// error does not repeat it.
pub fn expected_digest(value: &str) -> std::result::Result<String, String> {
    let value = value.trim();
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(value.to_ascii_lowercase())
    } else {
        Err("it takes the digest that a plan shows: 64 hexadecimal digits".to_owned())
    }
}

/// A plan that may be sent, once: it is not `Clone`, and sending takes it.
#[derive(Debug)]
pub struct ApprovedWrite(WritePlan);

impl ApprovedWrite {
    pub fn into_plan(self) -> WritePlan {
        self.0
    }
}

/// The options that decide about a plan. No variable sets any of them.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct Approval {
    #[arg(long, help = "Show the plan and its digest, and change nothing")]
    dry_run: bool,
    #[arg(long, help = "Approve the plan without being asked")]
    yes: bool,
    #[arg(
        long,
        value_name = "HEX",
        value_parser = expected_digest,
        help = "Change something only if the plan is the one with this digest"
    )]
    expect_digest: Option<String>,
}

impl Approval {
    pub fn dry_run(&self) -> bool {
        self.dry_run
    }
}

/// Why a plan was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotSent {
    ConfirmationRequired,
    DigestRequired,
    UnconditionalNotAccepted,
    Declined,
    DigestMismatch,
    PlanChanged,
}

impl NotSent {
    fn code(self) -> &'static str {
        match self {
            Self::ConfirmationRequired => "ConfirmationRequired",
            Self::DigestRequired => "DigestRequired",
            Self::UnconditionalNotAccepted => "UnconditionalNotAccepted",
            Self::Declined => "Declined",
            Self::DigestMismatch => "DigestMismatch",
            Self::PlanChanged => "PlanChanged",
        }
    }

    fn exit_code(self) -> i32 {
        match self {
            Self::ConfirmationRequired
            | Self::DigestRequired
            | Self::UnconditionalNotAccepted
            | Self::Declined => 3,
            Self::DigestMismatch | Self::PlanChanged => 1,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::ConfirmationRequired => {
                "nothing was changed, because nobody approved the plan. Add --yes to approve it, or \
                 run the command in a terminal without --no-input to be asked"
            }
            Self::DigestRequired => {
                "nothing was changed, because this cannot be taken back, and --yes counts only beside \
                 --expect-digest with the digest of a plan that somebody has read. --dry-run shows \
                 it"
            }
            Self::UnconditionalNotAccepted => {
                "nothing was changed, because the service cannot guard this request against a \
                 change at the last moment. --accept-unconditional beside --yes accepts that"
            }
            Self::Declined => "nothing was changed, because the plan was declined",
            Self::DigestMismatch => {
                "nothing was changed, because this is not the plan that --expect-digest names. \
                 Compare it with the one that was approved"
            }
            Self::PlanChanged => {
                "nothing was changed, because what the plan is about changed after the plan was \
                 made. Run the command again to see the new plan"
            }
        }
    }
}

/// What the service said to the request.
#[derive(Debug)]
pub enum Answer {
    Accepted(u16),
    Refused(PaflowError),
    /// Nothing that says whether it was carried out, and what came instead.
    None(String),
}

impl Answer {
    fn document(&self) -> Value {
        match self {
            Self::Accepted(status) => json!({"kind": "accepted", "status": status}),
            Self::Refused(error) => json!({
                "kind": "refused",
                "status": error.metadata().1,
                "message": error.to_string(),
            }),
            Self::None(why) => json!({"kind": "none", "why": why}),
        }
    }
}

/// What a read after the request shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    AsBefore,
    AsIntended,
    /// `ours` where only this request can have done it.
    SomethingElse {
        ours: bool,
    },
    /// A part of what was asked for, as while one service tells another. Waited
    /// for, and at the deadline it is something else.
    Halfway,
    /// It does not show it, and why.
    Unreadable(String),
}

/// What became of a change (section 7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// `--dry-run`.
    Planned,
    /// There was nothing to change.
    NotNeeded,
    NotSent,
    Applied,
    ChangedByOther,
    RejectedUnchanged,
    NotApplied,
    PartiallyApplied,
    Unknown,
}

impl Verdict {
    /// The table of section 7.2, by its first row that fits.
    pub fn of(answer: &Answer, found: &Found) -> Self {
        match (answer, found) {
            (_, Found::Unreadable(_)) => Self::Unknown,
            (Answer::Accepted(_) | Answer::None(_), Found::AsIntended) => Self::Applied,
            (Answer::Refused(_), Found::AsIntended) => Self::ChangedByOther,
            (Answer::Refused(_), Found::AsBefore) => Self::RejectedUnchanged,
            (Answer::Accepted(_), Found::AsBefore) => Self::NotApplied,
            (Answer::None(_), Found::AsBefore) => Self::Unknown,
            (_, Found::SomethingElse { ours: true }) => Self::PartiallyApplied,
            (_, Found::SomethingElse { ours: false } | Found::Halfway) => Self::ChangedByOther,
        }
    }

    fn exit_code(self) -> i32 {
        match self {
            Self::Planned | Self::NotNeeded | Self::Applied => 0,
            Self::NotSent | Self::RejectedUnchanged => 1,
            Self::ChangedByOther | Self::NotApplied | Self::PartiallyApplied | Self::Unknown => 4,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::NotNeeded => "not_needed",
            Self::NotSent => "not_sent",
            Self::Applied => "applied",
            Self::ChangedByOther => "changed_by_other",
            Self::RejectedUnchanged => "rejected_unchanged",
            Self::NotApplied => "not_applied",
            Self::PartiallyApplied => "partially_applied",
            Self::Unknown => "unknown",
        }
    }

    fn sentence(self) -> &'static str {
        match self {
            Self::Planned => "Dry run: nothing was changed.",
            Self::NotNeeded => "Nothing had to be changed, and nothing was sent.",
            Self::NotSent => "Nothing was changed.",
            Self::Applied => "Done, and read back.",
            Self::ChangedByOther => {
                "It is not as it was, and that cannot be put down to this request. Look at it."
            }
            Self::RejectedUnchanged => "The service refused, and it is as it was.",
            Self::NotApplied => {
                "The service accepted the request, and it is still as it was. It may change later."
            }
            Self::PartiallyApplied => "Only a part of it was done. Look at it.",
            Self::Unknown => {
                "It is not known whether the change was made. Look at it before you repeat \
                 the command."
            }
        }
    }
}

/// A line for a person. What `sanitize` takes out can stand in the middle of a
/// secret, so it is looked for on both sides of that.
fn clean(redactor: &Redactor, text: &str) -> String {
    redactor.redact_encoded(&sanitize(&redactor.redact_encoded(text)))
}

/// What the reads before a change led to.
pub enum Planned<T> {
    /// The plan, and what `look` needs to find the thing again.
    Change(Box<WritePlan>, T),
    /// It is as asked already, and in which words.
    NotNeeded(String),
}

/// The whole of one change. `plan` reads everything it says anew each time,
/// and the last thing it reads is the thing it changes. `look` reads that
/// again, and is told what the service answered. `keep` runs once the change
/// is approved and before everything is read again: it saves what is needed
/// of what is about to go, and says where.
pub async fn run<T>(
    env: &mut Env,
    options: &Options,
    session: &Session,
    approval: &Approval,
    plan: impl AsyncFn() -> Result<Planned<T>>,
    keep: impl FnOnce(&mut Env, &T) -> Result<Option<PathBuf>>,
    look: impl AsyncFn(&T, &Answer) -> Found,
) -> Result<Outcome> {
    let (shown, before) = match plan().await? {
        Planned::Change(shown, before) => (*shown, before),
        Planned::NotNeeded(why) => return not_needed(env, options, &why),
    };
    let mismatch = approval
        .expect_digest
        .as_ref()
        .is_some_and(|expected| *expected != shown.digest);
    if approval.dry_run {
        return planned(env, options, shown, mismatch);
    }
    if mismatch {
        return not_sent(env, options, &shown, NotSent::DigestMismatch, false, None);
    }
    if approval.yes {
        if let Consequence::Typed { unguarded, .. } = shown.consequence {
            let missing = match (&approval.expect_digest, unguarded) {
                (None, _) => Some(NotSent::DigestRequired),
                (Some(_), true) => Some(NotSent::UnconditionalNotAccepted),
                (Some(_), false) => None,
            };
            if let Some(missing) = missing {
                return not_sent(env, options, &shown, missing, false, None);
            }
        }
    }
    let ask = !approval.yes;
    if !ask && options.output.format != OutputFormat::Json {
        let redactor = env.redactor.clone();
        shown.write_text(&mut env.stderr, &redactor)?;
    }
    if ask {
        if options.no_input || !(env.stdin_is_terminal && env.stderr_is_terminal) {
            return not_sent(
                env,
                options,
                &shown,
                NotSent::ConfirmationRequired,
                false,
                None,
            );
        }
        if !asked(env, &shown).await? {
            return not_sent(env, options, &shown, NotSent::Declined, true, None);
        }
    }
    let kept = match keep(env, &before) {
        Ok(kept) => kept,
        Err(error) => return refused(env, options, &shown, &error, None),
    };
    if let Some(path) = &kept {
        let path = sanitize(&path.to_string_lossy());
        writeln!(env.stderr, "note: what is stored of it was saved to {path}")?;
    }
    // Everything again, now that it is approved: a plan is of one state.
    let again = plan().await;
    let same = match again {
        Ok(Planned::Change(now, _)) => now.digest == shown.digest,
        Ok(Planned::NotNeeded(_)) => false,
        Err(error) => return refused(env, options, &shown, &error, kept.as_deref()),
    };
    if !same {
        return not_sent(
            env,
            options,
            &shown,
            NotSent::PlanChanged,
            true,
            kept.as_deref(),
        );
    }
    // From here on, whatever stops the command must say that the change may
    // have been made.
    env.sent_write = true;
    let (plan, answer) = session.transport.send(ApprovedWrite(shown)).await;
    let answer = match answer {
        Ok(answer) => answer,
        Err(error) => {
            env.sent_write = false;
            return refused(env, options, &plan, &error, kept.as_deref());
        }
    };
    let started = env.clock.elapsed();
    let found = loop {
        // A read has its own, longer, limits and repeats.
        let left = DEADLINE
            .saturating_sub(env.clock.elapsed().saturating_sub(started))
            .max(Duration::from_secs(1));
        let found = tokio::time::timeout(left, look(&before, &answer)).await;
        let found = found.unwrap_or_else(|_| {
            Found::Unreadable("the read after the change took too long".to_owned())
        });
        let settled = match &found {
            Found::AsIntended | Found::SomethingElse { .. } => true,
            // What was refused does not arrive later.
            Found::AsBefore => matches!(answer, Answer::Refused(_)),
            Found::Halfway | Found::Unreadable(_) => false,
        };
        let took = env.clock.elapsed().saturating_sub(started);
        if settled || took >= DEADLINE {
            break found;
        }
        env.clock.sleep(PAUSE).await;
    };
    if Verdict::of(&answer, &found) == Verdict::RejectedUnchanged {
        // Known to have changed nothing, so exit 1 says what it should.
        env.sent_write = false;
    }
    report(env, options, &plan, &answer, &found, kept.as_deref())
}

/// The copy stays whatever becomes of the change, so every result after it says where it is.
fn with_copy(mut results: Value, kept: Option<&Path>) -> Value {
    if let Some(path) = kept {
        results["saved_copy"] = json!(path.to_string_lossy());
    }
    results
}

async fn asked(env: &mut Env, plan: &WritePlan) -> Result<bool> {
    let redactor = env.redactor.clone();
    plan.write_text(&mut env.stderr, &redactor)?;
    match &plan.consequence {
        Consequence::Reversible => write!(env.stderr, "Apply? [y/N] ")?,
        Consequence::Typed { typed, part, .. } => write!(
            env.stderr,
            "Type {}, {part}, to go ahead: ",
            sanitize(typed)
        )?,
    }
    env.stderr.flush()?;
    let answer = env.input.clone().read_line().await?;
    if answer.is_none() {
        // Nothing ended the prompt's line.
        writeln!(env.stderr)?;
    }
    let answer = answer.unwrap_or_default();
    let answer = answer.trim();
    Ok(match &plan.consequence {
        Consequence::Reversible => ["y", "yes"]
            .iter()
            .any(|yes| answer.eq_ignore_ascii_case(yes)),
        Consequence::Typed { typed, .. } => !typed.is_empty() && answer.eq_ignore_ascii_case(typed),
    })
}

fn planned(
    env: &mut Env,
    options: &Options,
    mut plan: WritePlan,
    mismatch: bool,
) -> Result<Outcome> {
    if mismatch {
        plan.warnings.push(
            "this is not the plan that --expect-digest names, so it would not be sent".to_owned(),
        );
    }
    if options.output.format == OutputFormat::Json {
        let results = json!({"write": Verdict::Planned, "plan": plan.document()});
        return document(options.output, 0, results, None);
    }
    let redactor = env.redactor.clone();
    plan.write_text(&mut env.stdout, &redactor)?;
    writeln!(env.stdout, "{}", Verdict::Planned.sentence())?;
    Ok(Outcome::finished(0, None))
}

fn not_needed(env: &mut Env, options: &Options, why: &str) -> Result<Outcome> {
    let verdict = Verdict::NotNeeded;
    if options.output.format == OutputFormat::Json {
        let results = json!({"write": verdict, "why": why});
        return document(options.output, 0, results, None);
    }
    let why = clean(&env.redactor, why);
    writeln!(env.stdout, "{}: {}", verdict.as_str(), why)?;
    Ok(Outcome::finished(0, None))
}

fn not_sent(
    env: &mut Env,
    options: &Options,
    plan: &WritePlan,
    why: NotSent,
    was_shown: bool,
    kept: Option<&Path>,
) -> Result<Outcome> {
    let message = match (&why, &plan.consequence) {
        (NotSent::ConfirmationRequired, Consequence::Typed { unguarded, .. }) => match unguarded {
            true => {
                "nothing was changed, because nobody approved the plan. Run the command in a \
                     terminal without --no-input to be asked, or give --yes, \
                     --accept-unconditional, and --expect-digest with the digest of this plan"
            }
            false => {
                "nothing was changed, because nobody approved the plan. Run the command in a \
                     terminal without --no-input to be asked, or give --yes, and --expect-digest \
                     with the digest of this plan"
            }
        },
        _ => why.message(),
    };
    if options.output.format == OutputFormat::Json {
        let results = json!({"write": Verdict::NotSent, "plan": plan.document()});
        let results = with_copy(results, kept);
        let error = json!({"code": why.code(), "status": 0, "message": message});
        return document(options.output, why.exit_code(), results, Some(error));
    }
    if !was_shown {
        let redactor = env.redactor.clone();
        plan.write_text(&mut env.stderr, &redactor)?;
    }
    writeln!(env.stderr, "{}: {}", why.code(), message)?;
    Ok(Outcome::finished(why.exit_code(), None))
}

/// An approved plan that a reason of this computer or a failed read stopped.
/// The plan was shown already.
fn refused(
    env: &mut Env,
    options: &Options,
    plan: &WritePlan,
    error: &PaflowError,
    kept: Option<&Path>,
) -> Result<Outcome> {
    let verdict = Verdict::NotSent;
    let message = match error {
        // It says so itself.
        PaflowError::NotSent(_) => error.to_string(),
        _ => format!("nothing was changed: {error}"),
    };
    if options.output.format == OutputFormat::Json {
        let results = with_copy(json!({"write": verdict, "plan": plan.document()}), kept);
        let error = error_value(error, &message)["error"].take();
        return document(options.output, verdict.exit_code(), results, Some(error));
    }
    let message = clean(&env.redactor, &message);
    writeln!(env.stderr, "{}: {}", error.metadata().0, message)?;
    Ok(Outcome::finished(verdict.exit_code(), None))
}

fn report(
    env: &mut Env,
    options: &Options,
    plan: &WritePlan,
    answer: &Answer,
    found: &Found,
    kept: Option<&Path>,
) -> Result<Outcome> {
    let verdict = Verdict::of(answer, found);
    let code = verdict.exit_code();
    let (read, why) = match found {
        Found::AsBefore => ("as-before", None),
        Found::AsIntended => ("as-intended", None),
        Found::SomethingElse { .. } | Found::Halfway => ("something-else", None),
        Found::Unreadable(why) => ("unreadable", Some(why)),
    };
    if options.output.format == OutputFormat::Json {
        let results = json!({
            "write": verdict,
            "delivered": match answer {
                Answer::None(_) => "not-known",
                _ => "yes",
            },
            "answer": answer.document(),
            "read": read,
            "why": why,
            "plan": plan.document(),
        });
        let results = with_copy(results, kept);
        let error = match answer {
            Answer::Refused(refusal) => {
                Some(error_value(refusal, &refusal.to_string())["error"].take())
            }
            _ => None,
        };
        return document(options.output, code, results, error);
    }
    let redactor = env.redactor.clone();
    let clean = |text: &str| clean(&redactor, text);
    if code != 0 {
        let answered = match answer {
            Answer::Accepted(status) => format!("accepted, with HTTP {status}"),
            Answer::Refused(refusal) => refusal.to_string(),
            Answer::None(why) => format!("none that says so: {why}"),
        };
        writeln!(env.stderr, "answer: {}", clean(&answered))?;
        let why = why.map_or(String::new(), |why| format!(": {why}"));
        writeln!(env.stderr, "read after it: {read}{}", clean(&why))?;
    }
    // The plan was shown on standard error. This line stands alone where only
    // standard output is kept.
    writeln!(
        env.stdout,
        "{}: {}. {}",
        verdict.as_str(),
        clean(&plan.subject()),
        verdict.sentence()
    )?;
    Ok(Outcome::finished(code, None))
}

/// The JSON of a change. An error is never left out, whatever
/// `--results-only` says: the bare results would hide that it failed.
fn document(
    output: OutputOptions,
    code: i32,
    results: Value,
    error: Option<Value>,
) -> Result<Outcome> {
    let mut outcome = Completeness::local();
    if results["write"] == json!(Verdict::Unknown) {
        outcome.complete = false;
        outcome.reasons.push(Reason::SourceFailed);
    }
    let output = OutputOptions {
        results_only: output.results_only && error.is_none(),
        ..output
    };
    let mut document = output.document(&results, 1, &outcome)?;
    if let Some(error) = error {
        document.stdout["error"] = error;
    }
    Ok(Outcome::finished(code, Some(document)))
}
