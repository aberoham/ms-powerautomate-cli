//! What Dataverse keeps around flows: solutions, connection references and
//! environment variables. Columns and answers Observed 2026-12-29.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::{json, Value};

use crate::cloud::OrgHost;
use crate::commands::Session;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Flow, Place, Surface};
use crate::http::Listing;
use crate::ids::{Guid, WorkflowId};
use crate::odata::ODataLiteral;
use crate::output::{Completeness, Source};
use crate::routes::{
    is_one_version, Request, Route, COMPONENT_TYPES, CONNECTION_REFERENCES, DEPENDENTS,
    FLOW_SHARES, SOLUTIONS, SOLUTION_COMPONENTS, TEAMS, USERS, VARIABLES, VARIABLE_VALUES,
};
use crate::run::Rows;
use crate::token::Resource;

/// A flow, a classic workflow or a business rule, as a part of a solution (Docs).
const WORKFLOW: u32 = 29;
const REFERENCE_COLUMNS: &str =
    "connectionreferenceid,connectionreferencelogicalname,connectionreferencedisplayname,\
     connectorid,connectionid,statecode,ismanaged,_ownerid_value";
const VARIABLE_COLUMNS: &str =
    "environmentvariabledefinitionid,schemaname,displayname,type,defaultvalue,ismanaged";
/// So many ids are asked for in one address.
const CHUNK: usize = 25;

fn text(record: &Value, column: &str) -> Option<String> {
    let text = record[column].as_str()?;
    (!text.is_empty()).then(|| text.to_owned())
}

fn id(record: &Value, column: &str) -> Result<Guid> {
    let id = record[column].as_str().and_then(Guid::parse);
    id.ok_or_else(|| PaflowError::message(format!("Dataverse sent a record without its {column}")))
}

#[derive(Debug, Clone)]
pub struct Solution {
    pub id: Guid,
    /// The unique name.
    pub name: String,
    /// What the portal shows.
    pub title: Option<String>,
    pub version: Option<String>,
    pub managed: Option<bool>,
    pub installed: Option<String>,
}

impl Solution {
    fn read(record: &Value) -> Result<Self> {
        Ok(Self {
            id: id(record, "solutionid")?,
            name: text(record, "uniquename").ok_or_else(|| {
                PaflowError::message("Dataverse sent a solution without its unique name")
            })?,
            title: text(record, "friendlyname"),
            version: text(record, "version"),
            managed: record["ismanaged"].as_bool(),
            installed: text(record, "installedon"),
        })
    }

    pub fn document(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "title": self.title,
            "version": self.version,
            "managed": self.managed,
            "installed_at": self.installed,
        })
    }
}

/// How a flow, or an app, names a connection without holding it.
#[derive(Debug, Clone)]
pub struct ConnectionReference {
    pub id: Guid,
    pub name: String,
    pub title: Option<String>,
    pub connector: Option<String>,
    pub connection: Option<String>,
    /// To a connection. A flow with one that is not cannot be turned on.
    pub bound: Option<bool>,
    pub active: Option<bool>,
    pub managed: Option<bool>,
    pub owner: Option<String>,
}

impl ConnectionReference {
    fn read(record: &Value) -> Result<Self> {
        Ok(Self {
            id: id(record, "connectionreferenceid")?,
            name: text(record, "connectionreferencelogicalname").ok_or_else(|| {
                PaflowError::message("Dataverse sent a connection reference without its name")
            })?,
            title: text(record, "connectionreferencedisplayname"),
            connector: text(record, "connectorid"),
            connection: text(record, "connectionid"),
            bound: match record.get("connectionid") {
                Some(Value::Null) => Some(false),
                Some(Value::String(id)) => Some(!id.is_empty()),
                _ => None,
            },
            active: match record["statecode"].as_i64() {
                Some(0) => Some(true),
                Some(1) => Some(false),
                _ => None,
            },
            managed: record["ismanaged"].as_bool(),
            owner: text(record, "_ownerid_value"),
        })
    }

