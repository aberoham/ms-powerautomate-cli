//! The one flow that a change is about: which service it is changed on, how
//! that is known, and a fingerprint of all that is stored of it
//! (`docs/SPEC.md` sections 7.2 and 7.3).
//!
//! The service is never guessed, and there is no second choice. A flow with a
//! row in Dataverse is changed there. The flow service is used only for a flow
//! without one: the environment has no database, or neither service has a row.

use serde_json::{json, Value};

use crate::admin;
use crate::commands::Session;
use crate::connection;
use crate::definition::{self, Definition};
use crate::environment::Database;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Flow, Place, State, Surface};
use crate::http::Transport;
use crate::ids::{EnvironmentRef, FlowName, FlowRef, Guid, WorkflowId};
use crate::routes::{is_one_version, Request, Route, ADMIN_FLOW, FLOW, WORKFLOW};
use crate::safety::digest;
use crate::token::Resource;

/// What of a record of the flow service is left out of the fingerprint: an
/// address that can hold a signature, and what the service counts and judges by
/// itself. Everything else is in it, known to this version or not.
const PASSING: [&str; 3] = ["flowTriggerUri", "licenseData", "throttleData"];

/// How it is known that no row in Dataverse holds a flow, for a plan.
pub const NO_ROW: &str = "flow-service, which states no row in Dataverse, and none that you can \
                          read there has the flow's id";
pub const NO_DATABASE: &str = "flow-service, because the environment has no database";

/// Where a flow is and what it is called there.
#[derive(Debug, Clone)]
pub struct At {
    pub surface: Surface,
    pub resource: Resource,
    pub id: String,
    pub environment: Option<String>,
    pub organisation: Option<String>,
    /// Who the caller is there, by the id that an owner has.
    caller: Guid,
    /// Asked by the administrative routes, whoever owns the flow.
    pub administrator: bool,
}

impl At {
    /// What reads it.
    fn route(&self) -> &'static Route {
        match (self.surface, self.administrator) {
            (Surface::Service, true) => &ADMIN_FLOW,
            (Surface::Service, false) => &FLOW,
            _ => &WORKFLOW,
        }
    }

    /// The administrative route need not give a definition.
    pub fn must_have_definition(&self) -> bool {
        !(self.administrator && self.surface == Surface::Service)
    }
}

/// What the answer says of the flow's steps, and so what a saved copy does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    Definition,
    /// Which kinds of steps there are, and not what they do.
    Summary,
    Nothing,
}

