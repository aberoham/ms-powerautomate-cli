//! The one flow that a change is about: which service it is changed on, how
//! that is known, and a fingerprint of all that is stored of it
//! (`docs/SPEC.md` sections 7.2 and 7.3).
//!
//! The service is never guessed, and there is no second choice. A flow with a
//! row in Dataverse is changed there. The flow service is used only where the
//! environment has no database.

use serde_json::{json, Value};

use crate::commands::Session;
use crate::definition::Definition;
use crate::environment::Database;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Flow, Place, Surface};
use crate::http::Transport;
use crate::ids::{EnvironmentRef, FlowName, FlowRef, Guid, WorkflowId};
use crate::routes::{Request, FLOW, WORKFLOW};
use crate::safety::digest;
use crate::token::Resource;

/// What of a record of the flow service a person or the service decided. The
/// other fields are estimates, addresses and data on licences, some of which
/// change by themselves.
const STORED: &[&str] = &[
    "displayName",
    "description",
    "definition",
    "connectionReferences",
    "state",
    "flowSuspensionReason",
    "isManaged",
    "creator",
    "lastModifiedTime",
    "workflowEntityId",
];

/// Where a flow is and what it is called there.
#[derive(Debug, Clone)]
pub struct At {
    pub surface: Surface,
    pub resource: Resource,
    pub id: String,
    pub environment: Option<String>,
    pub organisation: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Subject {
    pub at: At,
    pub flow: Flow,
    /// The version of the row. The flow service gives none.
    pub e_tag: Option<String>,
    pub fingerprint: String,
    /// The service's answer, unchanged.
    raw: Vec<u8>,
}

impl Subject {
    /// Everything read anew: the environment, the organisation, the flow that
    /// the reference stands for and what is stored of it, which comes last.
    pub async fn find(
        session: &Session,
        target: &EnvironmentRef,
        reference: &FlowRef,
    ) -> Result<Self> {
        let place = Place::find(session, target).await?;
        let surface =
            match place.environment.as_ref().map(|found| &found.database) {
                None | Some(Database::Organisation { .. }) => Surface::Dataverse,
                Some(Database::None) => Surface::Service,
                Some(Database::Unreadable) => return Err(PaflowError::NotSent(
                    "the environment's record does not say clearly whether it has a database, so \
                     it is not known where the flow is stored"
                        .to_owned(),
                )),
            };
        let transport = &session.transport;
        let found = flow::find(session, &place, reference, Some(surface)).await?;
        let environment = place.environment.as_ref();
        let environment = environment.map(|found| found.id.as_str().to_owned());
        let at = if surface == Surface::Dataverse {
            let organisation = place.organisation(transport).await?;
            At {
                surface,
                id: found
                    .workflow
                    .as_ref()
                    .map(WorkflowId::as_str)
                    .ok_or(PaflowError::FlowNotFound)?
                    .to_owned(),
                resource: Resource::Dataverse(organisation.host),
                environment,
                organisation: Some(organisation.organisation_id.as_str().to_owned()),
            }
        } else {
            At {
                surface,
                id: found
                    .service
                    .as_ref()
                    .map(FlowName::as_str)
                    .ok_or_else(row_without_database)?
                    .to_owned(),
                resource: Resource::FlowService,
                environment,
                organisation: None,
            }
        };
        Self::read(transport, at).await
    }