    /// `shared_office365` of `/providers/Microsoft.PowerApps/apis/shared_office365`.
    pub fn connector_name(&self) -> &str {
        let connector = self.connector.as_deref().unwrap_or_default();
        connector.rsplit('/').next().unwrap_or_default()
    }

    pub fn document(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "title": self.title,
            "connector": self.connector,
            "connection": self.connection,
            "bound": self.bound,
            "active": self.active,
            "managed": self.managed,
            "owner": self.owner,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Variable {
    pub id: Guid,
    pub name: String,
    pub title: Option<String>,
    pub kind: &'static str,
    pub managed: Option<bool>,
    /// What this environment has set, which counts before the default.
    pub value: Option<String>,
    pub default: Option<String>,
    /// Whether all that this environment has set was read.
    pub known: bool,
}

impl Variable {
    fn read(record: &Value) -> Result<Self> {
        Ok(Self {
            id: id(record, "environmentvariabledefinitionid")?,
            name: text(record, "schemaname").ok_or_else(|| {
                PaflowError::message("Dataverse sent an environment variable without its name")
            })?,
            title: text(record, "displayname"),
            // Docs, and the first three Observed.
            kind: match record["type"].as_i64() {
                Some(100_000_000) => "string",
                Some(100_000_001) => "number",
                Some(100_000_002) => "boolean",
                Some(100_000_003) => "json",
                Some(100_000_004) => "data-source",
                Some(100_000_005) => "secret",
                _ => "unknown",
            },
            managed: record["ismanaged"].as_bool(),
            value: None,
            known: true,
            default: text(record, "defaultvalue"),
        })
    }

    /// Where the value that counts comes from.
    pub fn from(&self) -> &'static str {
        match (&self.value, &self.default) {
            (Some(_), _) => "environment",
            (None, _) if !self.known => "unknown",
            (None, Some(_)) => "default",
            (None, None) => "none",
        }
    }

    /// The values are left out unless they were asked for (R-34). Of a secret
    /// it is the address in a vault.
    pub fn document(&self, shown: bool) -> Value {
        let mut document = json!({
            "id": self.id,
            "name": self.name,
            "title": self.title,
            "type": self.kind,
            "managed": self.managed,
            "set_by": self.from(),
        });
        if shown {
            document["value"] = json!(self.value);
            document["default"] = json!(self.default);
        }
        document
    }
}

/// The row that holds what an environment has set for a variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetValue {
    pub id: Guid,
    /// Its version.
    pub tag: String,
}

/// What Dataverse says of a person.
#[derive(Debug, Clone)]
pub struct Known {
    pub name: Option<String>,
    pub disabled: Option<bool>,
}

/// What uses a variable or a connection reference.
#[derive(Debug)]
pub struct Dependents {
    pub flows: Vec<Flow>,
    /// Rows that this account is not shown. They can be flows.
    pub hidden: Vec<Guid>,
    /// How many of each other type of component.
    pub others: BTreeMap<u64, usize>,
    /// The type and the id of each.
    pub all: BTreeSet<(u64, String)>,
}

/// Who has a flow, or was given it, as Dataverse says.
#[derive(Debug, Clone)]
pub struct Principal {
    pub id: Guid,
    /// `None` when nothing here told what it is.
    pub kind: Option<&'static str>,
    pub name: Option<String>,
    pub entra: Option<String>,
    pub disabled: Option<bool>,
    pub owner: bool,
    pub access: Vec<String>,
}

/// Reads of the organisation of one place.
pub struct Organisation<'a> {
    session: &'a Session,
    host: OrgHost,
}

impl<'a> Organisation<'a> {
    pub async fn of(session: &'a Session, place: &Place) -> Result<Self> {
        let host = place.organisation(&session.transport).await?.host;
        Ok(Self::at(session, host))
    }

    /// Where the organisation was looked up already.
    pub fn at(session: &'a Session, host: OrgHost) -> Self {
        Self { session, host }
    }

    /// Without what one page repeats of another (R-15).
    fn once<T>(rows: Vec<T>, id: impl Fn(&T) -> &Guid) -> Vec<T> {
        let mut seen = HashSet::new();
        let new = |row: &T| seen.insert(id(row).clone());
        rows.into_iter().filter(new).collect()
    }

