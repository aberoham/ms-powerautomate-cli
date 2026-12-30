//! What an administrator reads of other people's flows (`docs/SPEC.md` section
//! 3.5). Each route here answers by the caller's role in the environment. The
//! answers were Observed 2026-12-29 by a Power Platform administrator.

use std::collections::{BTreeMap, HashSet};

use serde_json::{json, Value};

use crate::commands::Session;
use crate::credential::Credential;
use crate::environment::Database;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Flow, Flows, Place, State, Surface};
use crate::ids::{FlowRef, Guid, WorkflowId};
use crate::output::{Completeness, Source, SourceStatus};
use crate::routes::{Request, ADMIN_FLOW, ADMIN_FLOWS, FLOW_ACTIONS};
use crate::run::Rows;
use crate::token::Resource;

/// Refused before anything is asked of a service.
pub fn allowed(credential: &Credential) -> Result<()> {
    if credential.administers() {
        return Ok(());
    }
    if credential.is_application() {
        return Err(PaflowError::message(
            "an administrative route needs a signed-in person, and this sign-in is an application",
        ));
    }
    if credential.access.reads_as_administrator() {
        return Err(PaflowError::message(
            "this sign-in is of a version of paflow that did not ask for the permission that the \
             administrative routes need. Sign in again with 'paflow auth login', and the same \
             --access",
        ));
    }
    Err(PaflowError::message(format!(
        "this sign-in has the access level {}, which uses no administrative route. 'paflow auth \
         login --access admin-read' raises it, with an app registration made with --with-admin. \
         Your role decides what such a route answers",
        credential.access.as_str()
    )))
}

/// Which flows a list is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Present,
    Deleted,
}

impl Which {
    fn covers(self) -> &'static str {
        match self {
            Self::Present => {
                "every flow of the environment, whoever owns it. The list says neither what \
                 starts a flow nor which connectors it uses"
            }
            Self::Deleted => {
                "flows without a row in Dataverse that an administrator deleted. One that its \
                 owner deleted was never seen here, nor one with a row in Dataverse"
            }
        }
    }
}

fn read(record: &Value) -> Result<Flow> {
    let flow = Flow::read(Surface::Service, record)?;
    Ok(Flow {
        // The list has an empty summary for a flow that does have a trigger.
        triggers: None,
        ..flow
    })
}

pub async fn list(
    session: &Session,
    place: &Place,
    which: Which,
    limit: Option<usize>,
) -> Result<Flows> {
    let transport = &session.transport;
    let id = place.environment(Surface::Service)?.id.as_str();
    let query: &[(&str, &str)] = match which {
        Which::Present => &[],
        Which::Deleted => &[("include", "softDeletedFlows")],
    };
    let resource = Resource::FlowService;
    let request = Request::new(transport.cloud(), &ADMIN_FLOWS, resource, &[id], query)?;
    let mut listing = transport.list(&request, None, None).await?;
    let mut rows = listing.read(read)?;
    let mut seen = HashSet::new();
    // With the option the list has all, and without it none that is deleted.
    // One whose state is not known could be meant, so it stays.
    rows.retain(|row| match row.state {
        State::Unknown => true,
        state => (state == State::Deleted) == (which == Which::Deleted),
    });
    rows.retain(|row| seen.insert(row.reference().to_ascii_lowercase()));
    let limited = limit.is_some_and(|limit| rows.len() > limit);
    rows.truncate(limit.unwrap_or(usize::MAX));
    let mut source = listing.source(which.covers());
    source.items = Some(rows.len() as u64);
    let name = Surface::Service.name().as_str();
    let sources = BTreeMap::from([(name.to_owned(), source)]);
    let outcome = Completeness::of(sources, &[name], limited);
    Ok(Flows { rows, outcome })
}

/// What only the record of one flow has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    pub triggers: Option<Vec<String>>,
    /// `None` when the record does not say.
    pub connectors: Option<Vec<String>>,
    pub reason: Option<String>,
}

