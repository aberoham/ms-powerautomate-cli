//! `paflow flow …`.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use serde_json::{json, Value};

use crate::capability::Need;
use crate::cli::Outcome;
use crate::cloud::PUBLIC;
use crate::commands::saved::{SavedDefinition, MAX_SAVED_BYTES};
use crate::commands::{
    default_environment, enable, finish, finish_table, in_whole_seconds, update,
    update::UpdateArgs, Options, Session, Table, Target,
};
use crate::config::config_dir;
use crate::credential::ResourceName;
use crate::definition::{self, Change, Saved};
use crate::env::Env;
use crate::error::{PaflowError, Result};
use crate::files::{ensure_private_dir, Existing, NewFile};
use crate::flow::{self, Flow, Flows, Join, Place, State, Surface};
use crate::http::random;
use crate::ids::{EnvironmentRef, FlowRef, Guid};
use crate::inventory;
use crate::output::{sanitize, Completeness, OutputFormat, Source, SourceStatus};
use crate::routes::{
    WriteRequest, ADMIN_DELETE_FLOW, ADMIN_STOP_FLOW, CHANGE_WORKFLOW, DELETE_FLOW,
    DELETE_WORKFLOW, MAX_DEFINITION_BYTES, STOP_FLOW,
};
use crate::run;
use crate::safety::{self, Answer, Approval, Consequence, Found, PlanInput, Planned, WritePlan};
use crate::subject::{At, Subject, Told};

#[derive(Debug, Clone, Subcommand)]
pub enum FlowCommand {
    #[command(about = "List the flows of an environment, as one service or two show them")]
    List(ListArgs),
    #[command(about = "Show one flow: its state, its ids, its owner and what starts it")]
    Get(OneFlow),
    #[command(about = "Save the definition of a flow to a file")]
    Definition(DefinitionArgs),
    #[command(
        about = "List the connections that a flow uses, and whether each is there and works"
    )]
    Connections(OnlyFlow),
    #[command(about = "List who has a flow: its owner, and whomever it is shared with")]
    Owners(OnlyFlow),
    #[command(about = "Compare a saved definition with the flow as it is now")]
    Diff(DiffArgs),
    #[command(about = "Turn a flow off, once its plan is approved")]
    Disable(ChangeArgs),
    #[command(about = "Turn on one flow of your own, after showing a plan. It can run at once")]
    Enable(EnableArgs),
    #[command(
        about = "Replace the definition of one flow of your own with a saved one, after showing a plan"
    )]
    Update(UpdateArgs),
    #[command(about = "Delete one flow that is off, after showing a plan and saving a copy")]
    Delete(DeleteArgs),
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
        help = "Who is asked; by default the first of the three that the sign-in has. all is the \
                flow service and Dataverse, joined"
    )]
    source: Option<ListSource>,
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
pub struct OneFlow {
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

/// A flow that more than one service is asked about.
#[derive(Debug, Clone, Args)]
pub struct OnlyFlow {
    #[arg(
        num_args = 1..=2,
        required = true,
        value_names = ["ENVIRONMENT", "FLOW"],
        help = "The environment, which can be left out, and the flow as in 'flow get'"
    )]
    target: Vec<String>,
}

#[derive(Debug, Clone, Args)]
pub struct DefinitionArgs {
    #[command(flatten)]
    flow: OneFlow,
    #[arg(
        long,
        value_name = "FILE",
        help = "Where to save it. What a maker typed into an action is in it, secrets too"
    )]
    out: PathBuf,
    #[arg(long, help = "Replace the file if it exists")]
    force: bool,
    #[arg(
        long,
        help = "Save the service's answer byte for byte. 'flow diff' does not read that"
    )]
    raw: bool,
}

#[derive(Debug, Clone, Args)]
pub struct ChangeArgs {
    #[arg(
        num_args = 1..=2,
        required = true,
        value_names = ["ENVIRONMENT", "FLOW"],
        help = "The environment, which no default stands in for, and the flow as in 'flow get'"
    )]
    target: Vec<String>,
    #[command(flatten)]
    pub approval: Approval,
}

#[derive(Debug, Clone, Args)]
pub struct EnableArgs {
    #[command(flatten)]
    pub change: ChangeArgs,
    #[arg(
        long,
        help = "Beside --yes: accept that a change at the last moment is not noticed, where the \
                service cannot guard against it"
    )]
    pub accept_unconditional: bool,
}

#[derive(Debug, Clone, Args)]
pub struct DeleteArgs {
    #[command(flatten)]
    change: ChangeArgs,
    #[arg(
        long,
        help = "Beside --yes: accept that a change at the last moment is not noticed, where the \
                service cannot guard against it"
    )]
    accept_unconditional: bool,
    #[arg(
        long,
        value_name = "DIR",
        help = "Save the copy in this folder, which must exist. Without it, the copy goes to \
                'backups' in the configuration folder"
    )]
    backup_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Args)]
pub struct AdminDeleteArgs {
    #[command(flatten)]
    pub delete: DeleteArgs,
    #[arg(
        long,
        value_name = "FILE",
        help = "Name in the plan a file that 'flow definition' saved of this flow, where the copy \
                would have no definition. The file is checked, and only read"
    )]
    pub saved_definition: Option<PathBuf>,
}

#[derive(Debug, Clone, Args)]
pub struct DiffArgs {
    #[arg(
        num_args = 2..=3,
        required = true,
        value_names = ["ENVIRONMENT", "FLOW", "FILE"],
        help = "The environment, which can be left out, the flow as in 'flow get', and the file \
                that 'flow definition' saved"
    )]
    target: Vec<String>,
    #[arg(
        long,
        help = "Show what each value was and is, and not only where they differ"
    )]
    show_values: bool,
}