    /// What `next` gives, or nothing of it and why. What was read before it
    /// stays. An interrupt is of the command.
    fn or_stopped(before: &mut Listing, next: Result<Listing>) -> Result<Listing> {
        let next = match next {
            Err(error) if error.metadata().0 == "Interrupted" => return Err(error),
            Err(error) => Listing {
                stopped: Some(error.to_string()),
                ..Listing::default()
            },
            Ok(next) => next,
        };
        before.pages += next.pages;
        if before.stopped.is_none() {
            before.stopped.clone_from(&next.stopped);
        }
        Ok(next)
    }

    async fn all(&self, route: &'static Route, query: &[(&str, &str)]) -> Result<Listing> {
        let transport = &self.session.transport;
        let resource = Resource::Dataverse(self.host.clone());
        let request = Request::new(transport.cloud(), route, resource, &[], query)?;
        transport.list(&request, None, None).await
    }

    fn outcome(listing: &Listing, covers: &str) -> Completeness {
        let name = Surface::Dataverse.name().as_str();
        let sources = BTreeMap::from([(name.to_owned(), listing.source(covers))]);
        Completeness::of(sources, &[name], listing.limited)
    }

    pub async fn solutions(&self) -> Result<Rows<Solution>> {
        let query = [
            (
                "$select",
                "solutionid,uniquename,friendlyname,version,ismanaged,installedon",
            ),
            // The others are parts of the platform's own workings.
            ("$filter", "isvisible eq true"),
            ("$orderby", "uniquename"),
        ];
        let mut listing = self.all(&SOLUTIONS, &query).await?;
        let rows = Self::once(listing.read(Solution::read)?, |row| &row.id);
        let covers = "the solutions that a person can see in the portal and that your security \
                      roles let you read";
        let outcome = Self::outcome(&listing, covers);
        Ok(Rows { rows, outcome })
    }

    /// By its id, its unique name, or the title that the portal shows, exactly.
    pub async fn solution(&self, wanted: &str) -> Result<Solution> {
        let Rows { rows, outcome } = self.solutions().await?;
        let id = Guid::parse(wanted);
        // No two have one unique name, in whatever letters.
        let own =
            |one: &&Solution| Some(&one.id) == id.as_ref() || one.name.eq_ignore_ascii_case(wanted);
        if let Some(found) = rows.iter().find(own) {
            return Ok(found.clone());
        }
        let titled: Vec<&Solution> = rows
            .iter()
            .filter(|one| one.title.as_deref() == Some(wanted))
            .collect();
        if titled.len() > 1 {
            let names: Vec<&str> = titled.iter().map(|one| &*one.name).collect();
            return Err(PaflowError::message(format!(
                "several solutions have that title; give one of these: {}",
                names.join(", ")
            )));
        }
        if !outcome.complete {
            return Err(PaflowError::message(
                "the list of solutions could not be read to its end, so nothing in it proves \
                 which one is meant",
            ));
        }
        titled.first().copied().cloned().ok_or_else(|| {
            PaflowError::message(
                "there is no such solution here, or it is hidden from this account; 'paflow \
                 solution list' shows those that are not",
            )
        })
    }

    /// The flows that `solution` has as its parts (R-33). The column
    /// `solutionid` of a flow says something else. A part whose row cannot be
    /// read may be a flow, so it is counted as unresolved.
    pub async fn flows(&self, solution: &Solution) -> Result<Rows<Flow>> {
        let filter = format!(
            "componenttype eq {WORKFLOW} and _solutionid_value eq {}",
            solution.id.as_str()
        );
        let query = [("$select", "objectid"), ("$filter", &*filter)];
        let mut parts = self.all(&SOLUTION_COMPONENTS, &query).await?;
        let mut seen = HashSet::new();
        let mut ids = parts.read(|record| id(record, "objectid"))?;
        ids.retain(|id| seen.insert(id.clone()));
        let (rows, missing) = self.flows_of(&mut parts, &ids).await?;
        let missing = missing.len();
        let covers = "the flows that this solution has as its parts and that your security roles \
                      let you read";
        let mut outcome = Self::outcome(&parts, covers);
        for source in outcome.sources.values_mut() {
            source.items = Some(rows.len() as u64);
        }
        if missing > 0 {
            // Which of them are flows, nobody can tell from here.
            outcome = outcome.unresolved(missing as u64);
            outcome.complete = false;
        }
        Ok(Rows { rows, outcome })
    }

