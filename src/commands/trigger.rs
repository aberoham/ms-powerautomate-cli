//! `paflow trigger …`.

use std::io::Write;

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::flow::{need_on_service, open_on_service};
use crate::commands::run::split;
use crate::commands::{finish_table, Options, Session, Table, Target};
use crate::env::Env;
use crate::error::Result;
use crate::flow::State;
use crate::ids::TriggerName;
use crate::output::OutputFormat;
use crate::run::{Firing, Rows, Runs, Trigger};

#[derive(Debug, Clone, Subcommand)]
pub enum TriggerCommand {
    #[command(about = "List what starts a flow. A flow that is off shows nothing")]
    List(ListArgs),
    #[command(about = "List each time that a trigger looked, and whether it started a run")]
    History(HistoryArgs),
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
}

#[derive(Debug, Clone, Args)]
pub struct HistoryArgs {
    #[arg(
        num_args = 2..=3,
        required = true,
        value_names = ["ENVIRONMENT", "FLOW", "TRIGGER"],
        help = "The environment, which can be left out, the flow as in 'flow get', and the \
                trigger's name from 'trigger list'"
    )]
    target: Vec<String>,
    #[arg(long, value_name = "N", help = "Stop after this many",
          value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
}

impl HistoryArgs {
    fn read(&self) -> Result<(&[String], TriggerName)> {
        let (flow, trigger) = split(&self.target, "a trigger")?;
        Ok((flow, TriggerName::parse(trigger)?))
    }
}

impl TriggerCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        let flow = match self {
            Self::List(args) => &args.target[..],
            Self::History(args) => args.read()?.0,
        };
        need_on_service(flow, target)
    }
}

pub async fn run(env: &mut Env, options: &Options, command: TriggerCommand) -> Result<Outcome> {
    match command {
        TriggerCommand::List(args) => list(env, options, args).await,
        TriggerCommand::History(args) => history(env, options, args).await,
    }
}

async fn list(env: &mut Env, options: &Options, args: ListArgs) -> Result<Outcome> {
    let mut table = Table::new(options, &["TRIGGER", "STATE", "CHANGED"])?;
    let session = Session::open(env, options)?;
    let (place, flow) = open_on_service(env, options, &session, &args.target).await?;
    let Rows { rows, outcome } = Runs::of(&session, &place, &flow)?.triggers().await?;
    for row in &rows {
        table.push(vec![
            row.name.clone(),
            row.state.clone().unwrap_or_default(),
            row.changed.clone().unwrap_or_default(),
        ]);
    }
    // The other forms can have an outcome on stderr, alone on its line (R-36).
    let human = options.output.format == OutputFormat::Human;
    if human && rows.is_empty() && flow.state != State::On {
        writeln!(
            env.stderr,
            "note: the flow service lists the triggers of a flow only while it is on, and the \
             state of this one is: {}",
            flow.state.as_str()
        )?;
    }
    let results: Vec<Value> = rows.iter().map(Trigger::document).collect();
    let name = flow.name.clone().unwrap_or_else(|| flow.reference());
    let title = format!("Triggers of {name} in {}", place.title());
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}

async fn history(env: &mut Env, options: &Options, args: HistoryArgs) -> Result<Outcome> {
    let mut table = Table::new(
        options,
        &["STARTED", "STATUS", "FIRED", "CODE", "RUN", "WHY"],
    )?;
    let (words, trigger) = args.read()?;
    let limit = args.limit.map(|limit| limit as usize);
    let session = Session::open(env, options)?;
    let (place, flow) = open_on_service(env, options, &session, words).await?;
    let runs = Runs::of(&session, &place, &flow)?;
    let Rows { rows, outcome } = runs.history(&trigger, limit).await?;
    for row in &rows {
        let fired = match row.fired {
            Some(true) => "yes",
            Some(false) => "no",
            None => "unknown",
        };
        table.push(vec![
            row.course.started.clone().unwrap_or_default(),
            row.course.status.as_str().to_owned(),
            fired.to_owned(),
            row.course.code.clone().unwrap_or_default(),
            row.run.clone().unwrap_or_default(),
            row.course.why(),
        ]);
    }
    let results: Vec<Value> = rows.iter().map(Firing::document).collect();
    let name = flow.name.clone().unwrap_or_else(|| flow.reference());
    let title = format!("History of the trigger {trigger} of {name}, newest first");
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}