/// The services that list flows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum ListSource {
    /// The flow service, which the portal uses.
    Service,
    /// The rows in Dataverse.
    Dataverse,
    /// The Power Platform API.
    Ppapi,
    /// The flow service and Dataverse, joined where the flow service states it.
    All,
}

impl ListSource {
    /// `None` for all.
    fn one(self) -> Option<Surface> {
        match self {
            Self::Service => Some(Surface::Service),
            Self::Dataverse => Some(Surface::Dataverse),
            Self::Ppapi => Some(Surface::Ppapi),
            Self::All => None,
        }
    }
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

pub(crate) const ENVIRONMENTS: &[ResourceName] =
    &[ResourceName::PowerPlatformApi, ResourceName::FlowService];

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

/// What it takes to read what Dataverse alone has.
pub fn need_dataverse(environment: Option<&str>, target: Target) -> Result<Need> {
    need(&target.place(environment)?, Some(Surface::Dataverse))
}

/// What it takes to ask both the flow service and Dataverse.
fn need_both(place: &EnvironmentRef) -> Result<Need> {
    need(place, Some(Surface::Service))?;
    Ok(Need::All(&[
        ENVIRONMENTS,
        &[ResourceName::FlowService],
        &[ResourceName::Dataverse],
    ]))
}

/// What it takes to find a flow whose kind of reference is known, on `source`.
fn need_of_one(
    place: &EnvironmentRef,
    flow: &FlowRef,
    source: Option<Surface>,
) -> Result<Option<Need>> {
    match (flow::native(flow), source) {
        (None, None) => Ok(None),
        (Some(native), Some(source)) if native != source => need_both(place).map(Some),
        (native, source) => need(place, native.or(source)).map(Some),
    }
}

impl ListArgs {
    fn need(&self, place: &EnvironmentRef) -> Result<Need> {
        match self.source {
            Some(ListSource::All) => need_both(place),
            source => need(place, source.and_then(ListSource::one)),
        }
    }
}

impl DiffArgs {
    /// The flow, and the file that it is compared with. The services are
    /// known only once the file is read.
    fn read(&self) -> Result<(OneFlow, &str)> {
        let (file, target) = self
            .target
            .split_last()
            .ok_or_else(|| PaflowError::message("name a flow and a file"))?;
        let target = target.to_vec();
        Ok((
            OneFlow {
                target,
                source: None,
            },
            file,
        ))
    }
}

impl ChangeArgs {
    pub fn read(&self, target: Target) -> Result<(EnvironmentRef, FlowRef)> {
        read_flow(&self.target, target, Target::typed)
    }
}

/// The place and the flow. An address of the portal names both, and is
/// checked against an environment that was typed.
fn read_flow<'t>(
    words: &[String],
    target: Target<'t>,
    choose: impl Fn(&Target<'t>, Option<&str>) -> Result<EnvironmentRef>,
) -> Result<(EnvironmentRef, FlowRef)> {
    let (environment, flow) = match words {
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
        _ => choose(&target, environment)?,
    };
    Ok((place, flow))
}

impl OneFlow {
    fn read(&self, target: Target) -> Result<(EnvironmentRef, FlowRef)> {
        read_flow(&self.target, target, Target::place)
    }

    fn source(&self) -> Option<Surface> {
        self.source.map(Surface::from)
    }

    /// `list_is_enough` where nothing is wanted that a list does not show.
    fn need(&self, target: Target, source: Option<Surface>, list_is_enough: bool) -> Result<Need> {
        let (place, flow) = self.read(target)?;
        if let Some(need) = need_of_one(&place, &flow, source)? {
            return Ok(need);
        }
        let by_list = list_is_enough && matches!(flow, FlowRef::Name(_));
        match &place {
            // The Power Platform API lists flows, by name too, and shows none
            // alone.
            EnvironmentRef::IdOrName(_) if !by_list => Ok(Need::All(&[
                ENVIRONMENTS,
                &[ResourceName::FlowService, ResourceName::Dataverse],
            ])),
            _ => need(&place, None),
        }
    }