    /// The flows among these rows of the `workflow` table, by name, and which
    /// of the ids this account was shown nothing for. What was not read to its
    /// end is told in `parts`, and is in neither.
    async fn flows_of(&self, parts: &mut Listing, ids: &[Guid]) -> Result<(Vec<Flow>, Vec<Guid>)> {
        let transport = &self.session.transport;
        let mut found = HashSet::new();
        let (mut seen, mut twice) = (HashSet::new(), false);
        let mut rows = Vec::new();
        let mut asked: Vec<&Guid> = Vec::new();
        for chunk in ids.chunks(CHUNK) {
            let each: Vec<String> = chunk
                .iter()
                .map(|id| format!("workflowid eq {}", id.as_str()))
                .collect();
            let filter = each.join(" or ");
            let listing = flow::workflows(transport, self.host.clone(), &filter, None).await;
            let mut listing = Self::or_stopped(parts, listing)?;
            let read = listing.read(|record| {
                let id = id(record, "workflowid")?;
                if !chunk.contains(&id) {
                    return Err(PaflowError::message(
                        "Dataverse answered with another row than the ones asked for",
                    ));
                }
                // One without its kind could be a flow.
                let has_kind = record["category"].is_i64() && record["type"].is_i64();
                // A solution can hold classic workflows and business rules too.
                let is_flow = has_kind && flow::is_cloud_flow(record);
                let flow = is_flow.then(|| flow::cloud_flow(record)).transpose()?;
                Ok((id, has_kind, flow))
            });
            let read = read.unwrap_or_default();
            if parts.stopped.is_none() {
                parts.stopped.clone_from(&listing.stopped);
            }
            for (id, has_kind, flow) in read {
                // Two need not agree, on who owns it for one.
                twice |= !seen.insert(id.clone());
                if has_kind && found.insert(id) {
                    rows.extend(flow);
                }
            }
            // Of a list that was cut, nobody knows what the rest would show.
            if listing.stopped.is_none() {
                asked.extend(chunk);
            }
        }
        rows.sort_by(|one, other| one.name.cmp(&other.name));
        let missing = asked.into_iter().filter(|id| !found.contains(*id));
        let missing = missing.cloned().collect();
        if twice && parts.stopped.is_none() {
            parts.stopped = Some("Dataverse gave one row twice".to_owned());
        }
        Ok((rows, missing))
    }

