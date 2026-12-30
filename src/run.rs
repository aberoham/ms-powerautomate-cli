//! Runs of a flow, their actions, and what started them, as the flow service
//! gives them (`docs/SPEC.md` sections 3.5 and 8).
//!
//! An answer also holds signed addresses of what went in and came out. Whoever
//! has one can read other people's data with it, so none leaves this module:
//! only how large the content is, and whether the maker hid it.

use std::collections::{BTreeMap, HashSet};

use jiff::Timestamp;
use serde::Serialize;
use serde_json::{json, Value};

use crate::cloud::ContentLink;
use crate::commands::Session;
use crate::error::{ErrorKind, PaflowError, Result};
use crate::flow::{Flow, Place, Surface};
use crate::http::Listing;
use crate::ids::{ActionName, FlowName, RepetitionName, RunId, TriggerName, WorkflowId};
use crate::output::{Completeness, Reason};
use crate::redact::{message_for_people, Redactor};
use crate::routes::{
    Request, Route, ADMIN_RUNS, REPETITION, REPETITIONS, RUN, RUNS, RUN_ACTION, RUN_ACTIONS,
    SCOPE_REPETITIONS, TRIGGERS, TRIGGER_HISTORY,
};
use crate::token::{Resource, SecretString};

/// How long the flow service keeps a run, from its start (Docs).
const KEPT: jiff::SignedDuration = jiff::SignedDuration::from_hours(30 * 24);
/// The most rows that the service gives in one page (Observed 2026-12-29).
const LARGEST_PAGE: u32 = 250;

/// How a run, an action or a trigger ended, or that it has not. `Succeeded`,
/// `Failed`, `Skipped`, `Running` and `Cancelled` were seen on 2026-12-29. The
/// others are Community.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Succeeded,
    Failed,
    Running,
    Cancelled,
    TimedOut,
    Waiting,
    Suspended,
    Aborted,
    Skipped,
    /// Missing, or a word this version does not know (R-23).
    #[value(skip)]
    Unknown,
}

impl Status {
    const ALL: [(Self, &'static str, &'static str); 9] = [
        (Self::Succeeded, "succeeded", "Succeeded"),
        (Self::Failed, "failed", "Failed"),
        (Self::Running, "running", "Running"),
        (Self::Cancelled, "cancelled", "Cancelled"),
        (Self::TimedOut, "timed-out", "TimedOut"),
        (Self::Waiting, "waiting", "Waiting"),
        (Self::Suspended, "suspended", "Suspended"),
        (Self::Aborted, "aborted", "Aborted"),
        (Self::Skipped, "skipped", "Skipped"),
    ];

    fn read(raw: Option<&str>) -> Self {
        // Microsoft's word for a copied run that succeeded (Docs).
        let raw = raw.map(|raw| if raw == "Success" { "Succeeded" } else { raw });
        let known = Self::ALL.iter().find(|(_, _, word)| Some(*word) == raw);
        known.map_or(Self::Unknown, |(status, _, _)| *status)
    }

    pub fn as_str(self) -> &'static str {
        let known = Self::ALL.iter().find(|(status, _, _)| *status == self);
        known.map_or("unknown", |(_, name, _)| name)
    }

    /// The service's word. `Unknown` cannot be asked for.
    fn word(self) -> &'static str {
        let known = Self::ALL.iter().find(|(status, _, _)| *status == self);
        known.map_or("", |(_, _, word)| word)
    }
}

/// The addresses in a record are signed, and each signature gives access to
/// what a run handled. Each is known to the redactor before anything is made of
/// the record.
fn hide(redactor: &Redactor, record: &Value) {
    let properties = &record["properties"];
    for owner in [properties, &properties["trigger"]] {
        for side in ["inputsLink", "outputsLink"] {
            if let Some(address) = owner[side]["uri"].as_str() {
                redactor.register_signatures(address);
            }
        }
    }
}

/// What every record has: how it went, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Course {
    pub status: Status,
    /// The service's own word.
    pub raw_status: Option<String>,
    pub code: Option<String>,
    /// The service's code and words for what went wrong.
    pub error: Option<(Option<String>, Option<String>)>,
    pub started: Option<String>,
    pub ended: Option<String>,
}