    /// The place and the reference, once it is known that they can be asked.
    async fn open(
        &self,
        env: &mut Env,
        options: &Options,
        session: &Session,
        source: Option<Surface>,
    ) -> Result<(Place, FlowRef)> {
        let default = default_environment(env, &session.credential)?;
        let (target, reference) = self.read(options.target(default.as_deref()))?;
        // What cannot be asked is refused before anything is sent.
        need_of_one(&target, &reference, source)?;
        Ok((Place::find(session, &target).await?, reference))
    }
}

/// What it takes to read something of a flow that the flow service alone has.
pub fn need_on_service(words: &[String], target: Target) -> Result<Need> {
    let (place, flow) = read_flow(words, target, Target::place)?;
    match need_of_one(&place, &flow, Some(Surface::Service))? {
        Some(need) => Ok(need),
        None => need(&place, Some(Surface::Service)),
    }
}

/// The same for a change to one of its runs: no default stands in for the
/// environment, and the flow is looked up as for every change.
pub fn read_to_change_a_run(
    words: &[String],
    target: Target,
) -> Result<(EnvironmentRef, FlowRef, Need)> {
    let (place, flow) = read_flow(words, target, Target::typed)?;
    if let EnvironmentRef::Organisation(_) = place {
        return Err(PaflowError::message(
            "org:<host> has Dataverse alone, and only the flow service holds runs",
        ));
    }
    // Where the environment has a database, Dataverse is asked as well.
    let need = Need::Change(match flow::native(&flow) {
        Some(Surface::Dataverse) => &[
            ENVIRONMENTS,
            &[ResourceName::FlowService],
            &[ResourceName::Dataverse],
        ],
        _ => &[ENVIRONMENTS, &[ResourceName::FlowService]],
    });
    Ok((place, flow, need))
}

/// What it takes to read the runs of a flow that `source` has a copy of.
pub fn need_on_copy(words: &[String], target: Target, source: Surface) -> Result<Need> {
    let (place, flow) = read_flow(words, target, Target::place)?;
    let known = match flow {
        FlowRef::Workflow(_) | FlowRef::Bare(_) | FlowRef::Name(_) => true,
        FlowRef::Unique(_) | FlowRef::Resource(_) => source == Surface::Dataverse,
        // Only the flow service knows these, and a copy is for whoever lacks it.
        FlowRef::Service(_) | FlowRef::Portal { .. } => false,
    };
    match known {
        true => need(&place, Some(source)),
        false => Err(PaflowError::message(
            "a copy knows a flow by its row in Dataverse: give its name, or workflow:<id>",
        )),
    }
}

/// The place and the flow, as `source` shows it, which has a copy of its runs.
pub async fn open_on_copy(
    env: &mut Env,
    options: &Options,
    session: &Session,
    words: &[String],
    source: Surface,
) -> Result<(Place, Flow)> {
    let default = default_environment(env, &session.credential)?;
    let target = || options.target(default.as_deref());
    need_on_copy(words, target(), source)?;
    source.is_had(&session.credential)?;
    let (place, reference) = read_flow(words, target(), Target::place)?;
    let place = Place::find(session, &place).await?;
    let flow = match source {
        Surface::Ppapi => flow::on_platform(session, &place, &reference).await?,
        _ => flow::find(session, &place, &reference, Some(source)).await?,
    };
    Ok((place, flow))
}

/// The place and the reference, for a command that asks more than one service.
pub async fn open_any(
    env: &mut Env,
    options: &Options,
    session: &Session,
    args: &OnlyFlow,
) -> Result<(Place, FlowRef)> {
    let default = default_environment(env, &session.credential)?;
    let target = options.target(default.as_deref());
    let (target, reference) = read_flow(&args.target, target, Target::place)?;
    // What cannot be asked is refused before anything is sent.
    need_of_one(&target, &reference, None)?;
    Ok((Place::find(session, &target).await?, reference))
}

/// Whether an administrative route can be asked about this flow at all.
pub fn need_admin(args: &OnlyFlow, target: Target) -> Result<()> {
    let (place, _) = read_flow(&args.target, target, Target::place)?;
    no_organisation(&place)
}

fn no_organisation(place: &EnvironmentRef) -> Result<()> {
    match place {
        EnvironmentRef::IdOrName(_) => Ok(()),
        EnvironmentRef::Organisation(_) => Err(PaflowError::message(
            "org:<host> has Dataverse alone, and an administrative route needs an environment",
        )),
    }
}

/// The place and the reference, for an administrative route.
pub async fn open_admin(
    env: &mut Env,
    options: &Options,
    session: &Session,
    args: &OnlyFlow,
) -> Result<(Place, FlowRef)> {
    crate::admin::allowed(&session.credential)?;
    Surface::Service.is_had(&session.credential)?;
    let default = default_environment(env, &session.credential)?;
    need_admin(args, options.target(default.as_deref()))?;
    let target = options.target(default.as_deref());
    let (target, reference) = read_flow(&args.target, target, Target::place)?;
    Ok((Place::find(session, &target).await?, reference))
}

/// The place and the flow, as the flow service shows it.
pub async fn open_on_service(
    env: &mut Env,
    options: &Options,
    session: &Session,
    words: &[String],
) -> Result<(Place, Flow)> {
    let default = default_environment(env, &session.credential)?;
    need_on_service(words, options.target(default.as_deref()))?;
    let target = options.target(default.as_deref());
    let (target, reference) = read_flow(words, target, Target::place)?;
    let place = Place::find(session, &target).await?;
    let flow = flow::find(session, &place, &reference, Some(Surface::Service)).await?;
    Ok((place, flow))
}

impl FlowCommand {
    pub fn need(&self, target: Target) -> Result<Need> {
        match self {
            Self::List(args) => args.need(&target.place(args.environment.as_deref())?),
            Self::Get(flow) | Self::Definition(DefinitionArgs { flow, .. }) => {
                flow.need(target, flow.source(), matches!(self, Self::Get(_)))
            }
            Self::Connections(args) => {
                let (place, flow) = read_flow(&args.target, target, Target::place)?;
                Ok(match (&place, flow::native(&flow)) {
                    (EnvironmentRef::Organisation(_), native) => return need(&place, native),
                    (_, Some(Surface::Service)) => Need::All(&[
                        &[ResourceName::FlowService],
                        &[ResourceName::PowerPlatformApi],
                    ]),
                    (_, Some(_)) => Need::All(&[
                        &[ResourceName::Dataverse],
                        &[ResourceName::PowerPlatformApi],
                    ]),
                    (_, None) => Need::All(&[
                        &[ResourceName::FlowService, ResourceName::Dataverse],
                        &[ResourceName::PowerPlatformApi],
                    ]),
                })
            }
            Self::Owners(args) => {
                let (place, flow) = read_flow(&args.target, target, Target::place)?;
                match place {
                    EnvironmentRef::Organisation(_) => need(&place, flow::native(&flow)),
                    _ => need_both(&place),
                }
            }
            Self::Diff(args) => {
                let (flow, file) = args.read()?;
                // The file names the service. One that is not there yet leaves
                // both.
                // Only a file: what a pipe gives can be read once, and not here.
                let source = std::fs::metadata(file)
                    .is_ok_and(|found| found.is_file())
                    .then(|| saved_file(file).ok().map(|saved| saved.surface))
                    .flatten();
                flow.need(target, source, false)
            }
            Self::Update(args) => need_to_update(&args.change.read(target)?),
            Self::Disable(args)
            | Self::Enable(EnableArgs { change: args, .. })
            | Self::Delete(DeleteArgs { change: args, .. }) => {
                need_to_change(&args.read(target)?, false)
            }
        }
    }
}

pub async fn run(env: &mut Env, options: &Options, command: FlowCommand) -> Result<Outcome> {
    match command {
        FlowCommand::List(args) => list(env, options, args).await,
        FlowCommand::Get(args) => get(env, options, args).await,
        FlowCommand::Definition(args) => definition(env, options, args).await,
        FlowCommand::Diff(args) => diff(env, options, args).await,
        FlowCommand::Connections(args) => {
            crate::commands::connection::of_flow(env, options, args).await
        }
        FlowCommand::Owners(args) => {
            crate::commands::connection::owners(env, options, args, false).await
        }
        FlowCommand::Disable(args) => disable(env, options, args, false).await,
        FlowCommand::Enable(args) => enable::enable(env, options, args, false).await,
        FlowCommand::Update(args) => update::update(env, options, args).await,
        FlowCommand::Delete(args) => delete(env, options, args, false, None).await,
    }
}

/// Nothing for an ordinary flow. The flow service does not tell the kind.
fn kind(row: &Flow) -> &str {
    match row.modern_flow_type {
        Some(_) => row.other_kind().unwrap_or_default(),
        None => "not stated",
    }
}

async fn list(env: &mut Env, options: &Options, args: ListArgs) -> Result<Outcome> {
    let all = args.source == Some(ListSource::All);
    let headers: &[&str] = match all {
        true => &[
            "NAME", "STATE", "KIND", "TRIGGER", "MODIFIED", "JOIN", "FLOW",
        ],
        false => &["NAME", "STATE", "KIND", "TRIGGER", "MODIFIED", "FLOW"],
    };
    let mut table = Table::new(options, headers)?;
    let session = Session::open(env, options)?;
    let default = default_environment(env, &session.credential)?;
    let target = options
        .target(default.as_deref())
        .place(args.environment.as_deref())?;
    // What cannot be asked is refused before anything is sent.
    args.need(&target)?;
    let place = Place::find(&session, &target).await?;
    let limit = args.limit.map(|limit| limit as usize);
    let Flows { rows, outcome } = if all {
        inventory::list(&session, &place, args.state, limit).await?
    } else {
        let surface = match args.source.and_then(ListSource::one) {
            Some(surface) => surface,
            None => Surface::choose(&session.credential, &place)?,
        };
        flow::list(&session, &place, surface, args.state, limit).await?
    };
    for row in &rows {
        let mut cells = vec![
            row.name.clone().unwrap_or_default(),
            row.state.as_str().to_owned(),
            kind(row).to_owned(),
            row.triggers.clone().unwrap_or_default().join(", "),
            row.modified.clone().unwrap_or_default(),
        ];
        if all {
            cells.push(row.join.map_or("", Join::as_str).to_owned());
        }
        cells.push(row.reference());
        table.push(cells);
    }
    // A column that says of each flow that nobody knows its kind tells nothing.
    if rows.iter().all(|row| row.modern_flow_type.is_none()) {
        table.leave_out("KIND");
    }
    // The other forms can have an outcome on stderr, alone on its line (R-36).
    let human = options.output.format == OutputFormat::Human;
    if human && rows.is_empty() && args.state.is_none() {
        writeln!(
            env.stderr,
            "note: no flow was found. This is what your account may see from there, and does not \
             prove that there are none"
        )?;
    }
    let results: Vec<Value> = rows.iter().map(Flow::document).collect();
    let from = |(name, source): (&String, &Source)| {
        // What a service would show says nothing where it was not read.
        match source.status {
            SourceStatus::Read | SourceStatus::StoppedEarly => {
                format!("{name}: {}", source.covers.clone().unwrap_or_default())
            }
            status => format!("{name}: {}", status.as_str()),
        }
    };
    let from: Vec<String> = outcome.sources.iter().map(from).collect();
    let first = match outcome.limited {
        true => format!("The first {} flows", rows.len()),
        false => "Flows".to_owned(),
    };
    let title = format!("{first} in {}, from {}", place.title(), from.join("; "));
    finish_table(env, options, &title, &table, &json!(results), &outcome)
}

/// What it takes to change one flow. Which of the two services holds it is
/// known once the environment is read.
pub fn need_to_change(
    (place, flow): &(EnvironmentRef, FlowRef),
    administrator: bool,
) -> Result<Need> {
    if administrator {
        no_organisation(place)?;
        return Ok(Need::AdminChange(&[
            ENVIRONMENTS,
            &[ResourceName::FlowService],
        ]));
    }
    if let EnvironmentRef::Organisation(_) = place {
        need_of_one(place, flow, Some(Surface::Dataverse))?;
        return Ok(Need::Change(&[&[ResourceName::Dataverse]]));
    }
    match flow::native(flow) {
        Some(Surface::Service) => {
            return Ok(Need::Change(&[ENVIRONMENTS, &[ResourceName::FlowService]]))
        }
        Some(_) => return Ok(Need::Change(&[ENVIRONMENTS, &[ResourceName::Dataverse]])),
        None => {}
    }
    Ok(Need::Change(&[
        ENVIRONMENTS,
        &[ResourceName::Dataverse, ResourceName::FlowService],
    ]))
}

/// A definition is replaced in Dataverse alone, however the flow is named.
pub fn need_to_update((place, flow): &(EnvironmentRef, FlowRef)) -> Result<Need> {
    if let EnvironmentRef::Organisation(_) = place {
        return need_to_change(&(place.clone(), flow.clone()), false);
    }
    Ok(Need::Change(match flow::native(flow) {
        Some(Surface::Service) => &[
            ENVIRONMENTS,
            &[ResourceName::FlowService],
            &[ResourceName::Dataverse],
        ],
        _ => &[ENVIRONMENTS, &[ResourceName::Dataverse]],
    }))
}

/// `administrator` for the command that takes a flow of anybody.
pub async fn disable(
    env: &mut Env,
    options: &Options,
    args: ChangeArgs,
    administrator: bool,
) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    safety::allowed(
        options,
        &session.credential,
        administrator,
        args.approval.dry_run(),
    )?;
    let stop = match administrator {
        true => &ADMIN_STOP_FLOW,
        false => &STOP_FLOW,
    };
    let typed = args.read(options.target(None))?;
    need_to_change(&typed, administrator)?;
    let (target, reference) = typed;
    let plan = async || {
        let subject = Subject::find(&session, &target, &reference, administrator).await?;
        subject.ordinary()?;
        subject.own()?;
        match subject.flow.state {
            State::On => {}
            State::Off => {
                let title = subject.title();
                return Ok(Planned::NotNeeded(format!("{title} is off already")));
            }
            State::Suspended => {
                return Err(PaflowError::NotSent(
                    "the service suspended the flow, and turning it off could hide why".to_owned(),
                ))
            }
            State::Deleted | State::Unknown => return Err(state_unknown()),
        }
        let at = &subject.at;
        let cloud = session.transport.cloud();
        let resource = at.resource.clone();
        let mut warnings = vec![match administrator {
            true => "'paflow admin flow enable' turns it on again, and it can then run at once",
            false => "'paflow flow enable' turns it on again, and it can then run at once",
        }
        .to_owned()];
        warnings.push(
            "the service can refuse to turn it on again, for example to an account without a \
             licence, though it lets that account turn it off"
                .to_owned(),
        );
        let request = match at.surface {
            Surface::Service => {
                warnings.push(UNGUARDED.to_owned());
                let ids = [at.environment.as_deref().unwrap_or_default(), &at.id];
                WriteRequest::new(cloud, stop, resource, &ids, None, None)?
            }
            _ => {
                let off = json!({"statecode": 0, "statuscode": 1});
                let tag = subject.e_tag.clone();
                let ids = [at.id.as_str()];
                WriteRequest::new(cloud, &CHANGE_WORKFLOW, resource, &ids, Some(&off), tag)?
            }
        };
        let plan = WritePlan::new(
            &session,
            PlanInput {
                command: match administrator {
                    true => "admin flow disable",
                    false => "flow disable",
                },
                request,
                target: subject.target(),
                fingerprint: subject.fingerprint.clone(),
                effects: vec![format!(
                    "Turns off {}. Its triggers start no more runs. Runs that have started go on.",
                    subject.title()
                )],
                warnings,
                consequence: Consequence::Reversible,
                saved_definition: None,
            },
        );
        Ok(Planned::Change(Box::new(plan), subject))
    };
    let keep = |_: &mut Env, _: &Subject| Ok(None);
    let look = async |before: &Subject, _: &Answer| {
        let now = match Subject::read(&session.transport, before.at.clone()).await {
            Ok(now) => now,
            Err(error) => return Found::Unreadable(error.to_string()),
        };
        // A row that was written has another version.
        let moved = before.at.surface == Surface::Service || now.e_tag != before.e_tag;
        match now.flow.state {
            State::Off if moved => Found::AsIntended,
            State::Unknown => {
                Found::Unreadable("the service did not say whether the flow is on".to_owned())
            }
            _ if now.fingerprint == before.fingerprint => Found::AsBefore,
            _ => Found::SomethingElse { ours: false },
        }
    };
    safety::run(env, options, &session, &args.approval, plan, keep, look).await
}

