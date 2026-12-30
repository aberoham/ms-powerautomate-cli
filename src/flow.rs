//! Cloud flows, as each of the three services gives them, and finding the one
//! that a person means (`docs/SPEC.md` sections 3.4, 3.5 and 8).
//!
//! Each function here reads one service. Records of two services are one flow
//! only where the flow service states the link.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;
use serde_json::{json, Value};

use crate::cloud::OrgHost;
use crate::commands::Session;
use crate::credential::{Credential, ResourceName, State as SignIn};
use crate::environment::{self, Database, Environment, OrgBinding, Source as EnvironmentSource};
use crate::error::{ErrorKind, PaflowError, Result};
use crate::http::{Listing, Transport};
use crate::ids::{EnvironmentId, EnvironmentRef, FlowName, FlowRef, Guid, WorkflowId};
use crate::output::{Completeness, Source, SourceStatus};
use crate::routes::{Request, FLOW, FLOWS, PLATFORM_FLOWS, WORKFLOW, WORKFLOWS};
use crate::token::Resource;

/// Where flows are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// The flow service, which the portal uses.
    Service,
    /// The rows in Dataverse.
    Dataverse,
    /// The Power Platform API.
    Ppapi,
}

impl Surface {
    /// In the order of the default.
    const ALL: [Self; 3] = [Self::Service, Self::Dataverse, Self::Ppapi];

    pub fn name(self) -> ResourceName {
        match self {
            Self::Service => ResourceName::FlowService,
            Self::Dataverse => ResourceName::Dataverse,
            Self::Ppapi => ResourceName::PowerPlatformApi,
        }
    }

    /// What a list from here can hold for this caller.
    pub fn covers(self) -> &'static str {
        match self {
            Self::Service => "flows you own or that are shared with you",
            Self::Dataverse => {
                "cloud flows with a row in Dataverse that your security roles let you read"
            }
            Self::Ppapi => {
                "cloud flows that the Power Platform API shows you, all with a row in \
                            Dataverse"
            }
        }
    }

    pub fn reachable(self, credential: &Credential) -> bool {
        matches!(
            credential.state(self.name()),
            SignIn::Have | SignIn::Deferred
        )
    }

    /// An error, unless this sign-in has it.
    pub fn is_had(self, credential: &Credential) -> Result<()> {
        match self.reachable(credential) {
            true => Ok(()),
            false => Err(PaflowError::SignInNeeded {
                name: self.name(),
                state: credential.state(self.name()),
            }),
        }
    }

    /// The first that the sign-in has. `org:` has Dataverse alone.
    pub fn choose(credential: &Credential, place: &Place) -> Result<Self> {
        if place.environment.is_none() {
            return Ok(Self::Dataverse);
        }
        Self::ALL
            .into_iter()
            .find(|surface| surface.reachable(credential))
            .ok_or_else(|| PaflowError::SignInNeeded {
                name: ResourceName::FlowService,
                state: credential.state(ResourceName::FlowService),
            })
    }
}

/// Where a command looks: an environment, or `org:<host>`.
pub struct Place {
    pub environment: Option<Environment>,
    host: Option<OrgHost>,
}

impl Place {
    pub fn of(environment: Environment) -> Self {
        Self {
            environment: Some(environment),
            host: None,
        }
    }

    pub fn organisation_alone(host: OrgHost) -> Self {
        Self {
            environment: None,
            host: Some(host),
        }
    }

    pub async fn find(session: &Session, target: &EnvironmentRef) -> Result<Self> {
        match target {
            EnvironmentRef::Organisation(host) => Ok(Self::organisation_alone(host.clone())),
            EnvironmentRef::IdOrName(wanted) => {
                let source = EnvironmentSource::choose(&session.credential)?;
                let found = environment::find(&session.transport, source, wanted).await?;
                Ok(Self::of(found))
            }
        }
    }

    pub fn title(&self) -> String {
        match (&self.environment, &self.host) {
            (Some(environment), _) => environment.title().to_owned(),
            (None, Some(host)) => format!("org:{host}, an organisation not tied to an environment"),
            (None, None) => String::new(),
        }
    }

    pub fn environment(&self, surface: Surface) -> Result<&Environment> {
        self.environment.as_ref().ok_or_else(|| {
            PaflowError::message(format!(
                "org:<host> has Dataverse alone; {} needs an environment",
                surface.name().as_str()
            ))
        })
    }

    pub async fn organisation(&self, transport: &Transport) -> Result<OrgBinding> {
        match (&self.environment, &self.host) {
            (Some(environment), _) => OrgBinding::of(transport, environment).await,
            (None, Some(host)) => OrgBinding::direct(transport, host).await,
            (None, None) => Err(PaflowError::NoDataverse),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    On,
    Off,
    Suspended,
    #[value(skip)]
    Deleted,
    /// Missing, or a word this version does not know (R-23).
    #[value(skip)]
    Unknown,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::Suspended => "suspended",
            Self::Deleted => "deleted",
            Self::Unknown => "unknown",
        }
    }

