"""Everything that a recording may hold: hosts, paths, query names, headers and fields. The rest stops `clean.py`.

A table has the form of the JSON that it describes: a dict for an object, a list of one for a list, and for a
value one of these:

- the name of a kind, which is a method `kind_…` of the cleaner, and says how the value is replaced;
- a set of words: the value must be one of them, and is kept;
- `Nested(table)`: a string that holds JSON.

In a dict, `"*"` stands for every key that is not named. Such a key is a name somebody chose, and is replaced.
Null passes everywhere.
"""

from dataclasses import dataclass


@dataclass(frozen=True)
class Nested:
    table: object


@dataclass(frozen=True)
class Route:
    service: str
    # `{id}` is an identifier.
    path: str
    answer: object


# --- Fields of the services' answers.

ON_OFF = {"Enabled", "Disabled"}
TYPES = {"Default", "Developer", "Production", "Sandbox", "SubscriptionBasedTrial", "Teams", "Trial"}
PRINCIPAL = {"id": "id", "displayName": "name", "email": "address", "type": {"User", "Application", "NotSpecified", "System"},
             "tenantId": "id", "userPrincipalName": "address"}
# Of an environment, the fields that `src/environment.rs` reads were Observed (docs/api-notes.md). All others here,
# and their words, are an Assumption until a capture has them. A wrong one costs a stop and lets nothing through.
PLATFORM_ENVIRONMENT = {
    "id": "id", "displayName": "name", "tenantId": "id", "type": TYPES, "geo": "region", "azureRegion": "region",
    "state": ON_OFF, "createdDateTime": "time", "lastModifiedDateTime": "time", "deletedDateTime": "time",
    "url": "organisation", "domainName": "name", "dataverseId": "id", "version": "version",
    "environmentGroupId": "id", "securityGroupId": "id", "createdBy": PRINCIPAL,
    "adminMode": ON_OFF, "backgroundOperationsState": ON_OFF, "protectionLevel": {"Basic", "Standard"},
    # Where Microsoft runs it. The name of the place narrows down the tenant.
    "islandName": "name", "islandCategory": {"prod"}, "schemaType": {"Standard", "Full"}, "platformSku": {"Standard"},
    "createdFor": PRINCIPAL, "retentionDetails": {"availableFromDateTime": "time"},
}
FLOW_ENVIRONMENT = {
    "name": "id", "id": "resource", "type": {"Microsoft.ProcessSimple/environments"}, "location": "region",
    "properties": {
        "displayName": "name", "description": "name", "createdTime": "time", "lastModifiedTime": "time",
        "createdBy": PRINCIPAL, "lastModifiedBy": PRINCIPAL,
        "provisioningState": {"Succeeded"}, "creationType": {"User", "DefaultTenant", "Developer"},
        "environmentSku": TYPES, "environmentType": {"Production", "Sandbox", "NotSpecified"},
        "states": {"management": {"id": {"Ready", "NotSpecified"}}, "runtime": {
            "id": ON_OFF, "runtimeReasonCode": {"NotSpecified"}, "requestedBy": PRINCIPAL}},
        "isDefault": "flag", "isPayAsYouGoEnabled": "flag", "is100PercentSolutionFlows": "flag",
        "protectionStatus": {"keyManagedBy": {"Microsoft", "Customer"}}, "azureRegionHint": "region", "azureRegion": "region",
        "runtimeEndpoints": {name: "endpoint" for name in (
            "microsoft.ApiManagement", "microsoft.BusinessAppPlatform", "microsoft.CommonDataModel", "microsoft.Flow",
            "microsoft.PowerApps", "microsoft.PowerAppsAdvisor", "microsoft.PowerVirtualAgents")},
        "databaseType": {"CommonDataService", "None"},
        "linkedEnvironmentMetadata": {
            "type": {"Dynamics365Instance", "NotSpecified"}, "resourceId": "id", "friendlyName": "name",
            "uniqueName": "name", "domainName": "name", "version": "version", "instanceUrl": "organisation",
            "instanceApiUrl": "organisation", "baseLanguage": "amount", "instanceState": {"Ready"},
            "createdTime": "time", "modifiedTime": "time", "backgroundOperationsState": ON_OFF, "scaleGroup": "name",
            "platformSku": {"Standard"}, "schemaType": {"Standard", "Full"},
        },
        "environmentFeatures": {"isOpenApiEnabled": "flag"},
        "cluster": {"category": {"Prod"}, "number": "name", "uriSuffix": "name", "geoShortName": "name",
                    "environment": {"Prod"}},
        "governanceConfiguration": {"protectionLevel": {"Basic", "Standard"}},
    },
}
# After `$metadata#`.
COLUMNS = ("workflowid,workflowidunique,resourceid,name,category,type,statecode,statuscode,ismanaged,modernflowtype,"
           "createdon,modifiedon,_ownerid_value")