pub const UNGUARDED: &str =
    "this request carries no precondition; a change made after the last read \
                         is not detected";

/// Names no id: what a service sent is never put into a command (section 7.4).
const SAVE_FIRST: &str =
    "To keep them, have an owner or a co-owner of the flow save it before you \
                          delete it: paflow flow definition <environment> service:<flow> --out \
                          <file>, with the environment and the flow of this plan";

pub fn state_unknown() -> PaflowError {
    PaflowError::NotSent(
        "the service did not say in words that this version knows whether the flow is on"
            .to_owned(),
    )
}

impl AdminDeleteArgs {
    pub fn need_as_administrator(&self, target: Target) -> Result<Need> {
        self.delete.change.need_as_administrator(target)
    }
}

impl ChangeArgs {
    pub fn need_as_administrator(&self, target: Target) -> Result<Need> {
        need_to_change(&self.read(target)?, true)
    }
}

/// Only a flow that is off is deleted. The services take one that is on too
/// (Observed 2026-12-29), so this is the tool's own rule.
pub async fn delete(
    env: &mut Env,
    options: &Options,
    args: DeleteArgs,
    administrator: bool,
    saved_definition: Option<PathBuf>,
) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    safety::allowed(
        options,
        &session.credential,
        administrator,
        args.change.approval.dry_run(),
    )?;
    let remove = match administrator {
        true => &ADMIN_DELETE_FLOW,
        false => &DELETE_FLOW,
    };
    let typed = args.change.read(options.target(None))?;
    need_to_change(&typed, administrator)?;
    let (target, reference) = typed;
    // Asked once, for the first plan. In the second, the read of the flow has to
    // be the last thing before the change.
    let runs = tokio::sync::OnceCell::new();
    let plan = async || {
        // Before the flow, so that the read of the flow stays the last one.
        let saved = saved_definition
            .as_deref()
            .map(|path| SavedDefinition::read(&session, path))
            .transpose()?;
        let subject = Subject::find(&session, &target, &reference, administrator).await?;
        subject.ordinary()?;
        subject.own()?;
        let refused = |why: &str| Err(PaflowError::NotSent(why.to_owned()));
        match subject.flow.managed {
            Some(false) => {}
            Some(true) => {
                return refused(
                    "the flow is managed: it came with a solution, and goes when that is \
                     uninstalled",
                )
            }
            None => return refused("the service did not say whether the flow is managed"),
        }
        match subject.flow.state {
            State::Off if subject.on_somewhere => {
                return refused(
                    "the reads do not agree whether the flow is off, so it is not plainly off",
                )
            }
            State::Off => {}
            State::On => {
                return refused(match administrator {
                    true => {
                        "the flow is on. Turn it off first, with 'paflow admin flow disable', and \
                         see whether anything misses it"
                    }
                    false => {
                        "the flow is on. Turn it off first, with 'paflow flow disable', and see \
                         whether anything misses it"
                    }
                })
            }
            State::Suspended => {
                return refused("the service suspended the flow, so it is not plainly off")
            }
            State::Deleted | State::Unknown => return Err(state_unknown()),
        }
        let at = &subject.at;
        let unguarded = at.surface == Surface::Service && !args.accept_unconditional;
        let consequence = Consequence::of_flow(&at.id, unguarded)?;
        let cloud = session.transport.cloud();
        let resource = at.resource.clone();
        let mut warnings = vec![
            runs.get_or_init(async || going(&session, at).await)
                .await
                .to_string(),
            "the saved copy is a record. Nothing here turns it back into a flow, and it holds \
             whatever secrets the service's answer holds"
                .to_owned(),
        ];
        let keep = match &saved {
            Some(saved) => saved.check(&session, &subject)?,
            None => SAVE_FIRST.to_owned(),
        };
        match subject.told {
            Told::Definition => {}
            Told::Summary => warnings.push(format!(
                "the administrative route did not give the flow's definition, so the saved \
                     copy says what kinds of steps it had and not what they did. {keep}"
            )),
            Told::Nothing => warnings.push(format!(
                "the administrative route did not give the flow's definition, and no summary \
                     of it, so the saved copy says nothing of its steps. {keep}"
            )),
        }
        let on_service = at.surface == Surface::Service;
        let request = if on_service {
            warnings.push(
                "an administrator may be able to bring it back with 'paflow admin flow restore'. Do not \
                 count on it: Microsoft says that it is kept for three weeks, and some were gone within \
                 hours. A flow that is made again has another id, no runs, and its maker as owner"
                    .to_owned(),
            );
            warnings.push(UNGUARDED.to_owned());
            let ids = [at.environment.as_deref().unwrap_or_default(), &at.id];
            WriteRequest::new(cloud, remove, resource, &ids, None, None)?
        } else {
            warnings.push(
                "nothing is known to bring it back: the service did not restore a flow that had \
                     a row in Dataverse when that was tried"
                    .to_owned(),
            );
            let tag = subject.e_tag.clone();
            WriteRequest::new(cloud, &DELETE_WORKFLOW, resource, &[&at.id], None, tag)?
        };
        // Without a version, the row could not be deleted safely.
        if !on_service && request.if_match.is_none() {
            return refused("the service did not say which version of the flow it holds");
        }
        let input = PlanInput {
            command: match administrator {
                true => "admin flow delete",
                false => "flow delete",
            },
            request,
            target: subject.target(),
            fingerprint: subject.fingerprint.clone(),
            effects: vec![format!(
                "Deletes {}, with its run history.",
                subject.title()
            )],
            warnings,
            consequence,
            saved_definition: saved.map(|saved| saved.file),
        };
        let plan = WritePlan::new(&session, input);
        Ok(Planned::Change(Box::new(plan), subject))
    };
    let tenant = session.credential.tenant_id.clone();
    let folder = args.backup_dir.clone();
    let keep = |env: &mut Env, subject: &Subject| save_copy(env, subject, tenant, folder).map(Some);
    let look = async |before: &Subject, answer: &Answer| {
        let error = match Subject::read(&session.transport, before.at.clone()).await {
            Ok(now) if now.fingerprint == before.fingerprint => return Found::AsBefore,
            Ok(_) => return Found::SomethingElse { ours: false },
            Err(error) => error,
        };
        let accepted = matches!(answer, Answer::Accepted(_));
        // The 404 of the service itself: signing in can fail with one too.
        if error.api().map(|refusal| refusal.status) != Some(404) {
            return Found::Unreadable(error.to_string());
        }
        match (accepted, error.service_code()) {
            (true, _) => Found::AsIntended,
            // It says that the flow was deleted, and not by whom.
            (false, "FlowSoftDeleted") => Found::SomethingElse { ours: false },
            // The same answer that a hidden flow gets.
            (false, _) => {
                Found::Unreadable("no longer visible to you: deleted or hidden".to_owned())
            }
        }
    };
    let approval = &args.change.approval;
    safety::run(env, options, &session, approval, plan, keep, look).await
}

