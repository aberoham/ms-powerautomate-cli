//! The commands, one file for each noun, and what they share.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::cli::{printable, Outcome};
use crate::config::{Account, Config};
use crate::credential::{Credential, StoredTokens};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::http::{HttpClient, Settings, Transport};
use crate::ids::EnvironmentRef;
use crate::output::{sanitize, Completeness, OutputFormat, OutputOptions};
use crate::redact::Redactor;
use crate::token::TokenProvider;

pub mod admin;
pub mod auth;
pub mod bind;
pub mod cancel;
pub mod co_owner;
pub mod connection;
pub mod doctor;
pub mod enable;
pub mod env;
pub mod flow;
pub mod restore;
pub mod run;
pub mod saved;
pub mod solution;
pub mod trigger;
pub mod update;
pub mod variable;

/// The global options a command reads, once flags and variables are joined.
#[derive(Debug, Clone)]
pub struct Options {
    pub output: OutputOptions,
    pub account: Option<String>,
    /// `--env`, or its variable.
    pub env: Option<String>,
    /// It was typed, and so cannot contradict the argument.
    pub env_is_flag: bool,
    /// The columns of a table, or empty for all.
    pub select: String,
    pub timeout: Duration,
    pub no_input: bool,
    pub no_write: bool,
    pub ca_bundle: Option<PathBuf>,
}

/// Where the environment of a command comes from when no argument names it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Target<'a> {
    pub env: Option<&'a str>,
    pub env_is_flag: bool,
    /// The account's own choice.
    pub default: Option<&'a str>,
}

impl Target<'_> {
    /// The environment of a command that takes one: the argument, else
    /// `--env`, else the account's default. `org:<host>` is refused.
    pub fn choose(&self, named: Option<&str>) -> Result<String> {
        crate::environment::id_or_name(&crate::cloud::PUBLIC, &self.text(named)?)
    }

    /// The same for a command that Dataverse alone can answer, which takes
    /// `org:<host>` too.
    pub fn place(&self, named: Option<&str>) -> Result<EnvironmentRef> {
        EnvironmentRef::parse(&crate::cloud::PUBLIC, &self.text(named)?)
    }

    /// The same for a change, which no stored default and no variable may aim.
    pub fn typed(&self, named: Option<&str>) -> Result<EnvironmentRef> {
        if named.is_none() && !self.env_is_flag {
            return Err(PaflowError::NotSent(
                "a change needs the environment typed with it, as an argument or with --env"
                    .to_owned(),
            ));
        }
        self.place(named)
    }

    fn text(&self, named: Option<&str>) -> Result<String> {
        Ok(match (named, self.env) {
            (Some(named), Some(flag)) if self.env_is_flag && named != flag => {
                return Err(PaflowError::message(
                    "the argument and --env name different environments",
                ))
            }
            (Some(named), _) => named.to_owned(),
            (None, Some(flag)) => flag.to_owned(),
            (None, None) => self.default.map(str::to_owned).ok_or_else(|| {
                PaflowError::message("name an environment, or choose one with 'paflow env default'")
            })?,
        })
    }
}

impl Options {
    pub fn target<'a>(&'a self, default: Option<&'a str>) -> Target<'a> {
        Target {
            env: self.env.as_deref(),
            env_is_flag: self.env_is_flag,
            default,
        }
    }

    pub fn settings(&self, env: &Env) -> Settings {
        Settings {
            cloud: &crate::cloud::PUBLIC,
            timeout: self.timeout,
            host_map: env.host_map.clone(),
        }
    }

    pub fn client(&self) -> Result<HttpClient> {
        HttpClient::new(self.ca_bundle.as_deref())
    }

    pub fn transport(
        &self,
        env: &Env,
        http: HttpClient,
        tokens: Arc<dyn TokenProvider>,
    ) -> Transport {
        Transport::new(
            http,
            self.settings(env),
            tokens,
            env.redactor.clone(),
            env.clock.clone(),
            env.exchanges.clone(),
        )
    }
}

