//! `paflow run …`.

use std::io::Write;
use std::path::PathBuf;

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::flow::{
    need_on_copy, need_on_service, open_on_copy, open_on_service, read_to_change_a_run,
};
use crate::commands::{cancel, finish, finish_as, finish_table, Options, Session, Table, Target};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::files::{Existing, NewFile};
use crate::flow::{Flow, Place, Surface};
use crate::ids::{ActionName, EnvironmentRef, FlowRef, RepetitionName, RunId};
use crate::output::{Completeness, OutputFormat, Reason};
use crate::routes::MAX_CONTENT_BYTES;
use crate::run::{moment, Action, Rows, Run, Runs, Side, Status, Wanted};
use crate::run_copy;
use crate::safety::Approval;

#[derive(Debug, Clone, Subcommand)]
pub enum RunCommand {
    #[command(about = "List the runs of a flow, newest first")]
    List(ListArgs),
    #[command(about = "Show one run: how it ended, when, and why")]
    Get(OneRun),
    #[command(about = "List what each action of a run did, in the order they started")]
    Actions(ActionsArgs),
    #[command(about = "Save what went into one action of a run, or what came out of it")]
    Content(ContentArgs),
    #[command(about = "Cancel one run of a flow of your own that is going, after showing a plan")]
    Cancel(CancelArgs),
}

/// Which runs are wanted.
#[derive(Debug, Clone, Args)]
pub struct Filter {
    #[arg(long, value_enum, help = "Only runs that ended, or stand, like this")]
    status: Option<Status>,
    #[arg(
        long,
        value_name = "TIME",
        help = "Only runs that started then or later: 2026-12-29, 2026-12-29T10:00:00Z, 12h or 7d"
    )]
    since: Option<String>,
    #[arg(long, value_name = "TIME", help = "Only runs that started before then")]
    until: Option<String>,
    #[arg(long, value_name = "N", help = "Stop after this many",
          value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
}

impl Filter {
    pub fn read(&self, now: jiff::Timestamp) -> Result<Wanted> {
        let time =
            |typed: &Option<String>| typed.as_deref().map(|text| moment(text, now)).transpose();
        let (since, until) = (time(&self.since)?, time(&self.until)?);
        if since
            .zip(until)
            .is_some_and(|(since, until)| since >= until)
        {
            return Err(PaflowError::message(
                "--since is not before --until, so no run could match",
            ));
        }
        Ok(Wanted {
            status: self.status,
            since,
            until,
            limit: self.limit.map(|limit| limit as usize),
        })
    }
}

#[derive(Debug, Clone, Args)]
pub struct ListArgs {
    #[arg(
        num_args = 1..=2,
        required = true,
        value_names = ["ENVIRONMENT", "FLOW"],
        help = "The environment, which can be left out, and the flow as in 'flow get'"
    )]
    target: Vec<String>,
    #[command(flatten)]
    filter: Filter,
    #[arg(
        long,
        value_enum,
        default_value = "service",
        help = "Who is asked. dataverse and ppapi have a copy that can lack runs, so a list from \
                there exits 4"
    )]
    source: ListSource,
    #[arg(
        long,
        help = "With a copy: do not exit 4 merely because it can lack runs"
    )]
    accept_lossy: bool,
}

/// Where the runs of a flow are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum ListSource {
    Service,
    Dataverse,
    Ppapi,
}

impl ListArgs {
    /// Which copy is asked, if it is one.
    fn copy(&self) -> Result<Option<Surface>> {
        match self.source {
            ListSource::Service if self.accept_lossy => Err(PaflowError::message(
                "--accept-lossy is for --source dataverse and --source ppapi",
            )),
            ListSource::Service => Ok(None),
            ListSource::Dataverse => Ok(Some(Surface::Dataverse)),
            ListSource::Ppapi => Ok(Some(Surface::Ppapi)),
        }
    }
}

#[derive(Debug, Clone, Args)]
pub struct OneRun {
    #[arg(
        num_args = 2..=3,
        required = true,
        value_names = ["ENVIRONMENT", "FLOW", "RUN"],
        help = "The environment, which can be left out, the flow as in 'flow get', and the run's \
                id from 'run list'"
    )]
    target: Vec<String>,
}

#[derive(Debug, Clone, Args)]
pub struct CancelArgs {
    #[arg(
        num_args = 2..=3,
        required = true,
        value_names = ["ENVIRONMENT", "FLOW", "RUN"],
        help = "The environment, which no default stands in for, the flow as in 'flow get', and \
                the run's id from 'run list'"
    )]
    target: Vec<String>,
    #[command(flatten)]
    pub approval: Approval,
}