    /// What uses a variable or a connection reference. `kind` is its type as a
    /// part of a solution, and `own` that of its own value, which does not count.
    pub async fn dependents(&self, of: &Guid, kind: u32, own: Option<u64>) -> Result<Dependents> {
        let incomplete = |why: &str| {
            PaflowError::NotSent(format!("Dataverse did not say in full what uses it: {why}"))
        };
        let asked = kind;
        let kind = kind.to_string();
        let query = [("@id", of.as_str()), ("@type", &*kind)];
        let mut listing = self.all(&DEPENDENTS, &query).await?;
        let rows = listing.read(|record| {
            let about = record["requiredcomponenttype"].as_u64() == Some(u64::from(asked));
            if !about || id(record, "requiredcomponentobjectid")? != *of {
                return Err(PaflowError::message(
                    "Dataverse answered with what uses something else",
                ));
            }
            let kind = record["dependentcomponenttype"].as_u64();
            let kind = kind.ok_or_else(|| {
                PaflowError::message("Dataverse did not say what kind of thing uses it")
            })?;
            Ok((kind, id(record, "dependentcomponentobjectid")?))
        })?;
        if let Some(why) = &listing.stopped {
            return Err(incomplete(why));
        }
        let rows: BTreeSet<(u64, String)> = rows
            .into_iter()
            .filter(|(kind, _)| Some(*kind) != own)
            .map(|(kind, id)| (kind, id.as_str().to_owned()))
            .collect();
        let is_flow = |kind: u64| kind == u64::from(WORKFLOW);
        let ids: Vec<Guid> = rows
            .iter()
            .filter(|(kind, _)| is_flow(*kind))
            .filter_map(|(_, id)| Guid::parse(id))
            .collect();
        let mut parts = Listing::default();
        let (flows, hidden) = self.flows_of(&mut parts, &ids).await?;
        if let Some(why) = &parts.stopped {
            return Err(incomplete(why));
        }
        let mut others = BTreeMap::new();
        // Classic workflows are in the table of the flows.
        let classic = ids.len() - flows.len() - hidden.len();
        if classic > 0 {
            others.insert(u64::from(WORKFLOW), classic);
        }
        for (kind, _) in rows.iter().filter(|(kind, _)| !is_flow(*kind)) {
            *others.entry(*kind).or_default() += 1;
        }
        Ok(Dependents {
            flows,
            hidden,
            others,
            all: rows,
        })
    }

    /// The type of a connection reference as a part of a solution, here.
    pub async fn reference_type(&self) -> Result<u32> {
        let query = [
            ("$select", "name,solutioncomponenttype"),
            ("$filter", "name eq 'connectionreference'"),
        ];
        let listing = self.all(&COMPONENT_TYPES, &query).await?;
        let kind = match (&listing.rows[..], &listing.stopped) {
            ([one], None) if one["name"] == "connectionreference" => {
                one["solutioncomponenttype"].as_u64()
            }
            _ => None,
        };
        kind.and_then(|kind| u32::try_from(kind).ok())
            .ok_or_else(|| {
                PaflowError::NotSent(
                    "Dataverse did not say how to ask what uses a connection reference".to_owned(),
                )
            })
    }

    /// One connection reference, by its name, and its version.
    pub async fn reference(&self, name: &str) -> Result<(ConnectionReference, String)> {
        let filter = format!(
            "connectionreferencelogicalname eq {}",
            ODataLiteral::new(name)
        );
        let query = [("$select", REFERENCE_COLUMNS), ("$filter", &*filter)];
        let mut listing = self.all(&CONNECTION_REFERENCES, &query).await?;
        let rows = listing.read(|record| {
            let tag = text(record, "@odata.etag").filter(|tag| is_one_version(tag));
            let tag = tag.ok_or_else(|| {
                PaflowError::message(
                    "Dataverse did not say which version of the reference it holds",
                )
            })?;
            Ok((ConnectionReference::read(record)?, tag))
        })?;
        let certain = listing.stopped.is_none() && rows.len() <= 1;
        match rows.into_iter().next() {
            Some(one) if certain && one.0.name.eq_ignore_ascii_case(name) => Ok(one),
            None if certain => Err(PaflowError::NotSent(format!(
                "no connection reference named \"{name}\" is there that this account may read. \
                 'paflow connref list' shows the names"
            ))),
            _ => Err(PaflowError::NotSent(
                "Dataverse did not give one reference of that name in a way that is certain"
                    .to_owned(),
            )),
        }
    }