impl Details {
    fn read(flow: &Flow, record: &Value) -> Result<Self> {
        let used = &record["properties"]["connectionReferences"];
        let connector = |one: &Value| {
            let id = one["id"].as_str().and_then(|id| id.rsplit('/').next());
            id.filter(|id| !id.is_empty()).map(str::to_owned)
        };
        let unreadable =
            || PaflowError::message("the service sent a flow whose connectors cannot be read");
        let connectors = match used {
            Value::Null => None,
            Value::Object(used) => {
                let names: Option<Vec<String>> = used.values().map(connector).collect();
                let mut names = names.ok_or_else(unreadable)?;
                names.sort();
                names.dedup();
                Some(names)
            }
            _ => return Err(unreadable()),
        };
        Ok(Self {
            triggers: flow.triggers.clone(),
            connectors,
            reason: flow.reason.clone(),
        })
    }
}

async fn one(session: &Session, place: &Place, id: &str) -> Result<(Flow, Value)> {
    let transport = &session.transport;
    let environment = place.environment(Surface::Service)?.id.as_str();
    let ids = [environment, id];
    let resource = Resource::FlowService;
    let request = Request::new(transport.cloud(), &ADMIN_FLOW, resource, &ids, &[])?;
    let record = transport.get(&request).await?;
    flow::hide(transport, &record);
    // It can hold a definition, which a later read of another service lacks.
    crate::definition::secrets(&record["properties"], transport.redactor());
    let mut found = Flow::read(Surface::Service, &record)?;
    let resource = record.pointer("/properties/resourceId");
    found.resource = resource.and_then(Value::as_str).and_then(Guid::parse);
    // It takes each of these ids, and keeps its own name for the flow.
    let known = [
        found.service.as_ref().map(|id| id.as_str()),
        found.workflow.as_ref().map(WorkflowId::as_str),
        found.unique.as_ref().map(Guid::as_str),
        found.resource.as_ref().map(Guid::as_str),
    ];
    let same = |known: &&str| known.eq_ignore_ascii_case(id);
    if !known.iter().flatten().any(same) {
        return Err(PaflowError::message(
            "the flow service answered with another flow than the one asked for",
        ));
    }
    Ok((found, record))
}

/// Marks what is not whole, and keeps an earlier reason.
fn cut(source: &mut Source, why: &str) {
    let before = source.reason.take().map(|before| format!("{before}; "));
    source.reason = Some(format!("{}{why}", before.unwrap_or_default()));
    source.status = SourceStatus::StoppedEarly;
}

/// How many times in a row a flow may fail to be read before the rest is left.
const PATIENCE: usize = 5;

/// `flows`, each with its details. One that could not be read has none, and the
/// result is then not whole.
pub async fn details(
    session: &Session,
    place: &Place,
    flows: &mut Flows,
) -> Result<Vec<Option<Details>>> {
    let mut all = Vec::new();
    let mut failed: Option<String> = None;
    let mut in_a_row = 0;
    for flow in &flows.rows {
        if in_a_row == PATIENCE {
            all.push(None);
            continue;
        }
        let workflow = flow.workflow.as_ref().map(WorkflowId::as_str);
        let id = workflow.or(flow.service.as_ref().map(|name| name.as_str()));
        let read = match id {
            Some(id) => one(session, place, id).await,
            None => Err(PaflowError::FlowNotFound),
        };
        match read.and_then(|(flow, record)| Details::read(&flow, &record)) {
            Ok(details) => {
                in_a_row = 0;
                all.push(Some(details));
            }
            Err(error) if error.metadata().0 == "Interrupted" => return Err(error),
            Err(error) => {
                in_a_row += 1;
                failed.get_or_insert(error.to_string());
                all.push(None);
            }
        }
    }
    let missing = all.iter().filter(|details| details.is_none()).count();
    if let Some(error) = failed {
        let mut sources = std::mem::take(&mut flows.outcome.sources);
        for source in sources.values_mut() {
            cut(
                source,
                &format!("{missing} flows were not read by themselves: {error}"),
            );
        }
        let name = Surface::Service.name().as_str();
        flows.outcome = Completeness::of(sources, &[name], flows.outcome.limited);
    }
    Ok(all)
}