fn text(value: &Value, pointer: &str) -> Option<String> {
    let text = value.pointer(pointer)?.as_str()?;
    (!text.is_empty()).then(|| text.to_owned())
}

impl Course {
    fn read(properties: &Value) -> Self {
        let raw_status = text(properties, "/status");
        // An action can have called an address with a secret of its own, and
        // the words can repeat it outside of the address.
        let told = ["/error/code", "/error/message"].map(|at| text(properties, at));
        let own = Redactor::new();
        for text in told.iter().flatten() {
            own.register_signatures_in(text);
        }
        let [code, message] = told.map(|text| text.map(|text| message_for_people(&text, &own)));
        let error = (code, message);
        Self {
            status: Status::read(raw_status.as_deref()),
            raw_status,
            code: text(properties, "/code"),
            error: (error.0.is_some() || error.1.is_some()).then_some(error),
            started: text(properties, "/startTime"),
            ended: text(properties, "/endTime"),
        }
    }

    /// The service gave one time for both ends. Less than a millisecond is not that.
    pub fn at_one_time(&self) -> bool {
        let ended = self.ended.as_deref().and_then(|time| time.parse().ok());
        ended.is_some() && ended == self.start()
    }

    pub(crate) fn start(&self) -> Option<Timestamp> {
        self.started.as_deref()?.parse().ok()
    }

    /// `None` while it runs.
    pub fn milliseconds(&self) -> Option<i64> {
        let end: Timestamp = self.ended.as_deref()?.parse().ok()?;
        let took = end.duration_since(self.start()?).as_millis();
        i64::try_from(took).ok().filter(|took| *took >= 0)
    }

    /// For a person.
    pub fn took(&self) -> String {
        let Some(all) = self.milliseconds() else {
            return String::new();
        };
        let seconds = all / 1000;
        match seconds {
            0 => format!("{all}ms"),
            1..=59 => format!("{seconds}.{}s", all % 1000 / 100),
            60..=3599 => format!("{}m{:02}s", seconds / 60, seconds % 60),
            _ => format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60),
        }
    }

    /// What went wrong, in the service's words where it gave some.
    pub fn why(&self) -> String {
        let told = self.error.as_ref();
        let told = told.and_then(|(code, message)| message.as_ref().or(code.as_ref()));
        told.cloned().unwrap_or_default()
    }

    fn write(&self, document: &mut Value) {
        document["status"] = json!(self.status);
        document["raw_status"] = json!(self.raw_status);
        document["code"] = json!(self.code);
        document["error"] = match &self.error {
            Some((code, message)) => json!({ "code": code, "message": message }),
            None => Value::Null,
        };
        document["started_at"] = json!(self.started);
        document["ended_at"] = json!(self.ended);
        document["duration_ms"] = json!(self.milliseconds());
    }
}

#[derive(Debug, Clone)]
pub struct Run {
    pub id: RunId,
    pub course: Course,
    pub trigger: Option<String>,
    pub tracking: Option<String>,
    /// `Instant` and the like, which only a copy tells.
    pub trigger_type: Option<String>,
}

fn tracking(properties: &Value) -> Option<String> {
    text(properties, "/correlation/clientTrackingId")
}

impl Run {
    /// Of a copy: a row of the table in Dataverse, or a record of the Power
    /// Platform API, whose names are others.
    pub fn from_copy(record: &Value, flow: &WorkflowId) -> Result<Self> {
        let either = |row: &str, api: &str| text(record, row).or_else(|| text(record, api));
        let of = either("/_workflow_value", "/workflowId").unwrap_or_default();
        if !of.eq_ignore_ascii_case(flow.as_str()) {
            return Err(PaflowError::message(
                "the copy answered with a run of another flow than the one asked for",
            ));
        }
        // JSON in a string, with the code and the words.
        let error = text(record, "/errormessage").map(|told| {
            let read: Value = serde_json::from_str(&told).unwrap_or_default();
            match read.is_object() {
                true => read,
                false => json!({ "message": told }),
            }
        });
        let mut error = error.unwrap_or_else(|| json!({}));
        if let Some(code) = text(record, "/errorcode") {
            error["code"] = json!(code);
        }
        let properties = json!({
            "status": either("/status", "/status"),
            "startTime": either("/starttime", "/startTime"),
            "endTime": either("/endtime", "/endTime"),
            "error": error,
        });
        Ok(Self {
            id: text(record, "/name")
                .and_then(|name| RunId::parse(&name).ok())
                .ok_or_else(|| PaflowError::message("the copy has a run without a usable id"))?,
            course: Course::read(&properties),
            trigger: None,
            tracking: text(record, "/clienttrackingid"),
            trigger_type: either("/triggertype", "/triggerType"),
        })
    }