#[derive(Debug, Clone)]
pub struct Subject {
    pub at: At,
    pub flow: Flow,
    /// The version of the row. The flow service gives none.
    pub e_tag: Option<String>,
    pub fingerprint: String,
    /// What the flow service calls it, as it said on the way here. That is not
    /// always the id of the row.
    pub in_service: Option<FlowName>,
    /// A service that was asked on the way here says that the flow is on.
    pub on_somewhere: bool,
    pub told: Told,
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
        administrator: bool,
    ) -> Result<Self> {
        let place = Place::find(session, target).await?;
        let source =
            match place.environment.as_ref().map(|found| &found.database) {
                // The reference means what it means to `flow get`. Only then is
                // the row looked for that this flow states.
                None | Some(Database::Organisation { .. }) => None,
                Some(Database::None) => Some(Surface::Service),
                Some(Database::Unreadable) => return Err(PaflowError::NotSent(
                    "the environment's record does not say clearly whether it has a database, so \
                     it is not known where the flow is stored"
                        .to_owned(),
                )),
            };
        let transport = &session.transport;
        let found = match administrator {
            true => admin::find(session, &place, reference).await?.0,
            false => flow::find(session, &place, reference, source).await?,
        };
        // The row does not always say what the flow service says of it.
        let mut states = found.states.iter().map(|(_, state, _)| *state);
        if states.any(|state| state == State::Suspended) {
            return Err(PaflowError::NotSent(
                "the service suspended the flow, and a change could hide why".to_owned(),
            ));
        }
        let mut states = found.states.iter().map(|(_, state, _)| *state);
        if states.any(|state| matches!(state, State::Deleted | State::Unknown)) {
            return Err(PaflowError::NotSent(
                "a service did not say in words that this version knows whether the flow is on"
                    .to_owned(),
            ));
        }
        let environment = place.environment.as_ref();
        let environment = environment.map(|found| found.id.as_str().to_owned());
        let organisation = match source {
            None => Some(place.organisation(transport).await?),
            Some(_) => None,
        };
        let at = match (organisation, &found.workflow) {
            (Some(organisation), Some(row)) => At {
                surface: Surface::Dataverse,
                id: row.as_str().to_owned(),
                caller: organisation.user_id.clone(),
                resource: Resource::Dataverse(organisation.host),
                environment,
                organisation: Some(organisation.organisation_id.as_str().to_owned()),
                administrator,
            },
            // One read says that the flow has a row, and the environment has no
            // database for it. A later read that is silent does not settle it.
            (None, Some(_)) => return Err(row_stated()),
            (organisation, None) => {
                if found.hints_at_row {
                    return Err(row_stated());
                }
                let id = found.service.as_ref().ok_or_else(row_stated)?;
                // A flow that is older than the database can lack a row
                // (Observed 2026-12-29). Dataverse has to agree.
                if let Some(organisation) = &organisation {
                    if environment.is_none() {
                        return Err(missing("which row in Dataverse is that flow"));
                    }
                    let id = Guid::parse(id.as_str())
                        .ok_or_else(|| missing("an id of the flow that Dataverse could know"))?;
                    flow::has_no_row(transport, organisation.host.clone(), &id).await?;
                }
                At {
                    surface: Surface::Service,
                    caller: session.credential.oid.clone(),
                    id: id.as_str().to_owned(),
                    resource: Resource::FlowService,
                    environment,
                    organisation: organisation
                        .map(|found| found.organisation_id.as_str().to_owned()),
                    administrator,
                }
            }
        };
        let on = found.states.iter().any(|(_, state, _)| *state == State::On);
        let mut subject = Self::read(transport, at).await?;
        // A row that states no kind now, and stated one a moment ago, is no case
        // of a row without one.
        let kind = &found.modern_flow_type;
        if kind.is_some() && *kind != subject.flow.modern_flow_type {
            return Err(PaflowError::NotSent(
                "the two reads of the flow do not agree on what kind of flow it is".to_owned(),
            ));
        }
        subject.in_service = found.service.clone();
        subject.on_somewhere = on || subject.flow.state == State::On;
        Ok(subject)
    }

    /// What is stored now.
    pub async fn read(transport: &Transport, at: At) -> Result<Self> {
        let cloud = transport.cloud();
        let resource = at.resource.clone();
        let request = match at.surface {
            Surface::Service => {
                let environment = at.environment.as_deref().unwrap_or_default();
                Request::new(cloud, at.route(), resource, &[environment, &at.id], &[])?
            }
            _ => {
                let columns = format!("{},clientdata", flow::COLUMNS);
                let query = [("$select", columns.as_str())];
                Request::new(cloud, &WORKFLOW, resource, &[&at.id], &query)?
            }
        };
        let (record, raw) = transport.get_with_bytes(&request).await?;
        flow::hide(transport, &record);
        let (flow, version) = match at.surface {
            Surface::Service => {
                let found = Flow::read(at.surface, &record)?;
                if found.hints_at_row {
                    return Err(row_stated());
                }
                let name = found.service.as_ref().map(FlowName::as_str);
                if !name.is_some_and(|name| name.eq_ignore_ascii_case(&at.id)) {
                    return Err(another());
                }
                // An owner that cannot be read is not the creator.
                if stated(&record, "/properties/owningUser") && found.owner_in_entra.is_none() {
                    return Err(missing("its owner"));
                }
                // This service guards nothing, so the time is all there is.
                if found.modified.is_none() {
                    return Err(missing("when it was last changed"));
                }
                (found, None)
            }
            _ => {
                let found = flow::cloud_flow(&record)?;
                if found.workflow.as_ref().map(WorkflowId::as_str) != Some(at.id.as_str()) {
                    return Err(another());
                }
                let tag = record["@odata.etag"].as_str();
                let tag = tag.ok_or_else(|| missing("its version"))?.to_owned();
                if !is_one_version(&tag) {
                    return Err(missing("its version in a form that names one"));
                }
                (found, Some(tag))
            }
        };
        let (mut content, told) = match at.must_have_definition() {
            true => (definition::content(at.surface, &raw)?, Told::Definition),
            false => {
                // Read as strictly as a definition: of two fields of one name
                // the ordinary reader would keep the last.
                let whole = definition::strict(&raw)?;
                let content = whole["properties"].clone();
                let steps = |kind: &str| {
                    let steps = content["definitionSummary"][kind].as_array();
                    steps.is_some_and(|steps| !steps.is_empty())
                };
                let told = match content["definition"].is_object() {
                    true => Told::Definition,
                    false if steps("triggers") || steps("actions") => Told::Summary,
                    false => Told::Nothing,
                };
                (content, told)
            }
        };
        // What is in it is not printed, wherever else it stands.
        definition::secrets(&content, transport.redactor());
        if let (Surface::Service, Some(fields)) = (at.surface, content.as_object_mut()) {
            fields.retain(|name, _| !PASSING.contains(&name.as_str()));
        }
        let owner = owner(at.surface, &flow).ok_or_else(|| missing("its owner"))?;
        let whole = json!({
            "surface": at.surface.name(),
            "id": at.id,
            "environment": at.environment,
            "organisation": at.organisation,
            "unique": flow.unique,
            "resource": flow.resource,
            "owner": owner,
            "managed": flow.managed.ok_or_else(|| missing("whether it is managed"))?,
            "kind": flow.modern_flow_type,
            "name": flow.name,
            "state": flow.raw_state.as_deref().ok_or_else(|| missing("its state"))?,
            "modified": flow.modified,
            "version": version,
        });
        let fingerprint = digest(&[whole.to_string().as_bytes(), content.to_string().as_bytes()]);
        Ok(Self {
            at,
            flow,
            e_tag: version,
            fingerprint,
            in_service: None,
            on_somewhere: false,
            told,
            raw,
        })
    }

    /// The service's answer, unchanged.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// All that was read of it, to keep before it goes.
    pub fn definition(&self, tenant: Guid) -> Definition {
        // As `flow definition` has it, which asks no organisation about a flow of the
        // flow service.
        let organisation = match self.at.surface {
            Surface::Service => None,
            _ => self.at.organisation.clone(),
        };
        let place = [
            ("environment", self.at.environment.clone()),
            ("organisation", organisation),
        ];
        let place = place.into_iter().filter_map(|(name, id)| Some((name, id?)));
        Definition::of(
            self.flow.clone(),
            (self.at.surface, self.at.route()),
            tenant,
            place.collect(),
            self.raw.clone(),
        )
    }

    /// Only the caller's own flow, whatever else their role allows
    /// (`docs/SPEC.md` section 5.2), except by an administrator's command.
    pub fn own(&self) -> Result<()> {
        if self.at.administrator || owner(self.at.surface, &self.flow) == Some(&self.at.caller) {
            return Ok(());
        }
        Err(PaflowError::NotSent(
            "somebody else owns the flow, and only your own are changed".to_owned(),
        ))
    }

    /// The caller's own flow, or one without a row that they are a co-owner of.
    /// Whoever that is not is refused as in `own`. Gives what was read last, and
    /// whether somebody else owns it.
    pub async fn own_or_shared(self, transport: &Transport) -> Result<(Self, bool)> {
        let refused = match self.own() {
            Ok(()) => return Ok((self, false)),
            Err(refused) => refused,
        };
        if self.at.surface != Surface::Service {
            return Err(refused);
        }
        let environment = self.at.environment.as_deref().unwrap_or_default();
        let person = &self.at.caller;
        if !connection::is_co_owner(transport, environment, &self.at.id, person).await? {
            return Err(PaflowError::NotSent(
                "somebody else owns the flow, and the service does not name you as a co-owner. A \
                 share with a group does not count here"
                    .to_owned(),
            ));
        }
        // The read of the flow stays the last one.
        let mut now = Self::read(transport, self.at.clone()).await?;
        if now.fingerprint != self.fingerprint {
            return Err(PaflowError::NotSent(
                "the flow changed while it was read".to_owned(),
            ));
        }
        now.in_service = self.in_service;
        now.on_somewhere = self.on_somewhere;
        Ok((now, true))
    }

    /// Only an ordinary cloud flow is changed. A row can state no kind, and then
    /// the plan says that.
    pub fn ordinary(&self) -> Result<()> {
        let kind = self.flow.modern_flow_type.as_deref();
        match (self.at.surface, kind) {
            (Surface::Service, None) | (_, Some("0")) => Ok(()),
            // One was turned off and on, replaced and deleted like any other (Observed
            // 2026-12-30).
            (_, None) if self.states_no_kind() => Ok(()),
            (_, None) => Err(PaflowError::NotSent(
                "the service did not say what kind of flow it is, and only an ordinary cloud flow is \
                 changed. Whoever may edit the flow can do it in Power Automate"
                    .to_owned(),
            )),
            (_, Some(_)) => Err(PaflowError::NotSent(
                "that is not an ordinary cloud flow but one of another kind, such as Copilot \
                 Studio's"
                    .to_owned(),
            )),
        }
    }

    /// The column is there, and empty.
    fn states_no_kind(&self) -> bool {
        let record: Option<Value> = serde_json::from_slice(&self.raw).ok();
        self.at.surface != Surface::Service
            && record.is_some_and(|record| record.get("modernflowtype") == Some(&Value::Null))
    }

    pub fn title(&self) -> String {
        match &self.flow.name {
            Some(name) => format!("\"{name}\""),
            None => format!("the flow {}", self.at.id),
        }
    }

    /// Which flow it is, for the plan.
    pub fn target(&self) -> Vec<(&'static str, String)> {
        let evidence = match self.at.surface {
            Surface::Service if self.at.organisation.is_some() => NO_ROW,
            Surface::Service => NO_DATABASE,
            _ => "dataverse, where its row was read",
        };
        let managed = self.flow.managed.map(|managed| managed.to_string());
        // Whoever made it need not have it now.
        let creator = self.at.surface == Surface::Service
            && self.at.administrator
            && self.flow.owner_in_entra.is_none();
        [
            ("environment", self.at.environment.clone()),
            ("organisation", self.at.organisation.clone()),
            ("flow", Some(self.at.id.clone())),
            ("name", self.flow.name.clone()),
            (
                if creator { "creator" } else { "owner" },
                owner(self.at.surface, &self.flow).map(|id| id.as_str().to_owned()),
            ),
            ("managed", managed),
            (
                "kind",
                self.states_no_kind().then(|| {
                    "not stated in Dataverse, so it could be a flow of Copilot Studio".to_owned()
                }),
            ),
            ("state", Some(self.flow.state.as_str().to_owned())),
            ("changed on", Some(evidence.to_owned())),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect()
    }
}

/// The flow service names an owner beside the creator in some records only.
fn owner(surface: Surface, flow: &Flow) -> Option<&Guid> {
    match surface {
        Surface::Service => flow
            .owner_in_entra
            .as_ref()
            .or(flow.creator_in_entra.as_ref()),
        _ => flow.owner.as_ref(),
    }
}

fn missing(what: &str) -> PaflowError {
    PaflowError::NotSent(format!("the service did not say {what}"))
}

fn another() -> PaflowError {
    PaflowError::NotSent("the service answered with another flow than the one asked for".to_owned())
}

fn stated(record: &Value, at: &str) -> bool {
    record.pointer(at).is_some_and(|value| !value.is_null())
}

fn row_stated() -> PaflowError {
    PaflowError::NotSent(
        "the services do not agree whether the flow has a row in Dataverse, so it is not known \
         where the flow is stored"
            .to_owned(),
    )
}
