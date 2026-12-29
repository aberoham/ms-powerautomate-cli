//! `doctor --probe`: a fixed set of reads whose answers are printed as shapes
//! (`docs/SPEC.md` section 3.5). Nothing that belongs to the tenant is in a
//! finding: no name, id, address or count. So a finding can be shown to others.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::{json, Value};
use url::Url;

use crate::capability::Need;
use crate::commands::Session;
use crate::credential::ResourceName;
use crate::environment::OrgBinding;
use crate::error::{PaflowError, Result};
use crate::flow::{self, Place};
use crate::http::Listing;
use crate::ids::{FlowRef, RunId};
use crate::routes::{
    Request, Route, FLOWS, FLOW_ENVIRONMENT, FLOW_RUNS, PLATFORM_ENVIRONMENT, PLATFORM_FLOWS,
    PLATFORM_RUNS, RUNS, RUN_ACTIONS, WORKFLOW, WORKFLOWS, WORKFLOW_TABLE,
};
use crate::token::Resource;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Probe {
    /// Whether one list of the flow service holds what two hold.
    FlowListVariants,
    /// Which ids of the flow service equal which of Dataverse.
    FlowLinkFields,
    /// Which types of row cloud flows have.
    WorkflowKinds,
    /// Whether rows of flows can be changed on a condition.
    WorkflowEtag,
    /// The keys in the stored definition of --flow.
    ClientdataShape,
    /// What the Power Platform API gives of a flow, and of how many.
    PpapiFlows,
    /// What the two services give of an environment.
    EnvironmentRecord,
    /// What the flow service gives of the runs of --flow.
    RunShape,
    /// What it gives of the actions of --run.
    ActionShape,
    /// On which hosts the content of --run is.
    ContentLinkHosts,
    /// What Dataverse's copy of the runs of --flow has.
    FlowrunShape,
    /// What the Power Platform API gives of that copy.
    PpapiRuns,
}

impl Probe {
    /// Whether it looks at one flow, and at one run of it.
    pub fn wants(self) -> (bool, bool) {
        match self {
            Self::ClientdataShape | Self::RunShape | Self::FlowrunShape | Self::PpapiRuns => {
                (true, false)
            }
            Self::ActionShape | Self::ContentLinkHosts => (true, true),
            _ => (false, false),
        }
    }

    /// `organisation` is whether the target is `org:<host>`.
    pub fn need(self, organisation: bool) -> Need {
        use ResourceName::{Dataverse, FlowService, PowerPlatformApi};
        const ENVIRONMENTS: &[ResourceName] = &[PowerPlatformApi, FlowService];
        Need::All(match self {
            // Their target is no environment, so none is looked up.
            Self::WorkflowKinds
            | Self::WorkflowEtag
            | Self::ClientdataShape
            | Self::FlowrunShape
                if organisation =>
            {
                &[&[Dataverse]]
            }
            Self::FlowListVariants
            | Self::RunShape
            | Self::ActionShape
            | Self::ContentLinkHosts => &[ENVIRONMENTS, &[FlowService]],
            Self::FlowLinkFields => &[ENVIRONMENTS, &[FlowService], &[Dataverse]],
            Self::WorkflowKinds
            | Self::WorkflowEtag
            | Self::ClientdataShape
            | Self::FlowrunShape => &[ENVIRONMENTS, &[Dataverse]],
            // The comparison with Dataverse can be left out.
            Self::PpapiFlows | Self::PpapiRuns => &[ENVIRONMENTS, &[PowerPlatformApi]],
            Self::EnvironmentRecord => &[ENVIRONMENTS, &[FlowService], &[PowerPlatformApi]],
        })
    }
}

/// What was looked at, and its shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub about: &'static str,
    pub lines: Vec<String>,
}

impl Finding {
    pub fn document(&self) -> Value {
        json!({ "about": self.about, "found": self.lines })
    }
}

/// `none`, `one` or `several`, and never a count.
fn quantity(count: usize) -> &'static str {
    match count {
        0 => "none",
        1 => "one",
        _ => "several",
    }
}

