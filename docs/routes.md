# Routes

Every request that `paflow` can send to a service, apart from signing in. Made from `src/routes.rs` by `tests/documents.rs`. Do not edit it.

"Supported" is whether Microsoft lets others call it. The evidence is explained in [the specification](SPEC.md).

## Flow service

| Route | Request | Version | Callers | Pages | Supported | Evidence |
|---|---|---|---|---|---|---|
| `flow-service.environments` | GET `/providers/Microsoft.ProcessSimple/environments` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.environment` | GET `/providers/Microsoft.ProcessSimple/environments/{env}` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.flows` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.flow` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.runs` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.run` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.run-actions` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.run-action` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions/{action}` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.repetitions` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions/{action}/repetitions` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.scope-repetitions` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions/{action}/scopeRepetitions` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.repetition` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/actions/{action}/repetitions/{repetition}` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.triggers` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/triggers` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.trigger-history` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/triggers/{trigger}/histories` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.flow-permissions` | GET `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/permissions` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.admin-flows`, for administrators | GET `/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/v2/flows` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.admin-flow`, for administrators | GET `/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.admin-flow-permissions`, for administrators | GET `/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/permissions` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.admin-runs`, for administrators | GET `/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/runs` | 2016-11-01 | person | yes | no | Observed 2026-12-29 |
| `flow-service.flow-change` | **PATCH** `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}` | 2016-11-01 | person | no | no | Observed 2026-12-30 |
| `flow-service.flow-stop` | **POST** `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/stop` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.flow-delete` | **DELETE** `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.admin-flow-stop`, for administrators | **POST** `/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/stop` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.admin-flow-delete`, for administrators | **DELETE** `/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.admin-flow-restore`, for administrators | **POST** `/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/restore` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.admin-change-permissions`, for administrators | **POST** `/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/modifyPermissions` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.flow-start` | **POST** `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/start` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.admin-flow-start`, for administrators | **POST** `/providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}/start` | 2016-11-01 | person | no | no | Observed 2026-12-29 |
| `flow-service.run-cancel` | **POST** `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs/{run}/cancel` | 2016-11-01 | person | no | no | Observed 2026-12-29 |

## Power Platform API

| Route | Request | Version | Callers | Pages | Supported | Evidence |
|---|---|---|---|---|---|---|
| `power-platform-api.environments` | GET `/environmentmanagement/environments` | 2022-03-01-preview | person | yes | yes | Observed 2026-12-29 |
| `power-platform-api.environment` | GET `/environmentmanagement/environments/{env}` | 2022-03-01-preview | person | no | yes | Observed 2026-12-29 |
| `power-platform-api.flow-runs` | GET `/powerautomate/environments/{env}/flowRuns` | 2024-10-01 | person | yes | yes | Observed 2026-12-29 |
| `power-platform-api.flows` | GET `/powerautomate/environments/{env}/cloudFlows` | 2024-10-01 | person | yes | yes | Observed 2026-12-29 |
| `power-platform-api.flow-actions` | GET `/powerautomate/environments/{env}/flowActions` | 2024-10-01 | person | yes | yes | Observed 2026-12-29 |
| `power-platform-api.connections` | GET `/connectivity/environments/{env}/connections` | 2024-10-01 | person | yes | yes | Observed 2026-12-29 |

## Dataverse

| Route | Request | Version | Callers | Pages | Supported | Evidence |
|---|---|---|---|---|---|---|
| `dataverse.who-am-i` | GET `/api/data/v9.2/WhoAmI` | in the path | person, application | no | yes | Observed 2026-12-29 |
| `dataverse.flow-runs` | GET `/api/data/v9.2/flowruns` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.flow-events` | GET `/api/data/v9.2/flowevents` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.organizations` | GET `/api/data/v9.2/organizations` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.workflows` | GET `/api/data/v9.2/workflows` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.workflow` | GET `/api/data/v9.2/workflows({id})` | in the path | person, application | no | yes | Observed 2026-12-29 |
| `dataverse.workflow-table` | GET `/api/data/v9.2/EntityDefinitions(LogicalName='workflow')` | in the path | person, application | no | yes | Observed 2026-12-29 |
| `dataverse.solutions` | GET `/api/data/v9.2/solutions` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.solution-components` | GET `/api/data/v9.2/solutioncomponents` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.connection-references` | GET `/api/data/v9.2/connectionreferences` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.variables` | GET `/api/data/v9.2/environmentvariabledefinitions` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.variable-values` | GET `/api/data/v9.2/environmentvariablevalues` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.users` | GET `/api/data/v9.2/systemusers` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.teams` | GET `/api/data/v9.2/teams` | in the path | person, application | yes | yes | Observed 2026-12-29 |
| `dataverse.flow-shares` | GET `/api/data/v9.2/RetrieveSharedPrincipalsAndAccess(Target=@flow)` | in the path | person, application | no | yes | Observed 2026-12-29 |
| `dataverse.component-types` | GET `/api/data/v9.2/solutioncomponentdefinitions` | in the path | person | yes | yes | Observed 2026-12-30 |
| `dataverse.dependents` | GET `/api/data/v9.2/RetrieveDependentComponents(ObjectId=@id,ComponentType=@type)` | in the path | person | yes | yes | Observed 2026-12-30 |
| `dataverse.workflow-change` | **PATCH** `/api/data/v9.2/workflows({id})` | in the path | person | no | yes | Observed 2026-12-29 |
| `dataverse.variable-value-new` | **POST** `/api/data/v9.2/environmentvariablevalues` | in the path | person | no | yes | Observed 2026-12-30 |
| `dataverse.variable-value-change` | **PATCH** `/api/data/v9.2/environmentvariablevalues({id})` | in the path | person | no | yes | Observed 2026-12-30 |
| `dataverse.connection-reference-bind` | **PATCH** `/api/data/v9.2/connectionreferences({id})` | in the path | person | no | yes | Observed 2026-12-30 |
| `dataverse.workflow-delete` | **DELETE** `/api/data/v9.2/workflows({id})` | in the path | person | no | yes | Observed 2026-12-29 |

## Contents of runs

| Route | Request | Version | Callers | Pages | Supported | Evidence |
|---|---|---|---|---|---|---|
| `run-content.content` | GET `/{signed}` | none | person | no | no | Observed 2026-12-29 |