    fn read(record: &Value) -> Result<Self> {
        let properties = &record["properties"];
        Ok(Self {
            id: text(record, "/name")
                .and_then(|name| RunId::parse(&name).ok())
                .ok_or_else(|| {
                    PaflowError::message("the service sent a run without a usable id")
                })?,
            course: Course::read(properties),
            trigger: text(properties, "/trigger/name"),
            tracking: tracking(properties),
            trigger_type: None,
        })
    }

    pub fn document(&self) -> Value {
        let mut document = json!({
            "id": self.id.as_str(),
            "trigger": self.trigger,
            "tracking_id": self.tracking,
        });
        // Not known is not the same as none.
        if let Some(kind) = &self.trigger_type {
            document["trigger_type"] = json!(kind);
        }
        self.course.write(&mut document);
        document
    }
}

/// What went into an action or came out of it, without its address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    pub bytes: Option<u64>,
    /// The maker hid it, so the service gives no address.
    pub hidden: bool,
    /// It is long, and the service keeps it in a file of its own. Its version is
    /// then the quoted ETag of that file, and else a hash (Observed 2026-12-29).
    in_a_file: bool,
    address: Option<SecretString>,
}

/// Which of the two contents of an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Input,
    Output,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Output => "output",
        }
    }
}

/// One content, read.
pub struct Fetched {
    pub action: Action,
    pub bytes: Vec<u8>,
    /// The size that the record states.
    pub stated: Option<u64>,
    in_a_file: bool,
    pub kind: Option<String>,
}

impl Fetched {
    /// Of a content that the service keeps in a file of its own it states three
    /// bytes more than it sends (Observed 2026-12-29): a byte order mark.
    pub fn has_stated_size(&self) -> bool {
        let sent = self.bytes.len() as u64;
        self.stated
            .is_none_or(|stated| stated == sent || self.in_a_file && stated == sent + 3)
    }
}

impl Content {
    fn read(link: Option<&Value>) -> Option<Self> {
        let link = link.filter(|link| link.is_object())?;
        let address = link["uri"].as_str().filter(|address| !address.is_empty());
        Some(Self {
            bytes: link["contentSize"].as_u64(),
            hidden: address.is_none(),
            in_a_file: link["contentVersion"]
                .as_str()
                .is_some_and(|version| version.starts_with("\"0x")),
            address: address.map(SecretString::new),
        })
    }

    fn document(content: Option<&Self>) -> Value {
        match content {
            Some(content) => json!({ "bytes": content.bytes, "hidden": content.hidden }),
            None => Value::Null,
        }
    }
}

/// An action of a run, or one of its repetitions in a loop.
#[derive(Debug, Clone)]
pub struct Action {
    pub name: String,
    pub kind: Option<String>,
    pub course: Course,
    /// Where it stood in the service's list, which has no order that means
    /// anything (Observed 2026-12-29: by name, or by neither name nor time).
    pub position: usize,
    /// `000001-000000`: the second time round the outer loop, the first round
    /// the inner one.
    pub repetition: Option<String>,
    /// Each loop around it with the item, from 0, outermost first.
    pub rounds: Vec<(String, u64)>,
    pub inputs: Option<Content>,
    pub outputs: Option<Content>,
}

