//! `paflow admin …`: the commands that use an administrative route.

use std::io::Write;

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::admin::{self, Details, User, Which};
use crate::capability::Need;
use crate::cli::Outcome;
use crate::commands::bind::{self, BindArgs};
use crate::commands::flow::{
    need_admin, open_admin, AdminDeleteArgs, ChangeArgs, EnableArgs, OnlyFlow, ENVIRONMENTS,
};
use crate::commands::run::{self, Filter};
use crate::commands::variable::{self, SetArgs};
use crate::commands::{
    co_owner, co_owner::CoOwnerArgs, connection, default_environment, enable, finish_table, flow,
    restore, Options, Session, Table, Target,
};
use crate::credential::ResourceName;
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{Place, Surface};
use crate::ids::FlowRef;
use crate::output::OutputFormat;
use crate::overview::{self, Chosen, Recent, KEPT_DAYS, RECENT};
use crate::run::{Rows, Runs};

#[derive(Debug, Clone, Subcommand)]
pub enum AdminCommand {
    #[command(subcommand, about = "Flows of other people")]
    Flow(FlowCommand),
    #[command(subcommand, about = "Runs of other people's flows")]
    Run(RunCommand),
    #[command(
        subcommand,
        about = "Environment variables that flows of other people use"
    )]
    Envvar(VariableCommand),
    #[command(
        subcommand,
        about = "Connection references that flows of other people use"
    )]
    Connref(ReferenceCommand),
}

#[derive(Debug, Clone, Subcommand)]
pub enum ReferenceCommand {
    #[command(
        about = "Bind a connection reference to another connection of yours, whoever's flows use \
                 it, once a plan that names them is approved"
    )]
    Bind(BindArgs),
}

#[derive(Debug, Clone, Subcommand)]
pub enum VariableCommand {
    #[command(
        about = "Give an environment variable another value, whoever's flows use it, once a plan \
                 that names them is approved"
    )]
    Set(SetArgs),
}

#[derive(Debug, Clone, Subcommand)]
pub enum FlowCommand {
    #[command(about = "List every flow of an environment, whoever owns it")]
    List(ListArgs),
    #[command(
        about = "Show chosen flows with what starts each, its newest runs, and whether Dataverse \
                 has its creator as disabled"
    )]
    Overview(OverviewArgs),
    #[command(about = "Show one flow, whoever owns it")]
    Get(OnlyFlow),
    #[command(about = "List who has a flow, whoever owns it")]
    Owners(OnlyFlow),
    #[command(about = "List the flows that call a connector")]
    Uses(UsesArgs),
    #[command(about = "Turn off a flow, whoever owns it, once its plan is approved")]
    Disable(ChangeArgs),
    #[command(about = "Turn on a flow, whoever owns it, after showing a plan. It can run at once")]
    Enable(EnableArgs),
    #[command(
        about = "Delete one flow that is off, whoever owns it, after showing a plan and saving a copy"
    )]
    Delete(AdminDeleteArgs),
    #[command(
        about = "Bring back one deleted flow, turned off, once its plan is approved. Only a flow \
                 without a row in Dataverse"
    )]
    Restore(ChangeArgs),
    #[command(
        about = "Make a person a co-owner of a flow, whoever owns it, after showing a plan. Only a \
                 flow with a row in Dataverse"
    )]
    AddCoOwner(CoOwnerArgs),
    #[command(about = "Take a flow back from a co-owner, whoever owns it, after showing a plan")]
    RemoveCoOwner(CoOwnerArgs),
}

#[derive(Debug, Clone, Subcommand)]
pub enum RunCommand {
    #[command(
        about = "List the runs of a flow, whoever owns it. What a run did, only an owner can read"
    )]
    List(RunsArgs),
}

#[derive(Debug, Clone, Args)]
pub struct ListArgs {
    #[arg(
        help = "The environment, by id or exact display name; --env and the default stand in for it"
    )]
    environment: Option<String>,
    #[arg(
        long,
        help = "Only deleted flows that can still be restored, as far as the service shows them, and \
                those whose state is not known"
    )]
    deleted: bool,
    #[arg(
        long,
        conflicts_with = "deleted",
        help = "Read each flow by itself too, for what starts it and which connectors it uses"
    )]
    details: bool,
    #[arg(long, value_name = "N", help = "Stop after this many",
          value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
}