    /// One variable, by its name, and the row that holds what this environment
    /// has set for it.
    pub async fn variable(&self, name: &str) -> Result<(Variable, Option<SetValue>)> {
        let several = |what: &str| {
            Err(PaflowError::NotSent(format!(
                "Dataverse did not give {what} in a way that is certain"
            )))
        };
        let filter = format!("schemaname eq {}", ODataLiteral::new(name));
        let query = [("$select", VARIABLE_COLUMNS), ("$filter", &*filter)];
        let mut listing = self.all(&VARIABLES, &query).await?;
        let rows = listing.read(Variable::read)?;
        if listing.stopped.is_some() || rows.len() > 1 {
            return several("one variable of that name");
        }
        let Some(mut variable) = rows.into_iter().next() else {
            return Err(PaflowError::NotSent(format!(
                "no environment variable named \"{name}\" is there that this account may read. \
                 'paflow envvar list' shows the names"
            )));
        };
        if !variable.name.eq_ignore_ascii_case(name) {
            return several("the variable of that name");
        }
        let of = "_environmentvariabledefinitionid_value";
        let select = format!("environmentvariablevalueid,value,{of}");
        let filter = format!("{of} eq {}", variable.id.as_str());
        let query = [("$select", &*select), ("$filter", &*filter)];
        let mut listing = self.all(&VARIABLE_VALUES, &query).await?;
        let rows = listing.read(|record| {
            if id(record, of)? != variable.id {
                return Err(PaflowError::message(
                    "Dataverse answered with the value of another variable",
                ));
            }
            let tag = text(record, "@odata.etag");
            let tag = tag.ok_or_else(|| {
                PaflowError::message("Dataverse did not say which version of the value it holds")
            })?;
            if !is_one_version(&tag) {
                return Err(PaflowError::message(
                    "Dataverse gave a version of the value that names no single one",
                ));
            }
            let value = match record.get("value") {
                Some(Value::Null) => None,
                Some(Value::String(value)) => Some(value.clone()),
                _ => {
                    return Err(PaflowError::message(
                        "Dataverse did not say what the value of the variable is",
                    ))
                }
            };
            Ok((id(record, "environmentvariablevalueid")?, tag, value))
        })?;
        if listing.stopped.is_some() || rows.len() > 1 {
            return several("the value of the variable");
        }
        let set = rows.into_iter().next().map(|(id, tag, value)| {
            variable.value = value;
            SetValue { id, tag }
        });
        Ok((variable, set))
    }

    /// The owner of a flow and whomever it is shared with. A name that cannot be
    /// read is left out, and the source says so.
    pub async fn principals(
        &self,
        flow: &WorkflowId,
        owner: Option<Guid>,
    ) -> Result<(Vec<Principal>, Source)> {
        let transport = &self.session.transport;
        let target = json!({ "@odata.id": format!("workflows({})", flow.as_str()) }).to_string();
        let query = [("@flow", &*target)];
        let resource = Resource::Dataverse(self.host.clone());
        let request = Request::new(transport.cloud(), &FLOW_SHARES, resource, &[], &query)?;
        let told = transport.get(&request).await.and_then(|told| {
            let shares = told["PrincipalAccesses"].as_array().cloned();
            let rows = shares.ok_or_else(|| {
                PaflowError::message("Dataverse did not say with whom the flow is shared")
            })?;
            Ok(Listing {
                rows,
                pages: 1,
                ..Listing::default()
            })
        });
        // The owner is known already, and stays known.
        if owner.is_none() {
            if let Err(error) = told {
                return Err(error);
            }
        }
        let mut parts = Listing::default();
        let shares = Self::or_stopped(&mut parts, told)?.rows;
        if owner.is_none() {
            parts.stopped = Some("Dataverse did not say who owns the flow".to_owned());
        }
        let mut all: Vec<Principal> = Vec::new();
        let one = |id: Guid, owner: bool, access: Vec<String>| Principal {
            id,
            kind: None,
            name: None,
            entra: None,
            disabled: None,
            owner,
            access,
        };
        all.extend(owner.map(|id| one(id, true, Vec::new())));
        for share in &shares {
            let principal = &share["Principal"];
            let id = ["ownerid", "systemuserid", "teamid"]
                .iter()
                .find_map(|column| id(principal, column).ok());
            let Some(id) = id else {
                parts.stopped = Some("Dataverse sent a share without its principal".to_owned());
                continue;
            };
            let access = share["AccessMask"].as_str().unwrap_or_else(|| {
                parts.stopped = Some("Dataverse sent a share without its rights".to_owned());
                ""
            });
            let access = access.split(',').map(str::trim);
            let access: Vec<String> = access
                .filter(|one| !one.is_empty())
                .map(str::to_owned)
                .collect();
            match all.iter_mut().find(|known| known.id == id) {
                Some(known) => {
                    for right in access {
                        if !known.access.contains(&right) {
                            known.access.push(right);
                        }
                    }
                }
                None => all.push(one(id, false, access)),
            }
        }
        for (route, column, select) in [
            (
                &USERS,
                "systemuserid",
                "systemuserid,fullname,isdisabled,applicationid,azureactivedirectoryobjectid",
            ),
            (&TEAMS, "teamid", "teamid,name,azureactivedirectoryobjectid"),
        ] {
            let open: Vec<Guid> = all
                .iter()
                .filter(|one| one.kind.is_none())
                .map(|one| one.id.clone())
                .collect();
            for chunk in open.chunks(CHUNK) {
                let each: Vec<String> = chunk
                    .iter()
                    .map(|id| format!("{column} eq {}", id.as_str()))
                    .collect();
                let filter = each.join(" or ");
                let query = [("$select", select), ("$filter", &*filter)];
                let listing = self.all(route, &query).await;
                let named = Self::or_stopped(&mut parts, listing)?;
                for record in &named.rows {
                    let Ok(id) = id(record, column) else {
                        parts.stopped = Some("Dataverse sent a name without its id".to_owned());
                        continue;
                    };
                    let Some(known) = all.iter_mut().find(|one| one.id == id) else {
                        continue;
                    };
                    known.kind = Some(match (column, text(record, "applicationid").is_some()) {
                        ("teamid", _) => "Team",
                        (_, true) => "Application",
                        _ => "User",
                    });
                    known.name = text(record, "fullname").or_else(|| text(record, "name"));
                    known.entra = text(record, "azureactivedirectoryobjectid");
                    known.disabled = record["isdisabled"].as_bool();
                }
            }
        }
        // Without a name nobody can tell whether it is somebody whom the flow
        // service told of too.
        let nameless = all.iter().filter(|one| one.kind.is_none()).count();
        if nameless > 0 && parts.stopped.is_none() {
            parts.stopped = Some(format!(
                "Dataverse does not show who {nameless} of them are"
            ));
        }
        let mut source =
            parts.source("the owner in Dataverse, and whom the flow is shared with there");
        source.items = Some(all.len() as u64);
        Ok((all, source))
    }

