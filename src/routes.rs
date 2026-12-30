//! Requests as data (`docs/SPEC.md` sections 4.3 and 4.4). A `Route` is one
//! row: the service it belongs to, its path, and what is known about it. The
//! service decides the host, and the host decides the token.
//!
//! A `Route` reads: this type holds no method, and the transport sends a
//! `GET` for each. What changes a tenant is a `WriteRoute`, in a list of its
//! own, and only an approved plan can carry one to the transport (R-29). A
//! route arrives with the command that needs it.

use url::Url;

use crate::cloud::Cloud;
use crate::error::{PaflowError, Result};
use crate::ids::encode;
use crate::token::{Caller, Resource};

/// The largest answer that is read.
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// The same where the answer holds a definition, which is escaped once more
/// inside a string.
pub const MAX_DEFINITION_BYTES: usize = 64 * 1024 * 1024;
/// The largest content of an action that is saved.
pub const MAX_CONTENT_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    FlowService,
    PowerPlatformApi,
    Dataverse,
    /// The host of one environment that serves the contents of its runs. A
    /// signed address leads there, and no token (R-10).
    RunContent,
}

/// Which form of a call a route is. The administrative one answers by the
/// caller's role, and only the service decides whether there is one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Maker,
    Admin,
}

/// How the next page of a list is asked for (section 4.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paging {
    /// The route reads one thing.
    Single,
    /// `nextLink`, on the same origin and path.
    NextLink,
    /// `@odata.nextLink`, with the page size asked for in a header.
    Dataverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Supported,
    /// Microsoft says that others may not call it, and may change it.
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// Seen on a live tenant, on this day.
    Observed(&'static str),
    Docs(&'static str),
    Community(&'static str),
    Assumption,
}

/// How a page size is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeParameter {
    /// `$top` in the first address. Later links carry their own.
    Top,
    /// `Prefer: odata.maxpagesize` on every page. Never with `$top`, which
    /// the service then ignores (Docs, R-30).
    Prefer,
}

/// How many rows a page may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSize {
    pub parameter: SizeParameter,
    pub usual: u32,
    /// The largest value known to be accepted.
    pub largest: u32,
}

/// One request the tool can send.
#[derive(Debug, PartialEq, Eq)]
pub struct Route {
    /// A short name for output and for the tests that list the routes.
    pub name: &'static str,
    pub service: Service,
    /// Each `{name}` stands for one identifier.
    pub path: &'static str,
    /// Sent as `api-version`. Dataverse has its version in the path.
    pub api_version: Option<&'static str>,
    pub form: Form,
    pub callers: &'static [Caller],
    pub paging: Paging,
    pub page_size: Option<PageSize>,
    /// Whether 204 means an empty list here. Elsewhere it is an error.
    pub no_content_is_empty: bool,
    /// More bytes than this are not read.
    pub largest_answer: usize,
    pub support: Support,
    pub evidence: Evidence,
}

