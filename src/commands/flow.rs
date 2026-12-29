//! `paflow flow …`.

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::capability::Need;
use crate::cli::Outcome;
use crate::cloud::PUBLIC;
use crate::commands::{default_environment, finish, finish_table, Options, Session, Table, Target};
use crate::credential::ResourceName;
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Flow, Flows, Place, State, Surface};
use crate::ids::{EnvironmentRef, FlowRef};

#[derive(Debug, Clone, Subcommand)]
pub enum FlowCommand {
    #[command(about = "List the flows of an environment, as one service shows them")]
    List(ListArgs),
    #[command(about = "Show one flow: its state, its ids, its owner and what starts it")]
    Get(GetArgs),
}

#[derive(Debug, Clone, Args)]
pub struct ListArgs {
    #[arg(
        help = "The environment, by id or exact display name, or org:<host> for a Dataverse \
                  organisation; --env and the default stand in for it"
    )]
    environment: Option<String>,
    #[arg(
        long,
        value_enum,
        help = "Who is asked; by default the first of these that the sign-in has"
    )]
    source: Option<Surface>,
    #[arg(
        long,
        value_enum,
        help = "Only flows in this state, and those whose state is not known"
    )]
    state: Option<State>,
    #[arg(long, value_name = "N", help = "Stop after this many",
          value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
}

#[derive(Debug, Clone, Args)]
pub struct GetArgs {
    #[arg(
        num_args = 1..=2,
        required = true,
        value_names = ["ENVIRONMENT", "FLOW"],
        help = "The environment, which can be left out, and the flow: its exact name, an id, \
                service:<id>, workflow:<id>, unique:<id>, resource:<id>, or its address in the portal"
    )]
    target: Vec<String>,
    #[arg(long, value_enum, help = "Who is asked")]
    source: Option<OneSource>,
}

/// The services that show one flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum OneSource {
    Service,
    Dataverse,
}

impl From<OneSource> for Surface {
    fn from(source: OneSource) -> Self {
        match source {
            OneSource::Service => Self::Service,
            OneSource::Dataverse => Self::Dataverse,
        }
    }
}

const ENVIRONMENTS: &[ResourceName] = &[ResourceName::PowerPlatformApi, ResourceName::FlowService];

/// What it takes to ask `source` about a place.
fn need(place: &EnvironmentRef, source: Option<Surface>) -> Result<Need> {
    if let EnvironmentRef::Organisation(_) = place {
        return match source {
            None | Some(Surface::Dataverse) => Ok(Need::All(&[&[ResourceName::Dataverse]])),
            Some(_) => Err(PaflowError::message(
                "org:<host> has Dataverse alone, so --source can only be dataverse",
            )),
        };
    }
    Ok(Need::All(match source {
        None => &[
            ENVIRONMENTS,
            &[
                ResourceName::FlowService,
                ResourceName::Dataverse,
                ResourceName::PowerPlatformApi,
            ],
        ],
        Some(Surface::Service) => &[ENVIRONMENTS, &[ResourceName::FlowService]],
        Some(Surface::Dataverse) => &[ENVIRONMENTS, &[ResourceName::Dataverse]],
        Some(Surface::Ppapi) => &[ENVIRONMENTS, &[ResourceName::PowerPlatformApi]],
    }))
}

impl GetArgs {
    /// The place and the flow. An address of the portal names both, and is
    /// checked against an environment that was typed.
    fn read(&self, target: Target) -> Result<(EnvironmentRef, FlowRef)> {
        let (environment, flow) = match self.target.as_slice() {
            [flow] => (None, flow),
            [environment, flow] => (Some(environment.as_str()), flow),
            _ => return Err(PaflowError::message("name one flow")),
        };
        let flow = FlowRef::parse(&PUBLIC, flow)?;
        let typed = environment.is_some() || target.env_is_flag;
        let place = match &flow {
            FlowRef::Portal { environment, .. } if !typed => {
                EnvironmentRef::IdOrName(environment.as_str().to_owned())
            }
            _ => target.place(environment)?,
        };
        Ok((place, flow))
    }

    fn source(&self) -> Option<Surface> {
        self.source.map(Surface::from)
    }
}

impl FlowCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        match self {
            Self::List(args) => need(&target.place(args.environment.as_deref())?, args.source),
            Self::Get(args) => {
                let (place, flow) = args.read(target)?;
                let native = flow::native(&flow, args.source())?;
                match (native, &place, &flow) {
                    // The Power Platform API lists flows, by name too, and
                    // shows none alone.
                    (None, EnvironmentRef::IdOrName(_), FlowRef::Bare(_)) => Ok(Need::All(&[
                        ENVIRONMENTS,
                        &[ResourceName::FlowService, ResourceName::Dataverse],
                    ])),
                    _ => need(&place, native),
                }
            }
        }
    }
}

