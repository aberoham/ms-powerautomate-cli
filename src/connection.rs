//! Connections, what a flow uses them for, and who a flow belongs to. Answers
//! Observed 2026-12-29.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{json, Value};

use crate::admin;
use crate::commands::Session;
use crate::definition;
use crate::environment::Database;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Flow, Place, Surface};
use crate::http::Transport;
use crate::ids::{FlowRef, Guid};
use crate::inventory::unread;
use crate::output::{Completeness, Source, SourceStatus};
use crate::redact::{message_for_people, Redactor};
use crate::routes::{Request, ADMIN_FLOW_PERMISSIONS, CONNECTIONS, FLOW_PERMISSIONS};
use crate::run::Rows;
use crate::safety;
use crate::solution::{Organisation, Principal};
use crate::token::Resource;

fn text(record: &Value, pointer: &str) -> Option<String> {
    let text = record.pointer(pointer)?.as_str()?;
    (!text.is_empty()).then(|| text.to_owned())
}

/// Words that another service gave to this one. An address in them can hold a
/// secret.
fn foreign(text: &str) -> String {
    let own = Redactor::new();
    own.register_signatures_in(text);
    message_for_people(text, &own)
}

/// The last part of `/providers/Microsoft.PowerApps/apis/shared_office365`.
fn last(path: String) -> String {
    path.rsplit('/').next().unwrap_or_default().to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub id: String,
    /// Often the address of the account that it signs in with.
    pub title: Option<String>,
    pub connector: Option<String>,
    /// The service's words. Several parts of one connection can each have one.
    pub statuses: Vec<Option<String>>,
    /// Why it does not work, as the service told.
    pub why: Option<String>,
    /// In Entra: who made it.
    pub owner: Option<String>,
    pub created: Option<String>,
    pub changed: Option<String>,
}

impl Connection {
    fn read(record: &Value) -> Result<Self> {
        let parts = record.pointer("/properties/statuses");
        let parts = parts.and_then(Value::as_array).cloned();
        let parts = parts.unwrap_or_default();
        let told = |part: &Value| {
            text(part, "/error/message")
                .or_else(|| text(part, "/error/code"))
                .map(|told| foreign(&told))
        };
        Ok(Self {
            id: text(record, "/name").ok_or_else(|| {
                PaflowError::message("the service sent a connection without its id")
            })?,
            title: text(record, "/properties/displayName"),
            connector: text(record, "/properties/apiId").map(last),
            statuses: parts.iter().map(|part| text(part, "/status")).collect(),
            why: parts.iter().find_map(told),
            owner: text(record, "/properties/createdBy/id"),
            created: text(record, "/properties/createdTime"),
            changed: text(record, "/properties/lastModifiedTime"),
        })
    }

    /// `connected` when every part says so, and `not-connected` when one says
    /// something else.
    /// The service lists flows as connections of this connector.
    pub fn is_a_flow(&self) -> bool {
        self.connector.as_deref() == Some("shared_logicflows")
    }

    pub fn health(&self) -> &'static str {
        let works = |part: &Option<String>| part.as_deref().map(|word| word == "Connected");
        let parts: Vec<Option<bool>> = self.statuses.iter().map(works).collect();
        match &parts[..] {
            parts if parts.contains(&Some(false)) => "not-connected",
            [] => "unknown",
            parts if parts.contains(&None) => "unknown",
            _ => "connected",
        }
    }

    pub fn document(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "connector": self.connector,
            "health": self.health(),
            "statuses": self.statuses,
            "why": self.why,
            "owner": self.owner,
            "created_at": self.created,
        })
    }
}