    /// The name of each of these people, by their id in Entra in small letters, and
    /// whether the account is disabled. Whom Dataverse does not know, or knows
    /// twice, is left out. With it comes why the reading broke off, if it did.
    pub async fn people(&self, ids: &[Guid]) -> Result<(HashMap<String, Known>, Option<String>)> {
        let mut known = HashMap::new();
        for (at, chunk) in ids.chunks(CHUNK).enumerate() {
            match self.some_people(chunk).await {
                Ok(Ok(some)) => known.extend(some),
                Ok(Err(why)) => return Ok((known, Some(why))),
                Err(error) if at > 0 && error.metadata().0 != "Interrupted" => {
                    return Ok((known, Some(error.to_string())));
                }
                Err(error) => return Err(error),
            }
        }
        Ok((known, None))
    }

    /// Of a list that broke off nobody is told: the rest could have named somebody
    /// twice. Then there is only why it did.
    async fn some_people(
        &self,
        ids: &[Guid],
    ) -> Result<std::result::Result<HashMap<String, Known>, String>> {
        let each: Vec<String> = ids
            .iter()
            .map(|id| format!("azureactivedirectoryobjectid eq {}", id.as_str()))
            .collect();
        let filter = each.join(" or ");
        let columns = "systemuserid,fullname,isdisabled,azureactivedirectoryobjectid";
        let query = [("$select", columns), ("$filter", &*filter)];
        let listing = self.all(&USERS, &query).await?;
        if let Some(why) = listing.stopped {
            return Ok(Err(why));
        }
        let mut found: HashMap<String, Option<Known>> = HashMap::new();
        // One page can repeat a row of another (R-15).
        let mut seen = HashSet::new();
        for record in &listing.rows {
            let Some(entra) = text(record, "azureactivedirectoryobjectid") else {
                continue;
            };
            if !ids
                .iter()
                .any(|id| id.as_str().eq_ignore_ascii_case(&entra))
            {
                return Err(PaflowError::message(
                    "Dataverse named somebody who was not asked for",
                ));
            }
            if !seen.insert(id(record, "systemuserid")?) {
                continue;
            }
            let known = Known {
                name: text(record, "fullname"),
                disabled: record["isdisabled"].as_bool(),
            };
            found
                .entry(entra.to_ascii_lowercase())
                .and_modify(|twice| *twice = None)
                .or_insert(Some(known));
        }
        let once = |(id, known): (String, Option<Known>)| Some((id, known?));
        Ok(Ok(found.into_iter().filter_map(once).collect()))
    }