#[derive(Debug, Clone, Args)]
#[command(group = clap::ArgGroup::new("chosen").required(true).args(["flow", "limit"]))]
pub struct OverviewArgs {
    #[arg(
        help = "The environment, by id or exact display name; --env and the default stand in for it"
    )]
    environment: Option<String>,
    #[arg(
        long,
        value_name = "FLOW",
        help = "One flow, by service:<id>, workflow:<id> or its address in the portal, and not by \
                name. Can be given many times"
    )]
    flow: Vec<String>,
    #[arg(long, value_name = "N", help = "The first N flows, in the order of 'admin flow list'",
          value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
}

impl OverviewArgs {
    fn chosen(&self) -> Result<Chosen> {
        if let Some(limit) = self.limit {
            return Ok(Chosen::First(limit as usize));
        }
        let read = |typed: &String| {
            match FlowRef::parse(&crate::cloud::PUBLIC, typed)? {
            // Each name would cost a read of the whole list.
            FlowRef::Name(_) => Err(PaflowError::message(
                "here a flow is named by service:<id> or workflow:<id>, as 'paflow admin flow list' \
                 shows it",
            )),
            flow => Ok(flow),
        }
        };
        let these: Result<Vec<_>> = self.flow.iter().map(read).collect();
        these.map(Chosen::These)
    }
}

#[derive(Debug, Clone, Args)]
pub struct UsesArgs {
    #[arg(
        help = "The environment, by id or exact display name; --env and the default stand in for it"
    )]
    environment: Option<String>,
    #[arg(
        long,
        value_name = "NAME",
        help = "The connector, such as shared_office365, as 'connection list' names it"
    )]
    connector: String,
}

#[derive(Debug, Clone, Args)]
pub struct RunsArgs {
    #[command(flatten)]
    flow: OnlyFlow,
    #[command(flatten)]
    filter: Filter,
}

const SERVICE: Need = Need::Admin(&[ENVIRONMENTS, &[ResourceName::FlowService]]);

impl AdminCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        let place = |environment: &Option<String>| target.choose(environment.as_deref());
        match self {
            Self::Flow(FlowCommand::List(args)) => place(&args.environment).map(|_| SERVICE),
            Self::Flow(FlowCommand::Overview(args)) => {
                args.chosen()?;
                place(&args.environment)?;
                Ok(Need::Admin(&[
                    ENVIRONMENTS,
                    &[ResourceName::FlowService],
                    &[ResourceName::Dataverse],
                ]))
            }
            Self::Flow(FlowCommand::Uses(args)) => {
                admin::connector(&args.connector)?;
                place(&args.environment)?;
                Ok(Need::Admin(&[&[ResourceName::PowerPlatformApi]]))
            }
            Self::Flow(FlowCommand::Disable(args)) => args.need_as_administrator(target),
            Self::Flow(FlowCommand::Enable(args)) => args.change.need_as_administrator(target),
            Self::Flow(FlowCommand::Delete(args)) => args.need_as_administrator(target),
            Self::Flow(FlowCommand::Restore(args)) => restore::need(&args.read(target)?),
            Self::Flow(FlowCommand::AddCoOwner(args) | FlowCommand::RemoveCoOwner(args)) => {
                args.need(target)
            }
            Self::Envvar(VariableCommand::Set(args)) => args.need(target, true),
            Self::Connref(ReferenceCommand::Bind(args)) => args.need(target, true),
            Self::Flow(FlowCommand::Get(flow)) => need_admin(flow, target).map(|()| SERVICE),
            Self::Run(RunCommand::List(args)) => need_admin(&args.flow, target).map(|()| SERVICE),
            Self::Flow(FlowCommand::Owners(flow)) => {
                need_admin(flow, target)?;
                Ok(Need::Admin(&[
                    ENVIRONMENTS,
                    &[ResourceName::FlowService],
                    &[ResourceName::Dataverse],
                ]))
            }
        }
    }
}