# What a change is planned from.
EVERYTHING = COLUMNS + ",clientdata"
CONTEXTS = {f"workflows({EVERYTHING})/$entity", "Microsoft.Dynamics.CRM.WhoAmIResponse", f"workflows({COLUMNS})", f"workflows({COLUMNS})/$entity"}
WHO_AM_I = {"@odata.context": "context", "BusinessUnitId": "id", "UserId": "id", "OrganizationId": "id"}

# --- Flows. All Observed 2026-12-29, with the flow made for tests.

SUMMARY = {"triggers": [{"type": {"Request", "Recurrence"}, "kind": {"Button"}}], "actions": [{"type": {"Compose"}}]}
# Only what the flows made for tests have. A name in it was chosen by whoever made the flow.
DEFINITION = {
    "$schema": {"https://schema.management.azure.com/providers/Microsoft.Logic/schemas/2016-06-01/workflowdefinition.json#"},
    "contentVersion": {"1.0.0.0"}, "outputs": {},
    "parameters": {"*": {"type": {"Object", "SecureObject"}, "defaultValue": {}}},
    "triggers": {"*": {"type": {"Request"}, "kind": {"Button"}, "inputs": {"schema": {
        "type": {"object"}, "properties": {}, "required": []}}}},
    "actions": {"*": {"type": {"Compose"}, "inputs": "name", "runAfter": {}}},
}
FLOW = {
    "name": "id", "id": "resource", "type": {"Microsoft.ProcessSimple/environments/flows"},
    "properties": {
        "apiId": {"/providers/Microsoft.PowerApps/apis/shared_logicflows"}, "displayName": "name", "userType": {"Owner"},
        "definition": DEFINITION, "triggerSchema": {"type": {"object"}, "properties": {}, "required": []},
        "connectionReferences": {}, "referencedResources": [], "machineDescriptionData": {},
        "state": {"Started", "Stopped"}, "sharingType": {"CommonDataService"}, "createdTime": "time",
        "lastModifiedTime": "time", "flowSuspensionReason": {"None"}, "flowSuspensionReasonDetails": {""}, "flowSuspensionTime": "time",
        "environment": {"name": "id", "type": {"Microsoft.ProcessSimple/environments"}, "id": "resource"},
        "definitionSummary": SUMMARY,
        "creator": {"tenantId": "id", "objectId": "id", "userId": "id", "userType": {"ActiveDirectory"}},
        "owningUser": {"id": "id", "azureActiveDirectoryObjectId": "id"}, "flowTriggerUri": "trigger",
        "installationStatus": {"Installed", "Uninstalled"}, "provisioningMethod": {"FromDefinition"},
        "flowFailureAlertSubscribed": "flag", "workflowEntityId": "id", "workflowUniqueId": "id", "isManaged": "flag",
        "componentState": {"Published"}, "resourceId": "id",
        "isCustomizable": {"value": "flag", "canBeChanged": "flag",
                           "managedPropertyLogicalName": {"iscustomizableanddeletable"}},
        "flowOpenAiData": {"isConsequential": "flag", "isConsequentialFlagOverwritten": "flag"},
    },
}
ROW = {
    "@odata.context": "context", "@odata.etag": "etag", "workflowid": "id", "workflowidunique": "id", "resourceid": "id",
    "name": "name", "category": "number", "type": "number", "statecode": "number", "statuscode": "number",
    "ismanaged": "flag", "modernflowtype": "number", "createdon": "time", "modifiedon": "time", "_ownerid_value": "id",
    "clientdata": Nested({"schemaVersion": {"1.0.0.0"}, "properties": {"connectionReferences": {}, "definition": DEFINITION}}),
}
PLATFORM_FLOW = {
    "name": "name", "description": "name", "createdOn": "time", "modifiedOn": "time", "workflowId": "id",
    "resourceId": "id", "stateCode": {"Published", "Draft"}, "statusCode": {"Published", "Draft"},
    "modernFlowType": {"PowerAutomateFlow"}, "definition": "definition", "createdBy": "id", "modifiedBy": "id",
    "ownerId": "id", "owningBusinessUnit": "id", "owningUser": "id",
}
CODES = {"FlowNotFound", "FlowSoftDeleted", "0x80040217", "EnvironmentAccessDenied", "EnvironmentNotFound", "ResourceNotFound", "Forbidden", "Unauthorized", "NotFound"}
REFUSAL = {"code": CODES, "message": "message"}
ERROR = {**REFUSAL, "error": REFUSAL}