    /// The person whom Entra gives this id, as this organisation knows them.
    pub async fn person(&self, entra: &Guid) -> Result<Option<Principal>> {
        let filter = format!("azureactivedirectoryobjectid eq {}", entra.as_str());
        let query = [
            (
                "$select",
                "systemuserid,fullname,isdisabled,applicationid,azureactivedirectoryobjectid",
            ),
            ("$filter", &*filter),
        ];
        let listing = self.all(&USERS, &query).await?;
        if let Some(why) = &listing.stopped {
            return Err(PaflowError::NotSent(format!(
                "Dataverse did not say in full who has that id: {why}"
            )));
        }
        let [record] = &listing.rows[..] else {
            if listing.rows.is_empty() {
                return Ok(None);
            }
            return Err(PaflowError::NotSent(
                "Dataverse knows several users with that id".to_owned(),
            ));
        };
        let same = text(record, "azureactivedirectoryobjectid");
        if !same.is_some_and(|id| id.eq_ignore_ascii_case(entra.as_str())) {
            return Err(PaflowError::NotSent(
                "Dataverse answered with another user than the one asked for".to_owned(),
            ));
        }
        if text(record, "applicationid").is_some() {
            return Err(PaflowError::NotSent(
                "that is an application, and the service does not share a flow with one".to_owned(),
            ));
        }
        Ok(Some(Principal {
            id: id(record, "systemuserid")?,
            kind: Some("User"),
            name: text(record, "fullname"),
            entra: Some(entra.as_str().to_owned()),
            disabled: record["isdisabled"].as_bool(),
            owner: false,
            access: Vec::new(),
        }))
    }

    pub async fn references(&self) -> Result<Rows<ConnectionReference>> {
        let query = [
            ("$select", REFERENCE_COLUMNS),
            ("$orderby", "connectionreferencelogicalname"),
        ];
        let mut listing = self.all(&CONNECTION_REFERENCES, &query).await?;
        let rows = Self::once(listing.read(ConnectionReference::read)?, |row| &row.id);
        let covers = "the connection references that your security roles let you read";
        let outcome = Self::outcome(&listing, covers);
        Ok(Rows { rows, outcome })
    }

    /// The definitions, each with what this environment set for it.
    pub async fn variables(&self) -> Result<Rows<Variable>> {
        let query = [("$select", VARIABLE_COLUMNS), ("$orderby", "schemaname")];
        let mut listing = self.all(&VARIABLES, &query).await?;
        let mut rows = Self::once(listing.read(Variable::read)?, |row| &row.id);
        let query = [("$select", "value,_environmentvariabledefinitionid_value")];
        let values = self.all(&VARIABLE_VALUES, &query).await;
        let mut values = Self::or_stopped(&mut listing, values)?;
        let set = values.read(|record| {
            let of = id(record, "_environmentvariabledefinitionid_value")?;
            Ok((of, text(record, "value")))
        })?;
        let mut set: HashMap<Guid, Option<String>> = set.into_iter().collect();
        for row in &mut rows {
            row.value = set.remove(&row.id).flatten();
            row.known = values.stopped.is_none();
        }
        if listing.stopped.is_none() {
            listing.stopped = values.stopped;
        }
        let covers = "the environment variables that your security roles let you read";
        let outcome = Self::outcome(&listing, covers);
        Ok(Rows { rows, outcome })
    }
}
