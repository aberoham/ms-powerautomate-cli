//! Environments, and which Dataverse organisation belongs to one
//! (`docs/SPEC.md` sections 3.4 and 5.3).

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::capability::Need;
use crate::cloud::{Cloud, OrgHost};
use crate::credential::{Credential, ResourceName, State};
use crate::error::{ErrorKind, PaflowError, Result};
use crate::http::Transport;
use crate::ids::{EnvironmentId, EnvironmentRef, Guid};
use crate::output::Completeness;
use crate::routes::{
    Request, Route, FLOW_ENVIRONMENT, FLOW_ENVIRONMENTS, PLATFORM_ENVIRONMENT,
    PLATFORM_ENVIRONMENTS, WHO_AM_I,
};
use crate::token::Resource;

/// The two services that know environments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    PowerPlatformApi,
    FlowService,
}

impl Source {
    /// Any one of them will do for a command that reads environments.
    pub const NEED: Need =
        Need::FirstOf(&[ResourceName::PowerPlatformApi, ResourceName::FlowService]);

    /// The supported one, else the other. It is chosen by what the sign-in
    /// has and not by trying: a failure of one is not answered by the other.
    pub fn choose(credential: &Credential) -> Result<Self> {
        let preferred = [Self::PowerPlatformApi, Self::FlowService];
        preferred
            .into_iter()
            .find(|source| credential.state(source.name()) == State::Have)
            .ok_or_else(|| PaflowError::SignInNeeded {
                name: ResourceName::PowerPlatformApi,
                state: credential.state(ResourceName::PowerPlatformApi),
            })
    }

    pub fn name(self) -> ResourceName {
        match self {
            Self::PowerPlatformApi => ResourceName::PowerPlatformApi,
            Self::FlowService => ResourceName::FlowService,
        }
    }

    fn resource(self) -> Resource {
        match self {
            Self::PowerPlatformApi => Resource::PowerPlatformApi,
            Self::FlowService => Resource::FlowService,
        }
    }

    fn list_route(self) -> &'static Route {
        match self {
            Self::PowerPlatformApi => &PLATFORM_ENVIRONMENTS,
            Self::FlowService => &FLOW_ENVIRONMENTS,
        }
    }

    fn one_route(self) -> &'static Route {
        match self {
            Self::PowerPlatformApi => &PLATFORM_ENVIRONMENT,
            Self::FlowService => &FLOW_ENVIRONMENT,
        }
    }
}

/// What an environment's record says about Dataverse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Database {
    Organisation {
        host: OrgHost,
        id: Option<Guid>,
    },
    /// The record names none.
    None,
    /// It speaks of one, and not in a form that says which: an address that is
    /// no Dataverse host this tool knows, or an id that is none.
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    pub id: EnvironmentId,
    /// The Power Platform API leaves it out for the default environment
    /// (Observed 2026-12-29).
    pub name: Option<String>,
    pub kind: Option<String>,
    pub region: Option<String>,
    pub state: Option<String>,
    pub database: Database,
}

fn text(value: &Value, pointer: &str) -> Option<String> {
    let text = value.pointer(pointer)?.as_str()?;
    (!text.is_empty()).then(|| text.to_owned())
}

