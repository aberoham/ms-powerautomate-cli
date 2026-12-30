"""Everything that a recording may hold: hosts, paths, query names, headers and fields. The rest stops `clean.py`.

A table has the form of the JSON that it describes: a dict for an object, a list of one for a list, and for a
value one of these:

- the name of a kind, which is a method `kind_…` of the cleaner, and says how the value is replaced;
- a set of words: the value must be one of them, and is kept;
- `Nested(table)`: a string that holds JSON.

In a dict, `"*"` stands for every key that is not named. Such a key is a name somebody chose, and is replaced.
Null passes everywhere.
"""

import json
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Nested:
    table: object


@dataclass(frozen=True)
class Route:
    service: str
    # `{id}` is an identifier, `{run}` one of a run, `{step}` the name of an action or a trigger, `{round}` one repetition.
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
CONTEXTS = {f"workflows({EVERYTHING})/$entity", "Microsoft.Dynamics.CRM.WhoAmIResponse", f"workflows({COLUMNS})", f"workflows({COLUMNS})/$entity",
            "organizations(flowruntimetoliveinseconds)", "flowevents(eventcode,createdon)",
            "flowruns(name,status,starttime,endtime,triggertype,errorcode,errormessage,clienttrackingid,_workflow_value)"}
WHO_AM_I = {"@odata.context": "context", "BusinessUnitId": "id", "UserId": "id", "OrganizationId": "id"}

# --- Flows. All Observed 2026-12-29, with the flow made for tests.

APIS = {"shared_commondataserviceforapps", "shared_conversionservice", "shared_msnweather", "shared_logicflows"}
CONNECTORS = {f"/providers/Microsoft.PowerApps/apis/{name}" for name in APIS}
# What an action that calls a connector has, in the flow made for tests.
API_INPUTS = {
    "host": {"connectionName": APIS, "operationId": {"CurrentWeather"}, "apiId": CONNECTORS},
    "parameters": {"Location": {"Oslo"}, "units": {"C"}}, "authentication": "name"}
# What the action has that keeps a run going.
WAIT_INPUTS = {"interval": {"count": "number", "unit": {"Minute"}}}
SUMMARY = {"triggers": [{"type": {"Request", "Recurrence"}, "kind": {"Button"}}], "actions": [{"type": {"Compose", "Foreach", "If", "Scope", "Until", "OpenApiConnection", "Wait"}, "swaggerOperationId": {"CurrentWeather"}}]}
# Only what the flows made for tests have. A name in it was chosen by whoever made the flow.
DEFINITION = {
    "$schema": {"https://schema.management.azure.com/providers/Microsoft.Logic/schemas/2016-06-01/workflowdefinition.json#"},
    "contentVersion": {"1.0.0.0"}, "outputs": {},
    "parameters": {"*": {"type": {"Object", "SecureObject"}, "defaultValue": {}}},
    "triggers": {"*": {"type": {"Request"}, "kind": {"Button"}, "inputs": {"schema": {
        "type": {"object"}, "properties": {}, "required": []}}}},
    "actions": {"*": {"type": {"Compose", "OpenApiConnection", "Wait"}, "inputs": "inputs", "runAfter": {}}},
}
# What `flow_update` puts into the one `Compose` action. `tests/recordings.rs` has it too.
CHANGED_TEXT = "paflow put this here"
# What `envvar_set` changes a variable from, and to. `tests/recordings.rs` has them too.
VALUE_TEXTS = ("paflow first text", "paflow second text")
# The flow whose runs are recorded. It is public, so the names in it are kept, and the whole of it is left out.
RUN_FLOW = json.loads((Path(__file__).resolve().parent / "run-flow.json").read_text(encoding="utf-8"))


def steps(inner):
    """The names of the actions and triggers, at any depth."""
    for kind in ("triggers", "actions"):
        for name, one in inner.get(kind, {}).items():
            yield name
            yield from steps(one)
    if "else" in inner:
        yield from steps(inner["else"])


STEPS = frozenset(steps(RUN_FLOW))
USED_ON_SERVICE = {
    "connectionName": "connection", "connectionReferenceLogicalName": "name", "source": {"Embedded"}, "id": CONNECTORS,
    "displayName": {"MSN Weather"}, "iconUri": "icon", "brandColor": {""}, "tier": {"Standard"}, "apiName": {"msnweather"},
    "isProcessSimpleApiReferenceConversionAlreadyDone": "flag"}