pub fn load_config(env: &mut Env) -> Result<(PathBuf, Config)> {
    let dir = crate::config::config_dir(env.config_dir.as_deref())?;
    let config = Config::load(&dir, &mut env.stderr)?;
    Ok((dir, config))
}

/// The stored sign-in of the chosen account.
pub fn stored(env: &mut Env, options: &Options) -> Result<Credential> {
    let (_, config) = load_config(env)?;
    let (name, account) = config.account(options.account.as_deref())?;
    account.check_store(env.credentials.name())?;
    let credential = Credential::load(
        env.credentials.as_ref(),
        &account.store_key(),
        &env.redactor,
    )?;
    let credential = credential.ok_or_else(|| {
        PaflowError::message(format!(
            "no sign-in is saved for {name} in {}; run 'paflow auth login' again",
            env.credentials.kind()
        ))
    })?;
    // Before its refresh token could be sent to another cloud's authority.
    if credential.cloud != crate::cloud::PUBLIC.name {
        return Err(PaflowError::message(
            "this sign-in is for a cloud that this version does not know",
        ));
    }
    Ok(credential)
}

/// The account in `config` that holds this very sign-in. Another process may
/// have chosen another default, or signed somebody else in, since the command
/// started.
pub fn account_of<'a>(config: &'a mut Config, credential: &Credential) -> Result<&'a mut Account> {
    config
        .accounts
        .values_mut()
        .find(|account| account.store_key() == credential.key())
        .ok_or_else(|| PaflowError::message("the account was signed out while this command ran"))
}

/// The environment that the person of this sign-in chose.
pub fn default_environment(env: &mut Env, credential: &Credential) -> Result<Option<String>> {
    let (_, mut config) = load_config(env)?;
    Ok(account_of(&mut config, credential)?
        .default_environment
        .clone())
}

pub async fn locked(env: &Env) -> Result<Option<crate::secrets::CredentialLock>> {
    match &env.state_lock {
        Some(lock) => lock.take().await.map(Some),
        None => Ok(None),
    }
}

/// Reads, changes and saves `config.json` under the lock.
pub async fn change_config<T>(
    env: &mut Env,
    change: impl FnOnce(&mut Config) -> Result<T>,
) -> Result<T> {
    let _lock = locked(env).await?;
    let (dir, mut config) = load_config(env)?;
    let result = change(&mut config)?;
    config.save(&dir, &env.redactor)?;
    Ok(result)
}

/// A stored sign-in, ready to send requests.
pub struct Session {
    pub transport: Transport,
    /// As it was when the command started.
    pub credential: Credential,
}

impl Session {
    pub fn open(env: &mut Env, options: &Options) -> Result<Self> {
        let credential = stored(env, options)?;
        Self::of(env, options, credential)
    }

    /// For a sign-in that is read already, so that the whole command uses one.
    pub fn of(env: &Env, options: &Options, credential: Credential) -> Result<Self> {
        let tokens = Arc::new(tokens(env, options, credential.clone())?);
        Ok(Self {
            transport: options.transport(env, options.client()?, tokens),
            credential,
        })
    }
}

/// The tokens of a stored sign-in.
pub fn tokens(env: &Env, options: &Options, credential: Credential) -> Result<StoredTokens> {
    let settings = options.settings(env);
    let cloud = settings.cloud;
    let identity = crate::auth::IdentityClient::new(
        options.client()?,
        settings,
        credential.client_id.clone(),
        credential.tenant_id.clone(),
        env.redactor.clone(),
        env.clock.clone(),
    );
    Ok(StoredTokens::new(identity, cloud, env, credential))
}

/// Ends a command that read no list: `results` as JSON, or `lines` as text.
/// A line is a name and a value, which `--plain` separates by a tab.
pub fn finish(
    env: &mut Env,
    options: &Options,
    results: &Value,
    lines: &[(String, String)],
) -> Result<Outcome> {
    finish_as(env, options, results, lines, &Completeness::local())
}

