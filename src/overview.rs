//! One view of chosen flows, for an administrator who asks what can go
//! (`docs/SPEC.md` section 3.5). It tells facts and gives no score.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use jiff::{SignedDuration, Timestamp};
use serde_json::{json, Value};

use crate::admin::{self, cut, Details, Which, PATIENCE};
use crate::commands::Session;
use crate::environment::Database;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Flow, Place, State, Surface};
use crate::ids::{FlowRef, Guid};
use crate::inventory::unread;
use crate::output::{Completeness, Source, SourceStatus};
use crate::run::{Run, Runs, Status, Wanted};
use crate::solution::{Known, Organisation};

/// How many of the newest runs of each flow are read. One page holds them.
pub const RECENT: usize = 10;

/// How long the flow service keeps a run (Docs).
pub const KEPT_DAYS: u32 = 30;

/// Runs that start nearly together come in no strict order. Within a millisecond
/// that was seen (2026-12-30). That a second is enough, and not too much, is an
/// Assumption. Less than this apart is together.
const TOGETHER: SignedDuration = SignedDuration::from_secs(1);

pub enum Chosen {
    These(Vec<FlowRef>),
    First(usize),
}

/// The newest runs of one flow.
#[derive(Debug, Clone)]
pub struct Recent {
    pub last: Option<Run>,
    /// Whether others started, or may have started, together with the last one, with
    /// a status that is another or not known.
    pub mixed: bool,
    pub read: usize,
    /// Those that failed or took too long.
    pub failed: usize,
    /// Those whose status is missing, or a word that is not known.
    pub unknown: usize,
    /// Whether there are older ones that were not read.
    pub more: bool,
}