/// Their children have names that a maker chose.
const NAMED_BY_MAKERS: &[&str] = &[
    "actions",
    "triggers",
    "parameters",
    "connectionReferences",
    "cases",
    "staticResults",
    "authorizedUsers",
];

/// What a maker wrote, down to the last key.
const WRITTEN_BY_MAKERS: &[&str] = &[
    "inputs",
    "outputs",
    "metadata",
    "schema",
    "triggerSchema",
    "expression",
    "runAfter",
    "defaultValue",
    "allowedValues",
    "value",
    "error",
    "trackedProperties",
    "tags",
];

/// Fields whose words the service defines.
const VOCABULARY: &[&str] = &[
    "state",
    "type",
    "kind",
    "statecode",
    "statuscode",
    "category",
    "modernflowtype",
    "stateCode",
    "statusCode",
    "modernFlowType",
    "componentState",
    "sharingType",
    "provisioningMethod",
    "installationStatus",
    "userType",
    "flowSuspensionReason",
    "schemaVersion",
    "databaseType",
    "environmentSku",
    "status",
    "actionType",
    "triggertype",
    "triggerType",
];

/// The keys of a stored definition that this tool knows (Docs). Any other could
/// be a maker's, wherever it stands, and is not printed.
const OF_DEFINITIONS: &[&str] = &[
    "$schema",
    "actions",
    "allowedValues",
    "api",
    "apiName",
    "authentication",
    "cases",
    "conditions",
    "connection",
    "connectionName",
    "connectionReferenceLogicalName",
    "connectionReferences",
    "contentVersion",
    "default",
    "defaultValue",
    "definition",
    "description",
    "else",
    "expression",
    "foreach",
    "host",
    "id",
    "impersonation",
    "inputs",
    "kind",
    "limit",
    "metadata",
    "name",
    "operationMetadataId",
    "operationOptions",
    "outputs",
    "parameterReferences",
    "parameters",
    "properties",
    "recurrence",
    "runAfter",
    "runtimeConfiguration",
    "runtimeSource",
    "schema",
    "schemaVersion",
    "source",
    "splitOn",
    "state",
    "staticResults",
    "templateName",
    "tier",
    "trackedProperties",
    "triggers",
    "type",
];

/// A key of the service's own looks like one. Anything else is not printed.
fn key(name: &str) -> &str {
    let letters = name.chars().filter(char::is_ascii_alphabetic).count();
    let digits = name.chars().filter(char::is_ascii_digit).count();
    // `@odata.etag`, and no address of a person.
    let plain = name
        .strip_prefix("@odata")
        .unwrap_or(name)
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.'));
    match plain && letters > 0 && digits <= 2 && name.len() <= 60 {
        true => name,
        false => "<key>",
    }
}

/// A word such as `Started` or `Microsoft.Flow/flows`, or a small number.
fn word(value: &Value) -> Option<String> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .filter(|number| (-1..=10_000).contains(number))
            .map(|number| number.to_string()),
        Value::String(text) => {
            let digits = text.chars().filter(char::is_ascii_digit).count();
            let plain = text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.'));
            (plain && !text.is_empty() && digits <= 4 && text.len() <= 60).then(|| text.clone())
        }
        _ => None,
    }
}

#[derive(Debug, Default)]
struct Seen {
    kinds: BTreeSet<&'static str>,
    words: BTreeSet<String>,
    times: usize,
    /// How often it was an object, which its fields are counted against.
    objects: usize,
}

/// The fields of some JSON, by path: their types, and whether each was always
/// there.
#[derive(Debug, Default)]
struct Shape {
    fields: BTreeMap<String, Seen>,
    /// It is a definition, so a key that is not known ends the walk.
    definition: bool,
}

impl Shape {
    fn of_definition(value: &Value) -> Self {
        let mut shape = Self {
            definition: true,
            ..Self::default()
        };
        shape.walk(value, "", "");
        shape
    }