    /// `Started`, `Stopped`, `Published` and `Draft`, and the row's 0 and 1,
    /// were seen on 2026-12-29. The others are Docs and Community.
    fn read(surface: Surface, raw: Option<&str>) -> Self {
        match (surface, raw) {
            (Surface::Service, Some("Started"))
            | (Surface::Dataverse, Some("1"))
            | (Surface::Ppapi, Some("Published" | "Activated")) => Self::On,
            (Surface::Service, Some("Stopped"))
            | (Surface::Dataverse, Some("0"))
            | (Surface::Ppapi, Some("Draft")) => Self::Off,
            (Surface::Service | Surface::Ppapi, Some("Suspended"))
            | (Surface::Dataverse, Some("2")) => Self::Suspended,
            (Surface::Service, Some("Deleted")) => Self::Deleted,
            _ => Self::Unknown,
        }
    }
}

/// One flow, with the identifiers that the service itself gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    /// The services whose record this is.
    pub seen_on: Vec<Surface>,
    /// Its name in a list of the flow service. It is the `workflowid` of a flow
    /// that was never on and the `resourceid` of any other, so it can change
    /// (Observed 2026-12-29).
    pub service: Option<FlowName>,
    /// `workflowid`. In a record of the flow service this is the link that the
    /// service states.
    pub workflow: Option<WorkflowId>,
    pub unique: Option<Guid>,
    pub resource: Option<Guid>,
    pub name: Option<String>,
    pub state: State,
    /// The service's own word.
    pub raw_state: Option<String>,
    /// Why the service turned it off, in its words.
    pub reason: Option<String>,
    /// The owner, as Dataverse knows them: a user or a team.
    pub owner: Option<Guid>,
    /// The owner, as Entra knows them.
    pub owner_in_entra: Option<Guid>,
    pub creator_in_entra: Option<Guid>,
    pub created: Option<String>,
    pub modified: Option<String>,
    pub managed: Option<bool>,
    /// The type of each trigger, with its kind.
    pub triggers: Option<Vec<String>>,
    /// Anything but 0 is no ordinary cloud flow (Docs).
    pub modern_flow_type: Option<String>,
    /// Whether a record of the flow service has anything at all, readable or
    /// not, in a place for an id of a row in Dataverse.
    pub hints_at_row: bool,
    /// What each service that was read says of the state, in its own word too.
    pub states: Vec<(Surface, State, Option<String>)>,
    /// Between the flow service and Dataverse, where both were asked.
    pub join: Option<Join>,
}

/// What is known of the other record of a flow (section 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Join {
    /// The flow service states the row, and the row was read.
    Confirmed,
    /// It states a row that Dataverse does not show this caller.
    Unreadable,
    /// The other service was not read, or not to its end.
    NotRead,
    /// The environment has no database.
    NotApplicable,
    /// There is a database, and the flow service states no row.
    NoneStated,
    /// A row that no record of the flow service names.
    RowAlone,
    /// The links contradict each other.
    Unresolved,
}

impl Join {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Unreadable => "unreadable",
            Self::NotRead => "not-read",
            Self::NotApplicable => "not-applicable",
            Self::NoneStated => "none-stated",
            Self::RowAlone => "row-alone",
            Self::Unresolved => "unresolved",
        }
    }
}