/// What a deletion does to runs, for its plan. It decides nothing, so a read
/// that fails is told and stops nothing.
async fn going(session: &Session, at: &At) -> &'static str {
    let there = match &at.environment {
        Some(environment) if Surface::Service.reachable(&session.credential) => {
            run::any_going(session, environment, &at.id, at.administrator).await
        }
        _ => None,
    };
    match there {
        Some(true) => "a run of it is going or waiting. Deleting a flow cancels its runs",
        Some(false) => {
            "no run of it was seen going or waiting. Deleting a flow cancels those that are"
        }
        None => "whether a run is still going could not be read. Deleting a flow cancels its runs",
    }
}

/// The form of a saved copy.
const COPY: &str = "paflow.backup/1";
/// More than any answer that holds a flow, escaped once more.
const LARGEST_COPY: u64 = 256 * 1024 * 1024;

/// Writes what is about to be deleted to a new file that only this person can
/// read, and reads that back. Its name holds nothing of the service.
pub(crate) fn save_copy(
    env: &mut Env,
    subject: &Subject,
    tenant: Guid,
    folder: Option<PathBuf>,
) -> Result<PathBuf> {
    let now = env.clock.now();
    let (content, definition) = match subject.told == Told::Definition {
        true => {
            let definition = subject.definition(tenant);
            (
                definition.content()?,
                definition.envelope(&now.to_string())?,
            )
        }
        false => (serde_json::from_slice(subject.raw())?, Value::Null),
    };
    let copy = json!({
        "format": COPY,
        "definition": definition,
        "answer": String::from_utf8_lossy(subject.raw()),
    });
    let mut bytes = serde_json::to_vec_pretty(&copy)?;
    bytes.push(b'\n');
    let saved = place_copy(env, &bytes, folder)?;
    if !definition::secrets(&content, &env.redactor).is_empty() {
        writeln!(
            env.stderr,
            "warning: the saved copy holds what looks like a secret"
        )?;
    }
    Ok(saved)
}