USED_IN_DATAVERSE = {"runtimeSource": {"embedded"}, "connection": {"connectionReferenceLogicalName": "name"}, "api": {"name": APIS}}
FLOW = {
    "name": "id", "id": "resource", "type": {"Microsoft.ProcessSimple/environments/flows"},
    "properties": {
        "apiId": {"/providers/Microsoft.PowerApps/apis/shared_logicflows"}, "displayName": "name", "userType": {"Owner"},
        "definition": DEFINITION, "triggerSchema": {"type": {"object"}, "properties": {}, "required": []},
        "connectionReferences": {api: USED_ON_SERVICE for api in APIS}, "referencedResources": [], "machineDescriptionData": {},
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
# As an administrator gets it. What the service tells of a connector is Microsoft's own, long, and not used.
SUMMARY_ACTION = {"type": {"Compose", "Foreach", "If", "Scope", "Until", "OpenApiConnection", "Wait"}, "swaggerOperationId": {"CurrentWeather"},
                  "api": "left out"}
ADMIN_FLOW = {**FLOW, "properties": {
    **FLOW["properties"],
    "userType": {"Owner", "NotSpecified"}, "state": {"Started", "Stopped", "Deleted"},
    "connectionReferences": {api: {**USED_ON_SERVICE, "apiDefinition": "left out"} for api in APIS},
    "definitionSummary": {**SUMMARY, "actions": [SUMMARY_ACTION]},
    "creator": {**FLOW["properties"]["creator"], "tenantId": "id or nothing"}}}
# What a maker typed can hold a secret, and the service sends it with an action that has a parameter.
SEARCHED = {"workflowId": "id", "ownerId": "id", "connector": {"msnweather"}, "isTrigger": "flag", "operationId": {"CurrentWeather"},
            "operationType": {"OpenApiConnection"}, "owningBusinessUnit": "id", "processStageId": "id", "stageName": "name"}
ROW = {
    "@odata.context": "context", "@odata.etag": "etag", "workflowid": "id", "workflowidunique": "id", "resourceid": "id",
    "name": "name", "category": "number", "type": "number", "statecode": "number", "statuscode": "number",
    "ismanaged": "flag", "modernflowtype": "number", "createdon": "time", "modifiedon": "time", "_ownerid_value": "id",
    "clientdata": Nested({"schemaVersion": {"1.0.0.0"}, "properties": {"connectionReferences": {api: USED_IN_DATAVERSE for api in APIS}, "definition": DEFINITION}}),
}
PLATFORM_FLOW = {
    "name": "name", "description": "name", "createdOn": "time", "modifiedOn": "time", "workflowId": "id",
    "resourceId": "id", "stateCode": {"Published", "Draft"}, "statusCode": {"Published", "Draft"},
    "modernFlowType": {"PowerAutomateFlow"}, "definition": "definition", "createdBy": "id", "modifiedBy": "id", "modifiedOnBehalfBy": "id",
    "ownerId": "id", "owningBusinessUnit": "id", "owningUser": "id",
}
# --- Runs. All Observed 2026-12-29, with the flow of `run-flow.json`.

RUN_STATUSES = {"Succeeded", "Failed", "Running", "Cancelled", "Skipped"}
RUN_CODES = {"OK", "NotSpecified", "ActionFailed", "ActionSkipped", "BadRequest"}
RUN_ERRORS = {"ActionFailed", "ActionConditionFailed", "ActionDependencyFailed", "ActionBranchingConditionNotSatisfied", "InvalidTemplate"}
# What went in or came out. Its size can change with who asks, and is told in the output too.
CONTENT = {
    "uri": "content", "contentVersion": "token", "contentSize": "size", "contentHash": {"algorithm": {"md5"}, "value": "token"},
    "metadata": {"foreachItemsCount": "amount"}, "secureData": {"properties": [{"inputs", "outputs"}]},
}
# What a content may be: values of `run-flow.json`.
CONTENTS = ["contoso", 1, 2, 3]
SIZES = {len(json.dumps(content)) for content in CONTENTS}
CORRELATION = {"clientTrackingId": "run", "actionTrackingId": "id"}
COURSE = {
    "startTime": "time", "endTime": "time", "status": RUN_STATUSES, "code": RUN_CODES,
    "error": {"code": RUN_ERRORS, "message": "message", "messageTemplate": "message"}, "correlation": CORRELATION,
    "inputsLink": CONTENT, "outputsLink": CONTENT,
}
FLOWS = "Microsoft.ProcessSimple/environments/flows"
RUN = {
    "name": "run", "id": "resource", "type": {f"{FLOWS}/runs"}, "isMigrationSource": "flag",
    "properties": {**COURSE, "isAborted": "flag", "trigger": {**COURSE, "name": "step", "originHistoryName": "run"}},
}
ACTION = {
    "runName": "run", "name": "step", "id": "resource", "type": {f"{FLOWS}/runs/actions"},
    "properties": {**COURSE, "actionType": {"Compose", "Foreach", "If", "Scope", "Until"}},
}
REPETITION = {
    "runName": "run", "actionName": "step", "name": "round", "id": "resource",
    "type": {f"{FLOWS}/runs/actions/{kind}" for kind in ("repetitions", "scopeRepetitions")},
    "properties": {**ACTION["properties"], "trackingId": "id", "repetitionIndexes": [{"scopeName": "step", "itemIndex": "number"}]},
}
TRIGGER = {
    "name": "step", "id": "resource", "type": {f"{FLOWS}/triggers"},
    "properties": {"provisioningState": {"Succeeded"}, "createdTime": "time", "changedTime": "time", "state": ON_OFF},
}
FIRING = {
    "name": "run", "id": "resource", "type": {f"{FLOWS}/triggers/histories"},
    "properties": {**COURSE, "fired": "flag", "run": {
        "name": "run", "id": "resource", "type": {f"{FLOWS}/runs"}, "isMigrationSource": "flag"}},
}
# The copy of a run in Dataverse, and as the Power Platform API gives it.
RUN_COLUMNS = "name,status,starttime,endtime,triggertype,errorcode,errormessage,clienttrackingid,_workflow_value"
TRIGGER_TYPES = {"Instant", "Scheduled", "Automated"}
COPIED_RUN = {
    "@odata.etag": "etag", "name": "run", "status": RUN_STATUSES, "starttime": "time", "endtime": "time", "triggertype": TRIGGER_TYPES,
    "errorcode": RUN_ERRORS, "errormessage": Nested({"code": RUN_ERRORS, "message": "message", "messageTemplate": "message"}),
    "clienttrackingid": "run", "_workflow_value": "id", "flowrunid": "id", "partitionid": "run", "versionnumber": "amount",
}
PLATFORM_RUN = {
    "flowRunId": "id", "name": "run", "createdOn": "time", "modifiedOn": "time", "startTime": "time", "endTime": "time", "status": RUN_STATUSES,
    "durationMs": "amount", "ttlInSeconds": "number", "workflowId": "id", "triggerType": TRIGGER_TYPES, "runningUser": "id", "ownerId": "id",
}
# How long the copy is kept: 28 days unless somebody chose otherwise.
ORGANISATION = {"@odata.etag": "etag", "organizationid": "id", "flowruntimetoliveinseconds": "number"}
# --- Around flows. All Observed 2026-12-29.

SOLUTION_COLUMNS = "solutionid,uniquename,friendlyname,version,ismanaged,installedon"
REFERENCE_COLUMNS = ("connectionreferenceid,connectionreferencelogicalname,connectionreferencedisplayname,connectorid,connectionid,"
                     "statecode,ismanaged,_ownerid_value")
VARIABLE_COLUMNS = "environmentvariabledefinitionid,schemaname,displayname,type,defaultvalue,ismanaged"
VALUE_COLUMNS = "value,_environmentvariabledefinitionid_value"
ONE_VALUE_COLUMNS = f"environmentvariablevalueid,{VALUE_COLUMNS}"
# Microsoft's own names that are as long as an encoded secret, one after an encoded comma.
LONG_NAMES = ("_environmentvariabledefinitionid_value", "filter=_environmentvariabledefinitionid_value", "RetrieveSharedPrincipalsAndAccessResponse", "RetrieveSharedPrincipalsAndAccess",
              "isProcessSimpleApiReferenceConversionAlreadyDone", "ProcessSimple/scopes/admin/environments", "Microsoft.ProcessSimple/environments/flows/permissions",
              *(f"Microsoft.PowerApps/apis/{name}/connections/" for name in sorted(APIS)))
SOLUTION = {"@odata.etag": "etag", "solutionid": "id", "uniquename": "name", "friendlyname": "name", "version": "version",
            "ismanaged": "flag", "installedon": "time", "_publisherid_value": "id"}
REFERENCE = {
    "@odata.etag": "etag", "connectionreferenceid": "id", "connectionreferencelogicalname": "name",
    "connectionreferencedisplayname": "name", "connectorid": CONNECTORS, "connectionid": "connection", "statecode": "number",
    "ismanaged": "flag", "_ownerid_value": "id"}
VARIABLE = {"@odata.etag": "etag", "environmentvariabledefinitionid": "id", "schemaname": "name", "displayname": "name",
            "type": "number", "defaultvalue": "setting", "ismanaged": "flag"}
# What a connection was given can hold a secret, so only its name is known here.
CONNECTION = {
    "name": "connection", "id": "connection", "type": {"Microsoft.PowerApps/apis/connections"},
    "properties": {
        "apiId": CONNECTORS, "displayName": "name", "iconUri": "icon", "statuses": [{"status": {"Connected"}}],
        "connectionParameters": {"sku": {"Enterprise"}}, "keywordsRemaining": "amount", "isSsoConnection": "flag",
        "createdBy": {**PRINCIPAL, "userType": {"NotSpecified"}}, "createdTime": "time", "lastModifiedTime": "time",
        "environment": {"id": "environment", "name": "id"}, "allowSharing": "flag"},
}
PERMISSION = {
    "name": "id", "id": "permission", "type": {"/providers/Microsoft.ProcessSimple/environments/flows/permissions"},
    "properties": {"roleName": {"Owner", "CanEdit"}, "permissionType": {"Principal"}, "principal": {"id": "id", "type": {"User"}, "tenantId": "id"}},
}
EACH_RIGHT = {"ReadAccess", "WriteAccess", "AppendAccess", "AppendToAccess", "CreateAccess", "DeleteAccess", "ShareAccess", "AssignAccess"}
RIGHTS = {"ReadAccess, WriteAccess", "ReadAccess, WriteAccess, AppendAccess, AppendToAccess, CreateAccess, DeleteAccess, ShareAccess, AssignAccess"}
SHARES = {"@odata.context": "context", "PrincipalAccesses": [{"AccessMask": RIGHTS, "Principal": {
    "@odata.type": {"#Microsoft.Dynamics.CRM.team", "#Microsoft.Dynamics.CRM.systemuser"}, "ownerid": "id"}}]}
USER_COLUMNS = "systemuserid,fullname,isdisabled,applicationid,azureactivedirectoryobjectid"
PEOPLE_COLUMNS = "systemuserid,fullname,isdisabled,azureactivedirectoryobjectid"
TEAM_COLUMNS = "teamid,name,azureactivedirectoryobjectid"
USER = {"@odata.etag": "etag", "systemuserid": "id", "ownerid": "id", "fullname": "name", "isdisabled": "flag", "applicationid": "id",
        "azureactivedirectoryobjectid": "id"}
TEAM = {"@odata.etag": "etag", "teamid": "id", "ownerid": "id", "name": "name", "azureactivedirectoryobjectid": "id"}
VALUE = {"@odata.etag": "etag", "environmentvariablevalueid": "id", "value": "setting", "_environmentvariabledefinitionid_value": "id"}
CONTEXTS |= {f"systemusers({USER_COLUMNS})", f"systemusers({PEOPLE_COLUMNS})", f"teams({TEAM_COLUMNS})", "Microsoft.Dynamics.CRM.RetrieveSharedPrincipalsAndAccessResponse",
             f"solutions({SOLUTION_COLUMNS})", "solutioncomponents(objectid)", f"connectionreferences({REFERENCE_COLUMNS})",
             f"environmentvariabledefinitions({VARIABLE_COLUMNS})", f"environmentvariablevalues({VALUE_COLUMNS})",
             f"environmentvariablevalues({ONE_VALUE_COLUMNS})", "dependencies"}
TYPE_COLUMNS = "name,solutioncomponenttype"
CONTEXTS |= {f"solutioncomponentdefinitions({TYPE_COLUMNS})"}
COMPONENT_TYPE = {"@odata.etag": "etag", "name": {"connectionreference"}, "solutioncomponenttype": "number", "solutioncomponentdefinitionid": "id"}
DEPENDENCY = {
    "@odata.etag": "etag", "dependencyid": "id", "dependencytype": "number", "dependentcomponentobjectid": "id", "dependentcomponenttype": "number",
    "dependentcomponentparentid": "id", "dependentcomponentbasesolutionid": "id", "requiredcomponentobjectid": "id", "requiredcomponenttype": "number",
    "requiredcomponentparentid": "id", "requiredcomponentbasesolutionid": "id", "_dependentcomponentnodeid_value": "id",
    "_requiredcomponentnodeid_value": "id", "requiredcomponentintroducedversion": "left out"}
# These are as long as an encoded secret, and are none.
KINDS = {f"{FLOWS}/{below}" for below in (
    "runs", "runs/actions", "runs/actions/repetitions", "runs/actions/scopeRepetitions", "triggers", "triggers/histories")}
CODES = {"AzureResourceManagerRequestFailed", "FlowNotFound", "FlowSoftDeleted", "0x80040217", "EnvironmentAccessDenied", "EnvironmentNotFound", "ResourceNotFound", "Forbidden", "Unauthorized", "NotFound"}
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
    Route("dataverse", "/api/data/v9.2/flowruns", rows(COPIED_RUN)),
    Route("dataverse", "/api/data/v9.2/flowevents", rows({"eventcode": CODES, "createdon": "time"})),
    Route("dataverse", "/api/data/v9.2/organizations", rows(ORGANISATION)),
    Route("power-platform-api", "/powerautomate/environments/{id}/flowRuns", rows(PLATFORM_RUN)),
    Route("dataverse", "/api/data/v9.2/workflows({id})", ROW),
    *(Route("flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/" + path, answer) for path, answer in (
        ("runs", rows(RUN)), ("runs/{run}", RUN), ("runs/{run}/actions", rows(ACTION)),
        ("runs/{run}/actions/{step}", ACTION), ("runs/{run}/actions/{step}/repetitions/{round}", REPETITION), ("runs/{run}/actions/{step}/repetitions", rows(REPETITION)),
        ("runs/{run}/actions/{step}/scopeRepetitions", rows(REPETITION)), ("triggers", rows(TRIGGER)),
        ("triggers/{step}/histories", rows(FIRING)))),
    Route("dataverse", "/api/data/v9.2/solutions", rows(SOLUTION)),
    Route("dataverse", "/api/data/v9.2/solutioncomponents", rows({"@odata.etag": "etag", "solutioncomponentid": "id", "objectid": "id"})),
    Route("dataverse", "/api/data/v9.2/connectionreferences", rows(REFERENCE)),
    Route("dataverse", "/api/data/v9.2/environmentvariabledefinitions", rows(VARIABLE)),
    Route("dataverse", "/api/data/v9.2/environmentvariablevalues", rows(VALUE)),
    # Answers with nothing.
    Route("dataverse", "/api/data/v9.2/environmentvariablevalues({id})", {}),
    Route("dataverse", "/api/data/v9.2/connectionreferences({id})", {}),
    Route("dataverse", "/api/data/v9.2/solutioncomponentdefinitions", rows(COMPONENT_TYPE)),
    Route("dataverse", "/api/data/v9.2/RetrieveDependentComponents(ObjectId=@id,ComponentType=@type)", rows(DEPENDENCY)),
    Route("dataverse", "/api/data/v9.2/systemusers", rows(USER)),
    Route("dataverse", "/api/data/v9.2/teams", rows(TEAM)),
    Route("dataverse", "/api/data/v9.2/RetrieveSharedPrincipalsAndAccess(Target=@flow)", SHARES),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/permissions", rows(PERMISSION)),
    Route("power-platform-api", "/connectivity/environments/{id}/connections", rows(CONNECTION)),
    *(Route("flow-service", "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/" + path, answer) for path, answer in (
        ("v2/flows", rows(ADMIN_FLOW)), ("flows/{id}", ADMIN_FLOW), ("flows/{id}/permissions", rows(PERMISSION)), ("flows/{id}/runs", rows(RUN)))),
    Route("power-platform-api", "/powerautomate/environments/{id}/flowActions", rows(SEARCHED)),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/flows/{id}/restore", ADMIN_FLOW),
    # Answers with nothing.
    Route("flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/stop", {}),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/flows/{id}/stop", {}),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/start", {}),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/flows/{id}/start", {}),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/flows/{id}/modifyPermissions", {}),
    Route("flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/runs/{run}/cancel", {}),
]