pub async fn run(env: &mut Env, options: &Options, command: FlowCommand) -> Result<Outcome> {
    match command {
        FlowCommand::List(args) => list(env, options, args).await,
        FlowCommand::Get(args) => get(env, options, args).await,
    }
}

async fn list(env: &mut Env, options: &Options, args: ListArgs) -> Result<Outcome> {
    let mut table = Table::new(
        options,
        &["NAME", "STATE", "KIND", "TRIGGER", "MODIFIED", "FLOW"],
    )?;
    let session = Session::open(env, options)?;
    let default = default_environment(env, &session.credential)?;
    let target = options
        .target(default.as_deref())
        .place(args.environment.as_deref())?;
    // What cannot be asked is refused before anything is sent.
    need(&target, args.source)?;
    let place = Place::find(&session, &target).await?;
    let surface = match args.source {
        Some(surface) => surface,
        None => Surface::choose(&session.credential, &place)?,
    };
    let limit = args.limit.map(|limit| limit as usize);
    let Flows { rows, outcome } = flow::list(&session, &place, surface, args.state, limit).await?;
    for row in &rows {
        table.push(vec![
            row.name.clone().unwrap_or_default(),
            row.state.as_str().to_owned(),
            row.other_kind().unwrap_or_default().to_owned(),
            row.triggers.clone().unwrap_or_default().join(", "),
            row.modified.clone().unwrap_or_default(),
            row.reference(),
        ]);
    }
    let results: Vec<Value> = rows.iter().map(Flow::document).collect();
    let name = surface.name().as_str();
    let covers = outcome.sources[name].covers.clone().unwrap_or_default();
    let title = format!("Flows in {}, from {name}: {covers}", place.title());
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}

async fn get(env: &mut Env, options: &Options, args: GetArgs) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let default = default_environment(env, &session.credential)?;
    let (target, reference) = args.read(options.target(default.as_deref()))?;
    // What cannot be asked is refused before anything is sent.
    if let Some(surface) = flow::native(&reference, args.source())? {
        need(&target, Some(surface))?;
    }
    let place = Place::find(&session, &target).await?;
    let found = flow::find(&session, &place, &reference, args.source()).await?;
    let shown = |id: Option<&str>| id.map(str::to_owned);
    let seen: Vec<&str> = found.seen_on.iter().map(|on| on.name().as_str()).collect();
    let state = match &found.raw_state {
        Some(raw) => format!("{} ({raw})", found.state.as_str()),
        None => found.state.as_str().to_owned(),
    };
    let lines: Vec<(String, String)> = [
        match place.environment {
            Some(_) => ("environment", Some(place.title())),
            None => ("organisation", Some(place.title())),
        },
        ("name", found.name.clone()),
        ("state", Some(state)),
        ("why", found.reason.clone()),
        ("trigger", found.triggers.as_ref().map(|all| all.join(", "))),
        (
            "service",
            shown(found.service.as_ref().map(|id| id.as_str())),
        ),
        (
            "workflow",
            shown(found.workflow.as_ref().map(|id| id.as_str())),
        ),
        ("unique", shown(found.unique.as_ref().map(|id| id.as_str()))),
        (
            "resource",
            shown(found.resource.as_ref().map(|id| id.as_str())),
        ),
        (
            "owner in dataverse",
            shown(found.owner.as_ref().map(|id| id.as_str())),
        ),
        (
            "owner in entra",
            shown(found.owner_in_entra.as_ref().map(|id| id.as_str())),
        ),
        (
            "creator in entra",
            shown(found.creator_in_entra.as_ref().map(|id| id.as_str())),
        ),
        ("created", found.created.clone()),
        ("modified", found.modified.clone()),
        ("managed", found.managed.map(|managed| managed.to_string())),
        ("modern flow type", found.modern_flow_type.clone()),
        ("seen on", Some(seen.join(", "))),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name.to_owned(), value?)))
    .collect();
    let mut document = found.document();
    document["environment"] = match &place.environment {
        Some(environment) => json!({ "id": environment.id.as_str(), "name": environment.name }),
        None => Value::Null,
    };
    finish(env, options, &document, &lines)
}

/// Kept beside `need`, which has to ask for the same.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environments_are_read_from_the_same_services_as_env_does() {
        assert_eq!(crate::environment::Source::NEED, Need::All(&[ENVIRONMENTS]));
    }
}