fn text(value: &Value, pointer: &str) -> Option<String> {
    match value.pointer(pointer)? {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn guid(value: &Value, pointer: &str) -> Option<Guid> {
    text(value, pointer).as_deref().and_then(Guid::parse)
}

fn triggers(record: &Value) -> Option<Vec<String>> {
    let all = record
        .pointer("/properties/definitionSummary/triggers")?
        .as_array()?;
    let shown = |trigger: &Value| {
        let kind = text(trigger, "/kind").map(|kind| format!("/{kind}"));
        let name = text(trigger, "/type").unwrap_or_else(|| State::Unknown.as_str().to_owned());
        name + &kind.unwrap_or_default()
    };
    Some(all.iter().map(shown).collect())
}

/// The columns of a row. `clientdata` can be megabytes and `credentials` is
/// never asked for.
pub const COLUMNS: &str =
    "workflowid,workflowidunique,resourceid,name,category,type,statecode,statuscode,\
                       ismanaged,modernflowtype,createdon,modifiedon,_ownerid_value";

/// `category` of a cloud flow.
const CLOUD_FLOW: i64 = 5;
/// `type` of a definition, as opposed to an activation of one or a template
/// (Docs). No other was seen for cloud flows.
const DEFINITION: i64 = 1;

impl Flow {
    pub fn read(surface: Surface, record: &Value) -> Result<Self> {
        let at = |name: &str| match surface {
            Surface::Service => format!("/properties/{name}"),
            _ => format!("/{name}"),
        };
        let raw_state = match surface {
            Surface::Service => text(record, &at("state")),
            Surface::Dataverse => text(record, &at("statecode")),
            Surface::Ppapi => text(record, &at("stateCode")),
        };
        let flow = Self {
            seen_on: vec![surface],
            service: None,
            workflow: None,
            unique: None,
            resource: None,
            name: None,
            state: State::read(surface, raw_state.as_deref()),
            states: vec![(
                surface,
                State::read(surface, raw_state.as_deref()),
                raw_state.clone(),
            )],
            join: None,
            raw_state,
            reason: None,
            owner: None,
            owner_in_entra: None,
            creator_in_entra: None,
            created: None,
            modified: None,
            managed: None,
            triggers: None,
            modern_flow_type: None,
            hints_at_row: false,
        };
        let no_id = || PaflowError::message("the service sent a flow without a usable id");
        let row = |name: &str| guid(record, name).map(WorkflowId::new);
        let link = at("workflowEntityId");
        // Read as no link, it would hide that two records are one flow.
        if surface == Surface::Service && row(&link).is_none() {
            let stated = record.pointer(&link);
            if stated.is_some_and(|link| !link.is_null() && link.as_str() != Some("")) {
                return Err(PaflowError::message(
                    "the flow service sent a flow whose link to Dataverse cannot be read",
                ));
            }
        }
        Ok(match surface {
            Surface::Service => Self {
                service: Some(
                    text(record, "/name")
                        .and_then(|name| FlowName::parse(&name).ok())
                        .ok_or_else(no_id)?,
                ),
                workflow: row(&link),
                unique: guid(record, &at("workflowUniqueId")),
                name: text(record, &at("displayName")),
                reason: text(record, &at("flowSuspensionReason")).filter(|why| why != "None"),
                owner: guid(record, &at("owningUser/id")),
                owner_in_entra: guid(record, &at("owningUser/azureActiveDirectoryObjectId")),
                creator_in_entra: guid(record, &at("creator/objectId")),
                created: text(record, &at("createdTime")),
                modified: text(record, &at("lastModifiedTime")),
                managed: record.pointer(&at("isManaged")).and_then(Value::as_bool),
                triggers: triggers(record),
                hints_at_row: ["workflowEntityId", "workflowUniqueId", "resourceId"]
                    .iter()
                    .filter_map(|name| record.pointer(&at(name)))
                    .any(|value| !value.is_null() && value.as_str() != Some("")),
                ..flow
            },
            Surface::Dataverse => Self {
                workflow: Some(row("/workflowid").ok_or_else(no_id)?),
                unique: guid(record, "/workflowidunique"),
                resource: guid(record, "/resourceid"),
                name: text(record, "/name"),
                owner: guid(record, "/_ownerid_value"),
                created: text(record, "/createdon"),
                modified: text(record, "/modifiedon"),
                managed: record["ismanaged"].as_bool(),
                modern_flow_type: text(record, "/modernflowtype"),
                ..flow
            },
            Surface::Ppapi => Self {
                workflow: Some(row("/workflowId").ok_or_else(no_id)?),
                resource: guid(record, "/resourceId"),
                name: text(record, "/name"),
                owner: guid(record, "/ownerId"),
                created: text(record, "/createdOn"),
                modified: text(record, "/modifiedOn"),
                modern_flow_type: text(record, "/modernFlowType"),
                ..flow
            },
        })
    }

    /// The reference that finds this very flow again. The flow service takes
    /// the `workflowid` that it states, which never changes, wherever it takes
    /// the flow's name (Observed 2026-12-29).
    pub fn reference(&self) -> String {
        let kind = match self.seen_on.contains(&Surface::Service) {
            true => "service",
            false => "workflow",
        };
        let workflow = self.workflow.as_ref().map(WorkflowId::as_str);
        let name = self.service.as_ref().map(FlowName::as_str);
        let id = match self.join {
            // The link is what is in doubt.
            Some(Join::Unresolved) => name.or(workflow),
            _ => workflow.or(name),
        };
        format!("{kind}:{}", id.unwrap_or_default())
    }

    /// Dataverse's or the Power Platform API's word for a flow that is not an
    /// ordinary cloud flow, such as one of Copilot Studio.
    pub fn other_kind(&self) -> Option<&str> {
        let kind = self.modern_flow_type.as_deref()?;
        (!matches!(kind, "0" | "PowerAutomateFlow")).then_some(kind)
    }

    pub fn document(&self) -> Value {
        let seen: Vec<&str> = self.seen_on.iter().map(|on| on.name().as_str()).collect();
        let state = |(on, state, raw): &(Surface, State, Option<String>)| {
            let told = json!({ "state": state, "raw": raw });
            (on.name().as_str().to_owned(), told)
        };
        let states: serde_json::Map<String, Value> = self.states.iter().map(state).collect();
        json!({
            "name": self.name,
            "reference": self.reference(),
            "state": self.state,
            "raw_state": self.raw_state,
            "suspension_reason": self.reason,
            "states": states,
            "seen_on": seen,
            "join": self.join,
            "ids": {
                "service": self.service.as_ref().map(FlowName::as_str),
                "workflow": self.workflow.as_ref().map(WorkflowId::as_str),
                "unique": self.unique,
                "resource": self.resource,
            },
            "owner": self.owner,
            "owner_in_entra": self.owner_in_entra,
            "creator_in_entra": self.creator_in_entra,
            "created_at": self.created,
            "modified_at": self.modified,
            "managed": self.managed,
            "triggers": self.triggers,
            "modern_flow_type": self.modern_flow_type,
        })
    }
}

pub struct Flows {
    pub rows: Vec<Flow>,
    pub outcome: Completeness,
}

/// The flows of one service. `limit` counts what is left after duplicates and
/// other states are gone.
pub async fn list(
    session: &Session,
    place: &Place,
    surface: Surface,
    state: Option<State>,
    limit: Option<usize>,
) -> Result<Flows> {
    let transport = &session.transport;
    // Only a list that is not looked through may stop early.
    let early = limit.filter(|_| state.is_none());
    let (mut rows, mut source, cut) = match surface {
        Surface::Service => {
            let (rows, mut source, cut) = from_service(transport, place, early).await?;
            let rows = distinct(rows);
            source.items = Some(rows.len() as u64);
            (rows, source, cut)
        }
        Surface::Dataverse => {
            let host = place.organisation(transport).await?.host;
            from_dataverse(transport, host, early).await?
        }
        Surface::Ppapi => {
            let environment = place.environment(surface)?;
            if environment.database == Database::None {
                return Err(PaflowError::NoDataverse);
            }
            let id = environment.id.as_str();
            let resource = Resource::PowerPlatformApi;
            let request = Request::new(transport.cloud(), &PLATFORM_FLOWS, resource, &[id], &[])?;
            let mut read = finished(
                transport,
                transport.list(&request, None, early).await?,
                surface,
            )?;
            if fell_short(&read, early) {
                let listing = transport.list(&request, None, None).await;
                let again = listing.and_then(|listing| finished(transport, listing, surface));
                read = whole_or(read, again);
            }
            read
        }
    };
    if let Some(state) = state {
        // One whose state is not known could be meant, so it stays.
        rows.retain(|row| row.state == state || row.state == State::Unknown);
    }
    let over = limit.filter(|limit| rows.len() > *limit);
    if let Some(limit) = over {
        rows.truncate(limit);
    }
    source.covers = Some(surface.covers().to_owned());
    let name = surface.name().as_str();
    Ok(Flows {
        rows,
        outcome: Completeness::of(
            BTreeMap::from([(name.to_owned(), source)]),
            &[name],
            cut || over.is_some(),
        ),
    })
}

/// The address that starts a flow can hold a signature, and a maker can have
/// pasted it into a name (section 7.5).
pub fn hide(transport: &Transport, record: &Value) {
    let Some(address) = text(record, "/properties/flowTriggerUri") else {
        return;
    };
    if let Some((_, query)) = address.split_once('?') {
        if query.split('&').any(|part| part.starts_with("sig=")) {
            transport.redactor().register(&address);
        }
    }
    transport.redactor().register_signatures(&address);
}

pub type Read = (Vec<Flow>, Source, bool);

/// The flows of one list, without a second record of the same flow (R-15).
fn finished(transport: &Transport, mut listing: Listing, surface: Surface) -> Result<Read> {
    listing
        .rows
        .iter()
        .chain(&listing.beyond)
        .for_each(|record| hide(transport, record));
    let rows = listing.read(|record| match surface {
        // The filter asks for these alone. Whether it was heeded is seen here.
        Surface::Dataverse => cloud_flow(record),
        _ => Flow::read(surface, record),
    })?;
    let rows = match surface {
        Surface::Service => rows,
        _ => distinct(rows),
    };
    Ok((rows, listing.source(""), listing.limited))
}

/// The list read again without its limit. When that broke off or failed, what was
/// read before stays too, and all of it is not called the whole.
fn whole_or(first: Read, again: Result<Read>) -> Read {
    let (mut rows, source, _) = first;
    let (more, source) = match again {
        Ok(again) if again.1.status == SourceStatus::Read => return again,
        Ok((more, source, _)) => (more, source),
        Err(error) => {
            let source = Source {
                status: SourceStatus::StoppedEarly,
                reason: Some(format!("reading on failed: {error}")),
                ..source
            };
            (Vec::new(), source)
        }
    };
    rows.extend(more);
    let rows = distinct(rows);
    let items = Some(rows.len() as u64);
    (rows, Source { items, ..source }, false)
}

/// Whether duplicates used up a part of the limit, which counts flows.
fn fell_short(read: &Read, limit: Option<usize>) -> bool {
    read.2 && limit.is_some_and(|limit| read.0.len() < limit)
}

fn distinct(rows: Vec<Flow>) -> Vec<Flow> {
    let mut seen = HashSet::new();
    let new = |row: &Flow| seen.insert(row.reference().to_ascii_lowercase());
    rows.into_iter().filter(new).collect()
}

/// The rows of cloud flows, activations left out.
pub async fn from_dataverse(
    transport: &Transport,
    host: OrgHost,
    early: Option<usize>,
) -> Result<Read> {
    let surface = Surface::Dataverse;
    let filter = format!("category eq {CLOUD_FLOW} and type eq {DEFINITION}");
    let listing = workflows(transport, host.clone(), &filter, early).await?;
    let read = finished(transport, listing, surface)?;
    if !fell_short(&read, early) {
        return Ok(read);
    }
    let listing = workflows(transport, host, &filter, None).await;
    let again = listing.and_then(|listing| finished(transport, listing, surface));
    Ok(whole_or(read, again))
}

/// Two requests: the caller's own flows, and those shared with them. Whether
/// one request gives both is not known (Q7b). Records that name one row in
/// different ways are all kept.
///
/// With a limit it stops once there are so many flows, and then the second list
/// may not be read at all.
pub async fn from_service(
    transport: &Transport,
    place: &Place,
    limit: Option<usize>,
) -> Result<Read> {
    let surface = Surface::Service;
    let id = place.environment(surface)?.id.as_str();
    let mut read = Vec::new();
    let mut failed = Vec::new();
    let mut limited = false;
    for filter in ["search('personal')", "search('team')"] {
        let query = [
            ("include", "includeSolutionCloudFlows"),
            ("$filter", filter),
        ];
        let resource = Resource::FlowService;
        let request = Request::new(transport.cloud(), &FLOWS, resource, &[id], &query)?;
        let first = part_of(transport, &request, limit).await;
        // Records of the same flow used up a part of the limit.
        let part = match first {
            Ok(first) if first.2 && limit.is_some_and(|limit| count(&first) < limit) => {
                Ok(whole_or(first, part_of(transport, &request, None).await))
            }
            first => first,
        };
        match part {
            Ok(part) => read.push(part),
            Err(error) => failed.push(error),
        }
        // One that failed has to be told, so then the other is read too.
        let enough = limit.is_some_and(|limit| read.iter().any(|part| count(part) >= limit));
        if failed.is_empty() && enough && filter != "search('team')" {
            // What was not read may hold more.
            limited = true;
            break;
        }
    }
    limited |= read.iter().any(|part| part.2);
    let whole = failed.is_empty();
    if let Some(error) = failed.into_iter().next() {
        if read.is_empty() {
            return Err(error);
        }
        // What the other one gave is kept, and is not called the whole.
        read.push((
            Vec::new(),
            Source {
                status: SourceStatus::StoppedEarly,
                reason: Some(format!("one of the two lists failed: {error}")),
                pages: None,
                items: None,
                covers: None,
            },
            false,
        ));
    }
    let add =
        |count: fn(&Source) -> Option<u64>| read.iter().filter_map(|part| count(&part.1)).sum();
    let stopped = |part: &&Read| part.1.status == SourceStatus::StoppedEarly;
    let source = Source {
        status: match read.iter().find(stopped) {
            Some(_) => SourceStatus::StoppedEarly,
            None => SourceStatus::Read,
        },
        reason: read
            .iter()
            .find(stopped)
            .and_then(|part| part.1.reason.clone()),
        pages: Some(add(|source| source.pages)),
        items: None,
        covers: None,
    };
    debug_assert!(whole || source.status == SourceStatus::StoppedEarly);
    let mut seen = HashSet::new();
    let mut rows: Vec<Flow> = read.into_iter().flat_map(|part| part.0).collect();
    rows.retain(|row| seen.insert(key(row)));
    let items = Some(rows.len() as u64);
    Ok((rows, Source { items, ..source }, limited))
}

/// How many flows there are among the records.
fn count(read: &Read) -> usize {
    distinct(read.0.clone()).len()
}

/// What a record of the flow service is known by: its own id and that of its row.
fn key(row: &Flow) -> (Option<String>, Option<String>) {
    let lower = |id: &str| id.to_ascii_lowercase();
    (
        row.service.as_ref().map(|name| lower(name.as_str())),
        row.workflow.as_ref().map(|id| lower(id.as_str())),
    )
}

/// One of the two lists of the flow service.
async fn part_of(transport: &Transport, request: &Request, limit: Option<usize>) -> Result<Read> {
    let listing = transport.list(request, None, limit).await?;
    finished(transport, listing, Surface::Service)
}

/// Whether this caller sees any flow here on `surface`. `None` when the list broke
/// off before the first, and an error when the caller may not list them. One row
/// is enough.
pub async fn answers(
    transport: &Transport,
    place: &Place,
    surface: Surface,
) -> Result<Option<bool>> {
    let any = |found: Listing| match (found.rows.is_empty(), found.stopped) {
        (true, Some(_)) => None,
        (empty, _) => Some(!empty),
    };
    if surface == Surface::Dataverse {
        let host = place.organisation(transport).await?.host;
        let filter = format!("category eq {CLOUD_FLOW}");
        let found = workflows(transport, host, &filter, Some(1)).await?;
        return Ok(any(found));
    }
    let id = place.environment(surface)?.id.as_str();
    let resource = Resource::FlowService;
    let request = Request::new(transport.cloud(), &FLOWS, resource, &[id], &[])?;
    let found = transport.list(&request, None, Some(1)).await?;
    Ok(any(found))
}

pub async fn workflows(
    transport: &Transport,
    host: OrgHost,
    filter: &str,
    limit: Option<usize>,
) -> Result<Listing> {
    let query = [
        ("$select", COLUMNS),
        ("$filter", filter),
        ("$orderby", "name,workflowid"),
    ];
    let resource = Resource::Dataverse(host);
    let request = Request::new(transport.cloud(), &WORKFLOWS, resource, &[], &query)?;
    transport.list(&request, None, limit).await
}

/// The service whose kind of id `reference` holds. A name and a bare id are of
/// none.
pub fn native(reference: &FlowRef) -> Option<Surface> {
    match reference {
        FlowRef::Service(_) | FlowRef::Portal { .. } => Some(Surface::Service),
        FlowRef::Workflow(_) | FlowRef::Unique(_) | FlowRef::Resource(_) => {
            Some(Surface::Dataverse)
        }
        FlowRef::Bare(_) | FlowRef::Name(_) => None,
    }
}

/// The one flow that `reference` stands for, as `source` shows it. No id is
/// tried as another kind of id: from one service to the other goes only the link
/// that the flow service states (R-18).
pub async fn find(
    session: &Session,
    place: &Place,
    reference: &FlowRef,
    source: Option<Surface>,
) -> Result<Flow> {
    let crosses = |source: &Surface| native(reference).is_some_and(|native| native != *source);
    let Some(source) = source.filter(crosses) else {
        return find_there(session, place, reference, source).await;
    };
    let transport = &session.transport;
    if place.environment(source)?.database == Database::None {
        return Err(PaflowError::NoDataverse);
    }
    let found = find_there(session, place, reference, None).await?;
    let row = found.workflow.as_ref().ok_or_else(|| {
        PaflowError::message("no Dataverse row is stated for this flow, so it cannot be read there")
    })?;
    match source {
        Surface::Service => {
            let on_service = on_service(transport, place, row.as_str()).await?;
            match on_service.workflow.as_ref() == Some(row) {
                // Only the row says that a flow is of another kind.
                true => Ok(Flow {
                    modern_flow_type: found.other_kind().map(str::to_owned),
                    ..on_service
                }),
                false => Err(PaflowError::message(
                    "the flow service does not say that its flow is that row in Dataverse",
                )),
            }
        }
        _ => on_dataverse(transport, place, row.as_str()).await,
    }
}

/// The one flow as the Power Platform API shows it, for a sign-in that may have
/// nothing else. It knows a flow by its row in Dataverse alone.
pub async fn on_platform(session: &Session, place: &Place, reference: &FlowRef) -> Result<Flow> {
    let id = match reference {
        FlowRef::Name(name) => return by_name(session, place, Surface::Ppapi, name).await,
        FlowRef::Workflow(id) => id.as_str(),
        FlowRef::Bare(id) => id.as_str(),
        _ => {
            return Err(PaflowError::message(
                "the Power Platform API knows a flow by its name or as workflow:<id> alone",
            ))
        }
    };
    let transport = &session.transport;
    let environment = place.environment(Surface::Ppapi)?;
    // It would answer 404, as for a flow that is not there (R-25).
    if environment.database == Database::None {
        return Err(PaflowError::NoDataverse);
    }
    let resource = Resource::PowerPlatformApi;
    let query = [("workflowId", id)];
    let ids = [environment.id.as_str()];
    let request = Request::new(transport.cloud(), &PLATFORM_FLOWS, resource, &ids, &query)?;
    let mut listing = transport.list(&request, None, None).await?;
    let mut rows = distinct(listing.read(|record| Flow::read(Surface::Ppapi, record))?);
    if listing.stopped.is_some() {
        return Err(cut_short());
    }
    rows.retain(|row| row.workflow.as_ref().map(WorkflowId::as_str) == Some(id));
    only(rows)?.ok_or(PaflowError::FlowNotFound)
}

/// Whether an address of the portal is of `place`.
pub fn same_environment(place: &Place, environment: &EnvironmentId) -> Result<()> {
    let here = &place.environment(Surface::Service)?.id;
    match here.as_str().eq_ignore_ascii_case(environment.as_str()) {
        true => Ok(()),
        false => Err(PaflowError::message(
            "that address is of a flow in another environment than the one this command names",
        )),
    }
}

async fn find_there(
    session: &Session,
    place: &Place,
    reference: &FlowRef,
    source: Option<Surface>,
) -> Result<Flow> {
    let transport = &session.transport;
    match reference {
        FlowRef::Service(name) => on_service(transport, place, name.as_str()).await,
        FlowRef::Portal { environment, flow } => {
            same_environment(place, environment)?;
            on_service(transport, place, flow.as_str()).await
        }
        FlowRef::Workflow(id) => on_dataverse(transport, place, id.as_str()).await,
        FlowRef::Unique(id) => {
            let is_it = |row: &Flow| row.unique.as_ref().map(Guid::as_str) == Some(id.as_str());
            one_row(transport, place, "workflowidunique", id.as_str(), is_it).await
        }
        FlowRef::Resource(id) => {
            let is_it = |row: &Flow| row.resource.as_ref().map(Guid::as_str) == Some(id.as_str());
            one_row(transport, place, "resourceid", id.as_str(), is_it).await
        }
        FlowRef::Name(name) => {
            let surface = match source {
                Some(surface) => surface,
                None => Surface::choose(&session.credential, place)?,
            };
            by_name(session, place, surface, name).await
        }
        FlowRef::Bare(id) => by_id(session, place, id, source).await,
    }
}

async fn on_service(transport: &Transport, place: &Place, name: &str) -> Result<Flow> {
    let environment = place.environment(Surface::Service)?.id.as_str();
    let ids = [environment, name];
    let request = Request::new(transport.cloud(), &FLOW, Resource::FlowService, &ids, &[])?;
    let record = transport.get(&request).await?;
    hide(transport, &record);
    let mut found = Flow::read(Surface::Service, &record)?;
    let same = |given: &FlowName| given.as_str().eq_ignore_ascii_case(name);
    if !found.service.as_ref().is_some_and(same) {
        return Err(PaflowError::message(
            "the flow service answered with another flow than the one asked for",
        ));
    }
    // The service itself answers to the `workflowid`, the `workflowidunique`
    // and the `resourceid`, and repeats the one it was asked with as the name
    // (Observed 2026-12-29). So the name says nothing here, and the link does.
    if found.workflow.is_some() {
        found.service = None;
    }
    Ok(found)
}

async fn on_dataverse(transport: &Transport, place: &Place, id: &str) -> Result<Flow> {
    let resource = Resource::Dataverse(place.organisation(transport).await?.host);
    let query = [("$select", COLUMNS)];
    let request = Request::new(transport.cloud(), &WORKFLOW, resource, &[id], &query)?;
    let found = cloud_flow(&transport.get(&request).await?)?;
    if found.workflow.as_ref().map(WorkflowId::as_str) != Some(id) {
        return Err(PaflowError::message(
            "Dataverse answered with another row than the one asked for",
        ));
    }
    Ok(found)
}

async fn one_row(
    transport: &Transport,
    place: &Place,
    column: &str,
    id: &str,
    is_it: impl Fn(&Flow) -> bool,
) -> Result<Flow> {
    let filter = format!("{column} eq {id}");
    let host = place.organisation(transport).await?.host;
    let mut listing = workflows(transport, host, &filter, Some(2)).await?;
    let rows = listing.read(cloud_flow)?;
    if listing.stopped.is_some() {
        return Err(cut_short());
    }
    if !rows.iter().all(is_it) {
        return Err(PaflowError::message(
            "Dataverse answered with another row than the one asked for",
        ));
    }
    only(rows)?.ok_or(PaflowError::FlowNotFound)
}

/// Refuses unless no row in Dataverse, of any kind, has one of the three ids
/// `id`. The service's own silence about a row is not enough (R-24).
pub async fn has_no_row(transport: &Transport, host: OrgHost, id: &Guid) -> Result<()> {
    let id = id.as_str();
    let filter = format!("workflowid eq {id} or workflowidunique eq {id} or resourceid eq {id}");
    let query = [("$select", "workflowid"), ("$filter", filter.as_str())];
    let resource = Resource::Dataverse(host);
    let request = Request::new(transport.cloud(), &WORKFLOWS, resource, &[], &query)?;
    let mut listing = transport.list(&request, None, None).await?;
    let rows = listing.read(|record| Ok(record.clone()))?;
    if listing.stopped.is_some() {
        return Err(PaflowError::NotSent(
            "the search in Dataverse for a row of the flow did not end, so it is not known where \
             the flow is stored"
                .to_owned(),
        ));
    }
    match rows.is_empty() {
        true => Ok(()),
        false => Err(PaflowError::NotSent(
            "the flow service names no row in Dataverse for the flow, and Dataverse has one with \
             its id, so it is not known where the flow is stored"
                .to_owned(),
        )),
    }
}

pub fn is_cloud_flow(record: &Value) -> bool {
    let is = |column: &str, value| record[column].as_i64() == Some(value);
    is("category", CLOUD_FLOW) && is("type", DEFINITION)
}

/// A row that is one, and not a classic workflow or a business rule.
pub fn cloud_flow(record: &Value) -> Result<Flow> {
    if !is_cloud_flow(record) {
        return Err(PaflowError::message(
            "that row in Dataverse is not a cloud flow",
        ));
    }
    Flow::read(Surface::Dataverse, record)
}

pub fn cut_short() -> PaflowError {
    PaflowError::message(
        "the list of flows could not be read to its end, so nothing in it proves which flow is \
         meant; give the flow's id",
    )
}

/// Several flows are never answered with the first.
pub fn only(mut rows: Vec<Flow>) -> Result<Option<Flow>> {
    if rows.len() > 1 {
        let all: Vec<String> = rows.iter().map(Flow::reference).collect();
        return Err(PaflowError::message(format!(
            "several flows match; give one of these: {}",
            all.join(", ")
        )));
    }
    Ok(rows.pop())
}

async fn by_name(session: &Session, place: &Place, surface: Surface, name: &str) -> Result<Flow> {
    let Flows { mut rows, outcome } = list(session, place, surface, None, None).await?;
    rows.retain(|row| row.name.as_deref() == Some(name));
    let found = only(rows)?;
    if !outcome.complete {
        return Err(cut_short());
    }
    found.ok_or(PaflowError::FlowNotFound)
}

/// An id without a kind. Every service that this place and this sign-in have
/// must answer, or the id is not shown to mean one flow.
async fn by_id(
    session: &Session,
    place: &Place,
    id: &Guid,
    source: Option<Surface>,
) -> Result<Flow> {
    let transport = &session.transport;
    let id = id.as_str();
    match source {
        Some(Surface::Service) => return on_service(transport, place, id).await,
        Some(Surface::Dataverse | Surface::Ppapi) => {
            return on_dataverse(transport, place, id).await
        }
        None => {}
    }
    let Some(environment) = &place.environment else {
        return on_dataverse(transport, place, id).await;
    };
    let mut on_each = Vec::new();
    if Surface::Service.reachable(&session.credential) {
        on_each.push(on_service(transport, place, id).await);
    }
    let has_rows = environment.database != Database::None;
    if has_rows && Surface::Dataverse.reachable(&session.credential) {
        on_each.push(on_dataverse(transport, place, id).await);
    }
    if on_each.len() == 1 {
        return on_each.remove(0);
    }
    let mut found = Vec::new();
    for answer in on_each {
        match answer {
            Ok(flow) => found.push(flow),
            Err(error)
                // Said of the flow itself, and not of the way to it.
                if error.api().is_some_and(|api| {
                    api.kind == ErrorKind::NotFoundOrHidden
                        && (std::ptr::eq(api.route, &FLOW) || std::ptr::eq(api.route, &WORKFLOW))
                }) => {}
            Err(error) => return Err(error.context(
                "that id could be of the flow service or of Dataverse, and one of them did not \
                     say; give it as service:<id> or workflow:<id>",
            )),
        }
    }
    let row = found.pop();
    match (found.pop(), row) {
        (Some(service), Some(row)) if service.workflow == row.workflow => Ok(joined(service, row)),
        (Some(service), Some(row)) => Err(PaflowError::message(format!(
            "that id is of two flows, and the flow service does not say that they are one: {} and \
             {}",
            service.reference(),
            row.reference()
        ))),
        (None, Some(one)) => Ok(one),
        (_, None) if !Surface::Service.reachable(&session.credential) => {
            Err(PaflowError::SignInNeeded {
                name: ResourceName::FlowService,
                state: session.credential.state(ResourceName::FlowService),
            })
        }
        (_, None) => Err(PaflowError::FlowNotFound),
    }
}

/// One flow of the two records that the flow service says are one.
pub fn joined(service: Flow, row: Flow) -> Flow {
    let agreed = service.state == row.state;
    Flow {
        seen_on: vec![Surface::Service, Surface::Dataverse],
        join: Some(Join::Confirmed),
        states: [&service.states[..], &row.states].concat(),
        resource: row.resource,
        unique: row.unique.or(service.unique),
        // Neither is believed over the other.
        state: match agreed {
            true => service.state,
            false => State::Unknown,
        },
        raw_state: match agreed {
            true => service.raw_state,
            false => Some(format!(
                "{} on the flow service, {} in Dataverse",
                service.state.as_str(),
                row.state.as_str()
            )),
        },
        modern_flow_type: row.modern_flow_type,
        ..service
    }
}