pub async fn run(env: &mut Env, options: &Options, command: AdminCommand) -> Result<Outcome> {
    match command {
        AdminCommand::Flow(FlowCommand::List(args)) => list(env, options, args).await,
        AdminCommand::Flow(FlowCommand::Overview(args)) => overview(env, options, args).await,
        AdminCommand::Connref(ReferenceCommand::Bind(args)) => {
            bind::bind(env, options, args, true).await
        }
        AdminCommand::Envvar(VariableCommand::Set(args)) => {
            variable::set(env, options, args, true).await
        }
        AdminCommand::Flow(FlowCommand::Get(args)) => get(env, options, args).await,
        AdminCommand::Flow(FlowCommand::Owners(args)) => {
            connection::owners(env, options, args, true).await
        }
        AdminCommand::Flow(FlowCommand::Disable(args)) => {
            flow::disable(env, options, args, true).await
        }
        AdminCommand::Flow(FlowCommand::Enable(args)) => {
            enable::enable(env, options, args, true).await
        }
        AdminCommand::Flow(FlowCommand::Delete(args)) => {
            flow::delete(env, options, args.delete, true, args.saved_definition).await
        }
        AdminCommand::Flow(FlowCommand::Restore(args)) => {
            restore::restore(env, options, args).await
        }
        AdminCommand::Flow(FlowCommand::AddCoOwner(args)) => {
            co_owner::change(env, options, args, true).await
        }
        AdminCommand::Flow(FlowCommand::RemoveCoOwner(args)) => {
            co_owner::change(env, options, args, false).await
        }
        AdminCommand::Flow(FlowCommand::Uses(args)) => uses(env, options, args).await,
        AdminCommand::Run(RunCommand::List(args)) => runs(env, options, args).await,
    }
}

/// A sign-in that may use these routes, and the environment.
async fn open(
    env: &mut Env,
    options: &Options,
    environment: Option<&str>,
    surface: Surface,
) -> Result<(Session, Place)> {
    let session = Session::open(env, options)?;
    admin::allowed(&session.credential)?;
    surface.is_had(&session.credential)?;
    let default = default_environment(env, &session.credential)?;
    let target = options.target(default.as_deref());
    target.choose(environment)?;
    let target = options.target(default.as_deref()).place(environment)?;
    let place = Place::find(&session, &target).await?;
    Ok((session, place))
}

fn with_details(document: &mut Value, details: Option<&Details>) {
    document["connectors"] = json!(details.and_then(|details| details.connectors.as_ref()));
    if let Some(details) = details {
        document["triggers"] = json!(details.triggers);
        document["suspension_reason"] = json!(details.reason);
    }
}