@dataclass(frozen=True)
class Change:
    """What a scenario that writes may send to one of the ROUTES."""
    # The word after `flow`, with `admin` before it where the route is an administrative one.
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
    # On the flow service, and yet of the flow that has a row.
    has_row: bool = False


# Stands for the content of the file that `run.py` permits.
THE_DEFINITION = "the definition"
# Stands for the id in Entra of the person who is signed in.
THE_PERSON = "the person"
# Stand for the two connections of the variables.
THE_CONNECTIONS = ("the first connection", "the second connection")
SHARED = {"put": [{"properties": {"principal": {"id": "id", "type": {"User"}}, "roleName": {"CanEdit"}}}]}
TAKEN_BACK = {"delete": [{"id": "id"}]}
MODIFY = "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/flows/{id}/modifyPermissions"
CHANGES = [
    Change("disable", "PATCH", "dataverse", "/api/data/v9.2/workflows({id})", {"statecode": "number", "statuscode": "number"},
           {"statecode": 0, "statuscode": 1}, True),
    Change("disable", "POST", "flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/stop", None, None, False),
    Change("delete", "DELETE", "dataverse", "/api/data/v9.2/workflows({id})", None, None, True),
    Change("delete", "DELETE", "flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}", None, None, False),
    Change("admin disable", "POST", "flow-service", "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/flows/{id}/stop", None, None, False),
    Change("admin delete", "DELETE", "flow-service", "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/flows/{id}", None, None, False),
    Change("admin restore", "POST", "flow-service", "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/flows/{id}/restore", None, None, False),
    Change("enable", "PATCH", "dataverse", "/api/data/v9.2/workflows({id})", {"statecode": "number", "statuscode": "number"},
           {"statecode": 1, "statuscode": 2}, True),
    Change("enable", "POST", "flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/start", None, None, False),
    Change("admin enable", "POST", "flow-service", "/providers/Microsoft.ProcessSimple/scopes/admin/environments/{id}/flows/{id}/start", None, None, False),
    Change("update", "PATCH", "dataverse", "/api/data/v9.2/workflows({id})", {"clientdata": ROW["clientdata"]}, THE_DEFINITION, True),
    Change("update", "PATCH", "flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}",
           {"properties": {"definition": DEFINITION, "connectionReferences": {api: USED_ON_SERVICE for api in APIS}}}, THE_DEFINITION, False),
    *(Change("set", "PATCH", "dataverse", "/api/data/v9.2/environmentvariablevalues({id})", {"value": "setting"}, {"value": text}, True)
      for text in VALUE_TEXTS),
    *(Change("bind", "PATCH", "dataverse", "/api/data/v9.2/connectionreferences({id})", {"connectionid": "connection"}, {"connectionid": one}, True)
      for one in THE_CONNECTIONS),
    Change("cancel", "POST", "flow-service", "/providers/Microsoft.ProcessSimple/environments/{id}/flows/{id}/runs/{run}/cancel", None, None, False),
    Change("admin add-co-owner", "POST", "flow-service", MODIFY,
           SHARED,
           {"put": [{"properties": {"principal": {"id": THE_PERSON, "type": "User"}, "roleName": "CanEdit"}}]}, False, True),
    Change("admin remove-co-owner", "POST", "flow-service", MODIFY, TAKEN_BACK, {"delete": [{"id": THE_PERSON}]}, False, True),
]
HOSTS = {"flow-service": "api.flow.microsoft.com", "power-platform-api": "api.powerplatform.com"}
QUERY = {
    "api-version": {"2016-11-01", "2022-03-01-preview", "2024-10-01"}, "$top": "digits", "$skip": "digits",
    "$skiptoken": "token", "skiptoken": "token", "continuationToken": "token", "skiptokenSourceIndex": "digits",
    "include": {"includeSolutionCloudFlows", "softDeletedFlows"}, "connector": {"msnweather"}, "$select": {COLUMNS, EVERYTHING, RUN_COLUMNS, "flowruntimetoliveinseconds", "eventcode,createdon",
                                                           SOLUTION_COLUMNS, USER_COLUMNS, PEOPLE_COLUMNS, TEAM_COLUMNS, "objectid", REFERENCE_COLUMNS, VARIABLE_COLUMNS, VALUE_COLUMNS, ONE_VALUE_COLUMNS, TYPE_COLUMNS},
    "$orderby": {"name,workflowid", "starttime desc", "uniquename", "connectionreferencelogicalname", "schemaname"}, "workflowId": "id",
    "$filter": "filter", "@flow": "target row", "@id": "id", "@type": {"380", "10170"},
}
FILTERS = {"isvisible eq true", "name eq 'connectionreference'", "search('personal')", "search('team')", "category eq 5", "category eq 5 and type eq 1", "eventtype eq 'FlowRunIngestion'",
           "status eq 'Failed'", "status eq 'Running'", "status eq 'Waiting'"}

