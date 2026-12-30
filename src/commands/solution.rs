//! `paflow solution …`, `paflow connref …` and `paflow envvar …`.

use std::io::Write;

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::bind::{self, BindArgs};
use crate::commands::flow::need_dataverse;
use crate::commands::variable::{self, SetArgs};
use crate::commands::{default_environment, finish_table, Options, Session, Table, Target};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{Flow, Place, Surface};
use crate::output::OutputFormat;
use crate::run::Rows;
use crate::solution::{ConnectionReference, Organisation, Solution};

#[derive(Debug, Clone, Subcommand)]
pub enum SolutionCommand {
    #[command(about = "List the solutions of an environment")]
    List(In),
    #[command(about = "List the flows that a solution has as its parts")]
    Flows(FlowsArgs),
}

#[derive(Debug, Clone, Subcommand)]
pub enum ConnrefCommand {
    #[command(about = "List the connection references, and whether each is bound to a connection")]
    List(In),
    #[command(
        about = "Bind a connection reference to another connection of yours, once a plan that names \
                 the flows that use it is approved. Only your own flows may use it"
    )]
    Bind(BindArgs),
}

#[derive(Debug, Clone, Subcommand)]
pub enum EnvvarCommand {
    #[command(about = "List the environment variables, without their values")]
    List(VariablesArgs),
    #[command(
        about = "Give an environment variable another value, once a plan that names the flows that \
                 use it is approved. Only your own flows may use it"
    )]
    Set(SetArgs),
}

#[derive(Debug, Clone, Args)]
pub struct In {
    #[arg(
        help = "The environment, by id or exact display name, or org:<host> for a Dataverse \
                  organisation; --env and the default stand in for it"
    )]
    pub environment: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct FlowsArgs {
    #[arg(
        num_args = 1..=2,
        required = true,
        value_names = ["ENVIRONMENT", "SOLUTION"],
        help = "The environment, which can be left out, and the solution: its unique name, its \
                exact title or its id"
    )]
    target: Vec<String>,
}

#[derive(Debug, Clone, Args)]
pub struct VariablesArgs {
    #[command(flatten)]
    place: In,
    #[arg(
        long,
        help = "Print the values too. One can be a password that somebody put there"
    )]
    show_values: bool,
}

impl FlowsArgs {
    fn read(&self) -> Result<(Option<&str>, &str)> {
        // The parser asks for one or two.
        let (environment, solution) = match &self.target[..] {
            [environment, solution] => (Some(environment.as_str()), solution.as_str()),
            words => (None, words.last().map_or("", String::as_str)),
        };
        match solution.trim().is_empty() {
            true => Err(PaflowError::message("name a solution")),
            false => Ok((environment, solution)),
        }
    }
}

impl SolutionCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        need_dataverse(
            match self {
                Self::List(place) => place.environment.as_deref(),
                Self::Flows(args) => args.read()?.0,
            },
            target,
        )
    }
}

impl ConnrefCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        match self {
            Self::List(place) => need_dataverse(place.environment.as_deref(), target),
            Self::Bind(args) => args.need(target, false),
        }
    }
}

impl EnvvarCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        match self {
            Self::List(args) => need_dataverse(args.place.environment.as_deref(), target),
            Self::Set(args) => args.need(target, false),
        }
    }
}

pub async fn open(
    env: &mut Env,
    options: &Options,
    session: &Session,
    place: &In,
    surface: Surface,
) -> Result<Place> {
    // Before anything is sent.
    surface.is_had(&session.credential)?;
    let default = default_environment(env, &session.credential)?;
    let target = options.target(default.as_deref());
    Place::find(session, &target.place(place.environment.as_deref())?).await
}

pub fn yes(known: Option<bool>) -> String {
    match known {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    }
    .to_owned()
}

pub async fn solution(
    env: &mut Env,
    options: &Options,
    command: SolutionCommand,
) -> Result<Outcome> {
    match command {
        SolutionCommand::List(place) => list(env, options, place).await,
        SolutionCommand::Flows(args) => flows(env, options, args).await,
    }
}

