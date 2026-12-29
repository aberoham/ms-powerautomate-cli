//! The runs of a flow as Dataverse keeps a copy of them (`docs/SPEC.md` section
//! 3.5): from the table itself, or through the Power Platform API. For a sign-in
//! without the flow service.
//!
//! Microsoft says of the copy that it is not lossless, so a list from here is
//! never whole, and says so (R-26). It lags too: a run was in it some 10 to 25
//! minutes after its end (Observed 2026-12-29).

use std::collections::{BTreeMap, HashSet};

use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use crate::cloud::OrgHost;
use crate::commands::Session;
use crate::error::{is_plain_code, PaflowError, Result};
use crate::flow::{Flow, Place, Surface};
use crate::http::Listing;
use crate::ids::WorkflowId;
use crate::output::{Completeness, Reason, Source};
use crate::routes::{Request, Route, FLOW_EVENTS, FLOW_RUNS, ORGANIZATIONS, PLATFORM_RUNS};
use crate::run::{Rows, Run, Wanted};
use crate::token::Resource;

/// How long the copy keeps a run unless an administrator chose otherwise (Docs).
const USUALLY_KEPT: SignedDuration = SignedDuration::from_hours(28 * 24);

/// What a list of runs from a copy needs of the table.
const COLUMNS: &str = "name,status,starttime,endtime,triggertype,errorcode,errormessage,\
                       clienttrackingid,_workflow_value";

/// How long the copy keeps a run, as far as that could be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    For(SignedDuration),
    /// Nobody said, so it is what Microsoft documents.
    Assumed,
    /// Nothing is copied.
    Off,
}

impl Kept {
    fn length(self) -> SignedDuration {
        match self {
            Self::For(length) => length,
            Self::Assumed | Self::Off => USUALLY_KEPT,
        }
    }

    fn told(self) -> String {
        match self {
            Self::For(length) if length.as_secs() % 86_400 == 0 => {
                format!("{}-days", length.as_hours() / 24)
            }
            Self::For(length) => format!("{}-seconds", length.as_secs()),
            Self::Assumed => "assumed-default".to_owned(),
            Self::Off => "off".to_owned(),
        }
    }
}

/// The runs of one flow, newest first. `accepted` is the caller's statement that
/// they know that the copy is lossy: it removes that reason and no other.
pub async fn list(
    session: &Session,
    place: &Place,
    flow: &Flow,
    surface: Surface,
    wanted: &Wanted,
    accepted: bool,
    now: Timestamp,
) -> Result<Rows<Run>> {
    let id = flow.workflow.as_ref().ok_or_else(|| {
        PaflowError::message("no Dataverse row is stated for this flow, so no copy has its runs")
    })?;
    let (mut listing, kept, gaps) = match surface {
        Surface::Dataverse => {
            let host = place.organisation(&session.transport).await?.host;
            let listing = rows(session, &host, id, wanted).await?;
            let kept = kept(session, &host).await;
            let window = now.checked_sub(kept.length()).ok();
            let gaps = gaps(session, &host, wanted.since.or(window)).await;
            (listing, kept, gaps)
        }
        _ => (
            through_api(session, place, id).await?,
            Kept::Assumed,
            Gaps::default(),
        ),
    };
    let mut found = listing.read(|record| Run::from_copy(record, id))?;
    let mut seen = HashSet::new();
    found.retain(|run| {
        wanted.admits(&run.course) && seen.insert(run.id.as_str().to_ascii_lowercase())
    });
    // Those without a start come last.
    found.sort_by_key(|run| std::cmp::Reverse(run.course.start()));
    let mut limited = listing.limited;
    if let Some(limit) = wanted.limit.filter(|limit| found.len() > *limit) {
        found.truncate(limit);
        limited = true;
    }
    let source = listing.source(match surface {
        Surface::Dataverse => {
            "runs that Dataverse has a copy of and that your security roles let you read. A run \
             comes there minutes after it ended, or never"
        }
        _ => {
            "runs that Dataverse has a copy of and that the Power Platform API shows you. A run \
             comes there minutes after it ended, or never"
        }
    });
    Ok(Rows {
        rows: found,
        outcome: outcome(source, surface, limited, wanted, accepted, kept, gaps, now),
    })
}

#[allow(clippy::too_many_arguments)]
fn outcome(
    source: Source,
    surface: Surface,
    limited: bool,
    wanted: &Wanted,
    accepted: bool,
    kept: Kept,
    gaps: Gaps,
    now: Timestamp,
) -> Completeness {
    let has_gap = kept == Kept::Off || gaps.codes.as_ref().is_some_and(|codes| !codes.is_empty());
    let name = surface.name().as_str();
    let sources = BTreeMap::from([(name.to_owned(), source)]);
    let mut outcome = Completeness::of(sources, &[name], limited).lossy(accepted);
    outcome.retention = Some(kept.told());
    outcome.gaps = gaps.codes;
    if gaps.cut_short && !outcome.reasons.contains(&Reason::StoppedEarly) {
        outcome = outcome.short_of(Reason::StoppedEarly);
    }
    if has_gap {
        outcome = outcome.short_of(Reason::IngestionGap);
    }
    let oldest = now.checked_sub(kept.length()).ok();
    let before = |(since, oldest): (Timestamp, Timestamp)| since < oldest;
    if wanted.since.zip(oldest).is_some_and(before) {
        outcome = outcome.short_of(Reason::BeyondRetention);
    }
    outcome
}

