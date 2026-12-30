//! One view of chosen flows, for an administrator who asks what can go
//! (`docs/SPEC.md` section 3.5). It tells facts and gives no score.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use jiff::Timestamp;
use serde_json::{json, Value};

use crate::admin::{self, cut, Details, Which, PATIENCE};
use crate::commands::Session;
use crate::environment::Database;
use crate::error::{PaflowError, Result};
use crate::flow::{Flow, Place, Surface};
use crate::ids::{FlowRef, Guid};
use crate::inventory::unread;
use crate::output::{Completeness, Source, SourceStatus};
use crate::run::{Run, Runs, Status, Wanted};
use crate::solution::{Known, Organisation};

/// How many of the newest runs of each flow are read. One page holds them.
pub const RECENT: usize = 10;

pub enum Chosen {
    /// As they were typed, with what each stands for.
    These(Vec<(String, FlowRef)>),
    First(usize),
}

/// The newest runs of one flow.
#[derive(Debug, Clone)]
pub struct Recent {
    pub last: Option<Run>,
    pub read: usize,
    /// Those that failed or took too long.
    pub failed: usize,
    /// Whether there are older ones that were not read.
    pub more: bool,
}

impl Recent {
    fn document(&self) -> Value {
        json!({
            "last": self.last.as_ref().map(Run::document),
            "read": self.read,
            "failed": self.failed,
            "more": self.more,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Row {
    /// How to name the flow: what was typed, until the flow is read.
    pub reference: String,
    pub flow: Option<Flow>,
    pub details: Option<Details>,
    /// `None` when they could not be read, which is not the same as no run.
    pub recent: Option<Recent>,
    pub creator: Option<Known>,
}

impl Row {
    pub fn document(&self) -> Value {
        let mut document = self.flow.as_ref().map_or_else(|| json!({}), Flow::document);
        document["reference"] = json!(self.reference);
        let details = self.details.as_ref();
        document["triggers"] = json!(details.and_then(|one| one.triggers.as_ref()));
        document["connectors"] = json!(details.and_then(|one| one.connectors.as_ref()));
        document["suspension_reason"] = json!(details.and_then(|one| one.reason.as_ref()));
        document["recent_runs"] = json!(self.recent.as_ref().map(Recent::document));
        document["creator"] = json!({
            "name": self.creator.as_ref().and_then(|one| one.name.as_ref()),
            "disabled": self.creator.as_ref().and_then(|one| one.disabled),
        });
        document
    }

    fn creator_id(&self) -> Option<&Guid> {
        self.flow.as_ref()?.creator_in_entra.as_ref()
    }
}

/// The runs that count as failed here.
fn went_wrong(run: &Run) -> bool {
    matches!(run.course.status, Status::Failed | Status::TimedOut)
}

async fn recent(session: &Session, place: &Place, flow: &Flow, now: Timestamp) -> Result<Recent> {
    let wanted = Wanted {
        limit: Some(RECENT),
        ..Wanted::default()
    };
    let runs = Runs::of(session, place, flow)?.as_administrator();
    let found = runs.list(&wanted, now).await?;
    // The newest come first (Observed 2026-12-30), so a broken list has no last run to rely on.
    if !found.outcome.reasons.is_empty() {
        return Err(PaflowError::message("the list of its runs broke off"));
    }
    Ok(Recent {
        read: found.rows.len(),
        failed: found.rows.iter().filter(|run| went_wrong(run)).count(),
        more: found.outcome.limited,
        last: found.rows.into_iter().next(),
    })
}

/// Reads one row as far as that goes, and says what failed.
async fn fill(
    session: &Session,
    place: &Place,
    row: &mut Row,
    asked: Option<&FlowRef>,
    now: Timestamp,
) -> Result<()> {
    let bare;
    let reference = match (asked, &row.flow) {
        (Some(asked), _) => asked,
        (None, Some(listed)) => {
            let row = listed.workflow.clone().map(FlowRef::Workflow);
            let row = row.or(listed.service.clone().map(FlowRef::Service));
            bare = row.ok_or(PaflowError::FlowNotFound)?;
            &bare
        }
        (None, None) => return Err(PaflowError::FlowNotFound),
    };
    let (found, details) = admin::find(session, place, reference).await?;
    row.reference = found.reference();
    row.details = Some(details);
    let flow = row.flow.insert(found);
    row.recent = Some(recent(session, place, flow, now).await?);
    Ok(())
}

pub async fn read(
    session: &Session,
    place: &Place,
    chosen: Chosen,
    now: Timestamp,
) -> Result<(Vec<Row>, Completeness)> {
    let empty = |reference: String, flow: Option<Flow>| Row {
        reference,
        flow,
        details: None,
        recent: None,
        creator: None,
    };
    let (mut rows, asked, mut service, limited) = match chosen {
        Chosen::First(count) => {
            let listed = admin::list(session, place, Which::Present, Some(count)).await?;
            let mut outcome = listed.outcome;
            let source = outcome.sources.remove(Surface::Service.name().as_str());
            let rows: Vec<Row> = listed
                .rows
                .into_iter()
                .map(|flow| empty(flow.reference(), Some(flow)))
                .collect();
            let mut source =
                source.ok_or_else(|| PaflowError::message("the list has no source"))?;
            source.covers = Some("every flow of the environment, whoever owns it".to_owned());
            (rows, Vec::new(), source, outcome.limited)
        }
        Chosen::These(these) => {
            let (typed, asked): (Vec<String>, Vec<FlowRef>) = these.into_iter().unzip();
            let rows = typed.into_iter().map(|typed| empty(typed, None)).collect();
            let source = Source {
                status: SourceStatus::Read,
                reason: None,
                pages: None,
                items: None,
                covers: Some("the flows that were named".to_owned()),
            };
            (rows, asked, source, false)
        }
    };
    let mut failed: Option<PaflowError> = None;
    let mut missing = 0;
    let mut in_a_row = 0;
    for (at, row) in rows.iter_mut().enumerate() {
        if in_a_row == PATIENCE {
            missing += 1;
            continue;
        }
        match fill(session, place, row, asked.get(at), now).await {
            Ok(()) => in_a_row = 0,
            Err(error) if error.metadata().0 == "Interrupted" => return Err(error),
            Err(error) => {
                in_a_row += 1;
                missing += 1;
                failed.get_or_insert(error);
            }
        }
    }
    if let Some(error) = failed {
        if rows.iter().all(|row| row.flow.is_none()) {
            return Err(error);
        }
        let why = format!("{missing} flows were not read, or not with their runs: {error}");
        cut(&mut service, &why);
    }
    // One flow can be named in two ways.
    let mut seen = HashSet::new();
    rows.retain(|row| seen.insert(row.reference.to_ascii_lowercase()));
    service.items = Some(rows.len() as u64);

    let dataverse = creators(session, place, &mut rows).await?;
    let [flows, people] = [Surface::Service, Surface::Dataverse].map(|one| one.name().as_str());
    let sources = BTreeMap::from([(flows.to_owned(), service), (people.to_owned(), dataverse)]);
    let outcome = Completeness::of(sources, &[flows, people], limited);
    Ok((rows, outcome))
}

/// Who made each flow, as Dataverse knows them.
async fn creators(session: &Session, place: &Place, rows: &mut [Row]) -> Result<Source> {
    let source = |status: SourceStatus, reason: Option<String>| Source {
        status,
        reason,
        pages: None,
        items: None,
        covers: None,
    };
    let environment = place.environment.as_ref();
    if environment.is_some_and(|environment| environment.database == Database::None) {
        let why = "the environment has no database, so nothing says who the creators are";
        return Ok(source(SourceStatus::NotApplicable, Some(why.to_owned())));
    }
    let ids: BTreeSet<String> = rows
        .iter()
        .filter_map(|row| Some(row.creator_id()?.as_str().to_ascii_lowercase()))
        .collect();
    let ids: Vec<Guid> = ids.iter().filter_map(|id| Guid::parse(id)).collect();
    let known = match people(session, place, &ids).await {
        Ok(known) => known,
        Err(error) if error.metadata().0 == "Interrupted" => return Err(error),
        Err(error) => return Ok(unread(Surface::Dataverse, session, &error)),
    };
    if ids.is_empty() {
        let why = "the flow service names no creator of these flows";
        return Ok(source(SourceStatus::NotApplicable, Some(why.to_owned())));
    }
    for row in rows.iter_mut() {
        let id = row.creator_id().map(|id| id.as_str().to_ascii_lowercase());
        row.creator = id.and_then(|id| known.get(&id).cloned());
    }
    let unsaid = |row: &&Row| {
        let known = row.creator.as_ref().and_then(|one| one.disabled);
        row.flow.is_some() && known.is_none()
    };
    let left = rows.iter().filter(unsaid).count();
    let why = (left > 0).then(|| {
        format!("it does not say of {left} flows whether the creator's account is enabled")
    });
    Ok(source(SourceStatus::Read, why))
}

async fn people(session: &Session, place: &Place, ids: &[Guid]) -> Result<HashMap<String, Known>> {
    Surface::Dataverse.is_had(&session.credential)?;
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Organisation::of(session, place).await?.people(ids).await
}