impl Action {
    /// Of `run`, and one of the repetitions of `repeated` if that is given.
    fn read(record: &Value, position: usize, run: &RunId, repeated: Option<&str>) -> Result<Self> {
        let properties = &record["properties"];
        for (field, expected) in [("runName", Some(run.as_str())), ("actionName", repeated)] {
            let given = record[field].as_str();
            let other = |(given, expected): (&str, &str)| !given.eq_ignore_ascii_case(expected);
            if given.zip(expected).is_some_and(other) {
                return Err(PaflowError::message(
                    "the service sent an action of another run or another action than the one \
                     asked for",
                ));
            }
        }
        let name = text(record, "/name");
        let no_name = || PaflowError::message("the service sent an action without a name");
        let (name, repetition) = match repeated {
            Some(action) => (action.to_owned(), Some(name.ok_or_else(no_name)?)),
            None => (name.ok_or_else(no_name)?, None),
        };
        let rounds = properties["repetitionIndexes"].as_array();
        let round = |at: &Value| Some((text(at, "/scopeName")?, at["itemIndex"].as_u64()?));
        Ok(Self {
            name,
            kind: text(properties, "/actionType"),
            course: Course::read(properties),
            position,
            repetition,
            rounds: rounds.into_iter().flatten().filter_map(round).collect(),
            inputs: Content::read(properties.get("inputsLink")),
            outputs: Content::read(properties.get("outputsLink")),
        })
    }

    pub fn is_loop(&self) -> bool {
        matches!(self.kind.as_deref(), Some("Foreach" | "Until"))
    }

    pub fn document(&self) -> Value {
        let round = |(scope, index): &(String, u64)| json!({ "loop": scope, "index": index });
        let mut document = json!({
            "name": self.name,
            "type": self.kind,
            "position": self.position,
            "repetition": self.repetition,
            "rounds": self.rounds.iter().map(round).collect::<Vec<_>>(),
            "inputs": Content::document(self.inputs.as_ref()),
            "outputs": Content::document(self.outputs.as_ref()),
        });
        self.course.write(&mut document);
        document
    }
}

#[derive(Debug, Clone)]
pub struct Trigger {
    pub name: String,
    pub state: Option<String>,
    pub created: Option<String>,
    pub changed: Option<String>,
}

impl Trigger {
    fn read(record: &Value) -> Result<Self> {
        let no_name = || PaflowError::message("the service sent a trigger without a name");
        Ok(Self {
            name: text(record, "/name").ok_or_else(no_name)?,
            state: text(record, "/properties/state"),
            created: text(record, "/properties/createdTime"),
            changed: text(record, "/properties/changedTime"),
        })
    }

    pub fn document(&self) -> Value {
        json!({
            "name": self.name,
            "state": self.state,
            "created_at": self.created,
            "changed_at": self.changed,
        })
    }
}

/// One time that a trigger looked, or was called.
#[derive(Debug, Clone)]
pub struct Firing {
    pub id: String,
    pub course: Course,
    pub fired: Option<bool>,
    /// The run that it started.
    pub run: Option<String>,
    pub tracking: Option<String>,
}

impl Firing {
    fn read(record: &Value) -> Result<Self> {
        let properties = &record["properties"];
        let no_id = || PaflowError::message("the service sent a trigger's history without an id");
        Ok(Self {
            id: text(record, "/name").ok_or_else(no_id)?,
            course: Course::read(properties),
            fired: properties["fired"].as_bool(),
            run: text(properties, "/run/name"),
            tracking: tracking(properties),
        })
    }

    pub fn document(&self) -> Value {
        let mut document = json!({
            "id": self.id,
            "fired": self.fired,
            "run": self.run,
            "tracking_id": self.tracking,
        });
        self.course.write(&mut document);
        document
    }
}

/// Which runs are asked for.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub status: Option<Status>,
    /// Inclusive.
    pub since: Option<Timestamp>,
    /// Exclusive.
    pub until: Option<Timestamp>,
    pub limit: Option<usize>,
}

impl Wanted {
    fn filter(&self) -> Option<String> {
        let parts: Vec<String> = [
            self.status
                .map(|status| format!("status eq '{}'", status.word())),
            self.since.map(|since| format!("startTime ge {since}")),
            self.until.map(|until| format!("startTime lt {until}")),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| parts.join(" and "))
    }