/// Those that this account has or was given. The service takes `$top` and
/// `$filter` and does as if they were not there, so neither is sent.
async fn read(session: &Session, place: &Place) -> Result<(Vec<Connection>, Source)> {
    Surface::Ppapi.is_had(&session.credential)?;
    let transport = &session.transport;
    let environment = place.environment(Surface::Ppapi)?.id.as_str();
    let resource = Resource::PowerPlatformApi;
    let ids = [environment];
    let request = Request::new(transport.cloud(), &CONNECTIONS, resource, &ids, &[])?;
    let mut listing = transport.list(&request, None, None).await?;
    let mut rows = listing.read(Connection::read)?;
    let mut seen = std::collections::HashMap::new();
    let mut differ = false;
    rows.retain(|row| {
        let connector = row.connector.as_ref().map(|name| name.to_ascii_lowercase());
        let first = seen.insert((connector, row.id.to_ascii_lowercase()), row.clone());
        differ |= first.as_ref().is_some_and(|first| first != row);
        first.is_none()
    });
    if differ && listing.stopped.is_none() {
        listing.stopped = Some("the service told of one connection in two ways".to_owned());
    }
    let mut source = listing.source(
        "connections of this environment that are yours or shared with you. An ordinary flow \
         outside of Dataverse is among them, with the connector shared_logicflows",
    );
    source.items = Some(rows.len() as u64);
    Ok((rows, source))
}

pub async fn list(session: &Session, place: &Place) -> Result<Rows<Connection>> {
    let (rows, source) = read(session, place).await?;
    let name = Surface::Ppapi.name().as_str();
    let sources = BTreeMap::from([(name.to_owned(), source)]);
    Ok(Rows {
        rows,
        outcome: Completeness::of(sources, &[name], false),
    })
}

/// One connection that a flow names.
#[derive(Debug, Clone)]
pub struct Use {
    /// What the actions call it.
    pub key: String,
    pub connector: Option<String>,
    /// The connection reference of a solution.
    pub reference: Option<String>,
    pub connection: Option<String>,
    /// Whose a run uses, in the service's word: `embedded` is the one that is kept
    /// in the flow, and `invoker` that of whoever starts it.
    pub source: Option<String>,
    pub bound: Option<bool>,
    /// As this account sees it. `not-visible` is one of somebody else, or gone.
    /// `none` is where there is no connection.
    pub health: &'static str,
    pub title: Option<String>,
    pub why: Option<String>,
}

/// Whose connection a run uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    Flow,
    Starter,
}

impl Use {
    /// Another word than the two that are known is told as nothing.
    pub fn whose(&self) -> Option<Whose> {
        match self.source.as_deref()? {
            "embedded" => Some(Whose::Flow),
            "invoker" => Some(Whose::Starter),
            _ => None,
        }
    }

    fn read(key: &str, record: &Value, surface: Surface) -> Self {
        let (connection, reference, connector, source) = match surface {
            Surface::Service => (
                "/connectionName",
                "/connectionReferenceLogicalName",
                "/id",
                "/source",
            ),
            _ => (
                "/connection/name",
                "/connection/connectionReferenceLogicalName",
                "/api/name",
                "/runtimeSource",
            ),
        };
        let connection = text(record, connection);
        Self {
            key: key.to_owned(),
            connector: text(record, connector).map(last),
            reference: text(record, reference),
            // The two services write it in another case.
            source: text(record, source).map(|word| word.to_ascii_lowercase()),
            bound: Some(connection.is_some()),
            connection,
            health: "unknown",
            title: None,
            why: None,
        }
    }

    pub fn document(&self) -> Value {
        json!({
            "key": self.key,
            "connector": self.connector,
            "reference": self.reference,
            "connection": self.connection,
            "source": self.source,
            "bound": self.bound,
            "health": self.health,
            "title": self.title,
            "why": self.why,
        })
    }
}

fn plain(status: SourceStatus, reason: &str) -> Source {
    Source {
        status,
        reason: Some(reason.to_owned()),
        pages: None,
        items: None,
        covers: None,
    }
}

/// An interrupt is of the command, and not of one source.
fn unless_stopped(error: PaflowError, surface: Surface, session: &Session) -> Result<Source> {
    match error.metadata().0 == "Interrupted" {
        true => Err(error),
        false => Ok(unread(surface, session, &error)),
    }
}