/// The one flow that `reference` stands for. A name is looked for in the list.
pub async fn find(
    session: &Session,
    place: &Place,
    reference: &FlowRef,
) -> Result<(Flow, Details)> {
    let mut listed = None;
    let id = match reference {
        FlowRef::Service(id) => id.as_str().to_owned(),
        FlowRef::Workflow(id) => id.as_str().to_owned(),
        FlowRef::Unique(id) => id.as_str().to_owned(),
        FlowRef::Resource(id) => id.as_str().to_owned(),
        FlowRef::Bare(id) => id.as_str().to_owned(),
        FlowRef::Portal { environment, flow } => {
            flow::same_environment(place, environment)?;
            flow.as_str().to_owned()
        }
        FlowRef::Name(name) => {
            let Flows { mut rows, outcome } = list(session, place, Which::Present, None).await?;
            rows.retain(|row| row.name.as_deref() == Some(name));
            let found = flow::only(rows)?;
            if !outcome.complete {
                return Err(flow::cut_short());
            }
            let found = found.ok_or(PaflowError::FlowNotFound)?;
            let row = found.workflow.as_ref().map(WorkflowId::as_str);
            let id = row.or(found.service.as_ref().map(|name| name.as_str()));
            let id = id.ok_or(PaflowError::FlowNotFound)?.to_owned();
            listed = Some(found);
            id
        }
    };
    let (mut found, record) = one(session, place, &id).await?;
    if let Some(listed) = listed {
        // What only the list says is not lost.
        if listed.workflow.is_some() && listed.workflow != found.workflow {
            return Err(PaflowError::message(
                "the flow service's list and its record do not agree which row in Dataverse the \
                 flow has",
            ));
        }
        found.hints_at_row |= listed.hints_at_row;
        if listed.state != found.state {
            found.states.extend(listed.states);
        }
    }
    let is = |known: Option<&str>| known.is_some_and(|known| known.eq_ignore_ascii_case(&id));
    // The kind that was typed is the kind that is meant (R-18).
    let meant = match reference {
        FlowRef::Workflow(_) => is(found.workflow.as_ref().map(WorkflowId::as_str)),
        FlowRef::Unique(_) => is(found.unique.as_ref().map(Guid::as_str)),
        FlowRef::Resource(_) => is(found.resource.as_ref().map(Guid::as_str)),
        _ => true,
    };
    if !meant {
        return Err(PaflowError::message(
            "that id is of a flow here, but not of the kind that was typed",
        ));
    }
    let details = Details::read(&found, &record)?;
    Ok((found, details))
}

/// A flow with an action or a trigger of one connector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub workflow: WorkflowId,
    pub name: Option<String>,
    pub state: State,
    /// What it calls there, each once.
    pub operations: Vec<String>,
    /// Whether the connector starts it. `None` when the service did not say.
    pub starts: Option<bool>,
}

impl User {
    pub fn reference(&self) -> String {
        format!("workflow:{}", self.workflow.as_str())
    }

    pub fn document(&self) -> Value {
        json!({
            "reference": self.reference(),
            "name": self.name,
            "state": self.state,
            "operations": self.operations,
            "is_trigger": self.starts,
        })
    }
}

/// `office365` of `shared_office365`, or of its whole path. The service knows
/// the short name alone, and answers with nothing for another.
pub fn connector(typed: &str) -> Result<String> {
    let last = typed.trim().rsplit('/').next().unwrap_or_default();
    let head = last.get(..7);
    let short = match head.is_some_and(|head| head.eq_ignore_ascii_case("shared_")) {
        true => &last[7..],
        false => last,
    };
    if short.is_empty()
        || short
            .chars()
            .any(|one| one.is_control() || one.is_whitespace())
    {
        return Err(PaflowError::message(
            "--connector takes the name of a connector, such as shared_office365",
        ));
    }
    Ok(short.to_owned())
}