def rows(record):
    return {"value": [record], "nextLink": "link", "@odata.nextLink": "link", "@odata.context": "context"}


# The routes of `src/routes.rs` that a scenario uses.
ROUTES = [
    Route("flow-service", "/providers/Microsoft.ProcessSimple/environments", rows(FLOW_ENVIRONMENT)),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}", FLOW_ENVIRONMENT),
    Route("power-platform-api", "/environmentmanagement/environments", rows(PLATFORM_ENVIRONMENT)),
    Route("power-platform-api", "/environmentmanagement/environments/{id}", PLATFORM_ENVIRONMENT),
    Route("dataverse", "/api/data/v9.2/WhoAmI", WHO_AM_I),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows", rows(FLOW)),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}", FLOW),
    Route("power-platform-api", "/powerautomate/environments/{id}/cloudFlows", rows(PLATFORM_FLOW)),
    Route("dataverse", "/api/data/v9.2/workflows", rows(ROW)),
    Route("dataverse", "/api/data/v9.2/workflows({id})", ROW),
    # Answers with nothing.
    Route("flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/stop", {}),
]


@dataclass(frozen=True)
class Change:
    """What a scenario that writes may send to one of the ROUTES."""
    # The word after `flow`.
    command: str
    method: str
    service: str
    path: str
    # The form of the body, for the recording. None is no body.
    body: object
    # The body itself: nothing else is let through.
    sends: object
    # With `If-Match` and one version.
    guarded: bool


CHANGES = [
    Change("disable", "PATCH", "dataverse", "/api/data/v9.2/workflows({id})", {"statecode": "number", "statuscode": "number"},
           {"statecode": 0, "statuscode": 1}, True),
    Change("disable", "POST", "flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/stop", None, None, False),
    Change("delete", "DELETE", "dataverse", "/api/data/v9.2/workflows({id})", None, None, True),
    Change("delete", "DELETE", "flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}", None, None, False),
]
HOSTS = {"flow-service": "api.flow.microsoft.com", "power-platform-api": "api.powerplatform.com"}
QUERY = {
    "api-version": {"2016-11-01", "2022-03-01-preview", "2024-10-01"}, "$top": "digits", "$skip": "digits",
    "$skiptoken": "token", "skiptoken": "token", "continuationToken": "token",
    "include": {"includeSolutionCloudFlows"}, "$select": {COLUMNS, EVERYTHING}, "$orderby": {"name,workflowid"},
    "$filter": "filter",
}
FILTERS = {"search('personal')", "search('team')", "category eq 5", "category eq 5 and type eq 1"}

# --- Headers.

REQUEST_HEADERS = {
    "accept": {"application/json"}, "content-type": {"application/json"}, "if-match": "etag", "odata-version": {"4.0"}, "odata-maxversion": {"4.0"},
    "prefer": {"odata.maxpagesize=500"},
}
RESPONSE_HEADERS = {
    "content-type": "media type", "retry-after": "digits", "www-authenticate": "challenge",
    **{name: "request id" for name in ("x-ms-request-id", "x-ms-service-request-id", "x-ms-correlation-id",
                                       "x-ms-correlation-request-id", "req_id", "traceparent")},
}
# Recognised, and left out whole.
LEFT_OUT = {
    "accept-encoding", "accept-ranges", "age", "allow", "alt-svc", "authactivityid", "cache-control", "connection",
    "content-encoding", "content-language", "content-length", "content-security-policy", "cross-origin-opener-policy",
    "cross-origin-resource-policy", "date", "etag", "expires", "host", "keep-alive", "last-modified", "location",
    "mise-correlation-id", "nel", "odata-entityid", "odata-version", "p3p", "permissions-policy", "pragma", "preference-applied",
    "public", "referrer-policy", "report-to", "request-context", "server", "server-timing", "strict-transport-security",
    "timing-allow-origin", "transfer-encoding", "user-agent", "vary", "via", "x-cache", "x-aspnet-version",
    "x-azure-ref", "x-content-type-options", "x-frame-options", "x-powered-by", "x-servicefabric",
    "x-source", "x-xss-protection",
}
LEFT_OUT_PREFIXES = ("access-control-", "x-ms-")