/// The connections that a stored flow names, for a plan, and whether a run uses
/// the one that is kept in the flow or that of whoever starts it. `None` when
/// its record does not say. Both words Observed 2026-12-30 on both services.
pub fn named_in(surface: Surface, raw: &[u8]) -> Option<Vec<String>> {
    let record: Value = serde_json::from_slice(raw).ok()?;
    let content: Value = match surface {
        Surface::Service => record["properties"].clone(),
        _ => serde_json::from_str::<Value>(record["clientdata"].as_str()?).ok()?["properties"]
            .clone(),
    };
    let mut names = Vec::new();
    for (key, one) in content["connectionReferences"].as_object()? {
        if !one.is_object() {
            return None;
        }
        let found = Use::read(key, one, surface);
        let whose = match found.whose() {
            Some(Whose::Starter) => ", used as whoever starts the flow",
            Some(Whose::Flow) => ", kept in the flow",
            None => "",
        };
        let connector = found
            .connector
            // In the form in which a key that is a secret is known to the redactor.
            .unwrap_or_else(|| {
                format!(
                    "{}, whose connector is not named",
                    definition::in_a_path(key)
                )
            });
        let by: Vec<String> = [found.reference, found.connection]
            .into_iter()
            .flatten()
            .collect();
        names.push(match by.is_empty() {
            false => format!("{connector} ({}){whose}", by.join(", ")),
            // Whoever starts the flow brings their own.
            true if whose.contains("whoever") => format!("{connector}{whose}"),
            true => format!("{connector} (nothing is bound to it)"),
        });
    }
    names.sort();
    Some(names)
}

/// The connections that a flow names, and whether each can be used.
pub async fn of_flow(
    session: &Session,
    place: &Place,
    reference: &FlowRef,
) -> Result<(Flow, Rows<Use>)> {
    let found = definition::read(session, place, reference, None).await?;
    let content = found.content()?;
    // What is in it is not printed, wherever else it stands.
    definition::secrets(&content, session.transport.redactor());
    let named = match found.surface {
        Surface::Service => &content["connectionReferences"],
        _ => &content["properties"]["connectionReferences"],
    };
    let none = serde_json::Map::new();
    let named = match named {
        Value::Null => &none,
        Value::Object(named) => named,
        _ => {
            return Err(PaflowError::message(
                "the definition names its connections in a form that is not known",
            ))
        }
    };
    let mut uses: Vec<Use> = named
        .iter()
        .filter(|(_, record)| record.is_object())
        .map(|(key, record)| Use::read(key, record, found.surface))
        .collect();
    let own = found.surface.name().as_str();
    let mut source = Source {
        status: SourceStatus::Read,
        reason: None,
        pages: Some(1),
        items: Some(uses.len() as u64),
        covers: Some("the connections that the flow's definition names".to_owned()),
    };
    if uses.len() < named.len() {
        source.status = SourceStatus::StoppedEarly;
        source.reason = Some("the definition names a connection that cannot be read".to_owned());
    }
    // The definition in Dataverse names a reference, and the reference has the
    // connection. The flow service has looked that up already.
    let by_reference = uses.iter().any(|one| one.reference.is_some());
    if found.surface == Surface::Dataverse && by_reference {
        let read = match Organisation::of(session, place).await {
            Ok(organisation) => organisation.references().await,
            Err(error) => Err(error),
        };
        let bindings = match read {
            Ok(Rows { rows, outcome }) => {
                let read = outcome.sources.into_values().next();
                if let Some(read) = read.filter(|read| read.status != SourceStatus::Read) {
                    (source.status, source.reason) = (read.status, read.reason);
                }
                rows
            }
            Err(error) => {
                let failed = unless_stopped(error, Surface::Dataverse, session)?;
                source.status = SourceStatus::StoppedEarly;
                source.reason = failed.reason;
                Vec::new()
            }
        };
        let known: HashMap<String, _> = bindings
            .into_iter()
            .map(|one| (one.name.to_ascii_lowercase(), one))
            .collect();
        for one in &mut uses {
            let Some(name) = &one.reference else { continue };
            let binding = known.get(&name.to_ascii_lowercase());
            // One that is not there may be hidden, and not unbound.
            one.bound = binding.and_then(|binding| binding.bound);
            one.connection = binding.and_then(|binding| binding.connection.clone());
            let connector = binding.map(|binding| binding.connector_name());
            one.connector = one
                .connector
                .take()
                .or(connector.filter(|name| !name.is_empty()).map(str::to_owned));
        }
    }
    for one in uses.iter_mut().filter(|one| one.bound == Some(false)) {
        one.health = "none";
    }
    let mut sources = BTreeMap::from([(own.to_owned(), source)]);
    let mut required = vec![own];
    let other = Surface::Ppapi.name().as_str();
    let to_look_up = uses.iter().any(|one| one.connection.is_some());
    let health = if place.environment.is_none() {
        plain(
            SourceStatus::NotRequested,
            "org:<host> has Dataverse alone, so the state of a connection is not known",
        )
    } else if !to_look_up {
        required.push(other);
        plain(SourceStatus::NotApplicable, "there is none to look up")
    } else {
        required.push(other);
        match read(session, place).await {
            Ok((all, source)) => {
                let whole = source.status == SourceStatus::Read;
                for one in &mut uses {
                    let Some(id) = &one.connection else { continue };
                    let same = |other: &&Connection| {
                        let connectors = one.connector.as_ref().zip(other.connector.as_ref());
                        other.id.eq_ignore_ascii_case(id)
                            && connectors.is_none_or(|(one, other)| one.eq_ignore_ascii_case(other))
                    };
                    match all.iter().find(same) {
                        Some(connection) => {
                            one.health = connection.health();
                            one.title.clone_from(&connection.title);
                            one.why.clone_from(&connection.why);
                        }
                        None if whole => one.health = "not-visible",
                        None => {}
                    }
                }
                source
            }
            Err(error) => unless_stopped(error, Surface::Ppapi, session)?,
        }
    };
    sources.insert(other.to_owned(), health);
    let outcome = Completeness::of(sources, &required, false);
    let rows = uses;
    Ok((found.flow, Rows { rows, outcome }))
}