impl Environment {
    fn read(cloud: &Cloud, source: Source, record: &Value) -> Result<Self> {
        let (id, name, kind, region, state, address, organisation) = match source {
            Source::PowerPlatformApi => (
                "/id",
                "/displayName",
                "/type",
                "/geo",
                "/state",
                "/url",
                "/dataverseId",
            ),
            // `databaseType` says `CommonDataService` for an environment
            // that has no database too (Observed 2026-12-29).
            Source::FlowService => (
                "/name",
                "/properties/displayName",
                "/properties/environmentSku",
                "/location",
                "/properties/states/runtime/id",
                "/properties/linkedEnvironmentMetadata/instanceUrl",
                "/properties/linkedEnvironmentMetadata/resourceId",
            ),
        };
        let id = text(record, id)
            .and_then(|id| EnvironmentId::parse(&id).ok())
            .ok_or_else(|| {
                PaflowError::message("the service sent an environment without a usable id")
            })?;
        // Only a record that leaves all of it out says that there is none.
        let stated = |pointer: &str| record.pointer(pointer).filter(|value| !value.is_null());
        let traces: &[&str] = match source {
            Source::PowerPlatformApi => &["/url", "/dataverseId"],
            Source::FlowService => &["/properties/linkedEnvironmentMetadata"],
        };
        let database = if traces.iter().all(|pointer| stated(pointer).is_none()) {
            Database::None
        } else {
            let host = text(record, address).and_then(|text| OrgHost::parse(cloud, &text).ok());
            let id = text(record, organisation).as_deref().and_then(Guid::parse);
            match host {
                Some(host) if id.is_some() || stated(organisation).is_none() => {
                    Database::Organisation { host, id }
                }
                _ => Database::Unreadable,
            }
        };
        // The Power Platform API calls the default environment `Disabled` where
        // the flow service calls it `Enabled` (Observed 2026-12-29). It seems
        // to speak of the database, so without one it says nothing here.
        let about_database = source == Source::PowerPlatformApi && database == Database::None;
        Ok(Self {
            id,
            name: text(record, name),
            kind: text(record, kind),
            region: text(record, region),
            state: text(record, state).filter(|_| !about_database),
            database,
        })
    }

    /// How a person sees it: the name, or the id where there is none.
    pub fn title(&self) -> &str {
        self.name.as_deref().unwrap_or(self.id.as_str())
    }

    pub fn dataverse(&self) -> &str {
        match &self.database {
            Database::Organisation { host, .. } => host.as_str(),
            Database::None => "none",
            Database::Unreadable => "unknown",
        }
    }

    pub fn document(&self) -> Value {
        let (host, id) = match &self.database {
            Database::Organisation { host, id } => (Some(host.as_str()), id.as_ref()),
            _ => (None, None),
        };
        json!({
            "id": self.id.as_str(),
            "name": self.name,
            "type": self.kind,
            "region": self.region,
            "state": self.state,
            "dataverse": match self.database {
                Database::Organisation { .. } => "present",
                Database::None => "none",
                Database::Unreadable => "unknown",
            },
            "dataverse_host": host,
            "organisation_id": id.map(Guid::as_str),
        })
    }
}

pub struct Environments {
    pub rows: Vec<Environment>,
    pub outcome: Completeness,
}

pub async fn list(
    transport: &Transport,
    source: Source,
    limit: Option<usize>,
) -> Result<Environments> {
    let cloud = transport.cloud();
    let request = Request::new(cloud, source.list_route(), source.resource(), &[], &[])?;
    let mut listing = transport.list(&request, None, limit).await?;
    let mut rows = Vec::new();
    for record in &listing.rows {
        match Environment::read(cloud, source, record) {
            Ok(row) => rows.push(row),
            // What could be read is kept, and is not called the whole.
            Err(error) if listing.stopped.is_none() => listing.stopped = Some(error.to_string()),
            Err(_) => {}
        }
    }
    if let (true, false, Some(why)) = (rows.is_empty(), listing.rows.is_empty(), &listing.stopped) {
        return Err(PaflowError::message(why.clone()));
    }
    let name = source.name().as_str();
    let read = listing.source("environments this account can open");
    Ok(Environments {
        rows,
        outcome: Completeness::of(
            BTreeMap::from([(name.to_owned(), read)]),
            &[name],
            listing.limited,
        ),
    })
}

/// `<guid>` or `Default-<guid>`: worth one request instead of a list. Other
/// ids are found in the list (R-19).
fn is_usual_id(text: &str) -> bool {
    let id = text.get(..8).filter(|start| *start == "Default-");
    Guid::parse(id.map_or(text, |_| &text[8..])).is_some()
}

async fn one(transport: &Transport, source: Source, id: &str) -> Result<Environment> {
    let cloud = transport.cloud();
    let request = Request::new(cloud, source.one_route(), source.resource(), &[id], &[])?;
    let record = transport.get(&request).await.map_err(|error| {
        // Observed 2026-12-29: an id that does not exist is a 404 from the
        // Power Platform API, and this 403 from the flow service.
        // Its kind weighs stronger evidence first, such as a claims challenge.
        let absent = error.api().is_some_and(|api| match api.kind {
            ErrorKind::NotFoundOrHidden => true,
            ErrorKind::AccessDenied => {
                source == Source::FlowService && api.code == "EnvironmentAccessDenied"
            }
            _ => false,
        });
        match absent {
            true => PaflowError::EnvironmentNotFound(error.api().cloned().map(Box::new)),
            false => error,
        }
    })?;
    let found = Environment::read(cloud, source, &record)?;
    if !found.id.as_str().eq_ignore_ascii_case(id) {
        return Err(PaflowError::message(
            "the service answered with another environment than the one asked for",
        ));
    }
    Ok(found)
}

