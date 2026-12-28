# Power Automate research for the `ms-powerautomate-cli` Rust CLI

Compiled 2026-12-28. **No tenant was touched**: no token was requested and no Power Platform API was called. The only network activity was reading public web pages and DNS name lookups. Labels: **Docs** = Microsoft page read directly; **Community** = blogs, forums, issue trackers, or source code of the cloned clients (repo path given); **Inferred** = my reasoning, untested; **Search** = seen only in a search summary, page not opened. Dates in brackets are the page's own `updated_at` (not necessarily the date the statement was written).

**Corrected by later work.** [dataverse-for-flows.md](dataverse-for-flows.md), section 13, lists where a closer reading of Dataverse differs from this document. In short: the Dataverse `flowrun.status` values are not the flow service's; `flowrun.workflowid` is a string and the lookup is a separate column; Microsoft's documented Dataverse create sample does carry `authentication` in action inputs, against the rule recorded in section 5; and how the flow-service `name` maps to the Dataverse ids has two conflicting source-backed answers. Where the two documents disagree about Dataverse, that one is the later and closer reading.

Local source refs (all under the project's `research/`, read only, never built or run):

| Clone | Commit | What it is |
|---|---|---|
| `cli-microsoft365` | e824287b9 (2026-12-23) | PnP CLI for Microsoft 365; `src/m365/{flow,pa,pp}`, `src/Auth.ts` |
| `power-platform-skills` | 0d81f03 (2026-12-28) | Microsoft's agent plugins; `plugins/power-automate` ships the "FlowAgent" engine as one bundled file, `server/mcp.mjs` |
| `terraform-provider-power-platform` | 2f60a6e (2026-12-28) | Microsoft's Terraform provider (Go); hosts, clouds, api-versions. **Has no flow resource** |
| `power-automate-mcp-server` | 3e85c0c (2026-12-19) | Community MCP server; `docs/api-notes.md` records its author's live results |
| `Microsoft-Power-Automate-CLI` | 6119a6e (2025-12-02) | Community Python CLI (service principal, Flow + Power Apps hosts) |
| `PowerAutomate_MCP` | 2ffa03a (2026-08-22) | Community MCP server; borrows a first-party client ID |
| `mcp-power-automate` | 841ec1f (2026-05-31) | Community MCP server + browser extension that reuses the portal session's tokens |
| `power-automate-mcp` | 11fe865 (2026-12-28) | Community MCP server for Power Automate **for desktop** (Windows, local Designer). Not a cloud API client |
| `flowforger` 4d17814, `user-vik-power-automate-mcp-server` 79a7ccd, `Mr-M-tastic-Power-Automate-MCP` efd4b32, `powerplatform-mcp-docs` f5d0825 | | Smaller community clients, cited where used |

URL prefixes: `L` = https://learn.microsoft.com/en-us ; `REST` = https://learn.microsoft.com/en-us/rest/api/power-platform

Names used below: **Flow RP** = the resource provider at `api.flow.microsoft.com/providers/Microsoft.ProcessSimple`. **PPAPI** = Power Platform API, `api.powerplatform.com`. **Env PPAPI** = the per-environment host `{id}.environment.api.powerplatform.com`.

---
## 1. API surfaces

| Surface | Host and path | Token audience | api-version | Unique value | Status | Label |
|---|---|---|---|---|---|---|
| Flow RP | `api.flow.microsoft.com/providers/Microsoft.ProcessSimple/environments/{env}/flows...` | `https://service.flow.microsoft.com/` | `2016-11-01` | The only surface that reaches **non-solution flows**, run history with action inputs/outputs, trigger histories, callback URL, owners and run-only users, flow checker, resubmit/cancel | **"isn't supported"**: "Customers can use the unsupported APIs at `api.flow.microsoft.com` at their own risk. These APIs are subject to change, so breaking changes could occur." Still what every client here uses | Docs: L/power-automate/web-api [2026-12-05]; Community: all clones |
| Flow RP, admin scope | `.../providers/Microsoft.ProcessSimple/scopes/admin/environments/{env}/flows/{flow}` and `.../scopes/admin/environments/{env}/v2/flows` | same | `2016-11-01` | Any flow in the environment regardless of ownership; soft-deleted flows (`include=softDeletedFlows`); `restore`; `modifyPermissions` as admin | Unsupported, as above. **V1 admin list is gone**, see 1.2 | Community: `cli-microsoft365` `src/m365/flow/commands/flow-list.ts`, `recyclebinitem/*.ts`; `power-platform-skills` `server/mcp.mjs` |
| Env PPAPI, `powerautomate` | `https://{prefix}.{shard}.environment.api.powerplatform.com/powerautomate/flows...` | Flow audience (`service.flow.microsoft.com`), **not** the PPAPI audience | `1` | Same operations as Flow RP under a new host; what Microsoft's own plugin calls first, falling back to Flow RP when the host does not resolve | Not documented on Learn (none found). Path shape maps 1:1 to Flow RP | Community: `power-platform-skills` `server/mcp.mjs` (`ppapiBaseUrl`, `classicFlowRpUrl`) |
| Env PPAPI, `connectivity` | same host, `/connectivity/connectors/{c}/connections/{id}`, `/connectivity/connections` | `https://api.powerplatform.com` | `1` | Create, share, delete connections; consent link | Not documented on Learn in this form | Community: `power-platform-skills`; `terraform-provider-power-platform` `internal/services/connection/api_connection.go` |
| PPAPI, Power Automate | `api.powerplatform.com/powerautomate/environments/{env}/cloudFlows`, `/flowRuns?workflowId=`, `/flowActions` | `https://api.powerplatform.com/.default` | `2024-10-01` | The **only documented, versioned REST API for flows**. Three GETs, read-only. Filters by workflow id, owner, creator, dates; action search by connector and parameter | Reference pages carry no preview mark; added June 2025. 404 = "Environment does not have a Microsoft Dataverse database" | Docs: REST/powerautomate/cloud-flows/list-cloud-flows [2026-11-11], /flow-runs/list-flow-runs [2026-05-08], /flow-actions/list-flow-actions [2026-05-08]; L/power-platform/admin/programmability-whats-new-changed [2026-12-08] |
| PPAPI, Connectivity | `api.powerplatform.com/connectivity/environments/{env}/connections`, `/connectors` | PPAPI | `2024-10-01` | Documented list of connections and connectors | Listed in the reference | Docs: REST/connectivity/connections/list-connections |
| PPAPI, Environments | `api.powerplatform.com/environmentmanagement/environments` | PPAPI | `2024-10-01` | "List Environments For User"; `$filter`, `$top`, `$skip` | The operation is described as "(preview)" | Docs: REST/environmentmanagement/environments/list-environments-for-user |
| PPAPI, Resource Query | `POST api.powerplatform.com/resourcequery/resources/query` | PPAPI | `2024-10-01` | Tenant-wide inventory of flows, apps, connectors through Azure Resource Graph; 429 = "ARG throttling". Delegated only: 403 for a service principal | Listed in the reference | Docs: REST/resourcequery/resource-query/query-resources; L/power-platform/admin/power-platform-inventory [2026-12-23] |
| PPAPI, Workflows agent (DSR) | `api.powerplatform.com/workflowsagent/flows`, `/flows/{id}` DELETE, run and action exports | PPAPI | `2024-10-01` | Flows "owned by the calling user" in the "M365 Copilot workflows environment" only; has a documented `DELETE` | Added February 2026. Narrow scope: not a general flow API | Docs: REST/workflowsagent/dsr-compliance/get-flows, /delete-flow |
| BAP | `api.bap.microsoft.com/providers/Microsoft.BusinessAppPlatform/...` | `https://service.powerapps.com/` | `2020-10-01`, `2021-04-01`, others | Environments, `linkedEnvironmentMetadata.instanceApiUrl` (the Dataverse URL), admin apps, DLP policies (`/providers/PowerPlatform.Governance/v2/policies`), legacy package export | `2020-10-01` is "Generally available"; "also commonly referred to as Business Application Platform (BAP) API" | Docs: L/power-platform/admin/programmability-versioning-support [2026-12-04]; Community: Terraform `internal/services/{environment,dlp_policy}`, `cli-microsoft365` |
| Power Apps | `api.powerapps.com/providers/Microsoft.PowerApps/...` and a regional host | `https://service.powerapps.com/` | `2016-11-01` and later | Connections (`/connections?$filter=environment eq '{env}'`), connectors (`/apis`) | Undocumented | Community: `Microsoft-Power-Automate-CLI` `powerautomate_cli/client.py`; `power-automate-mcp-server` `docs/api-notes.md` |
| Dataverse Web API | `https://{org}.{region}.dynamics.com/api/data/v9.2/` | the org URL itself | `v9.2` | The **supported** way to manage solution-aware flows: `workflows` (category 5), `connectionreferences`, `solutions`, `flowruns`, `ExportSolution`/`ImportSolution`, `GrantAccess` | Supported and documented | Docs: L/power-automate/web-api [2026-12-05] |
| Runtime endpoint | Trigger URLs; `inputsLink`/`outputsLink` content URLs | SAS in the query string, or a Flow-audience token for an OAuth-restricted trigger | `2016-06-01` in trigger URLs | Starting a flow; reading action inputs and outputs | Supported as a feature, not as a management API | Docs: L/power-automate/limits-and-config [2026-12-16]; L/power-automate/oauth-authentication [2026-10-31] |
| Azure Resource Graph | ARG, table `PowerPlatformResources` | ARM | n/a | "the only programmatic access method that supports app-only authentication" for inventory | Supported | Docs: L/power-platform/admin/power-platform-inventory [2026-12-23] |
| Microsoft Graph | n/a | n/a | n/a | Nothing found for cloud flows. Microsoft's plugin uses Graph only to look up users for sharing | n/a | Search (one query); Community: `power-platform-skills` (`graphUsersSearchUrl`) |
| ARM | `management.azure.com/providers/Microsoft.ProcessSimple` | ARM | n/a | Nothing | **Retired**, see 1.2 | Community |

"Not documented on Learn (none found)" means I did not find a page, not proof that none exists.

### 1.1 What the three documented flow endpoints cover

| Operation | Path | Filters | Notes | Label |
|---|---|---|---|---|
| List Cloud Flows | `GET /powerautomate/environments/{environmentId}/cloudFlows` | `workflowId`, `resourceId`, `createdBy`, `ownerId` ("Dataverse ID"), created/modified date ranges | 200 with items, **204 when nothing matches**, 404 when the environment has no Dataverse | Docs |
| List Flow Runs | `GET .../flowRuns?workflowId={id}` | `workflowId` is required | Same status codes | Docs |
| List Flow Actions | `GET .../flowActions` | `workflowId`, `connector`, `isTrigger`, `parameterName`, `parameterValue`, `exact`, `parentProcessStageId` | Searches actions across flows, for example "which flows call this connector" | Docs |

- Identifiers are Dataverse ids (workflow id, owner system-user id), and a missing Dataverse database is a 404. So these read Dataverse tables, and a non-solution flow that has no Dataverse row will not appear. (Inferred; the pages do not say which flows are included.)
- No get-definition, enable, disable, update, delete, run, owners or callback operation is documented under `powerautomate`. Docs: reference table of contents, read 2026-12-28.
- Permissions `PowerAutomate.Flows.Read` and `PowerAutomate.Flows.Write` exist on the PPAPI resource. No documented endpoint needs `Write` yet. Docs: L/power-platform/admin/programmability-permission-reference [2026-07-11]; second sentence Inferred.
- PPAPI policy: a version is declared deprecated at least 12 months before retirement; "Error codes are changed" and "Paging is introduced to existing collections" are listed as **non-breaking**. So classify by status and tolerate new paging. Docs: programmability-versioning-support.

### 1.2 Retired or announced

| What | Evidence | Label |
|---|---|---|
| Calling the Flow RP through ARM (`management.azure.com`) | Error body seen December 2023: `{"error":"Calling Power Automate through ARM is no longer supported. Please use \"https://api.flow.microsoft.com/\" instead."}`. PnP moved hosts on 2023-12-17. No Microsoft page with this text found | Community: https://github.com/pnp/cli-microsoft365/issues/5715, commit 9860c955c |
| List Flows as Admin, V1 | Error seen June 2024: "The List Flows as Admin API is no longer supported. Please use the List Flows as Admin (V2) API." The connector reference now lists only "List Flows as Admin (V2)". V2 "returns only the identifying information about the flow. The flow definition and much of the metadata is not returned"; call Get Flow as Admin per flow | Community: https://github.com/pnp/cli-microsoft365/issues/6096; Docs: L/connectors/flowmanagement/ [2026-07-11] |
| Old trigger URLs on `logic.azure.com` | "Starting on November 30, 2025, the old URLs stop working and flows don't trigger". New URLs "might be longer than 255 characters". Only environments still on the "LogicApps" hosting type were affected; `Get-AdminFlowWithMigratingTriggerUrl` lists affected flows | Docs: L/troubleshoot/power-platform/power-automate/flow-run-issues/triggers-troubleshoot [2026-08-11]; L/power-automate/environment-architecture [2026-10-29] |
| Trigger URL path, again | "Starting on June 2, 2026, a change in the Power Automate proxy layer exposes the scale unit identifier in the HTTP trigger callback URL (for example, `/direct/cu/20/workflows/...` instead of `/direct/workflows/...`)... the old URL will continue to work." | Docs: same troubleshooting page |
| Copilot in the flow designer, and "Describe it to design it" | Both retired 2026-11-30. Microsoft's stated replacement: "the Power Automate plugin in a supported AI assistant that your organization approves, such as GitHub Copilot" | Docs: L/power-platform/important-changes-coming [2026-12-14] |
| Power Automate mobile app | Deprecated 2026-08-31 | Docs: same |
| Personal Microsoft accounts in Power Automate | Listed as deprecated. Dates not extracted | Docs: same |
| Unmanaged developer environments; Dataverse for Teams environments | Suspended, then deleted from 2027-01-15 and 2027-10-30 respectively; 28-day recovery. "Recovery turns off solution-aware cloud flows." | Docs: same |
| Power Platform request transition period | Ends "in a phased rollout starting April 2027" for flows under user licences | Docs: L/power-platform/admin/api-request-limits-allocations [2026-11-11] |

Treat every Flow RP and Env PPAPI route as unversioned: record fixtures, tolerate unknown fields, and never assume an error body is an object. (Inferred)

---
## 2. Authentication

### 2.1 Audience per surface

| Surface | Delegated user | Service principal | Label |
|---|---|---|---|
| Flow RP, Env PPAPI `powerautomate` | Works. Community clients ask for `https://service.flow.microsoft.com/.default`, `//.default`, `/User`, `//user_impersonation`, or named scopes `Flows.Read.All` + `Flows.Manage.All` | Partly. "Cmdlets related to Flow are supported for service principal authentication in situations where a license isn't required". One community author notes app-only "generally cannot see personal 'My Flows'" | Docs: L/power-platform/admin/powershell-create-service-principal [2026-08-14]; Community: `power-automate-mcp-server` README |
| PPAPI (`api.powerplatform.com`) | Works. "Power Platform API uses delegated permissions only at this time." | "don't use application permissions. Instead... assign it an RBAC role" (Reader, Contributor, Owner, RBAC administrator; tenant, environment-group or environment scope). **The RBAC tutorial is marked preview.** Token scope is still `https://api.powerplatform.com/.default` | Docs: L/power-platform/admin/programmability-authentication-v2 [2026-12-11]; L/power-platform/admin/programmability-tutorial-rbac-role-assignment [2026-12-12] |
| PPAPI Resource Query | Works | **403** for a service principal or managed identity; use Azure Resource Graph | Docs: power-platform-inventory |
| BAP, Power Apps | Works; scope `https://service.powerapps.com//.default` (double slash as printed) | Works after the app is registered as a management app (2.4) | Docs: L/power-platform/admin/programmability-authentication [2026-12-18] |
| Dataverse | Works with the user's security roles | Works as an **application user** in that environment, with a security role. "Environment management permissions don't automatically grant Dataverse data access." | Docs: L/power-automate/web-api |
| Trigger URL | SAS in the URL, or a bearer token whose `aud` is the Flow audience when the trigger is restricted to tenant users | Same; the trigger's allowed-users list accepts service principal object ids | Docs: L/power-automate/oauth-authentication |

`cli-microsoft365` still asks for an **ARM-audience** token (`https://management.azure.com/`) and sends it to `api.flow.microsoft.com`; its flow commands are delegated-only and refuse any cloud but public. Community: `src/Auth.ts` (`getResourceFromUrl`), `src/m365/base/PowerAutomateCommand.ts`. Whether the Flow RP still accepts that audience is untested here.

### 2.2 Permissions that exist

| Resource | App id | Permissions | Label |
|---|---|---|---|
| Power Platform API | `8578e004-a5c6-46e7-913e-12f58912df43`, "the same app ID in every cloud" | Delegated only. Relevant: `PowerAutomate.Flows.Read`, `PowerAutomate.Flows.Write`, `Connectivity.Connections.Read`, `Connectivity.Connectors.Read`, `EnvironmentManagement.Environments.Read`, `ResourceQuery.Resources.Read`, `Authorization.RoleAssignments.Read/Write`; also `AiFlows.*`, `CopilotFlows.*` | Docs: programmability-permission-reference [2026-07-11] |
| Microsoft Flow Service ("Power Automate") | `7df0a125-d3be-4c96-aa54-591f83ff541c` | Delegated `Flows.Read.All`, `Flows.Manage.All`, `Activity.Read.All`, `Approvals.Manage.All`, `User`. **No Microsoft page listing these was found**; names come from client code and READMEs | Community: `power-automate-mcp-server` README, `powerplatform-mcp-docs` README and INSTALL, `flowforger` `packages/cli/src/auth.ts` |
| PowerApps Service | `475226c6-020e-4fb2-8a90-7a972cbfc1d4` | Delegated `User` ("Access the Power Apps Service API") | Docs: programmability-authentication (legacy) |
| Dataverse ("Dynamics CRM") | `00000007-0000-0000-c000-000000000000` | `user_impersonation` | Community: `flowforger` |

If "Power Platform API" is missing from the picker, create its service principal: `az ad sp create --id 8578e004-a5c6-46e7-913e-12f58912df43`. Docs: programmability-authentication-v2.

### 2.3 Does a custom public-client app work?

- **PPAPI: yes, documented.** Register a single-tenant app, add delegated PPAPI permissions, add redirect `https://login.microsoftonline.com/common/oauth2/nativeclient`, grant admin consent (or let users consent). "Allow public client flows" is needed only for the password grant: "For interactive browser or device code flows, you don't need to enable this setting." Docs: programmability-authentication-v2.
- **Flow RP: reported to work, not documented.** One author's record of a live run (2026-06-02) found four separate failures before success. Community: `power-automate-mcp-server` `docs/api-notes.md`.

| Missing piece | Error reported |
|---|---|
| Authority `common` instead of a tenant id, with a resource scope | `AADSTS50059` |
| No Microsoft Flow Service delegated permission on the app | `AADSTS650057` |
| `.default` on an app that also holds incrementally consented scopes | `AADSTS650051`; ask for the named scopes instead |
| "Allow public client flows" off, device-code grant | `invalid_client` at redemption |

- **Contradiction**: Docs say device code does not need the public-client toggle; the community record says it does. They describe different resources (PPAPI v Flow) and may both be right. Test it.
- Whether a user may consent to `Flows.Read.All` and `Flows.Manage.All` without an admin is not documented. The community record used admin consent. Under the managed consent policy that new tenants get by default, expect admin consent. (Inferred)
- Reading a connection's health needed no second token: the Flow-audience token was accepted on the regional Power Apps host named in the environment's `properties.runtimeEndpoints["microsoft.PowerApps"]`. Community: same notes.

### 2.4 Service principal as a management app

| Step | Detail | Label |
|---|---|---|
| Register | `pac admin application register --application-id <id>` or `New-PowerAppManagementApp -ApplicationId <id>`; lists through `GET api.bap.microsoft.com/providers/Microsoft.BusinessAppPlatform/adminApplications?api-version=2020-06-01` | Docs: L/power-platform/developer/cli/reference/admin [2026-09-11]; powershell-create-service-principal; Community: `cli-microsoft365` `src/m365/pp/commands/managementapp` |
| Effect | "this gives the SPN / client application same permissions as a tenant admin". "Granular roles and permissions can't be assigned to limit their capabilities." | Docs |
| Who can register | "Login interactively with a tenant administrator for Power Platform", then register; "there's no way to do this via the Power Platform admin center" | Docs |
| Flow limits | Flow cmdlets work only "where a license isn't required" | Docs |
| Newer alternative | PPAPI RBAC role assignment for the service principal (preview): built-in Reader `c886ad2e-27f7-4874-8381-5849b8d8a090`, Contributor `ff954d61-a89a-4fbe-ace9-01c367b89f87`. The caller needs Power Platform Administrator or the RBAC administrator role | Docs: RBAC tutorial |

A management app is all-or-nothing tenant administration. A CLI should say so before helping anyone create one. (Inferred)

### 2.5 Borrowed first-party client IDs

| Client ID | Known as | Used by | Label |
|---|---|---|---|
| `04b07795-8ddb-461a-bbee-02f9e1bf7b46` | Azure CLI | `user-vik-power-automate-mcp-server` `index.js`, `Mr-M-tastic-Power-Automate-MCP` `src/auth.ts`, as their default; and indirectly by Microsoft's plugin, which shells out to `az account get-access-token --resource https://service.flow.microsoft.com` | Community |
| `9cee029c-6210-4654-90bb-17e6e9d36617` | Named only `DEFAULT_CLIENT_ID` in the code; widely reported to be the Power Platform CLI's app. Not confirmed from a Microsoft page | Microsoft's plugin, for its separate MSAL sign-in to the connectivity endpoints | Community: `power-platform-skills` `server/mcp.mjs` |
| `51f81489-12ee-4a9e-aaae-a2591f45987d` | "Dynamics 365 Example Client" in the code's own comment | `PowerAutomate_MCP` `src/auth/token.ts`, with scope `https://service.flow.microsoft.com//user_impersonation`, chosen because it needs "no app registration" and no admin consent | Community |
| none: session tokens | Tokens captured from the signed-in portal tab by a browser extension | `mcp-power-automate` `extension/` | Community |

Risk in borrowing: Microsoft can change a first-party app's pre-authorised resources, redirect URIs or Conditional Access treatment without notice; sign-in logs attribute the activity to "Azure CLI" or another Microsoft product, which defeats the tenant's audit and app-governance controls; a tenant that blocks or restricts that app breaks the tool; and the tool cannot ask for less than the first-party app is pre-authorised for. PnP made every tenant register its own app on 2024-09-09 for the same reasons (see the SharePoint research). Recommendation: require the user's own client ID, offer a registration helper, ship no shared app, and make "use the token `az` or `pac auth token` already has" an explicit opt-in. (Inferred)

### 2.6 Sovereign clouds

| Cloud | Authority | Flow RP host | Flow audience (Docs) | BAP | Power Apps | PPAPI | Env PPAPI suffix |
|---|---|---|---|---|---|---|---|
| Public | login.microsoftonline.com | api.flow.microsoft.com | `https://service.flow.microsoft.com/` | api.bap.microsoft.com | api.powerapps.com | api.powerplatform.com | environment.api.powerplatform.com |
| GCC | login.microsoftonline.com | gov.api.flow.microsoft.us | `https://gov.service.flow.microsoft.us/` | gov.api.bap.microsoft.us | gov.api.powerapps.us | api.gov.powerplatform.microsoft.us | environment.api.gov.powerplatform.microsoft.us |
| GCC High | login.microsoftonline.us | high.api.flow.microsoft.us | `https://high.service.flow.microsoft.us/` | high.api.bap.microsoft.us | high.api.powerapps.us | api.high.powerplatform.microsoft.us | environment.api.high.powerplatform.microsoft.us |
| DoD | login.microsoftonline.us | api.flow.appsplatform.us | `https://service.flow.appsplatform.us/` | api.bap.appsplatform.us | api.apps.appsplatform.us | api.appsplatform.us | environment.api.appsplatform.us |
| China | login.chinacloudapi.cn | not found in any source | `https://service.powerautomate.cn/` | api.bap.partner.microsoftonline.cn | api.powerapps.cn | api.powerplatform.partner.microsoftonline.cn | not found |

- Audience column: Docs, L/power-automate/oauth-authentication [2026-10-31]: "You must match the audience values exactly, including trailing slashes." That page gives them for trigger tokens; that the management API uses the same audience is Community for public, GCC and GCC High, and Inferred for DoD and China.
- Hosts: Community, Terraform `internal/constants/constants.go` and `power-platform-skills` `server/mcp.mjs` (`CLOUD_ENDPOINTS`). Portal hosts for the US clouds are Docs: L/power-automate/us-govt [2026-12-05].
- **Contradiction**: Microsoft's plugin says the DoD Flow audience "cannot be inferred from DNS" and refuses to guess; the Learn page above states it.
- **Contradiction**: the Terraform clone sets GCC High's PPAPI domain and scope to `api.appsplatform.us` (the DoD value) while its own comment and Microsoft's plugin say `api.high.powerplatform.microsoft.us`. The plugin adds that `high.api.` "has no DNS record". A name lookup on 2026-12-28 agreed: `api.high.powerplatform.microsoft.us` resolved and `high.api.powerplatform.microsoft.us` did not. Use the plugin's value.
- Env PPAPI host: strip dashes from the environment id (keeping a `default` prefix for `Default-{tenantId}` environments), then split the last **2** hex characters (public) or **1** (US clouds) into their own label: `{prefix}.{shard}.environment.api.powerplatform.com`. Terraform builds a tenant-scoped `…{shard}.tenant.api.powerplatform.com` the same way. "Older Default environments and some regional tenants never received per-environment PPAPI DNS provisioning", hence the fallback to Flow RP. Community: `power-platform-skills` (`ppapiBaseUrl`, `isPpapiDnsFailure`); Terraform `internal/helpers/uri.go`.
- Dataverse domains: `dynamics.com` (public, and GCC as `crm9`), `microsoftdynamics.us` (GCC High), `crm.appsplatform.us` (DoD), `dynamics.cn`. Community: Terraform constants.
- Feature gaps: adding a SharePoint list as co-owner "isn't available in GCC High and DoD tenants". Docs: L/power-automate/create-team-flows [2026-11-19].
- `pac auth create --cloud` accepts `Public`, `UsGov`, `UsGovHigh`, `UsGovDod`, `China`, `UsNat`, `UsSec`. The admin PowerShell `-Endpoint` accepts `prod, preview, tip1, tip2, usgov, usgovhigh, dod, china`. Docs: L/power-platform/developer/cli/reference/auth [2026-10-23]; L/power-platform/admin/powerapps-powershell [2026-12-18].

---
## 3. Flow model

### 3.1 Solution-aware v non-solution

| | Solution-aware flow | Non-solution flow ("My flows") | Label |
|---|---|---|---|
| Stored as | Dataverse `workflow` row, `category = 5` ("Modern Flow"); definition and connection references in `clientdata` (string-encoded JSON, max length 1,073,741,823) | Flow RP only, as far as the documentation commits | Docs: web-api; L/power-apps/developer/data-platform/reference/entities/workflow [2026-09-17] |
| Supported API | Dataverse Web API | None. Flow RP only. "Don't assume that they apply to every flow listed under My flows." | Docs: web-api |
| PPAPI list endpoints | Yes | Not expected (Inferred, see 1.1) | |
| Change owner | Yes, with `prvChangeOwnerIdOfWorkflow`; afterwards "the original owner and the new owner become co-owners" | **No**: "the owner is part of the flow identity". Add it to a solution first, or export/import, Save as, Send a copy | Docs: L/power-automate/change-cloud-flow-owner [2026-12-16] |
| Drafts and version history | Yes. "Draft records expire after six (6) months, and published records expire after 12 months." | No | Docs: L/power-automate/drafts-versioning [2026-12-02] |
| Run history in Dataverse (`flowrun`) | Yes | No: "Only solution cloud flows... can have their run history stored in Dataverse." | Docs: L/power-automate/dataverse/cloud-flow-run-metadata [2026-10-29] |
| Process licence, flow groups | Yes ("The flow must be in a solution") | No | Docs: api-request-limits-allocations |
| Export | Solution zip (`ExportSolution`) | Legacy package zip; cannot be imported where "Create in Dataverse solutions" is on | Docs: L/power-automate/export-import-flow-non-solution [2026-10-31] |
| Per-user cap | none stated | 600 flows owned by one user | Docs: limits-and-config |
| Connections | Connection references (`connectionreferences` table, logical names) | Direct connection names | Docs: web-api (the `connectionReferenceLogicalName` in `clientdata`) |

- Two ids: `workflowid` ("unique identifier for a cloud flow across all imports") and `workflowidunique` ("for this installation"). The table also has `resourceid` ("For internal use only"); PPAPI and `pac` take both a `workflowId` and a `resourceId` filter. The Flow RP flow name is a third GUID that may equal either. Map them explicitly and never assume one from another. Docs for the columns; last two sentences Inferred.
- Category values: 0 workflow, 1 dialog, 2 business rule, 3 action, 4 business process flow, **5 Modern Flow**, 6 desktop flow, **7 AI Flow**. A `modernflowtype` column distinguishes kinds of modern flow. Docs: workflow entity reference.
- Flow RP listing: `…/flows?api-version=2016-11-01&$filter=search('personal')` or `search('team')`, and `&include=includeSolutionCloudFlows` to include solution flows. PnP added `--withSolutions` for this; it has a run of "does not return all flows" reports (#776, #5981, #6171) whose causes I did not trace. Community: `cli-microsoft365` `flow-list.ts`.
- "Power Automate admin APIs now fully support solution cloud flows", including ones never turned on (GA 2024-06-05). Docs (archived release plan): L/power-platform/release-plan/2024wave1/power-automate/manage-unpublished-solution-aware-cloud-flows-using-admin-apis.
- Admins can move flows into solutions in bulk with `Add-AdminFlowsToSolution`. A per-environment setting creates new flows in solutions by default; whether it is on by default is reported inconsistently. Docs: powerapps-powershell; Search for the default.

### 3.2 Ownership and sharing

| Role | Flow RP `roleName` | Can | Label |
|---|---|---|---|
| Owner (creator) | `Owner` | Everything, including delete | Docs: change-cloud-flow-owner |
| Co-owner | `CanEdit` | "view run history, edit the flow, and use its embedded... connection within that flow". The connection keeps the permissions of the account that created it, which can exceed the co-owner's own | Docs: create-team-flows; Community for the role name (`owner-ensure.ts`) |
| Run-only user | `CanView` | Trigger an instant flow only; the owner chooses whether they bring their own connection or use the embedded one | Docs; Community for the role name |
| Group or SharePoint list as co-owner | principal type `Group` | Everyone with edit access to the list can edit the flow | Docs |
| Admin | n/a | "If an administrator wants to make changes to a flow, they must first make themselves an owner or co-owner." | Docs: change-cloud-flow-owner |

- Flow RP: `GET …/flows/{id}/permissions`, `POST …/modifyPermissions` with `{"put":[{"properties":{"principal":{"id","type"},"roleName"}}]}` or a `delete` list; the admin form adds `/scopes/admin`. The permissions list does **not** return a display name, only the principal id. Community: `cli-microsoft365` `owner/*.ts`; `power-automate-mcp-server` notes.
- Dataverse: `GrantAccess`, `ModifyAccess`, `RevokeAccess`, `RetrieveSharedPrincipalsAndAccess` on the workflow row. Docs: web-api.
- Sharing needs a licence: "The Power Automate Free license doesn't include flow sharing." Docs: create-team-flows.
- "ensure only adds co-owners": an admin cannot change the real owner of a non-solution flow through the Flow RP. Community: `cli-microsoft365` issue #5373.
- An admin who is not an owner could not list another user's run history without the admin route: the error named a missing `shared_logicflows` connection permission. Community: issue #3709 (2022).

**Orphaned flows.** "An orphaned flow is a flow that no longer has a valid owner. These flows can fail if they use connections tied to that user account." Found in the admin center as an empty Owners column; fixed by adding a co-owner (`Set-AdminFlowOwnerRole -PrincipalType User -RoleName CanEdit -PrincipalObjectId …`). There is no documented "orphaned" flag, so a CLI must derive it: list owners, then resolve each principal in Entra. Docs: L/troubleshoot/power-platform/power-automate/flow-management/manage-orphan-flow-when-owner-leaves-org [2026-06-30]; last sentence Inferred.

### 3.3 States

| Flow RP `properties.state` | Dataverse `statecode` / `statuscode` | Meaning | Label |
|---|---|---|---|
| `Started` | 1 Activated / 2 | On | Docs: workflow entity; Community for the Flow RP strings |
| `Stopped` | 0 Draft / 1 | Off. Flows created through Dataverse start here | Docs: web-api |
| `Suspended` | 2 Suspended / **3 `CompanyDLPViolation`** | Turned off by the service | Docs: workflow entity |
| `Deleted` | n/a | Soft-deleted; visible only in the admin V2 list with `include=softDeletedFlows` | Community: `recyclebinitem-list.ts` |

The only documented `statuscode` for Suspended is the DLP one; other causes surface in `suspensionreasondetails` (500 characters) and, on the Flow RP, in fields the connector schema calls "Flow suspension reason" and "Flow estimated suspension time" (`$expand=properties.estimatedsuspensiondata`; V2 list option `expandSuspensionInfo`). Docs: workflow entity, flowmanagement connector; Community: `flow-get.ts` for the expand.

| Cause of being turned off | Timing | Label |
|---|---|---|
| DLP policy violation | "Enforcement is asynchronous and occurs within 24 hours"; a weekly consistency job; cloud flows "suspended in the previous seven (7) days are re-activated automatically if they no longer violate" | Docs: L/power-automate/prevent-data-loss [2026-10-29] |
| Trigger or actions failing continuously | 14 days | Docs: limits-and-config |
| No trigger activity | 90 days, with 30 days' notice; not applied to owners with premium or capacity licences | Docs: same |
| Consistently throttled | 14 days | Docs: same |
| Premium flow whose owner lost the licence, or owner left | "downgraded to lower performance... turned off in 14 days if no action is taken" | Docs: L/power-platform/admin/power-automate-licensing/faqs [2026-12-17] |
| Environment recovered after soft delete | "Recovery turns off solution-aware cloud flows." | Docs: important-changes-coming |
| Restored after deletion | "it defaults to the disabled state" | Docs: L/power-automate/how-tos-restore-deleted-flow [2026-09-25] |

Turning a flow off does not stop work in progress: "All in-progress and pending runs continue until they finish." Deleting cancels them. Docs: limits-and-config.

---
## 4. Reads

| Read | Flow RP (unsupported) | Supported route | Notes | Label |
|---|---|---|---|---|
| Environments | `GET /providers/Microsoft.ProcessSimple/environments` | PPAPI `environmentmanagement/environments` (preview); BAP `…/environments?api-version=2020-10-01` | Default environment id is `Default-{tenantId}`. BAP `linkedEnvironmentMetadata.instanceApiUrl` gives the Dataverse URL. Env PPAPI needs the id first, so discovery cannot start there | Community: `cli-microsoft365`, `power-automate-mcp-server` notes, `power-platform-skills` |
| List flows | `…/flows` with the filters in 3.1; admin: `…/scopes/admin/environments/{env}/v2/flows` | Dataverse `workflows?$filter=category eq 5`; PPAPI `cloudFlows` | Admin V2 returns identifiers only. One report of the admin list returning 5 flows of many (#5981): follow `nextLink` and verify counts | Docs, Community |
| Get flow and definition | `…/flows/{id}?$expand=…` returns `properties.definition` and `properties.connectionReferences` | Dataverse `workflows({id})?$select=clientdata` | PnP expands `swagger, properties.connectionreferences.apidefinition, properties.definitionsummary.operations.apioperation, operationDefinition, plan, properties.throttleData, properties.estimatedsuspensiondata, properties.licenseData` | Community: `flow-get.ts` |
| Connections | none on the Flow RP host: "every path 404s" | PPAPI `connectivity/environments/{env}/connections`; Power Apps host `…/connections?$filter=environment eq '{env}'` | A broken connection shows `status: "Error"` | Docs: list-connections; Community: `power-automate-mcp-server` notes |
| Connection references | inside the flow's `properties.connectionReferences` | Dataverse `connectionreferences?$filter=statecode eq 0`; `ListConnectionReferences` message on `workflow` | Reference modes: `Embedded` (flow's stored credential) or `Invoker` (caller's) | Docs: workflow entity; Community: `power-platform-skills` `references/connection-patterns.md` |
| Run history | `…/flows/{id}/runs?$filter=status eq 'Failed' and startTime ge … and startTime lt …&$top=` | PPAPI `flowRuns`; Dataverse `flowruns` (solution flows only) | Status values seen: `Succeeded`, `Running`, `Failed`, `Cancelled` | Community: `run-list.ts` |
| Run detail and actions | `…/runs/{run}?$expand=properties/actions`; `…/runs/{run}/actions`; `…/actions/{a}/repetitions` for loop iterations | none | A plain run GET has "no per-action `actions` array" | Community: `run-get.ts`, `power-automate-mcp-server` notes, `power-platform-skills` |
| Action inputs and outputs | `properties.inputsLink.uri` / `outputsLink.uri`, with `contentSize` | none | SAS-signed URLs. Fetch **without** an Authorization header: adding one fails with `DirectApiRequestHasMoreThanOneAuthorization` | Community: `power-platform-skills` `references/error-troubleshooting.md` |
| Trigger history | `…/flows/{id}/triggers`, `…/triggers/{t}/histories/{run}` | none | Trigger name comes from the definition; `manual` for instant and HTTP flows | Community: `run-resubmit.ts` |
| Callback URL | `POST …/triggers/{t}/listCallbackUrl` | Connector action "List Callback URL" | The result is a credential. Regenerate with `…/regenerateAccessKey`, which Microsoft documents via browser dev tools against `api.flow` | Docs: L/power-automate/regenerate-sas-key [2026-10-29]; Community |
| Flow checker | `POST …/flows/{id}/checkFlowErrors` and `/checkFlowWarnings` with the definition as body | none | PnP runs both before a PATCH | Community: `flow-set.ts` |
| Owners | see 3.2 | Dataverse `RetrieveSharedPrincipalsAndAccess` | | |
| Soft-deleted flows | admin V2 list with `include=softDeletedFlows`, then filter `state == 'Deleted'` | `Get-AdminFlow -IncludeDeleted $true` | | Community; Docs |
| DLP policies | none | BAP `providers/PowerPlatform.Governance/v2/policies` | A CLI can show policies; which policy suspended a flow is only in the suspension text | Community: Terraform `internal/services/dlp_policy` |
| Tenant inventory | none | PPAPI Resource Query; ARG | Covers "all cloud flows you create in Power Automate", agent flows, and Copilot workflows | Docs: power-platform-inventory |
| Licence and throttle data | `$expand=properties.throttleData, properties.licenseData`, `plan` | PPAPI `licensing/…/User Per Flow Capacity Source` | Dataverse columns `billingcontext`, `licensee`, `licenseentitledby`, `planverified` exist on `workflow` | Community; Docs: workflow entity |
| Analytics | not researched | Admin center downloadable reports (preview) | No API was looked for beyond the reference table of contents | |

**Retention.** Two numbers, both documented. The service keeps runs 30 days: "Run retention in storage | 30 days | Run retention is calculated using a run's start time." The Dataverse `flowrun` copy defaults to 28 days (`FlowRunTimeToLiveInSeconds` = 2,419,200 on the organization row; selectable 28, 14, 7 days or Disabled; 0 "stops all ingestion"). The `flowrun` data "might be incomplete for many reasons"; a `flowevent` table signals skipped runs, and "The lack of signals doesn't mean that the data set is complete." So a Dataverse-backed run list is `Completeness`-partial by nature. Docs: limits-and-config; cloud-flow-run-metadata.

**`flowrun` columns** (elastic table, partitioned by user): `name`, `workflowid`, `resourceid`, `starttime`, `endtime`, `durationinms`, `status`, `errorcode`, `errormessage`, `triggertype`, `parentrunid`, `isprimary`, `ttlinseconds`, `modernflowtype`. No inputs or outputs. Docs: L/power-apps/developer/data-platform/reference/entities/flowrun [2026-09-17].

**Paging.** Flow RP answers `{ "value": [...], "nextLink": "…" }`; the link carries a skip token. Microsoft's plugin accepts `@odata.nextLink`, `odata.nextLink`, `nextLink` or `nextPageLink`, and `continuationToken` or `nextPageToken`, and validates a link's origin before following it. PPAPI DSR lists use `nextLink` plus a `continuationToken` parameter; PPAPI environments use `$top` and `$skip`. The three flow list pages document no paging at all. No page size for the Flow RP is documented; clients send `$top` of 50 or 100. Community: `power-platform-skills` (`LINK_KEYS`); Docs for PPAPI.

**Secure inputs and outputs.** When an action has secure inputs or outputs turned on, the designer hides the content. How the run-actions API represents that (missing link, redacted body, or an error) was not established. Assumption until observed.

---
## 5. Writes and their hazards

| Write | Call | Hazards | Reversible | Label |
|---|---|---|---|---|
| Enable | Flow RP `POST …/flows/{id}/start` (admin: `/scopes/admin/…`); Dataverse `PATCH workflows({id})` `{"statecode":1}` | Acceptance is not proof it started. Microsoft's plugin reports `started`, `not_started` or `unverified` and trusts only a read-back. Webhook triggers register on enable and can fail on the connection's rights. A flow re-enabled after a long stop may process a backlog (Inferred) | Yes | Community: `flow-enable.ts`, `power-platform-skills` troubleshooting |
| Disable | `POST …/stop`; `{"statecode":0}` | In-flight runs continue | Yes | Docs: limits-and-config |
| Create | Flow RP `POST …/flows` `{properties:{displayName,state,definition,connectionReferences}}` → 201; Dataverse `POST workflows` with `category 5`, `type 1`, `primaryentity "none"`, `clientdata` → 204 + `OData-EntityId` | **Not idempotent**: a retry creates a second flow. Dataverse-created flows start off | Delete it | Docs: web-api; Community: `power-automate-mcp-server` notes |
| Update definition | Flow RP `PATCH …/flows/{id}` → 200; Dataverse `PATCH workflows({id})` with `clientdata` | Lost update: the documented sample sends `If-Match: *`, which overwrites blindly. Microsoft's plugin binds to the row's ETag and has a code, `ConcurrencyNotEnforced`, for tables that do not honour it. The definition must carry `$connections` and `$authentication` parameters (a missing one gives `500 NullReferenceException`), and must **not** carry `authentication` in action inputs (`WorkflowRunActionInputsInvalidProperty`). The read shape and the write shape differ, so a naive read-modify-write fails or drops fields; PnP has a `sanitizeDefinition` step | Only from your own backup (non-solution), or version history (solution) | Community: `power-platform-skills` `references/error-troubleshooting.md`; `flow-set.ts` |
| Connection reference binding | part of the update | A save can be rejected and still change the references (`FlowWriteRejectedReferenceDrift`, outcome `partially_applied`). Solution flows keep references in the saved definition; adding or rebinding a connector through the API can be refused (`ConnectionReferenceUpdateUnsupported`). `Invoker` mode breaks API-triggered runs (`InvokerConnectionOverrideFailed`) | Partly | Community: same |
| Delete | Flow RP `DELETE …/flows/{id}`; Dataverse `DELETE workflows({id})` | Cancels all in-progress and pending runs. Status codes are unreliable: one client saw **204 for a flow that does not exist** (2019), another **200 with an empty body** for a real delete (2026). Read back instead | 21 days, by an admin | Docs: limits-and-config; Community: `flow-remove.ts`, `power-automate-mcp-server` notes |
| Restore | `POST …/scopes/admin/environments/{env}/flows/{id}/restore`; `Restore-AdminFlow`; connector "Restore Deleted Flow as Admin" | "within 21 days of deletion", solution and non-solution alike; after that "Microsoft Support, can't restore them". Comes back disabled. Environment admin only | n/a | Docs: how-tos-restore-deleted-flow |
| Run | `POST …/triggers/{t}/run`; or the callback URL; or the "Logic Flows" connector runtime with an `https://apihub.azure.com` token | Starts real work with real connections. Three transports with different rules: six trigger kinds (`PowerApp`, `PowerAppV2`, `Button`, `ApiConnection`, `PowerPages`, `Skills`) reject a body over the SAS URL (`DirectApiAuthorizationRequired`, `MisMatchingOAuthClaims`); the management path leaves `triggerBody()` null. The run id comes back in `x-ms-workflow-run-id` with a 202. The connector does not validate required inputs | **No** | Community: `power-platform-skills` (`runFlowViaLogicFlowsConnector`), measured by its authors |
| Resubmit | `POST …/triggers/{t}/histories/{run}/resubmit` | Repeats every side effect of the original run with the original trigger payload | **No** | Community: `run-resubmit.ts`; Docs: connector "Resubmit Flow" |
| Cancel run | `POST …/runs/{run}/cancel`; Dataverse bound action `workflows({id})/Microsoft.Dynamics.CRM.CancelAllCloudFlowRuns` | Actions already executed are not undone. Cancel-all is unbounded in effect and "might take significant time" with thousands of runs | **No** | Community; Docs: limits-and-config for timing |
| Owners and run-only users | `modifyPermissions` (3.2) | Adding a co-owner grants use of the embedded connections. Removing an owner whose credentials back a connection breaks the flow | Yes | Docs: create-team-flows |
| Change owner | Dataverse `PATCH` with `ownerid@odata.bind` (solution flows only) | Changes whose licence and request quota the flow runs under; an unlicensed new owner means the flow is turned off after a grace period | Yes | Docs: change-cloud-flow-owner; web-api |
| Export, legacy package | BAP `POST …/environments/{env}/listPackageResources` then `/exportPackage` (api-version `2016-11-01`), then download `packageLink.value` | Download link is pre-signed: PnP fetches it with no token. Only an owner or co-owner can export. History of 403, wrong-audience and gateway-timeout bugs (#2091, #2573, #3393). Microsoft steers ALM to solutions | n/a (read) | Docs: export-import-flow-non-solution; Community: `flow-export.ts` |
| Export, definition | Flow RP `GET …/flows/{id}`; also `…/exportToARMTemplate` | Not importable as is | n/a | Community |
| Export / import, solution | Dataverse `ExportSolution` (base64 zip in the response), `ImportSolution`, `ImportSolutionAsync`, `StageSolution` | `OverwriteUnmanagedCustomizations: true` is needed to update existing flows, and overwrites them. `PublishWorkflows` "doesn't apply" to cloud flows, so imported flows may be off. Import affects every component in the solution, not one flow. Demanding on the Dataverse execution-time limit | Import: no | Docs: web-api; Community: Terraform `internal/services/solution` |
| Regenerate trigger key | `POST …/regenerateAccessKey` | Every caller holding the old URL breaks at once | **No** | Docs: regenerate-sas-key |
| Create or delete connection | Env PPAPI `connectivity` | Creation of an OAuth connection needs an interactive consent link | Delete: no | Community: `power-platform-skills` |

- None of these calls documents an idempotency key. Apply the SharePoint CLI's rule: plan, approve, send once, read back; never send twice. An unknown outcome (timeout, dropped connection) is reported as unknown, and "The write is never replayed through another route." (Inferred from the lack of any documented key; the quoted rule is Microsoft's plugin's own.)
- Microsoft's plugin keeps a local copy of the definition before every update or delete, because "Power Automate's own version history is available only for solution flows, so for non-solution flows the local copy is often the only way back." Community: `power-platform-skills` plugin README. A CLI write path should do the same.
- Its confirmation tiers are a useful prior: explicit confirmation for delete, cancel-all, restore-backup and edits that remove steps; ordinary approval for create, enable, disable, run, resubmit and single cancel. I would put run and resubmit in the stricter tier, since they cannot be undone. (Inferred)

---
## 6. Limits

**Calling the management APIs**

| Surface | Limit | Label |
|---|---|---|
| Flow RP direct | Not documented. The management connector, which fronts the same operations, allows "API calls per connection: 5 per 60 seconds" and "Non-Get requests per connection: 300 per 3600 seconds"; the admin connector 100 per 60 seconds. Those are connector limits, not necessarily the API's | Docs: L/connectors/flowmanagement/ [2026-07-11], L/connectors/microsoftflowforadmins/ [2025-10-29] |
| Runtime endpoint | Reads of run inputs and outputs: 6,000 per 5 minutes (Low profile), 60,000 (others). Invokes: 4,500 / 45,000 per 5 minutes. About 1,000 concurrent inbound calls. Content throughput 120 MB / 1.2 GB per 5 minutes | Docs: limits-and-config |
| Dataverse | Per user, per web server, 5-minute sliding window: 6,000 requests; 20 minutes of combined execution time; 52 or more concurrent requests. 429 with `Retry-After`. "These limits can change and might vary between different environments." A batch holds up to 1,000 operations | Docs: L/power-apps/developer/data-platform/api-limits [2026-10-29] |
| PPAPI | None documented for the flow endpoints. Resource Query passes on ARG throttling as 429 | Docs: query-resources |
| Microsoft's own client | Retries only 429 and 5xx, exponentially, a few times | Community: `power-platform-skills` (`connectivityRequest`) |

**Power Platform requests** (each trigger and action run is one; retries and pagination count; failed actions count)

| Licence | Official, per 24 h | Transition period, per 24 h |
|---|---|---|
| Power Automate Premium, Power Apps Premium, Dynamics 365 professional or enterprise | 40,000 per user | 200,000 per flow |
| Power Automate Process, Hosted Process, legacy per-flow | 250,000 per licence (Process stacks up to 10 on one flow) | 500,000 per licence |
| Power Automate Free, Office 365, Dynamics 365 Team Member | 6,000 per user | 10,000 per flow |
| Service-principal-owned flows without a Process licence | Tenant non-licensed pool: 25,000 base for Power Automate (500,000 + 5,000 per licence with Dynamics 365 enterprise) | |
| Any | 100,000 per 5 minutes | |

Docs: api-request-limits-allocations [2026-11-11]. The limits page gives the transition figures per performance profile as 10,000 Low, 200,000 Medium, 500,000 High. Automated and scheduled flows use the **owner's** quota; instant flows use the **invoker's**. From April 2027, in phases, per-user limits replace per-flow ones, "so flows that weren't throttled during the transition period can be throttled." Management API calls made by a CLI are not described as consuming this quota; runs a CLI starts do. (Last sentence Inferred.)

**Definition and run limits** (Docs: limits-and-config [2026-12-16])

| Item | Limit |
|---|---|
| Actions per flow | 500 |
| Nesting depth | 8 |
| Switch cases | 25 |
| Variables | 250 |
| Action or trigger name | 80 characters |
| Expression | 8,192 characters |
| Description | 256 characters |
| `trackedProperties` | 16,000 characters |
| Run duration | 30 days |
| Run retention | 30 days from start |
| Recurrence | 60 seconds minimum, 500 days maximum |
| Concurrent runs | unlimited, or 1 to 100 with concurrency control (default 25); turning it on "can't be undone without deleting and re-adding the trigger" |
| Apply-to-each items | 5,000 Low; 100,000 others |
| Message size | 100 MB; 1 GB chunked |
| Inbound and outbound synchronous request | 120 seconds |
| Request URL | 16,384 characters |
| Default retries | Low: 2; Medium and High: 12 |
| Flows owned by one user (non-solution) | 600 |
| Custom connectors | 50 per user |

A total definition size limit is not on that page. The Dataverse `clientdata` column allows about 1 GB of text, which is a column limit, not a service promise.

**Licensing effects an API client can see**
- Premium connector in an automated or scheduled flow: only the owner needs Premium. In an instant flow: every invoker does, or the flow needs a Process licence. Docs: licensing FAQ.
- A premium flow without a licensed owner is downgraded, then turned off after 14 days. It will read as stopped or suspended, with the reason in the suspension fields. Docs; second sentence Inferred.
- "You must have a premium or trial license to run any flow that uses a custom connector." Docs: limits-and-config.
- Sharing requires more than the Free licence. Docs: create-team-flows.
- Connection reference `tier` values such as `NotSpecified` appear in definitions. Community: `power-platform-skills` `references/connection-patterns.md`.

---
## 7. Error shapes

| Surface | Envelope | Notable codes and behaviour | Label |
|---|---|---|---|
| Flow RP | Usually `{"error":{"code":"…","message":"…"}}`. **Sometimes `{"error":"<string>"}`**: the ARM retirement notice was a bare string | `FlowNotFound`, `ConnectionAuthorizationFailed`, `InvalidOpenApiFlow` (named in the brief; none was seen in a source read here). Seen in sources: `WorkflowTriggerIsNotEnabled` (400, stopped flow), `InvokerConnectionOverrideFailed`, `DirectApiAuthorizationRequired`, `MisMatchingOAuthClaims`, `DirectApiRequestHasMoreThanOneAuthorization`, `WorkflowRunActionInputsInvalidProperty`, `InvalidTemplate`, `EnvironmentAccessDenied`, `ServiceToServiceEnvironmentNotFound`; `500 NullReferenceException` for a malformed definition | Community: `cli-microsoft365` issue #5715; `power-platform-skills` `references/error-troubleshooting.md` |
| Flow RP, empty bodies | 200 with no body on delete; 204 on delete of a missing flow | Treat any empty 2xx as "accepted", then read back | Community |
| Env PPAPI | Same as Flow RP (same service behind a new host). A host that does not resolve is a DNS failure, not an HTTP error, and usually means a malformed environment id | Community: `power-platform-skills` (`isPpapiDnsFailure`, `InvalidEnvironmentId`) |
| PPAPI | `{"error":{"code":"BadRequest","message":"…"}}` (`ErrorResponse`) on 400 and 404; **401, 403 and 500 have no documented body**; **204** for an empty list | 404 on the flow endpoints means "Environment does not have a Microsoft Dataverse database", not "flow missing" | Docs: list-cloud-flows |
| Dataverse | `{"error":{"code":"0x…","message":"…"}}` | Throttling: `0x80072322` (requests), `0x80072321` (execution time), `0x80072326` (concurrency), all 429 with `Retry-After`. Privilege errors name the missing privilege (for example `prvChangeOwnerIdOfWorkflow`). A new organization answers 401 or 403 for minutes while it provisions the caller | Docs: api-limits; Community: Terraform `internal/constants/constants.go` |
| BAP | ARM-style `{"error":{"code","message"}}` | "The host name 'api.bap.microsoft.com' is not allowed for provider 'Microsoft.ProcessSimple'": each host serves only its own provider. Operations can be accepted and then 404 on the status poll for a while | Community: `cli-microsoft365` issue #2398; Terraform constants |
| Entra | `AADSTS…` | See 2.3 | Community |
| Run and action errors | `error.code` and `error.message` on a run or action | Documented catalogue: `ActionFailed`, `ActionTimedOut`, `ConnectionAuthorizationFailed`, `ConnectionNotConfigured`, `InvalidConnection`, `ContentConversionFailed`, `ExpressionEvaluationFailed`, `InvalidTemplate`, `DuplicateActionName`, `MissingRequiredProperty`, `FlowCheckerError`, `FlowRunQuotaExceeded`, `WorkflowRunActionRepetitionQuotaExceeded`, `OperationTimedOut`, `TriggerConditionNotMet`, `DirectApiAuthorizationRequired` | Docs: L/power-automate/error-reference [2026-10-29] |

- **403 v 404.** Not documented for the Flow RP. What the sources show: a flow id that does not exist gave 404 on the run path; a flow the caller cannot use gave 403 "Permission denied due to missing connection ACL"; an environment the caller cannot see gave `EnvironmentAccessDenied` or `ServiceToServiceEnvironmentNotFound` (statuses not recorded). Whether a non-owner's GET of someone else's flow is 403 or 404 is unknown. Until observed, treat 404 as "missing or hidden", as the SharePoint CLI does. Community: `power-platform-skills`; last two sentences Inferred.
- **Environment not found v forbidden.** On PPAPI, 404 can mean "no Dataverse". On Env PPAPI, a wrong id is a name-resolution failure. On Flow RP it is one of the two codes above. Three different signals for one user mistake; `doctor` should check the environment first. (Inferred)
- **Localisation.** No statement found on whether Flow RP or PPAPI messages follow `Accept-Language`. Dataverse formatted values and messages do follow user language settings (the documented output shows localized date formats). Classify by `code` and status only. Docs for the sample; rest Inferred.
- **Correlation.** Microsoft's plugin sends `x-ms-client-request-id` and reports it with failed writes. Community.

---
## 8. Microsoft's own tooling, late 2026

| Tool | Flow coverage | Gaps | Label |
|---|---|---|---|
| `pac power-automate` (**preview**; part of the "generated command groups" announced 2026-09-17: "more than 200 commands across 15 command groups") | `list-cloud-flows`, `list-flow-actions`, `list-flow-runs`, "as an admin". Each mirrors one PPAPI operation | Read-only. No definition, enable, disable, run, owners, connections of a flow, non-solution flows. Parameters are Dataverse ids | Docs: L/power-platform/developer/cli/reference/power-automate [2026-09-11]; https://devblogs.microsoft.com/powerplatform/power-platform-cli-%e2%9d%a4%ef%b8%8f-power-platform-api/ |
| `pac connectivity` (preview) | `list-connections`, `list-connectors`, `get-connector-by-id` | Read-only | Docs: L/power-platform/developer/cli/reference/connectivity [2026-09-11] |
| `pac resource-query` (preview) | Tenant-wide inventory query | Delegated only | Docs: cli reference index [2026-10-23] |
| `pac workflows-agent` (preview, 16 commands) | DSR export and delete for the Copilot workflows environment | Not general | Docs: same |
| `pac solution`, `pac connection`, `pac connector`, `pac admin`, `pac env`, `pac pipeline` (GA) | Flows travel inside solutions: export, import, unpack, clone | No per-flow verb | Docs: L/power-platform/developer/cli/reference/solution [2026-04-02] |
| `pac auth token` | Prints a PPAPI access token for the active profile, so scripts can call endpoints "even before they become available in the CLI" | PPAPI audience only, as documented | Docs: cli reference auth; devblog |
| `Microsoft.PowerApps.Administration.PowerShell` | `Get-AdminFlow` (with `-IncludeDeleted`), `Enable-`, `Disable-`, `Remove-`, `Restore-AdminFlow`, `Get-/Set-/Remove-AdminFlowOwnerRole`, `Get-AdminFlowUserDetails`, `Get-AdminFlowApprovalRequest`, `Get-AdminFlowWithHttpAction`, `Get-AdminFlowWithMigratingTriggerUrl`, `Add-AdminFlowsToSolution`, DLP cmdlets | **Windows PowerShell 5.x only**: "use .NET Framework, which is incompatible with PowerShell 6.0 and later". No run history, no definition edit | Docs: L/power-platform/admin/powerapps-powershell [2026-12-18] |
| `Microsoft.PowerApps.PowerShell` (maker) | `Get-Flow`, `Get-FlowEnvironment` and similar | Same platform limit | Docs: same |
| Power Automate Management connector | 23 actions: create, get, update, delete, turn on/off, list my flows, list as admin (V2), get as admin, owners, run-only users, callback URL, cancel run, resubmit, restore as admin, connections, connectors | Only callable from inside a flow or app. No "list runs". Tight throttles (section 6) | Docs: L/connectors/flowmanagement/ |
| Power Automate for Admins connector | Enable, disable, remove as admin; owner roles; user details | Same | Docs: L/connectors/microsoftflowforadmins/ |
| Power Platform for Admins V2 connector | "the representation of the Power Platform API" as a connector | | Docs: L/power-platform/admin/wp-data-loss-prevention [2026-10-16] |
| `power-platform-skills` `power-automate` plugin ("FlowAgent", MCP, 50+ tools) | The broadest: list, get, create, action-level edit, copy, update, publish, disable, delete, runs, loop drill-down, cancel, cancel all, resubmit, diagnose, connection lifecycle, validation, local backups, desktop-flow listing and run | An MCP server for agents, not a CLI. Uses the unsupported Flow RP / Env PPAPI for nearly everything, Dataverse for solution flows. Needs Node 18+ and `az login`. Writes local telemetry by default | Community (Microsoft-authored code): `power-platform-skills` `plugins/power-automate/README.md` |
| .NET and Python SDKs (`Microsoft.PowerPlatform.Management`, `powerplatform-management`) | Generated from PPAPI, so the same three flow reads | | Docs: REST overview [2026-07-11] |
| Desktop flows | Dataverse: `workflows?$filter=category eq 6`, `flowsessions` (run, status, cancel), `flowmachines`, `flowmachinegroups`. "Desktop flow executions don't consume Power Platform requests." | Out of scope for a first version. The community `power-automate-mcp` drives the local Windows Designer instead | Docs: L/power-automate/developer/desktop-flow-public-apis [2026-09-01]; Community |

Reading of the field: Microsoft's **supported** surfaces for flows are read-only inventory (PPAPI, `pac`) plus Dataverse for solution flows; Microsoft's **most capable** tool (the plugin) is built on the surface Microsoft's documentation calls unsupported. Nothing found is a cross-platform, single-binary CLI that reads and manages both solution and non-solution flows with a write-safety model. `cli-microsoft365` is the nearest: Node, delegated only, public cloud only, Flow RP only. (Inferred from the table.)

---
## 9. Open questions to settle on a live tenant

Authentication
1. Does a custom public-client app with only `Flows.Read.All` get a token the Flow RP accepts, and can a non-admin user consent to it? Under the managed consent policy?
2. Does device code need "Allow public client flows" for the Flow audience?
3. Which scope spelling does Entra accept for the Flow audience: `/.default`, `//.default`, `/Flows.Read.All`? Does it differ per tenant, as one client claims?
4. Does the Flow RP still accept an ARM-audience token, as `cli-microsoft365` assumes? A PPAPI-audience token?
5. Does `Flows.Read.All` alone allow run history and action content, or is `Activity.Read.All` needed? Does a read-only scope refuse `start`, `stop` and `listCallbackUrl`?
6. What can a service principal see on the Flow RP: with a management-app registration, with only a PPAPI RBAC Reader role, with neither? Non-solution flows?
7. Does the Flow-audience token work on the regional Power Apps host for connections in every region?

Surfaces
8. Do the PPAPI `cloudFlows`, `flowRuns` and `flowActions` lists include non-solution flows? Do they page, and how? What does a non-admin get: 403, or their own flows?
9. Does the Env PPAPI host exist for the test tenant's default environment and for a non-default one? Is `api-version=1` accepted for every path the plugin uses?
10. Is `api-version=2016-11-01` still served for every Flow RP path used?
11. Which id does each surface use for the same flow: Flow RP name, `workflowid`, `workflowidunique`, `resourceid`?
12. What do `include=includeSolutionCloudFlows`, `search('personal')` and `search('team')` return in combination, and are there duplicates?
13. Does the admin V2 list page reliably (the "5 flows" report)? Default and maximum page size on flows and runs?
14. Is anything reachable through Microsoft Graph?

Reads
15. Run retention as seen through the API: 28 or 30 days, by start time? What is returned past it: empty list, or 404?
16. Which `$filter` fields and operators do runs accept beyond `status` and `startTime`?
17. Lifetime of `inputsLink` and `outputsLink` URLs; their hosts (needed for a download allow-list like the SharePoint CLI's); behaviour with an Authorization header.
18. What a run action looks like when secure inputs or outputs are on.
19. What `listCallbackUrl` returns for each trigger kind, and for a caller who is a co-owner, a run-only user, or an admin non-owner.
20. The exact Flow RP JSON for suspension: field names, reason values, and how `expandSuspensionInfo` changes the V2 list.
21. Whether `flowrun` rows exist for the tenant's solution flows, and how far they lag.

Errors
22. Real bodies and statuses for: unknown flow, someone else's flow, unknown environment, environment without access, environment without Dataverse, throttling. Is there a `Retry-After` on Flow RP 429s?
23. Does any surface localise `message`? Is `code` stable across languages?
24. Do `FlowNotFound`, `ConnectionAuthorizationFailed` and `InvalidOpenApiFlow` occur as written, and on which calls?

Writes (only in an environment the maintainer names)
25. Status and body of `start`, `stop`, `cancel`, `resubmit` and `DELETE`, for a real and a missing target.
26. Does the Flow RP honour `If-Match` on `PATCH`? Does Dataverse honour it on the `workflow` table?
27. The smallest definition round-trip that survives read, edit, write without `sanitizeDefinition`-style repair.
28. Does `restore` work for a flow deleted through Dataverse? At day 21?
29. Does disabling and re-enabling a flow change its trigger URL or key?

---
## Not confirmed

- No Microsoft page was found that states the ARM retirement or the V1 admin-list retirement; both rest on error text reported in a community issue tracker.
- No Microsoft page was found that lists the Microsoft Flow Service delegated permissions or documents the Env PPAPI `powerautomate` paths.
- The identity of client ID `9cee029c-…` as the Power Platform CLI.
- Flow RP and PPAPI request throttles, page sizes, and a total definition size limit.
- Graph: one search only.
- Flow analytics APIs, approvals APIs, and agent flows (`AiFlows.*`, category 7) were not researched.
- The China Flow RP host. DNS lookups (names only, 2026-12-28) resolved every other host in the 2.6 table, which shows a record exists and nothing more.
- The dates for the personal-account deprecation were not extracted.
- Pages seen only in search summaries: the community thread on moving to List Flows as Admin V2, the "solutions by default" setting's current default, and third-party posts on the 2025 trigger URL change.
- Everything labelled Community from `power-automate-mcp-server` `docs/api-notes.md` and from Microsoft's plugin is those authors' report of their own tenants. None of it was reproduced.