    fn of<'a>(values: impl IntoIterator<Item = &'a Value>) -> Self {
        let mut shape = Self::default();
        for value in values {
            shape.walk(value, "", "");
        }
        shape
    }

    fn walk(&mut self, value: &Value, path: &str, name: &str) {
        let seen = self.fields.entry(path.to_owned()).or_default();
        seen.times += 1;
        seen.objects += usize::from(value.is_object());
        seen.kinds.insert(match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(text) if text.is_empty() => "empty string",
            Value::String(_) => "string",
            Value::Array(items) => match quantity(items.len()) {
                "none" => "array of none",
                "one" => "array of one",
                _ => "array of several",
            },
            Value::Object(_) => "object",
        });
        if VOCABULARY.contains(&name) {
            seen.words.extend(word(value));
        }
        if WRITTEN_BY_MAKERS.contains(&name) {
            return;
        }
        match value {
            Value::Array(items) => {
                for item in items {
                    self.walk(item, &format!("{path}[]"), "");
                }
            }
            Value::Object(fields) => {
                for (field, value) in fields {
                    // A maker can call an action `state`, or `inputs`.
                    let chosen = NAMED_BY_MAKERS.contains(&name);
                    let unknown = self.definition && !OF_DEFINITIONS.contains(&field.as_str());
                    if unknown && !chosen {
                        let below = format!("{path}.<another key>");
                        self.fields
                            .entry(below)
                            .or_default()
                            .kinds
                            .insert("not shown");
                        continue;
                    }
                    let shown = if chosen { "<key>" } else { key(field) };
                    let below = match path {
                        "" => shown.to_owned(),
                        path => format!("{path}.{shown}"),
                    };
                    let known = if shown == "<key>" { "" } else { shown };
                    self.walk(value, &below, known);
                }
            }
            _ => {}
        }
    }

    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (path, seen) in &self.fields {
            // A key such as `@odata.etag` has a dot of its own.
            let objects = path
                .rmatch_indices('.')
                .map(|(at, _)| &path[..at])
                .chain([""])
                .find_map(|parent| self.fields.get(parent))
                .map_or(0, |parent| parent.objects);
            let mut line = format!(
                "{}: {}",
                if path.is_empty() { "<record>" } else { path },
                Vec::from_iter(seen.kinds.iter().copied()).join(" or ")
            );
            if !path.is_empty()
                && !path.ends_with("<key>")
                && !path.ends_with("[]")
                && seen.times < objects
            {
                line.push_str(", not always there");
            }
            if !seen.words.is_empty() {
                let words = Vec::from_iter(seen.words.iter().cloned());
                line.push_str(&format!(" ({})", words.join(", ")));
            }
            lines.push(line);
        }
        lines
    }
}

/// How two sets of ids compare: `equal`, `subset` or `differs`.
fn compare(left: &Option<HashSet<String>>, right: &Option<HashSet<String>>) -> &'static str {
    let (Some(left), Some(right)) = (left, right) else {
        return "not known, because a record has no id";
    };
    if left == right {
        "equal"
    } else if left.is_subset(right) || right.is_subset(left) {
        "subset"
    } else {
        "differs"
    }
}

/// The id of each row, or `None` when one row has none.
fn ids(rows: &[Value], pointer: &str) -> Option<HashSet<String>> {
    rows.iter()
        .map(|row| Some(row.pointer(pointer)?.as_str()?.to_ascii_lowercase()))
        .collect()
}

/// A failed read is a finding too: its kind, its status and the service's code.
pub fn failed(error: &PaflowError) -> String {
    let (kind, status) = error.metadata();
    match error.api() {
        Some(api) if !api.code.is_empty() => {
            format!("failed: {kind}, HTTP {status}, {}", key(&api.code))
        }
        _ => format!("failed: {kind}, HTTP {status}"),
    }
}

fn found(about: &'static str, lines: Result<Vec<String>>) -> Finding {
    let lines = lines.unwrap_or_else(|error| vec![failed(&error)]);
    Finding { about, lines }
}

/// Lists and records for one probe.
struct Reader<'a> {
    session: &'a Session,
    place: &'a Place,
}