async fn list(env: &mut Env, options: &Options, args: ListArgs) -> Result<Outcome> {
    let headers: &[&str] = match args.details {
        true => &["NAME", "STATE", "TRIGGER", "CONNECTORS", "MODIFIED", "FLOW"],
        false => &["NAME", "STATE", "CREATOR", "MODIFIED", "FLOW"],
    };
    let mut table = Table::new(options, headers)?;
    let (session, place) =
        open(env, options, args.environment.as_deref(), Surface::Service).await?;
    let which = match args.deleted {
        true => Which::Deleted,
        false => Which::Present,
    };
    let limit = args.limit.map(|limit| limit as usize);
    let mut flows = admin::list(&session, &place, which, limit).await?;
    // The other forms can have an outcome on stderr, alone on its line (R-36).
    let human = options.output.format == OutputFormat::Human;
    let details = match args.details {
        true => {
            if human {
                let count = flows.rows.len();
                writeln!(env.stderr, "note: reading {count} flows, one request each")?;
            }
            admin::details(&session, &place, &mut flows).await?
        }
        false => vec![None; flows.rows.len()],
    };
    let mut results = Vec::new();
    for (row, details) in flows.rows.iter().zip(&details) {
        let mut document = row.document();
        with_details(&mut document, details.as_ref());
        results.push(document);
        let name = row.name.clone().unwrap_or_default();
        let state = row.state.as_str().to_owned();
        let modified = row.modified.clone().unwrap_or_default();
        table.push(match args.details {
            true => {
                let told = details.as_ref();
                let triggers = told.and_then(|told| told.triggers.clone());
                let connectors = told.and_then(|told| told.connectors.as_ref());
                let connectors = connectors.map(|names| names.join(", "));
                vec![
                    name,
                    state,
                    triggers.unwrap_or_default().join(", "),
                    connectors.unwrap_or_else(|| "unknown".to_owned()),
                    modified,
                    row.reference(),
                ]
            }
            false => {
                let creator = row.creator_in_entra.as_ref().map(|id| id.as_str());
                let creator = creator.unwrap_or_default().to_owned();
                vec![name, state, creator, modified, row.reference()]
            }
        });
    }
    if human && flows.rows.is_empty() {
        let note = match which {
            Which::Present => "no flow was found",
            Which::Deleted => {
                "no deleted flow was found. The service shows only those without a row in Dataverse"
            }
        };
        writeln!(env.stderr, "note: {note}")?;
    }
    let count = flows.rows.len();
    let first = match (flows.outcome.limited, which) {
        (true, Which::Present) => format!("The first {count} flows"),
        (true, Which::Deleted) => format!("The first {count} deleted flows"),
        (false, Which::Present) => "All flows".to_owned(),
        (false, Which::Deleted) => "Deleted flows".to_owned(),
    };
    let title = format!(
        "{first} in {}, as an administrator sees them",
        place.title()
    );
    finish_table(
        env,
        options,
        &title,
        &table,
        &json!(results),
        &flows.outcome,
    )
}

/// The time of the last run, how it ended, and how many of the newest failed.
fn told(recent: Option<&Recent>) -> [String; 3] {
    let Some(recent) = recent else {
        return ["unknown"; 3].map(str::to_owned);
    };
    let Some(last) = &recent.last else {
        return [&*format!("none in {KEPT_DAYS} days"), "", ""].map(str::to_owned);
    };
    [
        last.course.started.clone().unwrap_or_default(),
        match recent.mixed {
            true => format!("{}, mixed", last.course.status.as_str()),
            false => last.course.status.as_str().to_owned(),
        },
        match recent.unknown {
            0 => format!("{} of {}", recent.failed, recent.read),
            unknown => format!("{} of {}, {unknown} unknown", recent.failed, recent.read),
        },
    ]
}

async fn overview(env: &mut Env, options: &Options, args: OverviewArgs) -> Result<Outcome> {
    let now = env.clock.now();
    let chosen = args.chosen()?;
    let mut table = Table::new(
        options,
        &[
            "NAME",
            "STATE",
            "TRIGGER",
            "LAST RUN",
            "RESULT",
            "FAILED",
            "CREATOR",
            "IN DATAVERSE",
            "FLOW",
        ],
    )?;
    let (session, place) =
        open(env, options, args.environment.as_deref(), Surface::Service).await?;
    let human = options.output.format == OutputFormat::Human;
    if human {
        let count = match &chosen {
            Chosen::These(these) => these.len(),
            Chosen::First(count) => *count,
        };
        writeln!(
            env.stderr,
            "note: reading {}, two requests each",
            match count {
                1 => "one flow".to_owned(),
                _ => format!("up to {count} flows"),
            }
        )?;
    }
    let (rows, outcome) = overview::read(&session, &place, chosen, now).await?;
    for row in &rows {
        let [last, ended, failed] = told(row.recent.as_ref());
        let flow = row.flow.as_ref();
        let state = flow.map_or("unknown", |flow| flow.state.as_str());
        let triggers = row.details.as_ref().and_then(|told| told.triggers.clone());
        let id = flow.and_then(|flow| flow.creator_in_entra.as_ref());
        let name = row.creator.as_ref().and_then(|one| one.name.clone());
        let account = match row.creator.as_ref().and_then(|one| one.disabled) {
            Some(true) => "disabled",
            Some(false) => "enabled",
            None => "unknown",
        };
        table.push(vec![
            flow.and_then(|flow| flow.name.clone()).unwrap_or_default(),
            state.to_owned(),
            triggers.unwrap_or_default().join(", "),
            last,
            ended,
            failed,
            name.or(id.map(|id| id.as_str().to_owned()))
                .unwrap_or_default(),
            account.to_owned(),
            row.reference.clone(),
        ]);
    }
    if human {
        writeln!(
            env.stderr,
            "note: FAILED counts the newest {RECENT} runs at most. The flow service keeps runs for \
             {KEPT_DAYS} days, so a flow without one can still be needed, such as once a year"
        )?;
        let mixed = |row: &overview::Row| row.recent.as_ref().is_some_and(|one| one.mixed);
        if rows.iter().any(mixed) {
            writeln!(
                env.stderr,
                "note: mixed means that other runs started less than a second from the last one, and \
                 that not all of them are known to have ended like it. Where there are more runs \
                 than were read, one of those can even be the last"
            )?;
        }
        let by_a_person = |row: &overview::Row| {
            let triggers = row.details.as_ref().and_then(|told| told.triggers.as_ref());
            triggers.is_some_and(|all| all.len() == 1 && all[0] == STARTED_ON_A_ROW)
        };
        if rows.iter().any(by_a_person) {
            writeln!(
                env.stderr,
                "note: {STARTED_ON_A_ROW} is as a rule a flow that a person starts, on a row or \
                 an item that they selected"
            )?;
        }
    }
    let results: Vec<Value> = rows.iter().map(overview::Row::document).collect();
    let title = format!(
        "{} in {}, as an administrator sees them",
        match rows.len() {
            1 => "One flow".to_owned(),
            count => format!("{count} flows"),
        },
        place.title()
    );
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}

