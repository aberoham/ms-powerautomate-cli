//! `paflow run …`.

use std::io::Write;

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::flow::{need_on_service, open_on_service};
use crate::commands::{finish, finish_table, Options, Session, Table, Target};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::ids::{ActionName, RunId};
use crate::output::OutputFormat;
use crate::run::{moment, Action, Rows, Run, Runs, Status, Wanted};

#[derive(Debug, Clone, Subcommand)]
pub enum RunCommand {
    #[command(about = "List the runs of a flow, newest first, as the flow service keeps them")]
    List(ListArgs),
    #[command(about = "Show one run: how it ended, when, and why")]
    Get(OneRun),
    #[command(about = "List what each action of a run did, in the order they started")]
    Actions(ActionsArgs),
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
            Self::List(args) => &args.target[..],
            Self::Get(run) => run.read()?.0,
            Self::Actions(args) => {
                args.action()?;
                args.run.read()?.0
            }
        };
        need_on_service(flow, target)
    }
}

pub async fn run(env: &mut Env, options: &Options, command: RunCommand) -> Result<Outcome> {
    match command {
        RunCommand::List(args) => list(env, options, args).await,
        RunCommand::Get(args) => get(env, options, args).await,
        RunCommand::Actions(args) => actions(env, options, args).await,
    }
}

async fn list(env: &mut Env, options: &Options, args: ListArgs) -> Result<Outcome> {
    let mut table = Table::new(
        options,
        &["STARTED", "STATUS", "TOOK", "TRIGGER", "RUN", "WHY"],
    )?;
    let now = env.clock.now();
    let time = |typed: &Option<String>| typed.as_deref().map(|text| moment(text, now)).transpose();
    let wanted = Wanted {
        status: args.status,
        since: time(&args.since)?,
        until: time(&args.until)?,
        limit: args.limit.map(|limit| limit as usize),
    };
    if wanted
        .since
        .zip(wanted.until)
        .is_some_and(|(since, until)| since >= until)
    {
        return Err(PaflowError::message(
            "--since is not before --until, so no run could match",
        ));
    }
    let session = Session::open(env, options)?;
    let (place, flow) = open_on_service(env, options, &session, &args.target).await?;
    let runs = Runs::of(&session, &place, &flow)?;
    let Rows { rows, outcome } = runs.list(&wanted, now).await?;
    for row in &rows {
        table.push(vec![
            row.course.started.clone().unwrap_or_default(),
            row.course.status.as_str().to_owned(),
            row.course.took(),
            row.trigger.clone().unwrap_or_default(),
            row.id.as_str().to_owned(),
            row.course.why(),
        ]);
    }
    // The other forms can have an outcome on stderr, alone on its line (R-36).
    let human = options.output.format == OutputFormat::Human;
    if human && rows.is_empty() {
        writeln!(
            env.stderr,
            "note: no run was found. The flow service keeps runs for 30 days, and 'paflow trigger \
             history' shows whether a trigger looked and did not fire"
        )?;
    }
    let results: Vec<Value> = rows.iter().map(Run::document).collect();
    let first = match outcome.limited {
        true => format!("The newest {} runs", rows.len()),
        false => "Runs".to_owned(),
    };
    let name = flow.name.clone().unwrap_or_else(|| flow.reference());
    let title = format!(
        "{first} of {name} in {}, newest first. The flow service keeps runs for 30 days",
        place.title()
    );
    finish_table(env, options, &title, &table, &json!(results), &outcome)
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
    for row in &rows {
        let mut cells = match repeated {
            true => vec![row.repetition.clone().unwrap_or_default()],
            false => vec![row.name.clone(), row.kind.clone().unwrap_or_default()],
        };
        cells.extend([
            row.course.status.as_str().to_owned(),
            row.course.code.clone().unwrap_or_default(),
            row.course.started.clone().unwrap_or_default(),
            row.course.took(),
            row.course.why(),
        ]);
        table.push(cells);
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