impl CancelArgs {
    pub fn read(&self, target: Target) -> Result<(EnvironmentRef, FlowRef, RunId, Need)> {
        let (flow, run) = split(&self.target, "a run")?;
        let (place, flow, need) = read_to_change_a_run(flow, target)?;
        Ok((place, flow, RunId::parse(run)?, need))
    }
}

#[derive(Debug, Clone, Args)]
pub struct ActionsArgs {
    #[command(flatten)]
    run: OneRun,
    #[arg(
        long,
        value_name = "ACTION",
        help = "Show each time that this action ran in its loop or, for a loop, each round"
    )]
    repetitions: Option<String>,
}

#[derive(Debug, Clone, Args)]
#[command(group = clap::ArgGroup::new("side").required(true).args(["input", "output"]))]
pub struct ContentArgs {
    #[arg(
        num_args = 3..=4,
        required = true,
        value_names = ["ENVIRONMENT", "FLOW", "RUN", "ACTION"],
        help = "The environment, which can be left out, the flow as in 'flow get', the run's id, \
                and the action's name from 'run actions'"
    )]
    target: Vec<String>,
    #[arg(
        long,
        value_name = "NAME",
        help = "For an action in a loop: which time, as 'run actions --repetitions' names it"
    )]
    repetition: Option<String>,
    #[arg(long, help = "What went into the action")]
    input: bool,
    #[arg(long, help = "What came out of it")]
    output: bool,
    #[arg(
        long,
        value_name = "FILE",
        help = "Where to save it. It can hold other people's data, so nothing of it is printed"
    )]
    out: PathBuf,
    #[arg(long, help = "Replace the file if it exists")]
    force: bool,
}

type OneAction<'a> = (&'a [String], RunId, ActionName, Option<RepetitionName>);

impl ContentArgs {
    fn read(&self) -> Result<OneAction<'_>> {
        let (rest, action) = split(&self.target, "a run and an action")?;
        let (flow, run) = split(rest, "a run and an action")?;
        let repetition = self.repetition.as_deref().map(RepetitionName::parse);
        Ok((
            flow,
            RunId::parse(run)?,
            ActionName::parse(action)?,
            repetition.transpose()?,
        ))
    }
}

/// The last word, and the ones before it that name the flow.
pub fn split<'a>(words: &'a [String], what: &str) -> Result<(&'a [String], &'a str)> {
    let (last, flow) = words
        .split_last()
        .filter(|(_, flow)| !flow.is_empty())
        .ok_or_else(|| PaflowError::message(format!("name a flow and {what}")))?;
    Ok((flow, last))
}

impl OneRun {
    fn read(&self) -> Result<(&[String], RunId)> {
        let (flow, run) = split(&self.target, "a run")?;
        Ok((flow, RunId::parse(run)?))
    }
}

impl ActionsArgs {
    fn action(&self) -> Result<Option<ActionName>> {
        self.repetitions
            .as_deref()
            .map(ActionName::parse)
            .transpose()
    }
}

impl RunCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        let flow = match self {
            Self::List(args) => match args.copy()? {
                Some(source) => return need_on_copy(&args.target, target, source),
                None => &args.target[..],
            },
            Self::Get(run) => run.read()?.0,
            Self::Actions(args) => {
                args.action()?;
                args.run.read()?.0
            }
            Self::Content(args) => args.read()?.0,
            Self::Cancel(args) => return Ok(args.read(target)?.3),
        };
        need_on_service(flow, target)
    }
}

pub async fn run(env: &mut Env, options: &Options, command: RunCommand) -> Result<Outcome> {
    match command {
        RunCommand::List(args) => list(env, options, args).await,
        RunCommand::Get(args) => get(env, options, args).await,
        RunCommand::Actions(args) => actions(env, options, args).await,
        RunCommand::Content(args) => content(env, options, args).await,
        RunCommand::Cancel(args) => cancel::cancel(env, options, args).await,
    }
}

async fn list(env: &mut Env, options: &Options, args: ListArgs) -> Result<Outcome> {
    let copy = args.copy()?;
    let mut table = table(options)?;
    let now = env.clock.now();
    let wanted = args.filter.read(now)?;
    let session = Session::open(env, options)?;
    let (place, flow) = match copy {
        None => open_on_service(env, options, &session, &args.target).await?,
        Some(source) => open_on_copy(env, options, &session, &args.target, source).await?,
    };
    let found = match copy {
        None => {
            let runs = Runs::of(&session, &place, &flow)?;
            runs.list(&wanted, now).await?
        }
        Some(source) => {
            let accepted = args.accept_lossy;
            run_copy::list(&session, &place, &flow, source, &wanted, accepted, now).await?
        }
    };
    show(
        env,
        options,
        &mut table,
        &place,
        &flow,
        &found,
        copy.is_some(),
    )
}