/// Somebody, or something, that a flow belongs to or is shared with.
#[derive(Debug, Clone)]
pub struct Owner {
    pub name: Option<String>,
    /// The service's word, such as `User`, or [`DELEGATE`].
    pub kind: Option<String>,
    /// `Owner`, `CanEdit` and so on. A share in Dataverse has rights and no role.
    pub role: Option<String>,
    pub access: Vec<String>,
    pub entra: Option<String>,
    /// A digest of what a [`DELEGATE`] holds, which is compared and never shown.
    delegate: Option<String>,
    pub dataverse: Option<String>,
    /// Dataverse alone knows.
    pub disabled: Option<bool>,
    pub seen_on: Vec<Surface>,
}

/// The kind of a permission that names no principal: who has the flow by it is
/// decided elsewhere.
const DELEGATE: &str = "AuthorizationDelegate";

impl Owner {
    fn on_service(record: &Value) -> Result<Self> {
        let entra = text(record, "/properties/principal/id");
        let role = text(record, "/properties/roleName");
        let properties = &record["properties"];
        let holds = properties["authorizationDelegate"].as_object();
        let plain = properties.get("principal").is_none()
            && properties["permissionType"] == DELEGATE
            && role.is_some();
        let delegate = holds
            .filter(|holds| plain && !holds.is_empty())
            .map(|_| safety::digest(&[properties["authorizationDelegate"].to_string().as_bytes()]));
        // One that is of both kinds is evidence of neither.
        let both = properties.get("principal").is_some()
            && (properties["permissionType"] == DELEGATE
                || properties.get("authorizationDelegate").is_some());
        if both {
            return Err(PaflowError::message(
                "the service sent a permission that names a principal and a delegate",
            ));
        }
        if entra.is_none() && delegate.is_none() {
            return Err(PaflowError::message(
                "the service sent a permission without its principal",
            ));
        }
        Ok(Self {
            name: text(record, "/properties/principal/displayName"),
            kind: match delegate {
                Some(_) => Some(DELEGATE.to_owned()),
                None => text(record, "/properties/principal/type"),
            },
            role,
            access: Vec::new(),
            entra,
            delegate,
            dataverse: None,
            disabled: None,
            seen_on: vec![Surface::Service],
        })
    }