# --- What `paflow` prints under `--json`, by the first words of the command.

SOURCE = {"status": "told", "reason": "told", "pages": "number", "items": "number", "covers": "told"}
OUTCOME = {
    "complete": "flag", "limited": "flag", "lossy": "flag", "unresolved": "number", "reasons": ["told"],
    "sources": {"flow-service": SOURCE, "power-platform-api": SOURCE, "dataverse": SOURCE},
}
FAILURE = {"error": {
    "code": "told", "status": "number", "message": "told", "service_code": CODES | {""}, "route": "told",
    "request_ids": {name: "request id" for name, kind in RESPONSE_HEADERS.items() if kind == "request id"},
}}
ENVIRONMENT = {
    "id": "id", "name": "name", "type": TYPES, "region": "region", "state": ON_OFF,
    "dataverse": {"present", "none", "unknown"}, "dataverse_host": "organisation", "organisation_id": "id",
}
CHECK = {"section": "told", "check": "told", "status": {"have", "missing", "unknown"}, "evidence": "told"}
KINDS_OF_ID = {"service": "id", "workflow": "id", "unique": "id", "resource": "id"}
STATES = {"on", "off", "suspended", "deleted", "unknown"}
RAW_STATES = {"Started", "Stopped", "Published", "Draft", "0", "1"}
STATE = {"state": STATES, "raw": RAW_STATES}
JOINS = {"confirmed", "unreadable", "not-read", "not-applicable", "none-stated", "row-alone", "unresolved"}
ONE_FLOW = {
    "states": {"flow-service": STATE, "dataverse": STATE, "power-platform-api": STATE}, "join": JOINS,
    "name": "name", "reference": "reference", "state": STATES,
    "raw_state": RAW_STATES | {f"{one} on the flow service, {other} in Dataverse" for one in STATES for other in STATES},
    "suspension_reason": "name", "seen_on": [{"flow-service", "dataverse", "power-platform-api"}], "ids": KINDS_OF_ID,
    "owner": "id", "owner_in_entra": "id", "creator_in_entra": "id", "created_at": "time", "modified_at": "time",
    "managed": "flag", "triggers": [{"Request/Button", "Recurrence"}], "modern_flow_type": {"0", "PowerAutomateFlow"},
}
# A plan, and what became of it.
WRITE = {
    "write": {"planned", "not_needed", "not_sent", "applied"}, "why": "told", "delivered": {"yes"}, "read": {"as-intended"},
    "saved_copy": "saved",
    "answer": {"kind": {"accepted"}, "status": "number"},
    "plan": {
        "command": {"flow disable", "flow delete"}, "account": "address", "tenant": "id", "route": "told", "method": {"PATCH", "POST", "DELETE"},
        "url": "link", "body": CHANGES[0].body, "if_match": "etag", "fingerprint": "hash", "digest": "hash",
        "effects": ["told"], "warnings": ["told"],
        "target": {"environment": "id", "organisation": "id", "flow": "id", "name": "name", "owner": "id",
                   "managed": {"true", "false"}, "state": STATES, "changed on": "told"},
    },
}
OUTPUT = {
    ("flow", "disable"): WRITE,
    ("flow", "delete"): WRITE,
    ("flow", "list"): [ONE_FLOW],
    ("flow", "get"): {**ONE_FLOW, "environment": {"id": "id", "name": "name"}},
    ("env", "list"): [ENVIRONMENT],
    ("env", "get"): ENVIRONMENT,
    ("doctor",): [CHECK],
}


def words(table):
    """Every word that a table keeps as it is."""
    if isinstance(table, (set, frozenset)):
        return set(table)
    if isinstance(table, Nested):
        return words(table.table)
    inner = table.values() if isinstance(table, dict) else table if isinstance(table, list) else ()
    return set().union(*map(words, inner))