/// The same for a result that may not be whole.
pub fn finish_as(
    env: &mut Env,
    options: &Options,
    results: &Value,
    lines: &[(String, String)],
    outcome: &Completeness,
) -> Result<Outcome> {
    let code = outcome.exit_code();
    if options.output.format == OutputFormat::Json {
        let count = results.as_array().map_or(1, Vec::len);
        let document = options.output.document(results, count, outcome)?;
        return Ok(Outcome::finished(code, Some(document)));
    }
    let plain = options.output.format == OutputFormat::Plain;
    tell_scope(env, outcome, plain)?;
    let width = lines
        .iter()
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);
    for (name, value) in lines {
        let value = env.redactor.redact_encoded(&sanitize(value));
        let name = env.redactor.redact_encoded(&sanitize(name));
        match plain {
            true => writeln!(env.stdout, "{name}\t{value}")?,
            false => writeln!(env.stdout, "{name:width$}  {value}")?,
        }
    }
    Ok(Outcome::finished(code, None))
}

/// The scope comes first, as in JSON: what has a scope that cannot be told is not
/// printed. A person gets it in words, and a program as one line of JSON.
fn tell_scope(env: &mut Env, outcome: &Completeness, plain: bool) -> Result<()> {
    if !plain {
        let words = outcome.in_words();
        if !words.is_empty() {
            let told = env.redactor.redact_encoded(&sanitize(&words.join("; ")));
            match outcome.lacks_nothing() {
                true => writeln!(env.stderr, "note: {told}")?,
                false => writeln!(env.stderr, "note: this may not be everything: {told}")?,
            }
            env.stderr.flush()?;
        }
        return Ok(());
    }
    if !outcome.is_plainly_complete() {
        let told = serde_json::json!({ "outcome": outcome });
        let (_, line) = printable(env, &told, false, None).ok_or_else(|| {
            PaflowError::message("what the list leaves out cannot be told without a secret")
        })?;
        env.stderr.write_all(&line)?;
        env.stderr.flush()?;
    }
    Ok(())
}

/// The columns that hold what somebody or a service wrote, of any length.
const LONG: [&str; 3] = ["NAME", "TITLE", "WHY"];
/// The columns that hold a time.
const TIMES: [&str; 6] = [
    "CHANGED",
    "CREATED",
    "INSTALLED",
    "LAST RUN",
    "MODIFIED",
    "STARTED",
];
/// What a person sees of a long one.
const WIDEST: usize = 60;

/// A cell for a person who did not pick the columns: a time in whole seconds, and
/// a long text cut.
fn for_a_person(header: &str, cell: String) -> String {
    if LONG.contains(&header) && cell.chars().count() > WIDEST {
        let start: String = cell.chars().take(WIDEST - 1).collect();
        return format!("{}…", start.trim_end());
    }
    match TIMES.contains(&header) {
        true => in_whole_seconds(cell),
        false => cell,
    }
}

/// A time as a person reads it. Anything else stays as it is.
pub fn in_whole_seconds(cell: String) -> String {
    // `2026-01-01T00:00:00.1234567Z`, and nothing else with a dot there.
    let seconds = cell.split_once('.').filter(|(seconds, rest)| {
        let fraction = rest.strip_suffix('Z').unwrap_or_default();
        !fraction.is_empty()
            && fraction.bytes().all(|byte| byte.is_ascii_digit())
            && cell.parse::<jiff::Timestamp>().is_ok()
            && seconds.len() == "2026-01-01T00:00:00".len()
    });
    match seconds {
        Some((seconds, _)) => format!("{seconds}Z"),
        None => cell,
    }
}

/// A table for people and for `--plain`. `--select` picks its columns. JSON
/// always holds the whole records.
pub struct Table {
    headers: &'static [&'static str],
    columns: Vec<usize>,
    /// By `--select`. Then every cell is whole.
    picked: bool,
    left_out: Option<usize>,
    rows: Vec<Vec<String>>,
}