    fn on_dataverse(one: Principal) -> Self {
        Self {
            name: one.name,
            kind: one.kind.map(str::to_owned),
            role: one.owner.then(|| "Owner".to_owned()),
            access: one.access,
            entra: one.entra,
            delegate: None,
            dataverse: Some(one.id.as_str().to_owned()),
            disabled: one.disabled,
            seen_on: vec![Surface::Dataverse],
        }
    }

    /// All that tells this one from another, also what is not shown.
    pub fn compared(&self) -> String {
        json!([self.document(), self.delegate]).to_string()
    }

    pub fn document(&self) -> Value {
        let seen: Vec<&str> = self.seen_on.iter().map(|on| on.name().as_str()).collect();
        json!({
            "name": self.name,
            "type": self.kind,
            "role": self.role,
            "access": self.access,
            "ids": { "entra": self.entra, "dataverse": self.dataverse },
            "disabled": self.disabled,
            "seen_on": seen,
        })
    }
}

/// Who has a flow. Each service knows of shares that the other does not show,
/// so both are asked.
pub async fn owners(
    session: &Session,
    place: &Place,
    reference: &FlowRef,
    as_administrator: bool,
) -> Result<(Flow, Rows<Owner>)> {
    let found = match as_administrator {
        true => admin::find(session, place, reference).await?.0,
        false => flow::find(session, place, reference, None).await?,
    };
    let has_database = |place: &Place| {
        let environment = place.environment.as_ref();
        environment.is_none_or(|environment| environment.database != Database::None)
    };
    let mut failures = Vec::new();
    let mut attempt = |surface: Surface, read: Result<(Vec<Owner>, Source)>| match read {
        Ok(read) => read,
        Err(error) => {
            let source = unread(surface, session, &error);
            failures.push(error);
            (Vec::new(), source)
        }
    };
    let (mut rows, service) = if place.environment.is_none() {
        let why = "org:<host> has Dataverse alone";
        (Vec::new(), plain(SourceStatus::NotRequested, why))
    } else {
        let read = on_service(session, place, &found, as_administrator).await;
        attempt(Surface::Service, read)
    };
    let (others, mut dataverse) = if !has_database(place) {
        let why = "the environment has no database";
        (Vec::new(), plain(SourceStatus::NotApplicable, why))
    } else if found.workflow.is_none() {
        let why = "the flow service states no row in Dataverse for this flow";
        (Vec::new(), plain(SourceStatus::NotApplicable, why))
    } else {
        attempt(
            Surface::Dataverse,
            on_dataverse(session, place, &found).await,
        )
    };
    let stop = |error: &PaflowError| error.metadata().0 == "Interrupted";
    let was_read = |source: &Source| {
        matches!(
            source.status,
            SourceStatus::Read | SourceStatus::StoppedEarly
        )
    };
    if let Some(at) = failures.iter().position(stop) {
        return Err(failures.swap_remove(at));
    }
    if !failures.is_empty() && !was_read(&service) && !was_read(&dataverse) {
        return Err(failures.swap_remove(0));
    }
    for other in others {
        let same = |one: &&mut Owner| {
            let ids = one.entra.as_ref().zip(other.entra.as_ref());
            ids.is_some_and(|(one, other)| one.eq_ignore_ascii_case(other))
        };
        match rows.iter_mut().find(same) {
            // Two rows of Dataverse for one identity stay two.
            Some(one) if one.dataverse.is_none() => {
                one.seen_on.push(Surface::Dataverse);
                // Only an owner has a role there, and the owner is the owner.
                one.role = other.role.or(one.role.take());
                one.name = one.name.take().or(other.name);
                one.access = other.access;
                one.dataverse = other.dataverse;
                one.disabled = other.disabled;
            }
            _ => rows.push(other),
        }
    }
    // The flow has no row, and the people can have one all the same.
    if has_database(place) && dataverse.status == SourceStatus::NotApplicable {
        let told = match name_them(session, place, &mut rows).await {
            Ok(None) => String::new(),
            Ok(Some((0, _))) => {
                ". Dataverse was asked about the people all the same, and says of each whether the \
                 account is enabled"
                    .to_owned()
            }
            Ok(Some((left, stopped))) => {
                let why = stopped.map(|why| format!(": {why}")).unwrap_or_default();
                format!(
                    ". Dataverse does not say whether the accounts of {left} of these people are \
                     enabled{why}"
                )
            }
            Err(error) if stop(&error) => return Err(error),
            Err(error) => {
                let why = unread(Surface::Dataverse, session, &error).reason;
                let why = why.map(|why| format!(": {why}")).unwrap_or_default();
                format!(". Dataverse could not be asked who these people are{why}")
            }
        };
        let why = dataverse.reason.take().unwrap_or_default();
        dataverse.reason = Some(format!("{why}{told}"));
    }
    let mut required = Vec::new();
    let mut sources = BTreeMap::new();
    for (surface, source) in [(Surface::Service, service), (Surface::Dataverse, dataverse)] {
        let name = surface.name().as_str();
        if place.environment.is_some() || surface == Surface::Dataverse {
            required.push(name);
        }
        sources.insert(name.to_owned(), source);
    }
    let outcome = Completeness::of(sources, &required, false);
    Ok((found, Rows { rows, outcome }))
}