impl Reader<'_> {
    fn environment(&self) -> Result<&str> {
        let environment = self.place.environment.as_ref();
        environment
            .map(|environment| environment.id.as_str())
            .ok_or_else(|| PaflowError::message("this probe needs an environment, not org:<host>"))
    }

    async fn organisation(&self) -> Result<OrgBinding> {
        self.place.organisation(&self.session.transport).await
    }

    async fn list(
        &self,
        route: &'static Route,
        resource: Resource,
        ids: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Listing> {
        let transport = &self.session.transport;
        let request = Request::new(transport.cloud(), route, resource, ids, query)?;
        let listing = transport.list(&request, None, None).await?;
        match listing.stopped {
            // Half a list compares as nothing.
            Some(_) => Err(PaflowError::message("a list did not end")),
            None => Ok(listing),
        }
    }

    async fn get(
        &self,
        route: &'static Route,
        resource: Resource,
        ids: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Value> {
        let transport = &self.session.transport;
        let request = Request::new(transport.cloud(), route, resource, ids, query)?;
        transport.get(&request).await
    }

    async fn flows(&self, query: &[(&str, &str)]) -> Result<Listing> {
        let id = self.environment()?;
        self.list(&FLOWS, Resource::FlowService, &[id], query).await
    }

    async fn rows(&self, columns: &str) -> Result<Listing> {
        let resource = Resource::Dataverse(self.organisation().await?.host);
        let query = [("$select", columns), ("$filter", "category eq 5")];
        self.list(&WORKFLOWS, resource, &[], &query).await
    }

    async fn variants(&self) -> Result<Vec<String>> {
        const WITH: (&str, &str) = ("include", "includeSolutionCloudFlows");
        const PERSONAL: (&str, &str) = ("$filter", "search('personal')");
        const SHARED: (&str, &str) = ("$filter", "search('team')");
        let of = |listing: Listing| ids(&listing.rows, "/name");
        let plain = of(self.flows(&[]).await?);
        let included = of(self.flows(&[WITH]).await?);
        let personal = of(self.flows(&[WITH, PERSONAL]).await?);
        let shared = of(self.flows(&[WITH, SHARED]).await?);
        let both = match (&personal, &shared) {
            (Some(personal), Some(shared)) => Some(personal.union(shared).cloned().collect()),
            _ => None,
        };
        let quantity = |ids: &Option<HashSet<String>>| match ids {
            Some(ids) => quantity(ids.len()),
            None => "a record without an id",
        };
        Ok(vec![
            format!("plain list: {}", quantity(&plain)),
            format!("personal list: {}", quantity(&personal)),
            format!("shared list: {}", quantity(&shared)),
            format!(
                "plain against plain with solution flows: {}",
                compare(&plain, &included)
            ),
            format!(
                "plain against personal and shared: {}",
                compare(&plain, &both)
            ),
        ])
    }

    async fn links(&self) -> Result<Vec<String>> {
        let flows = self.flows(&[]).await?;
        let rows = self.rows("workflowid,workflowidunique,resourceid").await?;
        let mut results: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for flow in &flows.rows {
            let link = flow.pointer("/properties/workflowEntityId");
            let stated = link.and_then(Value::as_str).is_some();
            let states = if stated { "stated" } else { "not stated" };
            results
                .entry("workflowEntityId".to_owned())
                .or_default()
                .insert(states);
            let row = rows
                .rows
                .iter()
                .find(|row| stated && same(link, row.get("workflowid")));
            let there = if row.is_some() { "found" } else { "not found" };
            results
                .entry("the row it states".to_owned())
                .or_default()
                .insert(there);
            let Some(row) = row else { continue };
            for (name, value) in [
                ("name", flow.get("name")),
                (
                    "workflowUniqueId",
                    flow.pointer("/properties/workflowUniqueId"),
                ),
            ] {
                for column in ["workflowid", "workflowidunique", "resourceid"] {
                    let value = value.filter(|value| !value.is_null());
                    let other = row.get(column).filter(|value| !value.is_null());
                    let result = match (value, other) {
                        (None, _) | (_, None) => "one is missing",
                        _ if same(value, other) => "equal",
                        _ => "differs",
                    };
                    let pair = format!("{name} against {column}");
                    results.entry(pair).or_default().insert(result);
                }
            }
        }
        let mut lines = vec![format!("flows: {}", quantity(flows.rows.len()))];
        for (pair, found) in results {
            lines.push(format!("{pair}: {}", Vec::from_iter(found).join(" or ")));
        }
        Ok(lines)
    }

    async fn kinds(&self) -> Result<Vec<String>> {
        let rows = self.rows("type,modernflowtype,statecode").await?.rows;
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for row in &rows {
            let shown = |name: &str| word(&row[name]).unwrap_or_else(|| "missing".to_owned());
            let kind = format!(
                "type {}, modernflowtype {}, statecode {}",
                shown("type"),
                shown("modernflowtype"),
                shown("statecode")
            );
            *counts.entry(kind).or_default() += 1;
        }
        let lines = counts
            .iter()
            .map(|(kind, count)| format!("{kind}: {}", quantity(*count)));
        Ok(std::iter::once(format!("rows: {}", quantity(rows.len())))
            .chain(lines)
            .collect())
    }

    async fn etag(&self) -> Result<Vec<String>> {
        let resource = Resource::Dataverse(self.organisation().await?.host);
        let query = [("$select", "LogicalName,IsOptimisticConcurrencyEnabled")];
        let table = self.get(&WORKFLOW_TABLE, resource, &[], &query).await?;
        let enabled = match table["IsOptimisticConcurrencyEnabled"].as_bool() {
            Some(true) => "true",
            Some(false) => "false",
            None => "missing",
        };
        let rows = self.rows("workflowid").await?.rows;
        let with = rows
            .iter()
            .filter(|row| row["@odata.etag"].is_string())
            .count();
        let tags = match with {
            0 => "none",
            with if with == rows.len() => "all",
            _ => "some",
        };
        Ok(vec![
            format!("IsOptimisticConcurrencyEnabled: {enabled}"),
            format!("rows with @odata.etag: {tags}"),
        ])
    }

    async fn clientdata(&self, reference: Option<&FlowRef>) -> Result<Vec<String>> {
        let reference = reference
            .ok_or_else(|| PaflowError::message("this probe looks at one flow; add --flow"))?;
        let source = Some(flow::Surface::Dataverse);
        let found = flow::find(self.session, self.place, reference, source).await?;
        let id = found.workflow.ok_or(PaflowError::FlowNotFound)?;
        let resource = Resource::Dataverse(self.organisation().await?.host);
        let query = [("$select", "clientdata")];
        let row = self
            .get(&WORKFLOW, resource, &[id.as_str()], &query)
            .await?;
        let Some(text) = row["clientdata"].as_str() else {
            return Ok(vec!["clientdata: missing".to_owned()]);
        };
        match serde_json::from_str::<Value>(text) {
            Ok(content) => Ok(Shape::of_definition(&content).lines()),
            Err(_) => Ok(vec!["clientdata: text that is not JSON".to_owned()]),
        }
    }

    async fn platform_flows(&self) -> Result<Vec<String>> {
        let id = self.environment()?;
        let resource = Resource::PowerPlatformApi;
        let listing = self.list(&PLATFORM_FLOWS, resource, &[id], &[]).await?;
        let mut lines = Shape::of(&listing.rows).lines();
        lines.push(format!("pages: {}", quantity(listing.pages as usize)));
        let compared = match self.rows("workflowid").await {
            Ok(rows) => compare(
                &ids(&listing.rows, "/workflowId"),
                &ids(&rows.rows, "/workflowid"),
            ),
            Err(_) => "the rows could not be read",
        };
        lines.push(format!("against the rows in Dataverse: {compared}"));
        Ok(lines)
    }

    /// The environment and the flow that --flow names, for the routes of runs.
    async fn of_runs(&self, reference: Option<&FlowRef>) -> Result<[String; 2]> {
        let reference = reference
            .ok_or_else(|| PaflowError::message("this probe looks at one flow; add --flow"))?;
        let source = Some(flow::Surface::Service);
        let found = flow::find(self.session, self.place, reference, source).await?;
        let row = found.workflow.map(|id| id.as_str().to_owned());
        let name = found.service.map(|name| name.as_str().to_owned());
        let id = row.or(name).ok_or(PaflowError::FlowNotFound)?;
        Ok([self.environment()?.to_owned(), id])
    }

    async fn run_shape(&self, reference: Option<&FlowRef>) -> Result<Vec<String>> {
        let [environment, flow] = self.of_runs(reference).await?;
        let ids = [environment.as_str(), &flow];
        let runs = self.list(&RUNS, Resource::FlowService, &ids, &[]).await?;
        let mut lines = Shape::of(&runs.rows).lines();
        lines.push(format!("pages: {}", quantity(runs.pages as usize)));
        Ok(lines)
    }

    /// Every column, those included that `run list` does not ask for.
    async fn copy_shape(&self, reference: Option<&FlowRef>) -> Result<Vec<String>> {
        let reference = reference
            .ok_or_else(|| PaflowError::message("this probe looks at one flow; add --flow"))?;
        let source = Some(flow::Surface::Dataverse);
        let found = flow::find(self.session, self.place, reference, source).await?;
        let id = found.workflow.ok_or(PaflowError::FlowNotFound)?;
        let resource = || async {
            let host = self.organisation().await?.host;
            Ok::<_, PaflowError>(Resource::Dataverse(host))
        };
        let lookup = format!("_workflow_value eq {}", id.as_str());
        let query = [("$filter", &*lookup)];
        let mut runs = self
            .list(&FLOW_RUNS, resource().await?, &[], &query)
            .await?;
        runs.rows.iter_mut().for_each(without_own_columns);
        let mut lines = Shape::of(&runs.rows).lines();
        lines.push(format!("pages: {}", quantity(runs.pages as usize)));
        let text = format!("workflowid eq '{}'", id.as_str());
        let query = [("$filter", &*text)];
        let compared = match self.list(&FLOW_RUNS, resource().await?, &[], &query).await {
            Ok(other) => compare(&ids(&runs.rows, "/name"), &ids(&other.rows, "/name")),
            Err(_) => "the other list could not be read",
        };
        lines.push(format!("by the lookup against by workflowid: {compared}"));
        Ok(lines)
    }

    async fn platform_runs(&self, reference: Option<&FlowRef>) -> Result<Vec<String>> {
        let reference = reference
            .ok_or_else(|| PaflowError::message("this probe looks at one flow; add --flow"))?;
        let found = flow::on_platform(self.session, self.place, reference).await?;
        let id = found.workflow.ok_or(PaflowError::FlowNotFound)?;
        let query = [("workflowId", id.as_str())];
        let resource = Resource::PowerPlatformApi;
        let ids = [self.environment()?];
        let runs = self.list(&PLATFORM_RUNS, resource, &ids, &query).await?;
        let mut lines = Shape::of(&runs.rows).lines();
        lines.push(format!("pages: {}", quantity(runs.pages as usize)));
        Ok(lines)
    }

    async fn actions(&self, reference: Option<&FlowRef>, run: Option<&RunId>) -> Result<Listing> {
        let run =
            run.ok_or_else(|| PaflowError::message("this probe looks at one run; add --run"))?;
        let [environment, flow] = self.of_runs(reference).await?;
        let ids = [environment.as_str(), &flow, run.as_str()];
        self.list(&RUN_ACTIONS, Resource::FlowService, &ids, &[])
            .await
    }

    async fn action_shape(
        &self,
        reference: Option<&FlowRef>,
        run: Option<&RunId>,
    ) -> Result<Vec<String>> {
        let actions = self.actions(reference, run).await?;
        let mut lines = Shape::of(&actions.rows).lines();
        lines.push(format!("pages: {}", quantity(actions.pages as usize)));
        Ok(lines)
    }

    async fn link_hosts(
        &self,
        reference: Option<&FlowRef>,
        run: Option<&RunId>,
    ) -> Result<Vec<String>> {
        let actions = self.actions(reference, run).await?;
        let mut found = BTreeSet::new();
        for action in &actions.rows {
            for side in ["inputsLink", "outputsLink"] {
                let link = &action["properties"][side];
                let shown = match link["uri"].as_str() {
                    Some(address) => host_shape(address),
                    None if link.is_object() => "a link without an address".to_owned(),
                    None => "no link".to_owned(),
                };
                found.insert(format!("{side}: {shown}"));
            }
        }
        Ok(found.into_iter().collect())
    }

    async fn record(&self, route: &'static Route, resource: Resource) -> Result<Vec<String>> {
        let id = self.environment()?;
        let record = self.get(route, resource, &[id], &[]).await?;
        Ok(Shape::of([&record]).lines())
    }
}

/// Words that stand in the hosts of Microsoft's services, and in every tenant.
const OF_HOSTS: &[&str] = &[
    "api",
    "azure",
    "blob",
    "com",
    "core",
    "dynamics",
    "environment",
    "flow",
    "logic",
    "microsoft",
    "net",
    "powerautomate",
    "powerplatform",
    "powerplatformusercontent",
    "windows",
];

/// The host of an address: known words from the end on, and of the rest only
/// what kind of text it is.
fn host_shape(address: &str) -> String {
    let Ok(url) = Url::parse(address) else {
        return "not an address".to_owned();
    };
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    let known = labels
        .iter()
        .rev()
        .take_while(|label| OF_HOSTS.contains(label));
    let known = labels.len() - known.count();
    let shown: Vec<String> = labels
        .iter()
        .enumerate()
        .map(|(at, label)| match at >= known {
            true => (*label).to_owned(),
            false if label.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
                "<hexadecimal>".to_owned()
            }
            false => "<another label>".to_owned(),
        })
        .collect();
    let port = if url.port().is_some() {
        ", with a port"
    } else {
        ""
    };
    let scheme = match url.scheme() {
        scheme @ ("https" | "http") => scheme,
        _ => "<another scheme>",
    };
    format!("{scheme}://{}{port}", shown.join("."))
}