impl Table {
    /// Made before anything is read, so that a wrong column costs nothing, in
    /// every output mode (R-35).
    pub fn new(options: &Options, headers: &'static [&'static str]) -> Result<Self> {
        let all = || headers.join(", ");
        let mut columns = Vec::new();
        for name in options.select.split(',').map(str::trim) {
            if name.is_empty() {
                continue;
            }
            let found = headers
                .iter()
                .position(|header| header.eq_ignore_ascii_case(name))
                // The name is not repeated: it could be anything.
                .ok_or_else(|| {
                    PaflowError::message(format!(
                        "--select names a column that is not here; the columns are {}",
                        all()
                    ))
                })?;
            columns.push(found);
        }
        let picked = !columns.is_empty();
        if columns.is_empty() {
            if !options.select.is_empty() {
                return Err(PaflowError::message(format!(
                    "--select names no column; the columns are {}",
                    all()
                )));
            }
            columns = (0..headers.len()).collect();
        }
        Ok(Self {
            headers,
            columns,
            picked,
            left_out: None,
            rows: Vec::new(),
        })
    }

    pub fn push(&mut self, row: Vec<String>) {
        debug_assert_eq!(row.len(), self.headers.len());
        self.rows
            .push(row.iter().map(|cell| sanitize(cell)).collect());
    }

    /// Without this column for a person who did not pick the columns.
    pub fn leave_out(&mut self, header: &str) {
        if !self.picked {
            self.left_out = self.headers.iter().position(|name| *name == header);
        }
    }

    /// Every output finds a secret as it is written. One that is encoded is
    /// looked for here, as in JSON.
    fn write(&self, out: &mut dyn Write, plain: bool, redactor: &Redactor) -> Result<()> {
        // A program counts on every column.
        let left_out = self.left_out.filter(|_| !plain);
        let columns = self.columns.iter().copied();
        let columns: Vec<usize> = columns.filter(|at| Some(*at) != left_out).collect();
        let pick = |row: &[String]| -> Vec<String> {
            let cells = columns.iter().map(|at| &row[*at]);
            cells.map(|cell| redactor.redact_encoded(cell)).collect()
        };
        let mut lines: Vec<Vec<String>> = self.rows.iter().map(|row| pick(row)).collect();
        if plain {
            for line in lines {
                writeln!(out, "{}", line.join("\t"))?;
            }
            return Ok(());
        }
        // After the search for secrets, which has to see the whole text.
        for line in lines.iter_mut().filter(|_| !self.picked) {
            for (cell, at) in line.iter_mut().zip(&columns) {
                *cell = for_a_person(self.headers[*at], std::mem::take(cell));
            }
        }
        let headers: Vec<String> = self.headers.iter().map(|name| (*name).to_owned()).collect();
        lines.insert(0, pick(&headers));
        let widths: Vec<usize> = (0..columns.len())
            .map(|at| lines.iter().map(|line| line[at].chars().count()).max())
            .map(Option::unwrap_or_default)
            .collect();
        for line in lines {
            let cells: Vec<String> = line
                .iter()
                .zip(&widths)
                .map(|(cell, width)| format!("{cell:width$}"))
                .collect();
            writeln!(out, "{}", cells.join("  ").trim_end())?;
        }
        Ok(())
    }
}

/// Ends a command that read a list. Whatever the output mode and the columns,
/// a scope that is not plainly complete is told (R-36).
pub fn finish_table(
    env: &mut Env,
    options: &Options,
    title: &str,
    table: &Table,
    results: &Value,
    outcome: &Completeness,
) -> Result<Outcome> {
    let code = outcome.exit_code();
    if options.output.format == OutputFormat::Json {
        let count = results.as_array().map_or(1, Vec::len);
        let document = options.output.document(results, count, outcome)?;
        return Ok(Outcome::finished(code, Some(document)));
    }
    let plain = options.output.format == OutputFormat::Plain;
    tell_scope(env, outcome, plain)?;
    if !plain {
        let title = env.redactor.redact_encoded(&sanitize(title));
        writeln!(env.stdout, "{title}")?;
    }
    table.write(&mut env.stdout, plain, &env.redactor)?;
    Ok(Outcome::finished(code, None))
}