/// What starts such a flow is seen in definitions that people published, and is not
/// in Microsoft's documentation (Community).
const STARTED_ON_A_ROW: &str = "Request/ApiConnection";

async fn get(env: &mut Env, options: &Options, args: OnlyFlow) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let (place, reference) = open_admin(env, options, &session, &args).await?;
    let (found, details) = admin::find(&session, &place, &reference).await?;
    let connectors = match &details.connectors {
        Some(names) => names.join(", "),
        None => "unknown".to_owned(),
    };
    let more = (!connectors.is_empty()).then(|| ("connectors".to_owned(), connectors));
    let mut document = found.document();
    with_details(&mut document, Some(&details));
    crate::commands::flow::show(env, options, &place, &found, document, more)
}

async fn uses(env: &mut Env, options: &Options, args: UsesArgs) -> Result<Outcome> {
    let connector = admin::connector(&args.connector)?;
    let mut table = Table::new(options, &["NAME", "STATE", "TRIGGER", "OPERATIONS", "FLOW"])?;
    let (session, place) = open(env, options, args.environment.as_deref(), Surface::Ppapi).await?;
    let Rows { rows, outcome } = admin::uses(&session, &place, &connector).await?;
    for row in &rows {
        table.push(vec![
            row.name.clone().unwrap_or_default(),
            row.state.as_str().to_owned(),
            crate::commands::solution::yes(row.starts),
            row.operations.join(", "),
            row.reference(),
        ]);
    }
    let human = options.output.format == OutputFormat::Human;
    if human && rows.is_empty() {
        writeln!(
            env.stderr,
            "note: no flow was found. The service says the same of a connector that does not \
             exist, and flows without a row in Dataverse are not searched"
        )?;
    }
    let results: Vec<Value> = rows.iter().map(User::document).collect();
    let title = format!(
        "Flows with a row in Dataverse that call {connector} in {}",
        place.title()
    );
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}

async fn runs(env: &mut Env, options: &Options, args: RunsArgs) -> Result<Outcome> {
    let now = env.clock.now();
    let wanted = args.filter.read(now)?;
    let mut table = run::table(options)?;
    let session = Session::open(env, options)?;
    let (place, reference) = open_admin(env, options, &session, &args.flow).await?;
    let (flow, _) = admin::find(&session, &place, &reference).await?;
    let runs = Runs::of(&session, &place, &flow)?.as_administrator();
    let found = runs.list(&wanted, now).await?;
    run::show(env, options, &mut table, &place, &flow, &found, false)
}