/// Writes a copy under a name of its own and reads it back.
pub(crate) fn place_copy(env: &Env, bytes: &[u8], folder: Option<PathBuf>) -> Result<PathBuf> {
    let now = env.clock.now();
    let folder = match folder {
        Some(folder) => folder,
        None => {
            let own = config_dir(env.config_dir.as_deref())?.join("backups");
            ensure_private_dir(&own)?;
            own
        }
    };
    let mut chance = [0_u8; 6];
    random(&mut chance)?;
    let chance: String = chance.iter().map(|byte| format!("{byte:02x}")).collect();
    let name = format!("{}-{chance}.json", now.strftime("%Y%m%dT%H%M%SZ"));
    let mut file = NewFile::create(&folder.join(name), Existing::Keep, LARGEST_COPY)?;
    file.append(bytes)?;
    let saved = file.place()?;
    let whole = std::fs::read(&saved).is_ok_and(|found| found == bytes);
    if !whole {
        return Err(PaflowError::NotSent(
            "the saved copy could not be read back as it was written".to_owned(),
        ));
    }
    Ok(saved)
}

async fn get(env: &mut Env, options: &Options, args: OneFlow) -> Result<Outcome> {
    let session = Session::open(env, options)?;
    let (place, reference) = args.open(env, options, &session, args.source()).await?;
    let found = flow::find(&session, &place, &reference, args.source()).await?;
    show(env, options, &place, &found, found.document(), None)
}