/// The environments of a caller. Their records name the Dataverse
/// organisation of each.
pub static FLOW_ENVIRONMENTS: Route = Route {
    name: "flow-service.environments",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

pub static FLOW_ENVIRONMENT: Route = Route {
    name: "flow-service.environment",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

pub static PLATFORM_ENVIRONMENTS: Route = Route {
    name: "power-platform-api.environments",
    service: Service::PowerPlatformApi,
    path: "/environmentmanagement/environments",
    // Marked preview (Docs).
    api_version: Some("2022-03-01-preview"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

pub static PLATFORM_ENVIRONMENT: Route = Route {
    name: "power-platform-api.environment",
    service: Service::PowerPlatformApi,
    path: "/environmentmanagement/environments/{env}",
    // Marked preview (Docs).
    api_version: Some("2022-03-01-preview"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// The caller and the organisation, by Dataverse's own ids.
pub static WHO_AM_I: Route = Route {
    name: "dataverse.who-am-i",
    service: Service::Dataverse,
    path: "/api/data/v9.2/WhoAmI",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// The flows of a caller. A page holds 50 at most (Observed 2026-12-29).
pub static FLOWS: Route = Route {
    name: "flow-service.flows",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

pub static FLOW: Route = Route {
    name: "flow-service.flow",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_DEFINITION_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// The runs of a flow, newest first. A page holds 250 at most.
pub static RUNS: Route = Route {
    name: "flow-service.runs",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: Some(PageSize {
        parameter: SizeParameter::Top,
        usual: 250,
        largest: 250,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

pub static RUN: Route = Route {
    name: "flow-service.run",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// What each action of a run did, in no useful order.
pub static RUN_ACTIONS: Route = Route {
    name: "flow-service.run-actions",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: Some(PageSize {
        parameter: SizeParameter::Top,
        usual: 250,
        largest: 250,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

pub static RUN_ACTION: Route = Route {
    name: "flow-service.run-action",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions/{action}",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Each time that an action in a loop ran. One outside every loop is not found.
pub static REPETITIONS: Route = Route {
    name: "flow-service.repetitions",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions/{action}/repetitions",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: Some(PageSize {
        parameter: SizeParameter::Top,
        usual: 250,
        largest: 250,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Each round of a loop.
pub static SCOPE_REPETITIONS: Route = Route {
    name: "flow-service.scope-repetitions",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions/{action}/scopeRepetitions",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: Some(PageSize {
        parameter: SizeParameter::Top,
        usual: 250,
        largest: 250,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// One time that an action in a loop ran.
pub static REPETITION: Route = Route {
    name: "flow-service.repetition",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions/{action}/repetitions/{repetition}",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Every flow of an environment, for an administrator. An option that it does not
/// know is ignored without a word.
pub static ADMIN_FLOWS: Route = Route {
    name: "flow-service.admin-flows",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/v2/flows",
    api_version: Some("2016-11-01"),
    form: Form::Admin,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: Some(PageSize {
        parameter: SizeParameter::Top,
        usual: 250,
        largest: 250,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// One flow, without its definition. It takes each id that a flow has.
pub static ADMIN_FLOW: Route = Route {
    name: "flow-service.admin-flow",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}",
    api_version: Some("2016-11-01"),
    form: Form::Admin,
    callers: &[Caller::Delegated],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Who has a flow. As for its owner, a share in Dataverse is not there.
pub static ADMIN_FLOW_PERMISSIONS: Route = Route {
    name: "flow-service.admin-flow-permissions",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/permissions",
    api_version: Some("2016-11-01"),
    form: Form::Admin,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// The runs of a flow. One run by itself has no administrative form.
pub static ADMIN_RUNS: Route = Route {
    name: "flow-service.admin-runs",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/runs",
    api_version: Some("2016-11-01"),
    form: Form::Admin,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: Some(PageSize {
        parameter: SizeParameter::Top,
        usual: 250,
        largest: 250,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// The actions and triggers of the flows with a row in Dataverse, found by their
/// connector. The answer can hold values that a maker typed.
pub static FLOW_ACTIONS: Route = Route {
    name: "power-platform-api.flow-actions",
    service: Service::PowerPlatformApi,
    path: "/powerautomate/environments/{env}/flowActions",
    api_version: Some("2024-10-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: true,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// What went into an action or came out of it. The service gives the whole
/// address, so this path only stands for one, in a trace and in messages.
pub static RUN_CONTENT: Route = Route {
    name: "run-content.content",
    service: Service::RunContent,
    path: "/{signed}",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_CONTENT_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// The copy of the runs in Dataverse, an elastic table.
pub static FLOW_RUNS: Route = Route {
    name: "dataverse.flow-runs",
    service: Service::Dataverse,
    path: "/api/data/v9.2/flowruns",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Where Dataverse notes that it did not copy some runs.
pub static FLOW_EVENTS: Route = Route {
    name: "dataverse.flow-events",
    service: Service::Dataverse,
    path: "/api/data/v9.2/flowevents",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// One row, with the settings of the organisation.
pub static ORGANIZATIONS: Route = Route {
    name: "dataverse.organizations",
    service: Service::Dataverse,
    path: "/api/data/v9.2/organizations",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// The same copy. It answers 204 for a flow without runs and for one that is not
/// there.
pub static PLATFORM_RUNS: Route = Route {
    name: "power-platform-api.flow-runs",
    service: Service::PowerPlatformApi,
    path: "/powerautomate/environments/{env}/flowRuns",
    api_version: Some("2024-10-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: true,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// None while the flow is off.
pub static TRIGGERS: Route = Route {
    name: "flow-service.triggers",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/triggers",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Each time that a trigger looked or was called.
pub static TRIGGER_HISTORY: Route = Route {
    name: "flow-service.trigger-history",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/triggers/{trigger}/histories",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: Some(PageSize {
        parameter: SizeParameter::Top,
        usual: 250,
        largest: 250,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Every row can hold a whole definition, which nothing here keeps.
pub static PLATFORM_FLOWS: Route = Route {
    name: "power-platform-api.flows",
    service: Service::PowerPlatformApi,
    path: "/powerautomate/environments/{env}/cloudFlows",
    api_version: Some("2024-10-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: true,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Cloud flows are rows of this table, among classic workflows and rules.
pub static WORKFLOWS: Route = Route {
    name: "dataverse.workflows",
    service: Service::Dataverse,
    path: "/api/data/v9.2/workflows",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

pub static WORKFLOW: Route = Route {
    name: "dataverse.workflow",
    service: Service::Dataverse,
    path: "/api/data/v9.2/workflows({id})",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_DEFINITION_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// What Dataverse says of the table itself.
pub static WORKFLOW_TABLE: Route = Route {
    name: "dataverse.workflow-table",
    service: Service::Dataverse,
    path: "/api/data/v9.2/EntityDefinitions(LogicalName='workflow')",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Solutions, the platform's own among them.
pub static SOLUTIONS: Route = Route {
    name: "dataverse.solutions",
    service: Service::Dataverse,
    path: "/api/data/v9.2/solutions",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Which part is in which solution.
pub static SOLUTION_COMPONENTS: Route = Route {
    name: "dataverse.solution-components",
    service: Service::Dataverse,
    path: "/api/data/v9.2/solutioncomponents",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// What a flow in a solution names instead of a connection.
pub static CONNECTION_REFERENCES: Route = Route {
    name: "dataverse.connection-references",
    service: Service::Dataverse,
    path: "/api/data/v9.2/connectionreferences",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Environment variables, with their defaults.
pub static VARIABLES: Route = Route {
    name: "dataverse.variables",
    service: Service::Dataverse,
    path: "/api/data/v9.2/environmentvariabledefinitions",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// What this environment set for them.
pub static VARIABLE_VALUES: Route = Route {
    name: "dataverse.variable-values",
    service: Service::Dataverse,
    path: "/api/data/v9.2/environmentvariablevalues",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// People and applications that Dataverse knows.
pub static USERS: Route = Route {
    name: "dataverse.users",
    service: Service::Dataverse,
    path: "/api/data/v9.2/systemusers",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Teams, which can own a flow or be given one.
pub static TEAMS: Route = Route {
    name: "dataverse.teams",
    service: Service::Dataverse,
    path: "/api/data/v9.2/teams",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Dataverse,
    page_size: Some(PageSize {
        parameter: SizeParameter::Prefer,
        usual: 500,
        largest: 5000,
    }),
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Whom a row is shared with, except its owner.
pub static FLOW_SHARES: Route = Route {
    name: "dataverse.flow-shares",
    service: Service::Dataverse,
    path: "/api/data/v9.2/RetrieveSharedPrincipalsAndAccess(Target=@flow)",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated, Caller::Application],
    paging: Paging::Single,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Which number stands for a type of component in this organisation. That of a
/// connection reference need not be the same in each (Docs).
pub static COMPONENT_TYPES: Route = Route {
    name: "dataverse.component-types",
    service: Service::Dataverse,
    path: "/api/data/v9.2/solutioncomponentdefinitions",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::Dataverse,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-30"),
};

/// What needs a part of a solution: flows, apps and others, by their ids and
/// types. It names those too that the account may not read (Observed 2026-12-30).
pub static DEPENDENTS: Route = Route {
    name: "dataverse.dependents",
    service: Service::Dataverse,
    path: "/api/data/v9.2/RetrieveDependentComponents(ObjectId=@id,ComponentType=@type)",
    api_version: None,
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::Dataverse,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-30"),
};

/// Who has a flow, and in which role. A share that was made in Dataverse is not
/// there (Observed 2026-12-29).
pub static FLOW_PERMISSIONS: Route = Route {
    name: "flow-service.flow-permissions",
    service: Service::FlowService,
    path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/permissions",
    api_version: Some("2016-11-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Unsupported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// It takes `$top` and `$filter`, and does as if they were not there.
pub static CONNECTIONS: Route = Route {
    name: "power-platform-api.connections",
    service: Service::PowerPlatformApi,
    path: "/connectivity/environments/{env}/connections",
    api_version: Some("2024-10-01"),
    form: Form::Maker,
    callers: &[Caller::Delegated],
    paging: Paging::NextLink,
    page_size: None,
    no_content_is_empty: false,
    largest_answer: MAX_RESPONSE_BYTES,
    support: Support::Supported,
    evidence: Evidence::Observed("2026-12-29"),
};

/// Every read that the tool can send.
pub static ALL: &[&Route] = &[
    &FLOW_ENVIRONMENTS,
    &FLOW_ENVIRONMENT,
    &PLATFORM_ENVIRONMENTS,
    &PLATFORM_ENVIRONMENT,
    &WHO_AM_I,
    &FLOWS,
    &FLOW,
    &RUNS,
    &RUN,
    &RUN_ACTIONS,
    &RUN_ACTION,
    &REPETITIONS,
    &SCOPE_REPETITIONS,
    &REPETITION,
    &RUN_CONTENT,
    &FLOW_RUNS,
    &FLOW_EVENTS,
    &ORGANIZATIONS,
    &PLATFORM_RUNS,
    &TRIGGERS,
    &TRIGGER_HISTORY,
    &PLATFORM_FLOWS,
    &WORKFLOWS,
    &WORKFLOW,
    &WORKFLOW_TABLE,
    &SOLUTIONS,
    &SOLUTION_COMPONENTS,
    &CONNECTION_REFERENCES,
    &VARIABLES,
    &VARIABLE_VALUES,
    &USERS,
    &TEAMS,
    &FLOW_SHARES,
    &COMPONENT_TYPES,
    &DEPENDENTS,
    &FLOW_PERMISSIONS,
    &ADMIN_FLOWS,
    &ADMIN_FLOW,
    &ADMIN_FLOW_PERMISSIONS,
    &ADMIN_RUNS,
    &FLOW_ACTIONS,
    &CONNECTIONS,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Post,
    Patch,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Post => "POST",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

/// One request that changes something. Nothing here is ever sent twice.
#[derive(Debug, PartialEq, Eq)]
pub struct WriteRoute {
    pub method: Method,
    /// Where it goes. Read, it would change nothing.
    pub at: Route,
    /// The answers that mean that the service took it.
    pub accepts: &'static [u16],
    /// The permission that its token must have, where the service has one for
    /// changes.
    pub scope: Option<&'static str>,
}

/// Turns the flow of a row on or off, or replaces its definition. The body says
/// which.
pub static CHANGE_WORKFLOW: WriteRoute = WriteRoute {
    method: Method::Patch,
    at: Route {
        name: "dataverse.workflow-change",
        service: Service::Dataverse,
        path: "/api/data/v9.2/workflows({id})",
        api_version: None,
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Supported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[204],
    scope: None,
};

/// Gives a variable its first value in this environment. A second one is refused,
/// so nothing else has to guard it (Observed 2026-12-30).
pub static SET_VARIABLE: WriteRoute = WriteRoute {
    method: Method::Post,
    at: Route {
        name: "dataverse.variable-value-new",
        service: Service::Dataverse,
        path: "/api/data/v9.2/environmentvariablevalues",
        api_version: None,
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Supported,
        evidence: Evidence::Observed("2026-12-30"),
    },
    accepts: &[201, 204],
    scope: None,
};

/// Replaces the value that this environment has set for a variable.
pub static CHANGE_VARIABLE: WriteRoute = WriteRoute {
    method: Method::Patch,
    at: Route {
        name: "dataverse.variable-value-change",
        service: Service::Dataverse,
        path: "/api/data/v9.2/environmentvariablevalues({id})",
        api_version: None,
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Supported,
        evidence: Evidence::Observed("2026-12-30"),
    },
    accepts: &[204],
    scope: None,
};

/// Points a connection reference at another connection. Dataverse refuses one
/// that does not exist or is of another connector (Observed 2026-12-30).
pub static BIND_REFERENCE: WriteRoute = WriteRoute {
    method: Method::Patch,
    at: Route {
        name: "dataverse.connection-reference-bind",
        service: Service::Dataverse,
        path: "/api/data/v9.2/connectionreferences({id})",
        api_version: None,
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Supported,
        evidence: Evidence::Observed("2026-12-30"),
    },
    accepts: &[204],
    scope: None,
};

/// Turns off a flow that no database holds.
pub static STOP_FLOW: WriteRoute = WriteRoute {
    method: Method::Post,
    at: Route {
        name: "flow-service.flow-stop",
        service: Service::FlowService,
        path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/stop",
        api_version: Some("2016-11-01"),
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[200],
    scope: Some("Flows.Manage.All"),
};

/// Replaces the definition of a flow that no database holds. An `If-Match` is
/// ignored. A connection reference that is left out is taken from the flow, also
/// when the request is refused (Observed 2026-12-30).
pub static CHANGE_FLOW: WriteRoute = WriteRoute {
    method: Method::Patch,
    at: Route {
        name: "flow-service.flow-change",
        service: Service::FlowService,
        path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}",
        api_version: Some("2016-11-01"),
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_DEFINITION_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-30"),
    },
    accepts: &[200],
    scope: Some("Flows.Manage.All"),
};

/// Deletes the row of a flow, and the flow with it.
pub static DELETE_WORKFLOW: WriteRoute = WriteRoute {
    method: Method::Delete,
    at: Route {
        name: "dataverse.workflow-delete",
        service: Service::Dataverse,
        path: "/api/data/v9.2/workflows({id})",
        api_version: None,
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Supported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[204],
    scope: None,
};

/// Deletes a flow that no database holds. It answers 204 when the flow was
/// deleted before, so that one does not count.
pub static DELETE_FLOW: WriteRoute = WriteRoute {
    method: Method::Delete,
    at: Route {
        name: "flow-service.flow-delete",
        service: Service::FlowService,
        path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}",
        api_version: Some("2016-11-01"),
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[200],
    scope: Some("Flows.Manage.All"),
};

/// Turns off a flow that no database holds, whoever owns it.
pub static ADMIN_STOP_FLOW: WriteRoute = WriteRoute {
    method: Method::Post,
    at: Route {
        name: "flow-service.admin-flow-stop",
        service: Service::FlowService,
        path:
            "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/stop",
        api_version: Some("2016-11-01"),
        form: Form::Admin,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[200],
    scope: Some("User"),
};

/// Deletes a flow that no database holds, whoever owns it. The service keeps it
/// for a while.
pub static ADMIN_DELETE_FLOW: WriteRoute = WriteRoute {
    method: Method::Delete,
    at: Route {
        name: "flow-service.admin-flow-delete",
        service: Service::FlowService,
        path: "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}",
        api_version: Some("2016-11-01"),
        form: Form::Admin,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[200],
    scope: Some("User"),
};

/// Brings back a deleted flow that no database holds, turned off. It answers 409
/// `FlowNotInDeletedState` for one that is not deleted, and 500 for one that had
/// a row in Dataverse.
pub static ADMIN_RESTORE_FLOW: WriteRoute = WriteRoute {
    method: Method::Post,
    at: Route {
        name: "flow-service.admin-flow-restore",
        service: Service::FlowService,
        path: "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/restore",
        api_version: Some("2016-11-01"),
        form: Form::Admin,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[200],
    scope: Some("User"),
};

/// Gives a flow to a person, or takes it back, whoever owns it. The service
/// writes the share into Dataverse too. It answers 200 for an application, and
/// changes nothing (Observed 2026-12-29).
pub static ADMIN_CHANGE_PERMISSIONS: WriteRoute = WriteRoute {
    method: Method::Post,
    at: Route {
        name: "flow-service.admin-change-permissions",
        service: Service::FlowService,
        path: "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/modifyPermissions",
        api_version: Some("2016-11-01"),
        form: Form::Admin,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[200],
    scope: Some("User"),
};

/// Turns on a flow that no database holds. One that is on already gets 200 too.
pub static START_FLOW: WriteRoute = WriteRoute {
    method: Method::Post,
    at: Route {
        name: "flow-service.flow-start",
        service: Service::FlowService,
        path: "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/start",
        api_version: Some("2016-11-01"),
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[200],
    scope: Some("Flows.Manage.All"),
};

/// The same, whoever owns it.
pub static ADMIN_START_FLOW: WriteRoute = WriteRoute {
    method: Method::Post,
    at: Route {
        name: "flow-service.admin-flow-start",
        service: Service::FlowService,
        path:
            "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/start",
        api_version: Some("2016-11-01"),
        form: Form::Admin,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[200],
    scope: Some("User"),
};

/// Cancels one run. A run that is cancelled already gets 200 too, and one that
/// has ended 400 with `WorkflowRunCanNotBeCancelled` inside. There is no such
/// route for an administrator.
pub static CANCEL_RUN: WriteRoute = WriteRoute {
    method: Method::Post,
    at: Route {
        name: "flow-service.run-cancel",
        service: Service::FlowService,
        path:
            "/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/cancel",
        api_version: Some("2016-11-01"),
        form: Form::Maker,
        callers: &[Caller::Delegated],
        paging: Paging::Single,
        page_size: None,
        no_content_is_empty: false,
        largest_answer: MAX_RESPONSE_BYTES,
        support: Support::Unsupported,
        evidence: Evidence::Observed("2026-12-29"),
    },
    accepts: &[200],
    scope: Some("Flows.Manage.All"),
};

/// Every change that the tool can send.
pub static ALL_WRITES: &[&WriteRoute] = &[
    &CHANGE_WORKFLOW,
    &CHANGE_FLOW,
    &SET_VARIABLE,
    &CHANGE_VARIABLE,
    &BIND_REFERENCE,
    &STOP_FLOW,
    &DELETE_WORKFLOW,
    &DELETE_FLOW,
    &ADMIN_STOP_FLOW,
    &ADMIN_DELETE_FLOW,
    &ADMIN_RESTORE_FLOW,
    &ADMIN_CHANGE_PERMISSIONS,
    &START_FLOW,
    &ADMIN_START_FLOW,
    &CANCEL_RUN,
];

/// How much of the body of a change a plan and an error show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Whole,
    /// How long it is, and its hash.
    Sized,
    /// Nothing: a value as short as `no` is told by its length. The words of a
    /// refusal are left out as well, since they could repeat it.
    Not,
}

/// A change with everything it is sent with: the bytes that are shown are the
/// bytes that are digested and sent.
#[derive(Debug, Clone)]
pub struct WriteRequest {
    pub route: &'static WriteRoute,
    request: Request,
    pub body: Vec<u8>,
    /// Sent as `If-Match`: one version, and never `*`.
    pub if_match: Option<String>,
    /// A plan shows the size and the hash of the body, because it can hold a
    /// secret that nobody recognised.
    pub shown: Shown,
}

impl WriteRequest {
    pub fn new(
        cloud: &Cloud,
        route: &'static WriteRoute,
        resource: Resource,
        ids: &[&str],
        body: Option<&serde_json::Value>,
        if_match: Option<String>,
    ) -> Result<Self> {
        if if_match.as_deref().is_some_and(|tag| !is_one_version(tag)) {
            return Err(PaflowError::message(
                "the service gave a version tag that does not name one version",
            ));
        }
        Ok(Self {
            route,
            request: Request::new(cloud, &route.at, resource, ids, &[])?,
            body: body.map_or(Ok(Vec::new()), serde_json::to_vec)?,
            if_match,
            shown: Shown::Whole,
        })
    }

    pub fn withheld(mut self) -> Self {
        self.shown = Shown::Sized;
        self
    }

    pub fn hidden(mut self) -> Self {
        self.shown = Shown::Not;
        self
    }

    pub fn resource(&self) -> &Resource {
        &self.request.resource
    }

    pub fn url(&self) -> &Url {
        &self.request.url
    }
}

/// Whether an `If-Match` with this value names one version: one tag in
/// quotes, never `*`, and nothing that a header cannot hold.
///
/// Copied from `ms-spo-cli` (`src/safety.rs`).
pub fn is_one_version(e_tag: &str) -> bool {
    e_tag
        .strip_prefix("W/")
        .unwrap_or(e_tag)
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .is_some_and(|tag| {
            !tag.is_empty()
                && tag
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic() && byte != b'"')
        })
}

/// A route with its identifiers and query filled in.
#[derive(Debug, Clone)]
pub struct Request {
    route: &'static Route,
    resource: Resource,
    url: Url,
}

impl Request {
    /// `ids` replace the placeholders of the path in their order, and
    /// `query` is added after the version. Both are plain text: this is the
    /// one place that encodes them.
    pub fn new(
        cloud: &Cloud,
        route: &'static Route,
        resource: Resource,
        ids: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Self> {
        let belongs = matches!(
            (route.service, &resource),
            (Service::FlowService, Resource::FlowService)
                | (Service::PowerPlatformApi, Resource::PowerPlatformApi)
                | (Service::Dataverse, Resource::Dataverse(_))
        );
        if !belongs {
            return Err(wrong(route, "was given another service's host"));
        }
        let prefers = route
            .page_size
            .is_some_and(|size| size.parameter == SizeParameter::Prefer);
        if prefers && query.iter().any(|(name, _)| *name == "$top") {
            return Err(wrong(route, "takes its page size in a header, not as $top"));
        }
        let mut path = String::new();
        let mut rest = route.path;
        let mut ids = ids.iter();
        while let Some((before, after)) = rest.split_once('{') {
            let Some((_, after)) = after.split_once('}') else {
                return Err(wrong(route, "has a path that cannot be read"));
            };
            let id = ids
                .next()
                // An address drops these two, encoded or not.
                .filter(|id| !matches!(**id, "" | "." | ".."))
                .ok_or_else(|| wrong(route, "lacks an identifier"))?;
            path.push_str(before);
            path.push_str(&encode(id));
            rest = after;
        }
        path.push_str(rest);
        if ids.next().is_some() {
            return Err(wrong(route, "was given too many identifiers"));
        }
        let pairs: Vec<String> = route
            .api_version
            .map(|version| ("api-version", version))
            .into_iter()
            .chain(query.iter().copied())
            // The names are the tool's own, and services expect a bare `$`.
            .map(|(name, value)| format!("{name}={}", encode(value)))
            .collect();
        let mark = if pairs.is_empty() { "" } else { "?" };
        let text = format!("{}{path}{mark}{}", resource.base(cloud), pairs.join("&"));
        let url = Url::parse(&text).map_err(|_| wrong(route, "made no valid address"))?;
        Ok(Self {
            route,
            resource,
            url,
        })
    }

    /// The same request for pages of `size` rows, where that is asked for in
    /// the address.
    pub(crate) fn with_top(mut self, size: u32) -> Self {
        let query = match self.url.query() {
            Some(query) => format!("{query}&$top={size}"),
            None => format!("$top={size}"),
        };
        self.url.set_query(Some(&query));
        self
    }

    pub fn route(&self) -> &'static Route {
        self.route
    }

    pub fn resource(&self) -> &Resource {
        &self.resource
    }

    pub fn url(&self) -> &Url {
        &self.url
    }
}

/// A mistake in this program, not in what a person typed.
fn wrong(route: &Route, what: &str) -> PaflowError {
    PaflowError::message(format!("internal error: the route {} {what}", route.name))
}

impl Resource {
    /// `https://<host>`. Every address starts with one of these.
    pub fn base(&self, cloud: &Cloud) -> String {
        match self {
            Self::FlowService => cloud.flow_service.to_owned(),
            Self::PowerPlatformApi => cloud.power_platform_api.to_owned(),
            Self::Dataverse(host) => format!("https://{host}"),
        }
    }
}