async fn list(env: &mut Env, options: &Options, place: In) -> Result<Outcome> {
    let mut table = Table::new(
        options,
        &["NAME", "TITLE", "VERSION", "MANAGED", "INSTALLED"],
    )?;
    let session = Session::open(env, options)?;
    let place = open(env, options, &session, &place, Surface::Dataverse).await?;
    let found = Organisation::of(&session, &place)
        .await?
        .solutions()
        .await?;
    for row in &found.rows {
        table.push(vec![
            row.name.clone(),
            row.title.clone().unwrap_or_default(),
            row.version.clone().unwrap_or_default(),
            yes(row.managed),
            row.installed.clone().unwrap_or_default(),
        ]);
    }
    let results: Vec<Value> = found.rows.iter().map(Solution::document).collect();
    let title = format!("Solutions in {}", place.title());
    finish_table(
        env,
        options,
        &title,
        &table,
        &json!(results),
        &found.outcome,
    )
}

async fn flows(env: &mut Env, options: &Options, args: FlowsArgs) -> Result<Outcome> {
    let mut table = Table::new(options, &["NAME", "STATE", "MODIFIED", "FLOW"])?;
    let (environment, wanted) = args.read()?;
    let session = Session::open(env, options)?;
    let place = In {
        environment: environment.map(str::to_owned),
    };
    let place = open(env, options, &session, &place, Surface::Dataverse).await?;
    let organisation = Organisation::of(&session, &place).await?;
    let solution = organisation.solution(wanted).await?;
    let Rows { rows, outcome } = organisation.flows(&solution).await?;
    for row in &rows {
        table.push(vec![
            row.name.clone().unwrap_or_default(),
            row.state.as_str().to_owned(),
            row.modified.clone().unwrap_or_default(),
            row.reference(),
        ]);
    }
    let human = options.output.format == OutputFormat::Human;
    if human && outcome.unresolved > 0 {
        writeln!(
            env.stderr,
            "note: {} more parts of this solution could be flows, and this account cannot read \
             them",
            outcome.unresolved
        )?;
    }
    let results: Vec<Value> = rows.iter().map(Flow::document).collect();
    let title = format!(
        "Flows of the solution {} in {}",
        solution.name,
        place.title()
    );
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}

pub async fn connref(env: &mut Env, options: &Options, command: ConnrefCommand) -> Result<Outcome> {
    let place = match command {
        ConnrefCommand::List(place) => place,
        ConnrefCommand::Bind(args) => return bind::bind(env, options, args, false).await,
    };
    let mut table = Table::new(options, &["NAME", "TITLE", "CONNECTOR", "BOUND", "MANAGED"])?;
    let session = Session::open(env, options)?;
    let place = open(env, options, &session, &place, Surface::Dataverse).await?;
    let found = Organisation::of(&session, &place)
        .await?
        .references()
        .await?;
    for row in &found.rows {
        table.push(vec![
            row.name.clone(),
            row.title.clone().unwrap_or_default(),
            row.connector_name().to_owned(),
            yes(row.bound),
            yes(row.managed),
        ]);
    }
    let results: Vec<Value> = found
        .rows
        .iter()
        .map(ConnectionReference::document)
        .collect();
    let title = format!("Connection references in {}", place.title());
    finish_table(
        env,
        options,
        &title,
        &table,
        &json!(results),
        &found.outcome,
    )
}

pub async fn envvar(env: &mut Env, options: &Options, command: EnvvarCommand) -> Result<Outcome> {
    let args = match command {
        EnvvarCommand::List(args) => args,
        EnvvarCommand::Set(args) => return variable::set(env, options, args, false).await,
    };
    let headers: &[&str] = match args.show_values {
        true => &["NAME", "TITLE", "TYPE", "SET BY", "MANAGED", "VALUE"],
        false => &["NAME", "TITLE", "TYPE", "SET BY", "MANAGED"],
    };
    let mut table = Table::new(options, headers)?;
    let session = Session::open(env, options)?;
    let place = open(env, options, &session, &args.place, Surface::Dataverse).await?;
    let found = Organisation::of(&session, &place)
        .await?
        .variables()
        .await?;
    for row in &found.rows {
        let mut cells = vec![
            row.name.clone(),
            row.title.clone().unwrap_or_default(),
            row.kind.to_owned(),
            row.from().to_owned(),
            yes(row.managed),
        ];
        if args.show_values {
            let counts = row.value.as_ref().or(row.default.as_ref());
            cells.push(match row.from() {
                "unknown" => String::new(),
                _ => counts.cloned().unwrap_or_default(),
            });
        }
        table.push(cells);
    }
    let shown = |row: &crate::solution::Variable| row.document(args.show_values);
    let results: Vec<Value> = found.rows.iter().map(shown).collect();
    let title = format!("Environment variables in {}", place.title());
    finish_table(
        env,
        options,
        &title,
        &table,
        &json!(results),
        &found.outcome,
    )
}