/// Gives each person their name and whether the account is disabled, as Dataverse
/// says. Returns of how many people it did not say that, and why it broke off if
/// it did, or `None` when there are no people.
async fn name_them(
    session: &Session,
    place: &Place,
    rows: &mut [Owner],
) -> Result<Option<(usize, Option<String>)>> {
    let is_person = |row: &Owner| row.kind.as_deref() == Some("User");
    // One person can have the flow in two roles.
    let ids: BTreeSet<String> = rows
        .iter()
        .filter(|row| is_person(row))
        .filter_map(|row| Some(row.entra.as_ref()?.to_ascii_lowercase()))
        .collect();
    let asked: Vec<Guid> = ids.iter().filter_map(|id| Guid::parse(id)).collect();
    if ids.is_empty() {
        return Ok(None);
    }
    Surface::Dataverse.is_had(&session.credential)?;
    let (known, stopped) = Organisation::of(session, place)
        .await?
        .people(&asked)
        .await?;
    let enabled_or_not = |id: &&String| known.get(*id).is_some_and(|one| one.disabled.is_some());
    let left = ids.len() - ids.iter().filter(enabled_or_not).count();
    for row in rows.iter_mut().filter(|row| is_person(row)) {
        let id = row.entra.as_ref().map(|id| id.to_ascii_lowercase());
        if let Some(one) = id.and_then(|id| known.get(&id)) {
            row.name = row.name.take().or_else(|| one.name.clone());
            row.disabled = one.disabled;
        }
    }
    Ok(Some((left, stopped)))
}

async fn on_service(
    session: &Session,
    place: &Place,
    found: &Flow,
    as_administrator: bool,
) -> Result<(Vec<Owner>, Source)> {
    Surface::Service.is_had(&session.credential)?;
    let transport = &session.transport;
    let there = match (found.seen_on.contains(&Surface::Service), &found.workflow) {
        (false, Some(row)) => {
            let row = FlowRef::Workflow(row.clone());
            &flow::find(session, place, &row, Some(Surface::Service)).await?
        }
        _ => found,
    };
    let row = there.workflow.as_ref().map(|row| row.as_str());
    let id = row
        .or(there.service.as_ref().map(|name| name.as_str()))
        .ok_or(PaflowError::FlowNotFound)?;
    let environment = place.environment(Surface::Service)?.id.as_str();
    let ids = [environment, id];
    let resource = Resource::FlowService;
    let route = match as_administrator {
        true => &ADMIN_FLOW_PERMISSIONS,
        false => &FLOW_PERMISSIONS,
    };
    let request = Request::new(transport.cloud(), route, resource, &ids, &[])?;
    let mut listing = transport.list(&request, None, None).await?;
    let mut rows = listing.read(Owner::on_service)?;
    let mut seen = std::collections::HashSet::new();
    rows.retain(|row| {
        // Without an id nothing tells that two are the same.
        let Some(id) = &row.entra else { return true };
        seen.insert((id.to_ascii_lowercase(), row.role.clone()))
    });
    let mut source = listing.source("who the flow service gives the flow to, and in which role");
    source.items = Some(rows.len() as u64);
    Ok((rows, source))
}