pub fn table(options: &Options) -> Result<Table> {
    Table::new(
        options,
        &["STARTED", "STATUS", "TOOK", "TRIGGER", "RUN", "WHY"],
    )
}

/// A list of runs, of the flow service or of a copy.
pub fn show(
    env: &mut Env,
    options: &Options,
    table: &mut Table,
    place: &Place,
    flow: &Flow,
    Rows { rows, outcome }: &Rows<Run>,
    is_copy: bool,
) -> Result<Outcome> {
    for row in rows {
        table.push(vec![
            row.course.started.clone().unwrap_or_default(),
            row.course.status.as_str().to_owned(),
            row.course.took(),
            row.trigger
                .clone()
                .or_else(|| row.trigger_type.clone())
                .unwrap_or_default(),
            row.id.as_str().to_owned(),
            row.course.why(),
        ]);
    }
    // The other forms can have an outcome on stderr, alone on its line (R-36).
    let human = options.output.format == OutputFormat::Human;
    if human && rows.is_empty() {
        let note = match is_copy {
            false => {
                "The flow service keeps runs for 30 days, and 'paflow trigger history' shows \
                 whether a trigger looked and did not fire"
            }
            true => {
                "That proves nothing: the copy can lack runs, and gets one some minutes after it \
                 ended"
            }
        };
        writeln!(env.stderr, "note: no run was found. {note}")?;
    }
    let results: Vec<Value> = rows.iter().map(Run::document).collect();
    let first = match outcome.limited {
        true => format!("The newest {} runs", rows.len()),
        false => "Runs".to_owned(),
    };
    let name = flow.name.clone().unwrap_or_else(|| flow.reference());
    let title = format!(
        "{first} of {name} in {}, newest first. {}",
        place.title(),
        match is_copy {
            false => "The flow service keeps runs for 30 days",
            true => "This is Dataverse's copy, which can lack runs",
        }
    );
    finish_table(env, options, &title, table, &json!(results), outcome)
}

async fn get(env: &mut Env, options: &Options, args: OneRun) -> Result<Outcome> {
    let (words, id) = args.read()?;
    let session = Session::open(env, options)?;
    let (place, flow) = open_on_service(env, options, &session, words).await?;
    let found = Runs::of(&session, &place, &flow)?.get(&id).await?;
    let course = &found.course;
    let (code, message) = course.error.clone().unwrap_or_default();
    let status = match (&course.raw_status, course.status) {
        (Some(raw), Status::Unknown) => format!("unknown ({raw})"),
        (_, status) => status.as_str().to_owned(),
    };
    let lines: Vec<(String, String)> = [
        ("environment", Some(place.title())),
        ("flow", flow.name.clone()),
        ("run", Some(found.id.as_str().to_owned())),
        ("status", Some(status)),
        ("why", message),
        ("code", code.or_else(|| course.code.clone())),
        ("trigger", found.trigger.clone()),
        ("started", course.started.clone()),
        ("ended", course.ended.clone()),
        ("took", Some(course.took()).filter(|took| !took.is_empty())),
        ("tracking id", found.tracking.clone()),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name.to_owned(), value?)))
    .collect();
    let mut document = found.document();
    document["flow"] = json!({ "name": flow.name, "reference": flow.reference() });
    finish(env, options, &document, &lines)
}

async fn content(env: &mut Env, options: &Options, args: ContentArgs) -> Result<Outcome> {
    let (words, id, action, repetition) = args.read()?;
    let existing = match args.force {
        true => Existing::Replace,
        false => Existing::Keep,
    };
    let side = match args.input {
        true => Side::Input,
        false => Side::Output,
    };
    // A file that cannot be written costs no request.
    let mut file = NewFile::create(&args.out, existing, MAX_CONTENT_BYTES as u64)?;
    let session = Session::open(env, options)?;
    let (place, flow) = open_on_service(env, options, &session, words).await?;
    let runs = Runs::of(&session, &place, &flow)?;
    let found = runs
        .content(&id, &action, repetition.as_ref(), side)
        .await?;
    file.append(&found.bytes)?;
    // A warning that cannot be printed leaves no file.
    let agrees = found.has_stated_size();
    let mut outcome = Completeness::local();
    if !agrees {
        outcome = outcome.short_of(Reason::StoppedEarly);
        writeln!(
            env.stderr,
            "warning: the service states another size for this content than what it sent, so \
             nothing shows that the file is whole"
        )?;
    }
    let shown = file.place()?.display().to_string();
    let bytes = found.bytes.len();
    let document = json!({
        "file": shown,
        "bytes": bytes,
        "stated_bytes": found.stated,
        "size_agrees": agrees,
        "content_type": found.kind,
        "side": side.as_str(),
        "action": found.action.name,
        "repetition": found.action.repetition,
        "run": id.as_str(),
        "flow": { "name": flow.name, "reference": flow.reference() },
    });
    let lines: Vec<(String, String)> = [
        ("flow", flow.name.clone()),
        ("action", Some(found.action.name.clone())),
        ("repetition", found.action.repetition.clone()),
        ("content", Some(side.as_str().to_owned())),
        ("type", found.kind.clone()),
        ("saved to", Some(shown)),
        ("bytes", Some(bytes.to_string())),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name.to_owned(), value?)))
    .collect();
    finish_as(env, options, &document, &lines, &outcome)
}

