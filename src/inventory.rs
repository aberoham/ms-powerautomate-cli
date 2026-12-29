//! `flow list --source all`: the flow service and Dataverse, joined
//! (`docs/SPEC.md` section 8).
//!
//! Two records are one flow only where the flow service states the row. What
//! does not fit together stays apart and is told.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::cloud::OrgHost;
use crate::commands::Session;
use crate::credential::State as SignIn;
use crate::environment::Database;
use crate::error::{ErrorKind, PaflowError, Result};
use crate::flow::{self, Flow, Flows, Join, Place, Read, State, Surface};
use crate::http::Transport;
use crate::ids::Guid;
use crate::output::{Completeness, Source, SourceStatus};

/// How many rows one request asks for by id. The address stays short.
const CHUNK: usize = 20;

pub async fn list(
    session: &Session,
    place: &Place,
    state: Option<State>,
    limit: Option<usize>,
) -> Result<Flows> {
    let transport = &session.transport;
    let environment = place.environment(Surface::Service)?;
    let mut failures = Vec::new();
    let mut attempt = |surface: Surface, read: Result<Read>| match read {
        Ok((rows, source, _)) => (rows, source),
        Err(error) => {
            let source = unread(surface, session, &error);
            failures.push(error);
            (Vec::new(), source)
        }
    };
    let read = match signed_in(session, Surface::Service) {
        Ok(()) => flow::from_service(transport, place).await,
        Err(error) => Err(error),
    };
    let (records, mut service) = attempt(Surface::Service, read);
    let mut host = None;
    let (rows, mut dataverse) = if environment.database == Database::None {
        let source = source(
            SourceStatus::NotApplicable,
            "the environment has no database",
        );
        (Vec::new(), source)
    } else {
        let read = match signed_in(session, Surface::Dataverse) {
            Ok(()) => match place.organisation(transport).await {
                Ok(organisation) => {
                    host = Some(organisation.host.clone());
                    flow::from_dataverse(transport, organisation.host, None).await
                }
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        attempt(Surface::Dataverse, read)
    };
    let was_read = |source: &Source| {
        matches!(
            source.status,
            SourceStatus::Read | SourceStatus::StoppedEarly
        )
    };
    // An interrupt is of the command, and not of one source.
    let stop = |error: &PaflowError| error.metadata().0 == "Interrupted";
    if let Some(at) = failures.iter().position(stop) {
        return Err(failures.swap_remove(at));
    }
    if !was_read(&service) && !was_read(&dataverse) {
        return Err(failures.swap_remove(0));
    }
    let mut known = Rows::of(rows);
    if let Some(host) = host.filter(|_| was_read(&dataverse)) {
        if let Err(error) = known.complete(transport, host, &records).await {
            if stop(&error) {
                return Err(error);
            }
            dataverse.status = SourceStatus::StoppedEarly;
            let why = format!("the rows of some flows were not read: {error}");
            dataverse.reason = Some(match dataverse.reason.take() {
                Some(before) => format!("{before}; {why}"),
                None => why,
            });
        }
        dataverse.pages = dataverse.pages.map(|pages| pages + known.pages);
        dataverse.items = Some(known.rows.len() as u64);
    }
    let mut flows = combine(records, known, service.status, dataverse.status);
    // Counted before a state or a limit takes any of them out of sight.
    let unresolved = |flow: &&Flow| flow.join == Some(Join::Unresolved);
    let unresolved = flows.iter().filter(unresolved).count() as u64;
    if let Some(state) = state {
        // One whose state is not known could be meant, so it stays.
        let meant = |found: State| found == state || found == State::Unknown;
        flows.retain(|flow| flow.states.iter().any(|(_, found, _)| meant(*found)));
    }
    let over = limit.filter(|limit| flows.len() > *limit);
    if let Some(limit) = over {
        flows.truncate(limit);
    }
    let mut sources = BTreeMap::new();
    let mut required = Vec::new();
    for (surface, source) in [
        (Surface::Service, &mut service),
        (Surface::Dataverse, &mut dataverse),
    ] {
        let name = surface.name().as_str();
        // What it could show says nothing where it was not read.
        source.covers = was_read(source).then(|| surface.covers().to_owned());
        sources.insert(name.to_owned(), source.clone());
        required.push(name);
    }
    Ok(Flows {
        rows: flows,
        outcome: Completeness::of(sources, &required, over.is_some()).unresolved(unresolved),
    })
}

fn source(status: SourceStatus, reason: &str) -> Source {
    Source {
        status,
        reason: Some(reason.to_owned()),
        pages: None,
        items: None,
        covers: None,
    }
}

fn signed_in(session: &Session, surface: Surface) -> Result<()> {
    match surface.reachable(&session.credential) {
        true => Ok(()),
        false => Err(PaflowError::SignInNeeded {
            name: surface.name(),
            state: session.credential.state(surface.name()),
        }),
    }
}

/// What became of a source that gave nothing.
fn unread(surface: Surface, session: &Session, error: &PaflowError) -> Source {
    let stored = session.credential.state(surface.name());
    let state = match error {
        PaflowError::SignInNeeded { state, .. } => Some(*state),
        error => match error.api().map(|refusal| refusal.kind) {
            Some(ErrorKind::ClaimsChallenge) => Some(SignIn::Challenged),
            _ => SignIn::from_refusal(error),
        },
    };
    let status = match state {
        // Never asked for until now, so nobody has refused it yet.
        Some(_) if stored == SignIn::Deferred => SourceStatus::SignInNeeded,
        Some(
            SignIn::Declined | SignIn::NotOnRegistration | SignIn::NotInTenant | SignIn::Untried,
        ) => SourceStatus::NotConsented,
        Some(_) => SourceStatus::SignInNeeded,
        // No token could be got silently, whatever the reason.
        None if error.oauth().is_some() => SourceStatus::SignInNeeded,
        None if !surface.reachable(&session.credential) => SourceStatus::SignInNeeded,
        None => SourceStatus::Failed,
    };
    source(status, &error.to_string())
}

/// The rows of Dataverse, by their id.
struct Rows {
    rows: Vec<Flow>,
    at: HashMap<String, usize>,
    /// Rows that are no cloud flow, though a flow states them.
    others: HashSet<String>,
    /// How many pages it took to ask for single rows.
    pages: u64,
}

fn link(flow: &Flow) -> Option<String> {
    let id = flow.workflow.as_ref()?;
    Some(id.as_str().to_ascii_lowercase())
}

impl Rows {
    fn of(rows: Vec<Flow>) -> Self {
        let mut all = Self {
            rows: Vec::new(),
            at: HashMap::new(),
            others: HashSet::new(),
            pages: 0,
        };
        rows.into_iter().for_each(|row| all.add(row));
        all
    }

    fn add(&mut self, row: Flow) {
        let Some(id) = link(&row) else { return };
        if !self.at.contains_key(&id) {
            self.at.insert(id, self.rows.len());
            self.rows.push(row);
        }
    }

    /// Asks for the rows that a flow states and the list did not have. One can
    /// be new, hidden, or no cloud flow.
    async fn complete(
        &mut self,
        transport: &Transport,
        host: OrgHost,
        records: &[Flow],
    ) -> Result<()> {
        let mut missing: Vec<String> = records.iter().filter_map(link).collect();
        missing.retain(|id| !self.at.contains_key(id));
        missing.sort();
        missing.dedup();
        for ids in missing.chunks(CHUNK) {
            let filter: Vec<String> = ids.iter().map(|id| format!("workflowid eq {id}")).collect();
            let filter = filter.join(" or ");
            let mut listing = flow::workflows(transport, host.clone(), &filter, None).await?;
            self.pages += listing.pages;
            let found = listing.read(|record| {
                let id = record["workflowid"].as_str().and_then(Guid::parse);
                let id = id.map(|id| id.as_str().to_ascii_lowercase());
                match id.filter(|id| ids.contains(id)) {
                    Some(id) => Ok((id, flow::cloud_flow(record).ok())),
                    None => Err(PaflowError::message(
                        "Dataverse answered with another row than those asked for",
                    )),
                }
            })?;
            for (id, row) in found {
                match row {
                    Some(row) => self.add(row),
                    None => {
                        self.others.insert(id);
                    }
                }
            }
            if let Some(why) = listing.source("").reason {
                return Err(PaflowError::message(why));
            }
        }
        Ok(())
    }
}

/// Whether the flow service can mean this row by that name. It has several
/// names for one flow (Observed 2026-12-29).
fn names(record: &Flow, row: Option<&Flow>) -> bool {
    let Some(name) = record.service.as_ref() else {
        return true;
    };
    let is = |id: Option<&str>| id.is_some_and(|id| id.eq_ignore_ascii_case(name.as_str()));
    let unique = |flow: &Flow| is(flow.unique.as_ref().map(Guid::as_str));
    let resource = |flow: &Flow| is(flow.resource.as_ref().map(Guid::as_str));
    is(link(record).as_deref())
        || match row {
            // The row's own word on it counts, and not what the record says.
            Some(row) => (unique(row) || resource(row)) && one_unique([record, row]),
            None => unique(record),
        }
}

/// Whether these records of one row state no two `workflowidunique`.
fn one_unique<'a>(records: impl IntoIterator<Item = &'a Flow>) -> bool {
    let all = records.into_iter().filter_map(|flow| flow.unique.as_ref());
    all.collect::<HashSet<_>>().len() < 2
}

fn combine(
    records: Vec<Flow>,
    known: Rows,
    service: SourceStatus,
    dataverse: SourceStatus,
) -> Vec<Flow> {
    let row = |id: &str| known.at.get(id).map(|at| &known.rows[*at]);
    // A name with two links, or a row with two flows.
    let mut links: HashMap<String, HashSet<Option<String>>> = HashMap::new();
    let mut by_link: HashMap<String, Vec<&Flow>> = HashMap::new();
    for record in &records {
        if let Some(name) = &record.service {
            let name = name.as_str().to_ascii_lowercase();
            links.entry(name).or_default().insert(link(record));
        }
        if let Some(id) = link(record) {
            by_link.entry(id).or_default().push(record);
        }
    }
    let two_links = |record: &Flow| {
        let name = record.service.as_ref().map(|name| name.as_str());
        let name = name.unwrap_or_default().to_ascii_lowercase();
        links.get(&name).is_some_and(|links| links.len() > 1)
    };
    let doubtful: HashSet<String> = by_link
        .iter()
        .filter(|(id, all)| {
            known.others.contains(*id)
                || all.iter().any(|record| two_links(record))
                || (all.len() > 1
                    && !(one_unique(all.iter().copied())
                        && all.iter().all(|record| names(record, row(id)))))
        })
        .map(|(id, _)| id.clone())
        .collect();
    let mut flows = Vec::new();
    let mut done = HashSet::new();
    for record in &records {
        let id = link(record);
        let mut flow = record.clone();
        flow.join = Some(match &id {
            Some(id) if doubtful.contains(id) => Join::Unresolved,
            None if two_links(record) => Join::Unresolved,
            // A row, where there is said to be no database.
            Some(_) if dataverse == SourceStatus::NotApplicable => Join::Unresolved,
            Some(id) => {
                if !done.insert(id.clone()) {
                    continue;
                }
                match row(id) {
                    Some(row) => {
                        flows.push(flow::joined(flow, row.clone()));
                        continue;
                    }
                    None if dataverse == SourceStatus::Read => Join::Unreadable,
                    None => Join::NotRead,
                }
            }
            None if dataverse == SourceStatus::NotApplicable => Join::NotApplicable,
            None if dataverse == SourceStatus::Read => Join::NoneStated,
            None => Join::NotRead,
        });
        flows.push(flow);
    }
    for row in &known.rows {
        let id = link(row).unwrap_or_default();
        if done.contains(&id) {
            continue;
        }
        let join = match doubtful.contains(&id) {
            true => Join::Unresolved,
            false if service == SourceStatus::Read => Join::RowAlone,
            false => Join::NotRead,
        };
        flows.push(Flow {
            join: Some(join),
            ..row.clone()
        });
    }
    flows
}