/// A column that a tenant added has the prefix of its publisher, `contoso_name`,
/// and Microsoft's own of this table have none.
fn without_own_columns(row: &mut Value) {
    if let Some(row) = row.as_object_mut() {
        row.retain(|name, _| {
            let plain = name
                .strip_prefix('_')
                .and_then(|name| name.strip_suffix("_value"));
            name.starts_with('@') || !plain.unwrap_or(name).contains(['_', '@'])
        });
    }
}

fn same(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left.and_then(Value::as_str), right.and_then(Value::as_str)) {
        (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
        _ => false,
    }
}

pub async fn run(
    session: &Session,
    place: &Place,
    probe: Probe,
    reference: Option<&FlowRef>,
    run: Option<&RunId>,
) -> Vec<Finding> {
    let read = Reader { session, place };
    match probe {
        Probe::FlowListVariants => vec![found("lists of the flow service", read.variants().await)],
        Probe::FlowLinkFields => {
            vec![found(
                "flows against their rows in Dataverse",
                read.links().await,
            )]
        }
        Probe::WorkflowKinds => vec![found("rows with category 5", read.kinds().await)],
        Probe::WorkflowEtag => vec![found("the table of flows", read.etag().await)],
        Probe::ClientdataShape => vec![found("clientdata", read.clientdata(reference).await)],
        Probe::PpapiFlows => {
            vec![found(
                "flows of the Power Platform API",
                read.platform_flows().await,
            )]
        }
        Probe::RunShape => vec![found("runs", read.run_shape(reference).await)],
        Probe::FlowrunShape => {
            vec![found("runs in Dataverse", read.copy_shape(reference).await)]
        }
        Probe::PpapiRuns => vec![found(
            "runs of the Power Platform API",
            read.platform_runs(reference).await,
        )],
        Probe::ActionShape => {
            vec![found(
                "actions of a run",
                read.action_shape(reference, run).await,
            )]
        }
        Probe::ContentLinkHosts => vec![found(
            "where the content of a run is",
            read.link_hosts(reference, run).await,
        )],
        Probe::EnvironmentRecord => {
            let service = read.record(&FLOW_ENVIRONMENT, Resource::FlowService).await;
            let platform = read
                .record(&PLATFORM_ENVIRONMENT, Resource::PowerPlatformApi)
                .await;
            vec![
                found("the flow service's record", service),
                found("the Power Platform API's record", platform),
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_holds_nothing_that_a_maker_or_a_tenant_wrote() {
        let planted = json!({
            "displayName": "planted name",
            "state": "Started",
            "type": "planted words here",
            "count": 48151,
            "00000000-0000-4000-8000-000000000001": 1,
            "planted key": 1,
            "planted-key": 1,
            "url": "https://planted.example/",
            "planted@contoso.example": 1,
            "definition": {
                "actions": {
                    "planted_action": {
                        "type": "Compose",
                        "inputs": {"planted_input": "planted"},
                        "runAfter": {"planted_before": ["Succeeded"]},
                        "actions": {"inputs": {"type": "Http", "planted": 1}},
                    },
                    "state": "planted",
                },
                "parameters": {"$connections": {
                    "defaultValue": {"planted_default": 1},
                    "allowedValues": [{"state": "plantedState", "planted_field": 1}],
                    "value": {"planted_api": {"type": "plantedType"}},
                }},
                "staticResults": {"planted_result": {"error": {"type": "plantedError"}}},
                "triggers": {"planted_trigger": {"kind": "Button"}},
            },
            "connectionReferences": {"planted_reference": {"id": "planted"}},
        });
        let lines = Shape::of_definition(&planted).lines();
        let text = lines.join("\n");
        for line in &lines {
            assert!(!line.contains("planted"), "{line}");
        }
        assert!(!text.contains("48151") && !text.contains("0000"), "{text}");
        for expected in [
            "state: string (Started)",
            "definition.actions.<key>.type: string (Compose)",
            "definition.actions.<key>.actions.<key>.type: string (Http)",
            "connectionReferences.<key>.id: string",
        ] {
            assert!(
                lines.iter().any(|line| line.contains(expected)),
                "{expected}\n{text}"
            );
        }
    }

    #[test]
    fn a_shape_of_records_says_what_is_not_always_there() {
        let records = [
            json!({"state": "Started", "name": "planted", "a@contoso.example": 1, "@odata.etag": "planted"}),
            json!({"state": "Stopped"}),
        ];
        let lines = Shape::of(&records).lines();
        for expected in [
            "state: string (Started, Stopped)",
            "name: string, not always there",
            "@odata.etag: string, not always there",
            "<key>: number",
        ] {
            assert!(lines.iter().any(|line| line == expected), "{lines:?}");
        }
    }

    #[test]
    fn a_host_is_shown_without_what_could_be_a_tenants() {
        let content = "environment.api.powerplatformusercontent.com";
        let of = |host: String| format!("https://{host}/a?{}=b", "sig");
        for (address, shown) in [
            (
                of(format!("0123456789abcdef.01.{content}")),
                format!("https://<hexadecimal>.<hexadecimal>.{content}"),
            ),
            (
                of("contoso.example.com:8443".to_owned()),
                "https://<another label>.<another label>.com, with a port".to_owned(),
            ),
            ("contoso".to_owned(), "not an address".to_owned()),
        ] {
            assert_eq!(host_shape(&address), shown);
        }
    }

    #[test]
    fn sets_are_compared_without_their_members() {
        let set = |ids: &[&str]| Some(ids.iter().map(|id| (*id).to_owned()).collect());
        assert!(compare(&set(&["a"]), &None).contains("not known"));
        assert_eq!(compare(&set(&["a", "b"]), &set(&["b", "a"])), "equal");
        assert_eq!(compare(&set(&["a", "b"]), &set(&["a"])), "subset");
        assert_eq!(compare(&set(&["a", "b"]), &set(&["a", "c"])), "differs");
    }
}