/// An action that ran, by the service in less than a millisecond.
fn timeless(row: &Action) -> bool {
    row.course.milliseconds() == Some(0) && row.course.status != Status::Skipped
}

async fn actions(env: &mut Env, options: &Options, args: ActionsArgs) -> Result<Outcome> {
    let repeated = args.repetitions.is_some();
    let headers: &[&str] = match repeated {
        true => &["REPETITION", "STATUS", "CODE", "STARTED", "TOOK", "WHY"],
        false => &["ACTION", "TYPE", "STATUS", "CODE", "STARTED", "TOOK", "WHY"],
    };
    let mut table = Table::new(options, headers)?;
    let (words, id) = args.run.read()?;
    let action = args.action()?;
    let session = Session::open(env, options)?;
    let (place, flow) = open_on_service(env, options, &session, words).await?;
    let runs = Runs::of(&session, &place, &flow)?;
    let Rows { rows, outcome } = match &action {
        Some(name) => runs.repetitions(&id, name).await?,
        None => runs.actions(&id).await?,
    };
    let human = options.output.format == OutputFormat::Human;
    for row in &rows {
        let mut cells = match repeated {
            true => vec![row.repetition.clone().unwrap_or_default()],
            false => vec![row.name.clone(), row.kind.clone().unwrap_or_default()],
        };
        cells.extend([
            row.course.status.as_str().to_owned(),
            row.course.code.clone().unwrap_or_default(),
            row.course.started.clone().unwrap_or_default(),
            match row.course.status {
                // It never ran, so it took no time and not 0ms.
                Status::Skipped if human => String::new(),
                _ if human && timeless(row) => "-".to_owned(),
                _ => row.course.took(),
            },
            row.course.why(),
        ]);
        table.push(cells);
    }
    if human && rows.iter().any(timeless) {
        writeln!(
            env.stderr,
            "note: '-' stands where the service gave less than a millisecond from the start to the \
             end, as it does for an action in a loop. --repetitions shows how long each round of one took"
        )?;
    }
    // The list can tell no reason, most of all for a step in a loop, whose outputs
    // are there by the round alone.
    let silent = |row: &&Action| {
        let failed = matches!(row.course.status, Status::Failed | Status::TimedOut);
        failed && row.course.why().is_empty()
    };
    let told_by_its_output =
        |row: &&Action| row.outputs.as_ref().is_some_and(|output| !output.hidden);
    let quiet: Vec<&Action> = rows.iter().filter(silent).collect();
    if human && !quiet.is_empty() {
        let content = "paflow run content ENVIRONMENT FLOW RUN ACTION";
        let how = match (quiet.iter().any(told_by_its_output), repeated) {
            (true, true) => {
                format!(". Its output can: '{content} --repetition NAME --output --out FILE'")
            }
            (true, false) => format!(". Its output can: '{content} --output --out FILE'"),
            (false, false) => format!(
                ". For a step in a loop, --repetitions names the rounds that failed, and the output \
                 of one can: '{content} --repetition NAME --output --out FILE'"
            ),
            (false, true) => String::new(),
        };
        writeln!(
            env.stderr,
            "note: the service gives no reason for a step that failed{how}"
        )?;
    }
    // As with the time that one took, less than a millisecond is none.
    let tied = |pair: &[Action]| {
        let both = pair[0].course.start().zip(pair[1].course.start());
        both.is_some_and(|(one, other)| other.duration_since(one).as_millis() == 0)
    };
    if human && rows.windows(2).any(tied) {
        writeln!(
            env.stderr,
            "note: some of these have one and the same start, as those in a loop can. The order \
             among them does not say which ran first"
        )?;
    }
    let results: Vec<Value> = rows.iter().map(Action::document).collect();
    let what = match action {
        Some(name) => format!("Repetitions of {name}"),
        None => "Actions".to_owned(),
    };
    let name = flow.name.clone().unwrap_or_else(|| flow.reference());
    let title = format!("{what} in run {id} of {name}, in the order they started");
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}