/// Whether the flow service gives this person themselves the flow to edit. A flow
/// that is shared with a group they are in does not show here. That they are named
/// is enough. That they are not takes the whole list, and each entry understood.
pub async fn is_co_owner(
    transport: &Transport,
    environment: &str,
    flow: &str,
    person: &Guid,
) -> Result<bool> {
    let ids = [environment, flow];
    let resource = Resource::FlowService;
    let request = Request::new(transport.cloud(), &FLOW_PERMISSIONS, resource, &ids, &[])?;
    let mut listing = transport.list(&request, None, None).await?;
    let mut unclear = None;
    let mut named = false;
    for row in listing.read(|record| Ok(Owner::on_service(record)))? {
        match row {
            Ok(row) => {
                let id = row.entra.as_deref().and_then(Guid::parse);
                named |= row.kind.as_deref() == Some("User")
                    && row.role.as_deref() == Some("CanEdit")
                    && id.as_ref() == Some(person);
            }
            Err(error) => unclear = Some(error.to_string()),
        }
    }
    match listing.stopped.take().or(unclear) {
        Some(why) if !named => Err(PaflowError::NotSent(format!(
            "somebody else owns the flow, and the list of who may edit it did not come whole: {why}"
        ))),
        _ => Ok(named),
    }
}

async fn on_dataverse(
    session: &Session,
    place: &Place,
    found: &Flow,
) -> Result<(Vec<Owner>, Source)> {
    Surface::Dataverse.is_had(&session.credential)?;
    let row = found.workflow.clone().ok_or(PaflowError::FlowNotFound)?;
    let there = match found.seen_on.contains(&Surface::Dataverse) && found.owner.is_some() {
        true => found,
        false => {
            let row = FlowRef::Workflow(row.clone());
            &flow::find(session, place, &row, Some(Surface::Dataverse)).await?
        }
    };
    let organisation = Organisation::of(session, place).await?;
    let owner = there.owner.clone();
    let (people, source) = organisation.principals(&row, owner).await?;
    Ok((
        people.into_iter().map(Owner::on_dataverse).collect(),
        source,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn whose_a_connection_is_comes_from_either_service_and_only_for_one_that_is_named() {
        let bound = json!({"connectionReferenceLogicalName": "contoso_mail"});
        for (word, whose) in [
            (json!("Embedded"), ", kept in the flow"),
            (json!("Invoker"), ", used as whoever starts the flow"),
            (json!("Other"), ""),
            (Value::Null, ""),
        ] {
            // Each service has its own field, and the other's word there is no answer.
            let stored = |field: &str, other: &str| {
                let mut one = json!({"apiName": "office365", "connection": bound,
                    "connectionReferenceLogicalName": "contoso_mail"});
                one[field] = word.clone();
                one[other] = json!("Other");
                json!({"properties": {"connectionReferences": {"shared_office365": one}}})
            };
            let service = stored("source", "runtimeSource");
            let row = json!({"clientdata": stored("runtimeSource", "source").to_string()});
            for (surface, record) in [(Surface::Service, service), (Surface::Dataverse, row)] {
                let names = named_in(surface, record.to_string().as_bytes()).unwrap();
                assert!(
                    names[0].ends_with(&format!("contoso_mail){whose}")),
                    "{names:?}"
                );
            }
        }
        let unbound = json!({"properties": {"connectionReferences": {"shared_office365": {
            "source": "Embedded"}}}});
        let names = named_in(Surface::Service, unbound.to_string().as_bytes()).unwrap();
        assert!(names[0].ends_with("(nothing is bound to it)"), "{names:?}");
        let brought = json!({"properties": {"connectionReferences": {"shared_office365": {
            "id": "/providers/Microsoft.PowerApps/apis/shared_office365", "source": "Invoker"}}}});
        let names = named_in(Surface::Service, brought.to_string().as_bytes()).unwrap();
        assert_eq!(names, ["shared_office365, used as whoever starts the flow"]);
    }
}