# --- Headers.

REQUEST_HEADERS = {
    "accept": {"application/json", "*/*"}, "content-type": {"application/json"}, "if-match": "etag", "odata-version": {"4.0"}, "odata-maxversion": {"4.0"},
    "prefer": {"odata.maxpagesize=500"},
}
RESPONSE_HEADERS = {
    "content-type": "media type", "retry-after": "digits", "www-authenticate": "challenge",
    **{name: "request id" for name in ("x-ms-request-id", "x-ms-service-request-id", "x-ms-correlation-id",
                                       "x-ms-correlation-request-id", "req_id", "traceparent")},
}
# Recognised, and left out whole.
LEFT_OUT = {
    "accept-encoding", "accept-ranges", "age", "allow", "alt-svc", "api-supported-versions", "authactivityid", "cache-control", "connection",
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
    "complete": "flag", "limited": "flag", "lossy": "flag", "unresolved": "number", "reasons": [{"inherently-lossy", "beyond-retention", "ingestion-gap", "stopped-early"}],
    "retention": {"28-days", "assumed-default"}, "gaps": ["told"],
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
RAW_STATES = {"Started", "Stopped", "Deleted", "Published", "Draft", "0", "1"}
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
        "command": {"flow disable", "flow delete", "admin flow disable", "admin flow delete", "admin flow restore",
                    "flow enable", "admin flow enable", "flow update", "run cancel", "envvar set", "connref bind", "admin flow add-co-owner", "admin flow remove-co-owner"}, "account": "address", "tenant": "id", "route": "told", "method": {"PATCH", "POST", "DELETE"},
        "url": "link", "body": {**CHANGES[0].body, "connectionid": "connection", **SHARED, **TAKEN_BACK, "withheld": "flag", "bytes": "size", "sha256": "hash"}, "if_match": "etag", "fingerprint": "hash", "digest": "hash",
        "effects": ["told"], "warnings": ["told"], "saved_definition": {"path": "out", "sha256": "hash", "read_at": "read at"},
        "target": {"environment": "id", "organisation": "id", "flow": "id", "name": "name", "owner": "id", "creator": "id",
                   "managed": {"true", "false"}, "kind": {"not stated in Dataverse, so it could be a flow of Copilot Studio"}, "state": STATES | {"running"}, "changed on": "told", "last changed": "time",
                   "run": "run", "started": "time", "connections": {"none"}, "applies": "told", "person": "name", "person's id": "id",
                   "variable": "id", "type": {"string"}, "set by": {"environment"}, "value now": "told", "new value": "told",
                   "reference": "id", "connector": APIS, "bound to": "connection", "connection": "connection", "its name": "name", "made by": "id"},
    },
}
STATUSES = {"succeeded", "failed", "running", "cancelled", "skipped", "unknown"}
# `duration_ms` is told anew, from the times that stand for the real ones.
WENT = {
    "status": STATUSES, "raw_status": RUN_STATUSES, "code": RUN_CODES, "error": {"code": RUN_ERRORS, "message": "message"},
    "started_at": "time", "ended_at": "time", "duration_ms": "duration",
}
PIECE = {"bytes": "size", "hidden": "flag"}
ONE_RUN = {**WENT, "id": "run", "trigger": "step", "tracking_id": "run", "trigger_type": TRIGGER_TYPES}
OUTPUT = {
    ("run", "list"): [ONE_RUN],
    ("run", "get"): {**ONE_RUN, "flow": {"name": "name", "reference": "reference"}},
    ("run", "actions"): [{
        **WENT, "name": "step", "type": ACTION["properties"]["actionType"], "position": "number", "repetition": "round",
        "rounds": [{"loop": "step", "index": "number"}], "inputs": PIECE, "outputs": PIECE}],
    ("run", "content"): {
        "file": "out", "bytes": "size", "stated_bytes": "size", "size_agrees": "flag", "content_type": "media type",
        "side": {"input", "output"}, "action": "step", "repetition": "round", "run": "run",
        "flow": {"name": "name", "reference": "reference"}},
    ("trigger", "list"): [{"name": "step", "state": ON_OFF, "created_at": "time", "changed_at": "time"}],
    ("trigger", "history"): [{**WENT, "id": "run", "fired": "flag", "run": "run", "tracking_id": "run"}],
    ("flow", "disable"): WRITE,
    ("flow", "delete"): WRITE,
    ("admin", "flow", "disable"): WRITE,
    ("admin", "flow", "delete"): WRITE,
    ("admin", "flow", "restore"): WRITE,
    ("admin", "flow", "add-co-owner"): WRITE,
    ("admin", "flow", "remove-co-owner"): WRITE,
    ("flow", "enable"): WRITE,
    ("admin", "flow", "enable"): WRITE,
    ("run", "cancel"): WRITE,
    ("flow", "update"): WRITE,
    ("flow", "definition"): {
        "file": "out", "bytes": "size", "format": {"paflow.definition/1"}, "source": {"dataverse", "flow-service"}, "reference": "reference",
        "name": "name", "state": STATES, "possible_secrets": []},
    ("flow", "diff"): {"same": "flag", "source": {"dataverse", "flow-service"}, "state": "never", "name": "never",
                       "content": [{"path": "place", "change": {"changed"}}]},
    ("flow", "list"): [ONE_FLOW],
    ("flow", "get"): {**ONE_FLOW, "environment": {"id": "id", "name": "name"}},
    ("admin", "run", "list"): [ONE_RUN],
    ("admin", "flow", "list"): [{**ONE_FLOW, "connectors": [APIS]}],
    ("admin", "flow", "overview"): [{
        **ONE_FLOW, "connectors": [APIS], "creator": {"name": "name", "disabled": "flag"},
        "recent_runs": {"last": ONE_RUN, "read": "number", "failed": "number", "unknown": "number", "more": "flag",
                        "kept_days": "number"}}],
    ("admin", "flow", "get"): {**ONE_FLOW, "connectors": [APIS], "environment": {"id": "id", "name": "name"}},
    ("admin", "flow", "uses"): [{"reference": "reference", "name": "name", "state": STATES, "operations": [{"CurrentWeather"}], "is_trigger": "flag"}],
    ("connection", "list"): [{"id": "connection", "title": "name", "connector": APIS, "health": {"connected"}, "statuses": [{"Connected"}],
                              "why": "message", "owner": "id", "created_at": "time"}],
    ("flow", "connections"): [{"key": APIS, "connector": APIS, "reference": "name", "connection": "connection", "bound": "flag",
                               "source": {"Embedded", "Invoker", "embedded", "invoker"},
                               "health": {"connected", "none", "unknown"}, "title": "name", "why": "message"}],
    ("flow", "owners"): [{"name": "name", "type": {"User", "Team"}, "role": {"Owner"}, "access": [{"ReadAccess", "WriteAccess"}],
                          "ids": {"entra": "id", "dataverse": "id"}, "disabled": "flag",
                          "seen_on": [{"flow-service", "dataverse"}]}],
    ("admin", "flow", "owners"): [{"name": "name", "type": {"User", "Team"}, "role": {"Owner", "CanEdit"}, "access": [EACH_RIGHT],
                          "ids": {"entra": "id", "dataverse": "id"}, "disabled": "flag",
                          "seen_on": [{"flow-service", "dataverse"}]}],
    ("solution", "list"): [{"id": "id", "name": "name", "title": "name", "version": "version", "managed": "flag", "installed_at": "time"}],
    ("solution", "flows"): [ONE_FLOW],
    ("connref", "list"): [{"id": "id", "name": "name", "title": "name", "connector": CONNECTORS, "connection": "connection",
                           "bound": "flag", "active": "flag", "managed": "flag", "owner": "id"}],
    ("envvar", "set"): WRITE,
    ("connref", "bind"): WRITE,
    ("envvar", "list"): [{"id": "id", "name": "name", "title": "name", "type": {"string", "number", "boolean"},
                          "managed": "flag", "set_by": {"environment", "default", "none"}, "value": "setting", "default": "setting"}],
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