/// The environment that an id or an exact display name stands for.
pub async fn find(transport: &Transport, source: Source, wanted: &str) -> Result<Environment> {
    if is_usual_id(wanted) {
        return one(transport, source, wanted).await;
    }
    let Environments { rows, outcome } = list(transport, source, None).await?;
    let nameless: Vec<String> = rows
        .iter()
        .filter(|row| row.name.is_none())
        .map(|row| row.id.as_str().to_owned())
        .collect();
    let mut matches: Vec<Environment> = rows
        .into_iter()
        .filter(|row| row.id.as_str() == wanted || row.name.as_deref() == Some(wanted))
        .collect();
    if matches.len() > 1 {
        let ids: Vec<&str> = matches.iter().map(|row| row.id.as_str()).collect();
        return Err(PaflowError::message(format!(
            "several environments have that name; give one of these ids: {}",
            ids.join(", ")
        )));
    }
    if !outcome.complete {
        return Err(PaflowError::message(
            "the list of environments could not be read to its end, so a name in it proves \
             nothing; give the environment's id",
        ));
    }
    match matches.pop() {
        Some(found) => Ok(found),
        None if nameless.is_empty() => Err(PaflowError::EnvironmentNotFound(None)),
        // One of these could be the one that was meant.
        None => Err(PaflowError::message(format!(
            "no environment is listed under that name, but {} gives no name for some; if you mean \
             one of these, use its id: {}",
            source.name().as_str(),
            nameless.join(", ")
        ))),
    }
}

/// A Dataverse organisation, and the environment it was reached through. Made
/// again in every run and never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgBinding {
    pub host: OrgHost,
    pub organisation_id: Guid,
    /// The caller, as this organisation knows them.
    pub user_id: Guid,
    /// `None` for `org:<host>`: nothing read there may be joined to another
    /// service (R-37).
    pub environment: Option<EnvironmentId>,
}

impl OrgBinding {
    /// The organisation of an environment, by its record alone (R-37).
    pub async fn of(transport: &Transport, environment: &Environment) -> Result<Self> {
        let (host, stated) =
            match &environment.database {
                Database::Organisation { host, id } => (host, id),
                Database::None => return Err(PaflowError::NoDataverse),
                Database::Unreadable => return Err(PaflowError::message(
                    "this environment's record names a Dataverse address that this version does \
                     not know, so nothing was sent to it",
                )),
            };
        let mut binding = Self::direct(transport, host).await?;
        if stated
            .as_ref()
            .is_some_and(|id| *id != binding.organisation_id)
        {
            return Err(PaflowError::OtherOrganisation);
        }
        binding.environment = Some(environment.id.clone());
        Ok(binding)
    }

    /// `org:<host>`, tied to no environment.
    pub async fn direct(transport: &Transport, host: &OrgHost) -> Result<Self> {
        let resource = Resource::Dataverse(host.clone());
        let request = Request::new(transport.cloud(), &WHO_AM_I, resource, &[], &[])?;
        let answer = transport.get(&request).await?;
        let id = |name: &str| {
            answer[name].as_str().and_then(Guid::parse).ok_or_else(|| {
                PaflowError::message(format!("Dataverse's answer has no usable {name}"))
            })
        };
        Ok(Self {
            host: host.clone(),
            organisation_id: id("OrganizationId")?,
            user_id: id("UserId")?,
            environment: None,
        })
    }
}

/// Refuses `org:<host>` for a command that needs an environment.
pub fn id_or_name(cloud: &Cloud, text: &str) -> Result<String> {
    match EnvironmentRef::parse(cloud, text)? {
        EnvironmentRef::IdOrName(text) => Ok(text),
        EnvironmentRef::Organisation(_) => Err(PaflowError::message(
            "org:<host> names a Dataverse organisation and no environment; this command needs an \
             environment",
        )),
    }
}