/// One flow, with what else is known of it.
pub fn show(
    env: &mut Env,
    options: &Options,
    place: &Place,
    found: &Flow,
    mut document: Value,
    more: Option<(String, String)>,
) -> Result<Outcome> {
    let shown = |id: Option<&str>| id.map(str::to_owned);
    let time = |time: &Option<String>| match options.output.format {
        OutputFormat::Human => time.clone().map(in_whole_seconds),
        _ => time.clone(),
    };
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
        ("created", time(&found.created)),
        ("modified", time(&found.modified)),
        ("managed", found.managed.map(|managed| managed.to_string())),
        ("modern flow type", found.modern_flow_type.clone()),
        ("seen on", Some(seen.join(", "))),
        ("join", found.join.map(|join| join.as_str().to_owned())),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name.to_owned(), value?)))
    .chain(more)
    .collect();
    document["environment"] = match &place.environment {
        Some(environment) => json!({ "id": environment.id.as_str(), "name": environment.name }),
        None => Value::Null,
    };
    finish(env, options, &document, &lines)
}

async fn definition(env: &mut Env, options: &Options, args: DefinitionArgs) -> Result<Outcome> {
    let existing = match args.force {
        true => Existing::Replace,
        false => Existing::Keep,
    };
    let limit = match args.raw {
        true => MAX_DEFINITION_BYTES as u64,
        false => MAX_SAVED_BYTES,
    };
    // A file that cannot be written costs no request.
    let mut file = NewFile::create(&args.out, existing, limit)?;
    let session = Session::open(env, options)?;
    let source = args.flow.source();
    let (place, reference) = args.flow.open(env, options, &session, source).await?;
    let found = definition::read(&session, &place, &reference, source).await?;
    // `--raw` keeps also what cannot be made an envelope.
    let content = match args.raw {
        true => found.content().ok(),
        false => Some(found.content()?),
    };
    match args.raw {
        true => file.append(&found.raw)?,
        false => {
            let envelope = found.envelope(&env.clock.now().to_string())?;
            let mut text = serde_json::to_vec_pretty(&envelope)?;
            // The envelope is one level deeper than what was read.
            definition::strict(&text).map_err(|error| {
                error.context(
                    "this version could not read the envelope again; --raw saves the answer",
                )
            })?;
            text.push(b'\n');
            file.append(&text)?;
        }
    }
    // A warning that cannot be printed leaves no file.
    let secrets = content
        .as_ref()
        .map(|content| definition::secrets(content, &env.redactor));
    match secrets.as_deref() {
        Some([]) => {}
        Some(found) => {
            writeln!(
                env.stderr,
                "warning: the definition holds what looks like a secret. This check does not find \
                 every one."
            )?;
            for (path, kind) in found {
                writeln!(env.stderr, "  {}: {kind}", sanitize(path))?;
            }
        }
        None => writeln!(
            env.stderr,
            "warning: the answer could not be looked through for secrets"
        )?,
    }
    let bytes = file.written();
    let saved = file.place()?;
    let kind_unknown = found.surface == Surface::Dataverse && found.flow.modern_flow_type.is_none();
    if kind_unknown {
        writeln!(
            env.stderr,
            "note: the row does not say which kind of flow it is"
        )?;
    }
    let shown = saved.display().to_string();
    let surface = found.surface.name().as_str();
    let form = if args.raw { "raw" } else { definition::FORMAT };
    let document = json!({
        "file": shown,
        "bytes": bytes,
        "format": form,
        "source": surface,
        "reference": found.flow.reference(),
        "name": found.flow.name,
        "state": found.flow.state,
        "possible_secrets": secrets.map(|all| {
            let one = |(path, kind): &(String, &str)| json!({ "path": path, "kind": kind });
            all.iter().map(one).collect::<Vec<Value>>()
        }),
    });
    let lines = [
        ("flow", found.flow.name.clone().unwrap_or_default()),
        ("read from", surface.to_owned()),
        ("form", form.to_owned()),
        ("saved to", shown),
        ("bytes", bytes.to_string()),
    ];
    finish(
        env,
        options,
        &document,
        &lines.map(|(name, value)| (name.to_owned(), value)),
    )
}