/// The rows of the table. The times are asked for there. A status is looked at
/// here, because the table finds nothing for a word in other letters, and says
/// nothing of it (Observed 2026-12-29).
async fn rows(
    session: &Session,
    host: &OrgHost,
    id: &WorkflowId,
    wanted: &Wanted,
) -> Result<Listing> {
    // The lookup, compared as the id that it is, and no `$expand` (R-32).
    let mut filter = format!("_workflow_value eq {}", id.as_str());
    if let Some(since) = wanted.since {
        filter.push_str(&format!(" and starttime ge {since}"));
    }
    if let Some(until) = wanted.until {
        filter.push_str(&format!(" and starttime lt {until}"));
    }
    let query = [
        ("$select", COLUMNS),
        ("$filter", &*filter),
        ("$orderby", "starttime desc"),
    ];
    // Of a list that is looked through here, nobody knows how much is needed.
    // One more shows whether the limit left anything out.
    let limit = wanted.limit.filter(|_| wanted.status.is_none());
    let limit = limit.map(|limit| limit.saturating_add(1));
    let found = table(session, &FLOW_RUNS, host, &query, limit).await?;
    let mut seen = HashSet::new();
    let mut names = found
        .rows
        .iter()
        .map(|row| row["name"].as_str().map(str::to_ascii_lowercase));
    match found.limited && !names.all(|name| seen.insert(name)) {
        // A run that is there twice took the place of another.
        true => match table(session, &FLOW_RUNS, host, &query, None).await {
            Ok(all) => Ok(all),
            // What was read is still true, and is not all.
            Err(error) => Ok(Listing {
                stopped: Some(error.to_string()),
                ..found
            }),
        },
        false => Ok(found),
    }
}

async fn table(
    session: &Session,
    route: &'static Route,
    host: &OrgHost,
    query: &[(&str, &str)],
    limit: Option<usize>,
) -> Result<Listing> {
    let transport = &session.transport;
    let resource = Resource::Dataverse(host.clone());
    let request = Request::new(transport.cloud(), route, resource, &[], query)?;
    transport.list(&request, None, limit).await
}

/// Every run: this service takes no filter, and says nothing of one that it was
/// given (Observed 2026-12-29).
async fn through_api(session: &Session, place: &Place, id: &WorkflowId) -> Result<Listing> {
    let environment = place.environment(Surface::Ppapi)?.id.as_str();
    let transport = &session.transport;
    let query = [("workflowId", id.as_str())];
    let resource = Resource::PowerPlatformApi;
    let ids = [environment];
    let request = Request::new(transport.cloud(), &PLATFORM_RUNS, resource, &ids, &query)?;
    transport.list(&request, None, None).await
}

/// What the organisation chose. A failure to read it costs only the certainty.
async fn kept(session: &Session, host: &OrgHost) -> Kept {
    let query = [("$select", "flowruntimetoliveinseconds")];
    let found = table(session, &ORGANIZATIONS, host, &query, Some(1)).await;
    let seconds = found
        .ok()
        .and_then(|found| found.rows.first()?["flowruntimetoliveinseconds"].as_i64());
    match seconds {
        Some(0) => Kept::Off,
        Some(seconds) if seconds > 0 => Kept::For(SignedDuration::from_secs(seconds)),
        _ => Kept::Assumed,
    }
}

#[derive(Default)]
struct Gaps {
    /// `None` when they could not be read.
    codes: Option<Vec<String>>,
    /// Some were read, and not all.
    cut_short: bool,
}

/// The codes of what Dataverse noted of runs that it did not copy. That there are none proves nothing (Docs). One that was
/// noted after `--until` can be of a run before it, so it counts.
async fn gaps(session: &Session, host: &OrgHost, since: Option<Timestamp>) -> Gaps {
    let query = [
        ("$select", "eventcode,createdon"),
        ("$filter", "eventtype eq 'FlowRunIngestion'"),
    ];
    let Ok(found) = table(session, &FLOW_EVENTS, host, &query, None).await else {
        return Gaps::default();
    };
    // One without a time could be of any.
    let within = |row: &&Value| {
        let noted = row["createdon"].as_str().and_then(|text| text.parse().ok());
        noted.is_none_or(|noted: Timestamp| since.is_none_or(|since| noted >= since))
    };
    let code = |row: &Value| match row["eventcode"].as_str() {
        Some(code) if is_plain_code(code) => code.to_owned(),
        _ => "unknown".to_owned(),
    };
    let codes: std::collections::BTreeSet<String> =
        found.rows.iter().filter(within).map(code).collect();
    // Half a list proves a gap that it has, and not that there is none.
    let cut_short = found.stopped.is_some();
    Gaps {
        codes: (!cut_short || !codes.is_empty()).then(|| codes.into_iter().collect()),
        cut_short,
    }
}