    /// What is stored now.
    pub async fn read(transport: &Transport, at: At) -> Result<Self> {
        let cloud = transport.cloud();
        let resource = at.resource.clone();
        let request = match at.surface {
            Surface::Service => {
                let environment = at.environment.as_deref().unwrap_or_default();
                Request::new(cloud, &FLOW, resource, &[environment, &at.id], &[])?
            }
            _ => {
                let columns = format!("{},clientdata", flow::COLUMNS);
                let query = [("$select", columns.as_str())];
                Request::new(cloud, &WORKFLOW, resource, &[&at.id], &query)?
            }
        };
        let (record, raw) = transport.get_with_bytes(&request).await?;
        flow::hide(transport, &record);
        let (flow, content, version) = match at.surface {
            Surface::Service => {
                let found = Flow::read(at.surface, &record)?;
                if found.workflow.is_some() {
                    return Err(row_without_database());
                }
                let name = found.service.as_ref().map(FlowName::as_str);
                if !name.is_some_and(|name| name.eq_ignore_ascii_case(&at.id)) {
                    return Err(another());
                }
                let stored = |name: &&str| {
                    let value = record["properties"].get(*name).cloned();
                    ((*name).to_owned(), value.unwrap_or_default())
                };
                let content: serde_json::Map<String, Value> = STORED.iter().map(stored).collect();
                if !content["definition"].is_object() {
                    return Err(missing("its definition"));
                }
                (found, Value::Object(content).to_string(), None)
            }
            _ => {
                let found = flow::cloud_flow(&record)?;
                if found.workflow.as_ref().map(WorkflowId::as_str) != Some(at.id.as_str()) {
                    return Err(another());
                }
                let content = record["clientdata"].as_str();
                let content = content.ok_or_else(|| missing("its definition"))?.to_owned();
                let tag = record["@odata.etag"].as_str();
                let tag = tag.ok_or_else(|| missing("its version"))?.to_owned();
                (found, content, Some(tag))
            }
        };
        let id = |id: Option<&Guid>| id.map(Guid::as_str).map(str::to_owned);
        let owner = match at.surface {
            Surface::Service => id(flow.creator_in_entra.as_ref()),
            _ => id(flow.owner.as_ref()),
        };
        let whole = json!({
            "surface": at.surface.name(),
            "id": at.id,
            "environment": at.environment,
            "organisation": at.organisation,
            "unique": flow.unique,
            "resource": flow.resource,
            "owner": owner.ok_or_else(|| missing("its owner"))?,
            "managed": flow.managed.ok_or_else(|| missing("whether it is managed"))?,
            "kind": flow.modern_flow_type,
            "name": flow.name,
            "state": flow.raw_state.as_deref().ok_or_else(|| missing("its state"))?,
            "modified": flow.modified,
            "version": version,
        });
        let fingerprint = digest(&[whole.to_string().as_bytes(), content.as_bytes()]);
        Ok(Self {
            at,
            flow,
            e_tag: version,
            fingerprint,
            raw,
        })
    }

    /// All that was read of it, to keep before it goes.
    pub fn definition(&self, tenant: Guid) -> Definition {
        let place = [
            ("environment", self.at.environment.clone()),
            ("organisation", self.at.organisation.clone()),
        ];
        let place = place.into_iter().filter_map(|(name, id)| Some((name, id?)));
        Definition::of(
            self.flow.clone(),
            self.at.surface,
            tenant,
            place.collect(),
            self.raw.clone(),
        )
    }

    /// Only an ordinary cloud flow is changed, and one that says so where its
    /// record can.
    pub fn ordinary(&self) -> Result<()> {
        let kind = self.flow.modern_flow_type.as_deref();
        match (self.at.surface, kind) {
            (Surface::Service, None) | (_, Some("0")) => Ok(()),
            (_, None) => Err(missing("what kind of flow it is")),
            (_, Some(_)) => Err(PaflowError::NotSent(
                "that is not an ordinary cloud flow but one of another kind, such as Copilot \
                 Studio's"
                    .to_owned(),
            )),
        }
    }

    pub fn title(&self) -> String {
        match &self.flow.name {
            Some(name) => format!("\"{name}\""),
            None => format!("the flow {}", self.at.id),
        }
    }

    /// Which flow it is, for the plan.
    pub fn target(&self) -> Vec<(&'static str, String)> {
        let owner = match self.at.surface {
            Surface::Service => ("creator", self.flow.creator_in_entra.as_ref()),
            _ => ("owner", self.flow.owner.as_ref()),
        };
        let evidence = match self.at.surface {
            Surface::Service => "flow-service, because the environment has no database",
            _ => "dataverse, where its row was read",
        };
        let managed = self.flow.managed.map(|managed| managed.to_string());
        [
            ("environment", self.at.environment.clone()),
            ("organisation", self.at.organisation.clone()),
            ("flow", Some(self.at.id.clone())),
            ("name", self.flow.name.clone()),
            (owner.0, owner.1.map(|id| id.as_str().to_owned())),
            ("managed", managed),
            ("state", Some(self.flow.state.as_str().to_owned())),
            ("changed on", Some(evidence.to_owned())),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect()
    }
}

fn missing(what: &str) -> PaflowError {
    PaflowError::NotSent(format!("the service did not say {what}"))
}

fn another() -> PaflowError {
    PaflowError::NotSent("the service answered with another flow than the one asked for".to_owned())
}

fn row_without_database() -> PaflowError {
    PaflowError::NotSent(
        "the flow states a row in Dataverse, though the environment's record says that it has no \
         database"
            .to_owned(),
    )
}