fn saved_file(path: &str) -> Result<Saved> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut text = Vec::new();
        let file = std::fs::File::open(Path::new(path))?;
        file.take(MAX_SAVED_BYTES + 1).read_to_end(&mut text)?;
        Ok(text)
    };
    let text = read().map_err(|error| PaflowError::Io(error).context(sanitize(path)))?;
    if text.len() as u64 > MAX_SAVED_BYTES {
        return Err(PaflowError::message(
            "that file is too large to be a saved definition",
        ));
    }
    Saved::parse(&text)
}

/// A value on one line, unless it looks like a secret. This goes to a terminal
/// or a log, and a saved definition does not.
fn shown_value(env: &Env, name: &str, value: Option<&Value>) -> Value {
    let Some(value) = value else {
        return Value::Null;
    };
    let named = json!({ name: value });
    match definition::secrets(&named, &env.redactor).is_empty() {
        true => value.clone(),
        false => json!("(looks like a secret)"),
    }
}

async fn diff(env: &mut Env, options: &Options, args: DiffArgs) -> Result<Outcome> {
    let headers: &[&str] = match args.show_values {
        true => &["PATH", "CHANGE", "SAVED", "NOW"],
        false => &["PATH", "CHANGE"],
    };
    let mut table = Table::new(options, headers)?;
    let (flow, file) = args.read()?;
    // `<(command)` is a pipe, and one that nobody writes to would keep an
    // interrupt waiting if it were read here.
    let path = file.to_owned();
    let saved = tokio::task::spawn_blocking(move || saved_file(&path))
        .await
        .map_err(|error| PaflowError::message(format!("reading the saved file: {error}")))??;
    let session = Session::open(env, options)?;
    let surface = Some(saved.surface);
    let (place, reference) = flow
        .open(env, options, &session, surface)
        .await
        .map_err(|error| {
            error.context(format!(
                "the file is from {}",
                saved.surface.name().as_str()
            ))
        })?;
    let now = definition::read(&session, &place, &reference, surface).await?;
    let compared = saved.compare(&now)?;
    // From here on, what either of them holds is not printed anywhere.
    definition::secrets(saved.content(), &env.redactor);
    definition::secrets(&now.content()?, &env.redactor);
    let mut rows = Vec::new();
    for difference in &compared.content {
        let name = last_name(&difference.path);
        let mut row = json!({ "path": difference.path, "change": difference.kind() });
        if args.show_values {
            row["saved"] = shown_value(env, &name, difference.saved.as_ref());
            row["now"] = shown_value(env, &name, difference.now.as_ref());
        }
        rows.push(row);
    }
    // The two that are not a part of the content come first.
    let own = |name: &str, change: &Change, values: bool| {
        let (saved, now) = change.as_ref()?;
        let mut row = json!({ "path": name, "change": "changed" });
        if values {
            row["saved"] = shown_value(env, name, Some(saved));
            row["now"] = shown_value(env, name, Some(now));
        }
        Some(row)
    };
    // A state is one of this tool's own words. A name is a maker's.
    let state = own("state", &compared.state, true);
    let name = own("name", &compared.name, args.show_values);
    for row in state.iter().chain(&name).chain(&rows) {
        let text = |key: &str| match &row[key] {
            Value::Null => String::new(),
            Value::String(text) => text.clone(),
            value => value.to_string(),
        };
        let mut cells = vec![text("path"), text("change")];
        if args.show_values {
            cells.extend([text("saved"), text("now")]);
        }
        table.push(cells);
    }
    let same = state.is_none() && name.is_none() && rows.is_empty();
    let document = json!({
        "same": same,
        "source": saved.surface.name().as_str(),
        "state": state,
        "name": name,
        "content": rows,
    });
    let title = match same {
        true => "No difference".to_owned(),
        false => "What is different now".to_owned(),
    };
    finish_table(
        env,
        options,
        &title,
        &table,
        &document,
        &Completeness::local(),
    )
}

/// The key that a path ends in, whatever list is below it.
fn last_name(path: &str) -> String {
    let mut path = path;
    while let Some((rest, index)) = path.rsplit_once('[') {
        if !index
            .trim_end_matches(']')
            .bytes()
            .all(|byte| byte.is_ascii_digit())
        {
            break;
        }
        path = rest;
    }
    match path
        .strip_suffix("']")
        .and_then(|path| path.rsplit_once("['"))
    {
        Some((_, name)) => name.to_owned(),
        None => path.rsplit('.').next().unwrap_or_default().to_owned(),
    }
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