/// The flows that call `connector`. The service searches the definitions. It
/// also gives the values that makers typed, and those stay here.
pub async fn uses(session: &Session, place: &Place, connector: &str) -> Result<Rows<User>> {
    let surface = Surface::Ppapi;
    surface.is_had(&session.credential)?;
    let transport = &session.transport;
    let environment = place.environment(surface)?;
    if environment.database == Database::None {
        return Err(PaflowError::NoDataverse);
    }
    let resource = Resource::PowerPlatformApi;
    let query = [("connector", connector)];
    let ids = [environment.id.as_str()];
    let request = Request::new(transport.cloud(), &FLOW_ACTIONS, resource, &ids, &query)?;
    let mut listing = transport.list(&request, None, None).await?;
    let found = listing.read(|record| {
        let told = record["connector"].as_str().unwrap_or_default();
        if !told.eq_ignore_ascii_case(connector) {
            return Err(PaflowError::message(
                "the service sent an action of another connector than the one asked for",
            ));
        }
        let id = record["workflowId"].as_str().and_then(Guid::parse);
        let id = id.ok_or_else(|| {
            PaflowError::message("the service sent an action without the id of its flow")
        })?;
        let operation = record["operationId"].as_str().map(str::to_owned);
        let starts = record["isTrigger"].as_bool();
        Ok((WorkflowId::new(id), operation, starts))
    })?;
    let mut rows: Vec<User> = Vec::new();
    for (workflow, operation, starts) in found {
        let at = rows.iter().position(|row| row.workflow == workflow);
        let at = at.unwrap_or_else(|| {
            rows.push(User {
                workflow,
                name: None,
                state: State::Unknown,
                operations: Vec::new(),
                starts: Some(false),
            });
            rows.len() - 1
        });
        let row = &mut rows[at];
        // One that starts it is enough, and one that is unknown leaves it open.
        row.starts = match (row.starts, starts) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        };
        row.operations.extend(operation);
        row.operations.sort();
        row.operations.dedup();
    }
    let mut source = listing
        .source("flows with a row in Dataverse that have an action or a trigger of this connector");
    if !rows.is_empty() {
        name_them(session, place, &mut rows, &mut source).await?;
    }
    source.items = Some(rows.len() as u64);
    rows.sort_by(|a, b| (&a.name, a.workflow.as_str()).cmp(&(&b.name, b.workflow.as_str())));
    let name = surface.name().as_str();
    let sources = BTreeMap::from([(name.to_owned(), source)]);
    let outcome = Completeness::of(sources, &[name], false);
    Ok(Rows { rows, outcome })
}

/// The search gives ids alone, so the names come from the list of flows.
async fn name_them(
    session: &Session,
    place: &Place,
    rows: &mut [User],
    source: &mut Source,
) -> Result<()> {
    let known = match flow::list(session, place, Surface::Ppapi, None, None).await {
        Ok(known) => {
            if !known.outcome.complete {
                let told = known.outcome.sources.into_values();
                let told = told.filter_map(|source| source.reason).next();
                let why = told.unwrap_or_else(|| "the list broke off".to_owned());
                cut(source, &format!("not every name was read: {why}"));
            }
            known.rows
        }
        Err(error) if error.metadata().0 == "Interrupted" => return Err(error),
        Err(error) => {
            cut(source, &format!("the names could not be read: {error}"));
            return Ok(());
        }
    };
    for row in rows {
        let is_it = |flow: &&Flow| flow.workflow.as_ref() == Some(&row.workflow);
        if let Some(flow) = known.iter().find(is_it) {
            row.name.clone_from(&flow.name);
            row.state = flow.state;
        }
    }
    Ok(())
}