    /// Whether the service heeded the filter. What cannot be told passes.
    pub(crate) fn admits(&self, course: &Course) -> bool {
        let status = |asked| course.status == asked || course.status == Status::Unknown;
        let start = course.start();
        self.status.is_none_or(status)
            && self
                .since
                .is_none_or(|since| start.is_none_or(|start| start >= since))
            && self
                .until
                .is_none_or(|until| start.is_none_or(|start| start < until))
    }
}

/// `2026-12-29`, at midnight UTC, `2026-12-29T10:00:00Z`, or so long ago: `12h`,
/// `7d`.
pub fn moment(typed: &str, now: Timestamp) -> Result<Timestamp> {
    let refused = || {
        PaflowError::message(
            "a time is a date such as 2026-12-29, a time with its zone such as \
             2026-12-29T10:00:00Z, or so long ago, such as 12h or 7d",
        )
    };
    let typed = typed.trim();
    for (unit, hours) in [('h', 1), ('d', 24)] {
        if let Some(count) = typed.strip_suffix(unit) {
            if count.is_empty() || !count.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(refused());
            }
            let count: i64 = count.parse().map_err(|_| refused())?;
            // Longer than anything is kept, and short enough to subtract.
            let hours = count
                .checked_mul(hours)
                .filter(|hours| *hours <= 24 * 36_600);
            let ago = jiff::SignedDuration::from_hours(hours.ok_or_else(refused)?);
            return now.checked_sub(ago).map_err(|_| refused());
        }
    }
    let whole = match typed.len() {
        10 => format!("{typed}T00:00:00Z"),
        _ => typed.to_owned(),
    };
    whole.parse().map_err(|_| refused())
}

/// A flow whose runs are read. Every read starts with its environment and id.
pub struct Runs<'a> {
    session: &'a Session,
    environment: String,
    flow: String,
    /// The route of the list, which has an administrative form.
    list: &'static Route,
}

pub struct Rows<T> {
    pub rows: Vec<T>,
    pub outcome: Completeness,
}

/// What a list of runs can hold.
const RUNS_COVER: &str = "runs that started in the last 30 days, which is how long the flow \
                          service keeps them";

/// Whether a run of the flow is going or waiting. `None` when that could not be
/// read. The service takes no `or` in this filter (Observed 2026-12-29), so
/// each is asked for by itself.
pub async fn any_going(
    session: &Session,
    environment: &str,
    flow: &str,
    administrator: bool,
) -> Option<bool> {
    let runs = Runs {
        session,
        environment: environment.to_owned(),
        flow: flow.to_owned(),
        list: if administrator { &ADMIN_RUNS } else { &RUNS },
    };
    for status in [Status::Running, Status::Waiting] {
        let wanted = Wanted {
            status: Some(status),
            limit: Some(1),
            ..Wanted::default()
        };
        let found = runs.list(&wanted, Timestamp::UNIX_EPOCH).await.ok()?;
        if found.rows.iter().any(|run| run.course.status == status) {
            return Some(true);
        }
        // Neither a broken list nor a run that does not say how it stands.
        if !found.outcome.reasons.is_empty() || !found.rows.is_empty() {
            return None;
        }
    }
    Some(false)
}

impl<'a> Runs<'a> {
    /// `flow` as the flow service showed it.
    pub fn of(session: &'a Session, place: &Place, flow: &Flow) -> Result<Self> {
        let environment = place.environment(Surface::Service)?.id.as_str().to_owned();
        // The `workflowid` never changes, and the service takes it wherever it
        // takes its own name for the flow (Observed 2026-12-29).
        let workflow = flow.workflow.as_ref().map(WorkflowId::as_str);
        let id = workflow.or(flow.service.as_ref().map(FlowName::as_str));
        let id =
            id.ok_or_else(|| PaflowError::message("the flow has no id on the flow service"))?;
        Ok(Self {
            session,
            environment,
            flow: id.to_owned(),
            list: &RUNS,
        })
    }