impl Recent {
    fn document(&self) -> Value {
        json!({
            "last": self.last.as_ref().map(Run::document),
            "mixed": self.mixed,
            "read": self.read,
            "failed": self.failed,
            "unknown": self.unknown,
            "more": self.more,
            // No run in this time is not "never".
            "kept_days": KEPT_DAYS,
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
    /// Why it was not read, or not with its runs.
    pub why: Option<String>,
}

impl Row {
    pub fn document(&self) -> Value {
        let mut document = self.flow.as_ref().map_or_else(|| json!({}), Flow::document);
        document["reference"] = json!(self.reference);
        let details = self.details.as_ref();
        document["triggers"] = json!(details.and_then(|one| one.triggers.as_ref()));
        document["connectors"] = json!(details.and_then(|one| one.connectors.as_ref()));
        // The list can have told it already.
        if let Some(reason) = details.and_then(|one| one.reason.as_ref()) {
            document["suspension_reason"] = json!(reason);
        }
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

/// The run that started last, and how long before it the earliest of `rows` did.
/// That the newest come first is an Assumption, and without it a later one could
/// be among the `more` that were not read.
fn last_of(rows: &[Run], more: bool) -> Result<Option<(&Run, SignedDuration)>> {
    let unknown = |why: &str| {
        PaflowError::message(format!(
            "the service did not show that it sent the newest runs first{why}, so the last one is \
             not known"
        ))
    };
    let Some(first) = rows.first() else {
        return Ok(None);
    };
    if rows.len() == 1 && !more {
        return Ok(Some((first, SignedDuration::ZERO)));
    }
    let start = first.course.start().ok_or_else(|| unknown(""))?;
    let (mut last, mut latest) = (first, start);
    // Against the earliest so far, so that small steps do not add up to a large one.
    let mut earliest = start;
    for run in &rows[1..] {
        let start = run.course.start().ok_or_else(|| unknown(""))?;
        if start.duration_since(earliest) >= TOGETHER {
            return Err(unknown(""));
        }
        earliest = earliest.min(start);
        if start > latest {
            (last, latest) = (run, start);
        }
    }
    let span = latest.duration_since(earliest);
    if more && span < TOGETHER {
        return Err(unknown(", because all that were read started together"));
    }
    Ok(Some((last, span)))
}

async fn recent(session: &Session, place: &Place, flow: &Flow, now: Timestamp) -> Result<Recent> {
    let wanted = Wanted {
        limit: Some(RECENT),
        ..Wanted::default()
    };
    let runs = Runs::of(session, place, flow)?.as_administrator();
    let found = runs.list(&wanted, now).await?;
    if !found.outcome.reasons.is_empty() {
        return Err(PaflowError::message("the list of its runs broke off"));
    }
    let more = found.outcome.limited;
    let last = last_of(&found.rows, more)?;
    let mixed = last.is_some_and(|(last, span)| {
        let together = |run: &&Run| {
            let both = last.course.start().zip(run.course.start());
            both.is_some_and(|(last, one)| last.duration_since(one) < TOGETHER)
        };
        let together: Vec<&Run> = found.rows.iter().filter(together).collect();
        let last = last.course.status;
        let alike = |run: &&Run| run.course.status == last && last != Status::Unknown;
        // One that was not read can have started almost a second after the earliest
        // that was, and so together with the last one.
        more && span < TOGETHER * 2 || together.len() > 1 && !together.iter().all(alike)
    });
    let last = last.map(|(last, _)| last.clone());
    let unknown = |run: &&Run| run.course.status == Status::Unknown;
    Ok(Recent {
        read: found.rows.len(),
        failed: found.rows.iter().filter(|run| went_wrong(run)).count(),
        unknown: found.rows.iter().filter(unknown).count(),
        more,
        last,
        mixed,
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
    let (mut found, details) = admin::find(session, place, reference).await?;
    row.reference = found.reference();
    row.details = Some(details);
    // What only the list says is not lost.
    if found.state == State::Suspended && found.reason.is_none() {
        found.reason = row.flow.take().and_then(|listed| listed.reason);
    }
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
        why: None,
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
            source.covers = Some(covers("the first flows of the administrators' list"));
            (rows, Vec::new(), source, outcome.limited)
        }
        Chosen::These(these) => {
            let mut asked = Vec::new();
            let mut rows = Vec::new();
            for one in these {
                if let FlowRef::Portal { environment, .. } = &one {
                    flow::same_environment(place, environment)?;
                }
                let typed = shown(&one);
                let is = |row: &Row| row.reference.eq_ignore_ascii_case(&typed);
                if !rows.iter().any(is) {
                    rows.push(empty(typed, None));
                    asked.push(one);
                }
            }
            let source = Source {
                status: SourceStatus::Read,
                reason: None,
                pages: None,
                items: None,
                covers: Some(covers("the flows that were named")),
            };
            (rows, asked, source, false)
        }
    };
    let mut failed: Option<PaflowError> = None;
    let mut in_a_row = 0;
    for (at, row) in rows.iter_mut().enumerate() {
        if in_a_row == PATIENCE {
            row.why = Some(format!("{PATIENCE} in a row failed, so the rest was left"));
            continue;
        }
        match fill(session, place, row, asked.get(at), now).await {
            Ok(()) => in_a_row = 0,
            Err(error) if error.metadata().0 == "Interrupted" => return Err(error),
            Err(error) => {
                in_a_row += 1;
                row.why = Some(error.to_string());
                failed.get_or_insert(error);
            }
        }
    }
    if let Some(error) = failed {
        if rows.iter().all(|row| row.flow.is_none()) {
            return Err(error);
        }
        rows = once(rows);
        let missing = rows.iter().filter(|row| row.recent.is_none()).count();
        // A flow named in two ways can have failed once and been read once.
        if missing > 0 {
            let why = rows.iter().find_map(|row| row.why.clone());
            let why = why.unwrap_or_else(|| error.to_string());
            let why = match missing {
                1 => format!("one flow was not read, or not with its runs: {why}"),
                _ => format!("{missing} flows were not read, or not with their runs: {why}"),
            };
            cut(&mut service, &why);
        }
    }
    let mut rows = once(rows);
    service.items = Some(rows.len() as u64);

    let dataverse = creators(session, place, &mut rows).await?;
    let [flows, people] = [Surface::Service, Surface::Dataverse].map(|one| one.name().as_str());
    let sources = BTreeMap::from([(flows.to_owned(), service), (people.to_owned(), dataverse)]);
    let outcome = Completeness::of(sources, &[flows, people], limited);
    Ok((rows, outcome))
}

/// Each flow once, by the row that has the most of it.
fn once(rows: Vec<Row>) -> Vec<Row> {
    let mut kept: Vec<Row> = Vec::new();
    for row in rows {
        let same = |one: &&mut Row| one.reference.eq_ignore_ascii_case(&row.reference);
        match kept.iter_mut().find(same) {
            Some(one) if one.recent.is_none() && row.flow.is_some() => *one = row,
            Some(_) => {}
            None => kept.push(row),
        }
    }
    kept
}

fn covers(which: &str) -> String {
    format!("{which}, and of each the newest {RECENT} runs of the last {KEPT_DAYS} days at most")
}

/// How a flow was named, without anything else that an address can hold.
fn shown(reference: &FlowRef) -> String {
    match reference {
        FlowRef::Service(id) => format!("service:{}", id.as_str()),
        FlowRef::Workflow(id) => format!("workflow:{}", id.as_str()),
        FlowRef::Unique(id) => format!("unique:{}", id.as_str()),
        FlowRef::Resource(id) => format!("resource:{}", id.as_str()),
        FlowRef::Bare(id) => id.as_str().to_owned(),
        FlowRef::Portal { flow, .. } => flow.as_str().to_owned(),
        FlowRef::Name(name) => name.clone(),
    }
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
    let (known, stopped) = match people(session, place, &ids).await {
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
    let why = (left > 0).then(|| match left {
        1 => "it does not say of one flow whether its creator is enabled there".to_owned(),
        _ => format!("it does not say of {left} flows whether their creator is enabled there"),
    });
    match stopped {
        Some(stopped) => {
            let why = why.map(|why| format!("{why}: ")).unwrap_or_default();
            let why = format!("{why}{stopped}");
            Ok(source(SourceStatus::StoppedEarly, Some(why)))
        }
        None => Ok(source(SourceStatus::Read, why)),
    }
}

async fn people(
    session: &Session,
    place: &Place,
    ids: &[Guid],
) -> Result<(HashMap<String, Known>, Option<String>)> {
    Surface::Dataverse.is_had(&session.credential)?;
    if ids.is_empty() {
        return Ok((HashMap::new(), None));
    }
    Organisation::of(session, place).await?.people(ids).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn why_a_flow_was_suspended_is_told_also_when_its_details_were_not_read() {
        let flow = json!({"name": "00000000-0000-4000-8000-00000000004a", "properties": {
            "state": "Suspended", "flowSuspensionReason": "Contoso policy"}});
        let row = Row {
            reference: "service:A".to_owned(),
            flow: Some(Flow::read(Surface::Service, &flow).unwrap()),
            details: None,
            recent: None,
            creator: None,
            why: None,
        };
        assert_eq!(row.document()["suspension_reason"], "Contoso policy");
        assert!(row.document()["recent_runs"].is_null());
    }

    #[test]
    fn of_two_rows_for_one_flow_the_one_that_was_read_stays() {
        let flow = json!({"name": "00000000-0000-4000-8000-00000000004a", "properties": {
            "displayName": "Contoso Flow", "state": "Started"}});
        let row = |was_read: bool| Row {
            reference: "service:A".to_owned(),
            flow: was_read.then(|| Flow::read(Surface::Service, &flow).unwrap()),
            details: None,
            recent: was_read.then_some(Recent {
                mixed: false,
                last: None,
                read: 0,
                failed: 0,
                unknown: 0,
                more: false,
            }),
            creator: None,
            why: None,
        };
        for rows in [vec![row(false), row(true)], vec![row(true), row(false)]] {
            let kept = once(rows);
            assert_eq!(kept.len(), 1);
            assert!(kept[0].recent.is_some());
        }
    }
}