    /// Of a flow whose ids are known.
    pub fn at(session: &'a Session, environment: &str, flow: &str) -> Self {
        Self {
            session,
            environment: environment.to_owned(),
            flow: flow.to_owned(),
            list: &RUNS,
        }
    }

    /// The same flow, whoever owns it. For the list alone.
    pub fn as_administrator(self) -> Self {
        Self {
            list: &ADMIN_RUNS,
            ..self
        }
    }

    fn request(
        &self,
        route: &'static Route,
        more: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Request> {
        let ids = [&[self.environment.as_str(), self.flow.as_str()], more].concat();
        let cloud = self.session.transport.cloud();
        Request::new(cloud, route, Resource::FlowService, &ids, query)
    }

    async fn all(
        &self,
        route: &'static Route,
        more: &[&str],
        query: &[(&str, &str)],
        limit: Option<usize>,
    ) -> Result<Listing> {
        let request = self.request(route, more, query)?;
        // No larger page than what is wanted.
        let size = limit.and_then(|limit| u32::try_from(limit).ok());
        let size = size.map(|size| size.clamp(1, LARGEST_PAGE));
        let size = size.filter(|_| route.page_size.is_some());
        let transport = &self.session.transport;
        let listing = transport.list(&request, size, limit).await?;
        for record in listing.rows.iter().chain(&listing.beyond) {
            hide(transport.redactor(), record);
        }
        Ok(listing)
    }

    /// One record, by itself.
    async fn one(&self, route: &'static Route, more: &[&str]) -> Result<Value> {
        let request = self.request(route, more, &[])?;
        let transport = &self.session.transport;
        let record = transport.get(&request).await?;
        hide(transport.redactor(), &record);
        Ok(record)
    }

    /// `all`, with each record once, by its name. Two pages can overlap while
    /// runs start, and what is there twice does not count for the limit. When
    /// too few are left, twice as many are asked for, so that a list of nothing
    /// but repeats ends soon.
    async fn once(
        &self,
        route: &'static Route,
        more: &[&str],
        query: &[(&str, &str)],
        limit: Option<usize>,
    ) -> Result<Listing> {
        let mut asked = limit;
        loop {
            let mut listing = self.all(route, more, query, asked).await?;
            let read = listing.rows.len();
            let mut seen = HashSet::new();
            listing.rows.retain(|row| match row["name"].as_str() {
                Some(name) => seen.insert(name.to_ascii_lowercase()),
                None => true,
            });
            let Some(limit) = limit else {
                return Ok(listing);
            };
            if listing.limited && listing.rows.len() < limit {
                asked = Some(read.max(limit) * 2);
                continue;
            }
            if listing.rows.len() > limit {
                listing.rows.truncate(limit);
                listing.limited = true;
                // What failed came after all that was wanted.
                listing.stopped = None;
            }
            return Ok(listing);
        }
    }

    fn outcome(listing: &Listing, covers: &str) -> Completeness {
        let name = Surface::Service.name().as_str();
        let sources = BTreeMap::from([(name.to_owned(), listing.source(covers))]);
        Completeness::of(sources, &[name], listing.limited)
    }

    pub async fn list(&self, wanted: &Wanted, now: Timestamp) -> Result<Rows<Run>> {
        let filter = wanted.filter();
        let query: Vec<(&str, &str)> = filter.iter().map(|text| ("$filter", &**text)).collect();
        let mut listing = self.once(self.list, &[], &query, wanted.limit).await?;
        let rows = listing.read(|record| {
            let run = Run::read(record)?;
            match wanted.admits(&run.course) {
                true => Ok(run),
                false => Err(PaflowError::message(
                    "the service sent a run that was not asked for, so its list is not to be \
                     relied on",
                )),
            }
        })?;
        let mut outcome = Self::outcome(&listing, RUNS_COVER);
        let kept = now.checked_sub(KEPT).ok();
        if wanted
            .since
            .zip(kept)
            .is_some_and(|(since, kept)| since < kept)
        {
            outcome = outcome.short_of(Reason::BeyondRetention);
        }
        Ok(Rows { rows, outcome })
    }

    pub async fn get(&self, run: &RunId) -> Result<Run> {
        let found = Run::read(&self.one(&RUN, &[run.as_str()]).await?)?;
        if !found.id.as_str().eq_ignore_ascii_case(run.as_str()) {
            return Err(PaflowError::message(
                "the flow service answered with another run than the one asked for",
            ));
        }
        Ok(found)
    }

    /// In the order in which they started, whatever order the service has
    /// (R-31).
    pub async fn actions(&self, run: &RunId) -> Result<Rows<Action>> {
        let listing = self.all(&RUN_ACTIONS, &[run.as_str()], &[], None).await?;
        let covers =
            "the actions that this run reached; one in a loop is there once, and its repetitions \
                      say how each time went";
        in_order(listing, run, None, covers)
    }

    async fn action(&self, run: &RunId, name: &ActionName) -> Result<Action> {
        let more = [run.as_str(), name.as_str()];
        let found = Action::read(&self.one(&RUN_ACTION, &more).await?, 0, run, None)?;
        if !found.name.eq_ignore_ascii_case(name.as_str()) {
            return Err(PaflowError::message(
                "the flow service answered with another action than the one asked for",
            ));
        }
        Ok(found)
    }

    /// What went into an action, or came out of it. The address is asked for
    /// here, because one is good for some hours only.
    pub async fn content(
        &self,
        run: &RunId,
        name: &ActionName,
        repetition: Option<&RepetitionName>,
        side: Side,
    ) -> Result<Fetched> {
        let action = match repetition {
            None => self.action(run, name).await?,
            Some(one) => self.repetition(run, name, one).await?,
        };
        let what = side.as_str();
        let content = match side {
            Side::Input => &action.inputs,
            Side::Output => &action.outputs,
        };
        let Some(content) = content else {
            return Err(PaflowError::message(match repetition {
                None => format!(
                    "the service has no {what} of this action here. For an action in a loop, name \
                     one time with --repetition, from 'paflow run actions --repetitions'"
                ),
                Some(_) => format!("the service has no {what} of this repetition"),
            }));
        };
        let Some(address) = &content.address else {
            return Err(PaflowError::message(format!(
                "the service does not give this {what}: the flow's maker hid it"
            )));
        };
        let transport = &self.session.transport;
        let link = ContentLink::parse(
            transport.cloud(),
            &self.environment,
            address.expose(),
            transport.redactor(),
        )?;
        let (stated, in_a_file) = (content.bytes, content.in_a_file);
        let (bytes, kind) = transport.content(&link).await?;
        Ok(Fetched {
            action,
            bytes,
            stated,
            in_a_file,
            kind,
        })
    }

    async fn repetition(
        &self,
        run: &RunId,
        name: &ActionName,
        one: &RepetitionName,
    ) -> Result<Action> {
        let more = [run.as_str(), name.as_str(), one.as_str()];
        let record = self.one(&REPETITION, &more).await.map_err(|error| {
            match error.api().map(|refusal| refusal.kind) {
                Some(ErrorKind::NotFoundOrHidden) => error.context(
                    "this run has no such repetition of an action with that name; 'paflow run \
                     actions --repetitions' lists them",
                ),
                _ => error,
            }
        })?;
        let found = Action::read(&record, 0, run, Some(name.as_str()))?;
        if found.repetition.as_deref() != Some(one.as_str()) {
            return Err(PaflowError::message(
                "the flow service answered with another repetition than the one asked for",
            ));
        }
        Ok(found)
    }

    /// Every time that an action in a loop ran, or each round of a loop.
    pub async fn repetitions(&self, run: &RunId, name: &ActionName) -> Result<Rows<Action>> {
        // A missing action and one outside every loop get the same answer
        // below (Observed 2026-12-29), so the action is read first.
        let action = self.action(run, name).await?;
        let (route, covers) = match action.is_loop() {
            true => (&SCOPE_REPETITIONS, "each round of this loop"),
            false => (&REPETITIONS, "each time that this action ran in its loops"),
        };
        let more = [run.as_str(), action.name.as_str()];
        let listing = match self.all(route, &more, &[], None).await {
            Err(error)
                if error
                    .api()
                    .is_some_and(|refusal| refusal.kind == ErrorKind::NotFoundOrHidden) =>
            {
                return Err(error.context(
                    "the action is in this run, and the service has no repetitions of it: it is \
                     probably in no loop",
                ))
            }
            other => other?,
        };
        let mut found = in_order(listing, run, Some(&action.name), covers)?;
        for row in &mut found.rows {
            row.kind = row.kind.take().or_else(|| action.kind.clone());
        }
        Ok(found)
    }

    pub async fn triggers(&self) -> Result<Rows<Trigger>> {
        let mut listing = self.all(&TRIGGERS, &[], &[], None).await?;
        let rows = listing.read(Trigger::read)?;
        let outcome = Self::outcome(&listing, "the triggers of the flow while it is on");
        Ok(Rows { rows, outcome })
    }

    pub async fn history(
        &self,
        trigger: &TriggerName,
        limit: Option<usize>,
    ) -> Result<Rows<Firing>> {
        let mut listing = self
            .once(&TRIGGER_HISTORY, &[trigger.as_str()], &[], limit)
            .await?;
        let rows = listing.read(Firing::read)?;
        let covers = "each time that the trigger looked or was called, as far back as the flow \
                      service keeps it";
        let outcome = Self::outcome(&listing, covers);
        Ok(Rows { rows, outcome })
    }
}

fn in_order(
    mut listing: Listing,
    run: &RunId,
    repeated: Option<&str>,
    covers: &str,
) -> Result<Rows<Action>> {
    for (position, record) in listing.rows.iter_mut().enumerate() {
        record["position"] = json!(position);
    }
    let mut rows = listing.read(|record| {
        let position = record["position"].as_u64().unwrap_or_default();
        Action::read(record, position as usize, run, repeated)
    })?;
    // One that never started comes last.
    rows.sort_by_key(|row| {
        let start = row.course.start();
        (start.is_none(), start, row.position)
    });
    let outcome = Runs::outcome(&listing, covers);
    Ok(Rows { rows, outcome })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_a_date_a_time_or_so_long_ago() {
        let now: Timestamp = "2026-01-31T12:00:00Z".parse().unwrap();
        for (typed, expected) in [
            ("2026-01-30", "2026-01-30T00:00:00Z"),
            ("2026-01-30T10:00:00+02:00", "2026-01-30T08:00:00Z"),
            ("12h", "2026-01-31T00:00:00Z"),
            ("30d", "2026-01-01T12:00:00Z"),
        ] {
            assert_eq!(moment(typed, now).unwrap().to_string(), expected, "{typed}");
        }
        for typed in [
            "",
            "d",
            "-1d",
            "+1d",
            "yesterday",
            "2026-01-30T10:00:00",
            "2026-13-01",
            "99999999999999999999d",
            "9999999999d",
            "1.5h",
            "élévation",
        ] {
            assert!(moment(typed, now).is_err(), "{typed}");
        }
    }

    #[test]
    fn r23_a_missing_or_strange_status_is_unknown_and_kept() {
        for (raw, status) in [
            (json!("Failed"), Status::Failed),
            (json!("Resting"), Status::Unknown),
            (Value::Null, Status::Unknown),
        ] {
            let course = Course::read(&json!({ "status": raw }));
            assert_eq!(course.status, status);
            assert_eq!(json!(course.raw_status), raw);
        }
    }

    #[test]
    fn a_duration_is_told_only_when_both_ends_are_known() {
        let course = |end: Value| {
            Course::read(&json!({"startTime": "2026-01-01T00:00:00.5Z", "endTime": end}))
        };
        assert_eq!(course(json!("2026-01-01T00:00:01.75Z")).took(), "1.2s");
        assert_eq!(course(json!("2026-01-01T00:01:05.5Z")).took(), "1m05s");
        assert_eq!(course(json!("2026-01-01T02:03:00.5Z")).took(), "2h03m");
        assert_eq!(course(Value::Null).milliseconds(), None);
        assert_eq!(course(json!("2025-01-01T00:00:00Z")).milliseconds(), None);
    }
}
