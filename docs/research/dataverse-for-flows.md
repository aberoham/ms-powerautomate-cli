# Dataverse as an API surface for cloud flows

Compiled 2026-12-28 for the planned `ms-powerautomate-cli`. **No tenant was touched**: no token was requested and no Dataverse, Power Platform or Flow API was called. Network activity was reading public Microsoft Learn pages, the GitHub API for four repositories' metadata and READMEs, one GitHub repository search and one crates.io search.

This document is narrow on purpose. It covers Dataverse only where a flow client needs it: the `workflow` table, `flowrun`, solutions and their components, connection references, environment variables, and how to find and sign in to an environment's Dataverse host. Everything else about Dataverse appears only where it explains how the Web API behaves. It extends `power-automate-platform.md` (the Dataverse row in section 1, and sections 3 to 7) and does not repeat it; where it disagrees, section 13 says so.

Labels:

| Label | Meaning |
|---|---|
| **Docs** | A Microsoft Learn page opened for this document. The date in brackets is the page's `updated_at` metadata, not the date a sentence was written |
| **Source** | Read in a clone, at `research/<clone>/<path>:<line>`. Says what that code does, not what the service does |
| **Community** | An issue report, README or blog. Second-hand |
| **Inferred** | My reasoning. Not observed |
| **Search** | A search result or repository description only. Not opened in full |

URL prefix: `L` = https://learn.microsoft.com/en-us ; `DP` = `L`/power-apps/developer/data-platform. Path prefixes: `SC/` = `research/PowerPlatform-DataverseServiceClient/src/GeneralTools/DataverseClient/Client/` ; `DS/` = `research/Dataverse-skills/.github/plugins/dataverse/` ; `PY/` = `research/PowerPlatform-DataverseClient-Python/src/PowerPlatform/Dataverse/` ; `FA/` = `research/power-platform-skills/plugins/power-automate/server/mcp.mjs` (Microsoft's FlowAgent, one bundled file).

---
## 0. Method and limits

| Material | Commit | What was read |
|---|---|---|
| `PowerPlatform-DataverseClient-Python` (Microsoft, Python SDK) | e2a1ced (2026-12-11) | `core/_http.py`, `core/_auth.py` and the request, error and paging parts of `data/_odata.py` and `data/_odata_base.py`, by search and excerpt. Table-metadata, batch, dataframe and file code was not read |
| `Dataverse-skills` (Microsoft, agent skills for the Dataverse MCP server and CLI) | d4c596a (2026-12-01) | `scripts/auth.py` by search; the eight `dv-*` skill files by search for flows, headers, error codes, paging and sign-in. It is instruction text for AI agents. It is described here, not followed |
| `PowerPlatform-DataverseServiceClient` (Microsoft, .NET) | 03fa4d1 (2025-06-12) | The retry decision in `ConnectionService.cs` and `ServiceClient.cs`, the defaults, host validation, authority discovery and the release notes, by search and excerpt. About 18,800 lines of client code; perhaps 600 were read |
| `flowforger` 4d17814, `claude-power-automate` a9676c2, `mcp-power-automate` 841ec1f, `Microsoft-Power-Automate-CLI` 6119a6e, `power-platform-skills` 0d81f03, `cli-microsoft365` e824287b9, `terraform-provider-power-platform` 2f60a6e | | Dataverse code only: the files and lines cited. `flowforger`'s `dataverse-sdk/src/index.ts` was read almost whole; the others by search and excerpt |
| `research/issues/dataverse-python-all.jsonl` | 28 issues, 2025-09 to 2026-11 | All titles; 11 bodies condensed |
| `research/issues/dataverse-skills-all.jsonl` | 43 issues, 2026-03 to 2026-12 | All titles; 19 bodies condensed |
| `research/issues/dataverse-serviceclient-all.jsonl` | 351 issues, 2020-03 to 2026-10 | All titles; about 75 bodies condensed to 300 to 1,300 characters |

- **The ServiceClient clone is not the shipping code.** Its README says it "cannot be built outside of Microsoft" because of internal packages. The last commit is 2025-06-12 and its release notes stop at the entry after 1.2.7, while issue 525 asks for "Release Notes (and code) for 1.2.10" and issue 536 cites a changelog "through 1.2.10". Treat every Source statement about it as "at 03fa4d1", not "today". The SOAP path, the WPF login control (125 of 507 files are its resources) and on-premises code are present and were ignored.
- **Issue files hold the issue body and a comment count, not the comments.** No fix diff was read and no commit history was walked (the clones are shallow). So evidence code **V** below means the cause or its handling was seen in the clone's current source, **C** that the issue is closed and the release notes or issue text name a fix, **R** report only.
- Issue bodies contain real organisation, tenant and host names. None is copied. Examples use `contoso`.
- 60 or so Learn pages were fetched as HTML and reduced to text; each was read in part, by section or by search for the facts cited. Tables of contents were not walked, so "no page found" means none of these pages said it.
- Not opened, although relevant: the Background operations page beyond its title, the `RemoveActiveCustomizations` and `RetrieveSolutionImportResult` reference pages (both redirected), "Query JSON columns in elastic tables", the security-roles reference, any page on creating application users through an API, and the known-limitations list for adding non-solution flows to a solution.
- Nothing from any clone was run, built or installed.

---
## 1. What Dataverse is

For a reader who knows Microsoft 365 and not Power Platform.

| Fact | Detail | Label |
|---|---|---|
| What it is | The database service of Power Platform. Each **environment** "can have zero or one Microsoft Dataverse database". Tables, rows, security roles and a REST endpoint (the Web API) come with it | Docs: L/power-platform/admin/environments-overview [2026-12-14] |
| Relation to Dynamics 365 | The same service and the same hosts. The region table is headed "URLs for Dynamics 365", hosts are `*.crmN.dynamics.com`, error names say `Crm`, the Entra resource is listed as "Dynamics CRM", and the delegated permission is "Access Dynamics 365 as organization users". A Dynamics 365 Sales tenant is a Dataverse environment with more tables | Docs: L/power-platform/admin/new-datacenter-regions [2026-12-10], DP/authenticate-oauth [2026-07-25]; last sentence Inferred |
| Where flows meet it | A solution-aware cloud flow **is** a row in the `workflow` table. Solutions, connection references and environment variables are tables too. A flow outside a solution has no row | Docs: L/power-automate/manage-flows-with-code [2026-12-05] |
| Environment without a database | Possible. Then there is no Dataverse host, no solutions, no `workflow` table, and the three PPAPI flow lists answer 404. Flows there exist only in the flow service | Docs: environments-overview; `power-automate-platform.md` 1.1 |
| Default environment | One per tenant, created automatically, named "{tenant name} (default)", cannot be deleted. Every new user gets the Maker role in it. Limited to 1 TB; includes 3 GB database, 3 GB file and 1 GB log capacity. The page does not say whether it always has a database | Docs: environments-overview |
| Environment types | Production, Sandbox, Trial (30 days), Developer, Default, Dataverse for Teams. A production environment needs "1 GB available database capacity" to create | Docs: same |
| Dataverse for Teams | A cut-down Dataverse tied to one team. **"No direct API access to Dataverse for Teams is provided"**: the comparison table gives "API access: No". Deprecated: no new ones from 2026-11-15, suspended from 2027-09-15, deleted from 2027-10-30 unless upgraded | Docs: L/power-platform/admin/about-teams-environment [2026-12-14]; L/power-apps/teams/data-platform-compare [2026-10-16] |
| Unmanaged developer environments | No new ones from 2026-11-15; marked suspended from 2026-12-15 ("a warning state only"); deleted from 2027-01-15. As of today they are in the warning state | Docs: environments-overview |
| Access is separate from environment roles | "Users or groups assigned to these environment roles aren't automatically given access to the environment's database (if it exists) and must be given access separately." And for flows: "Environment management permissions don't automatically grant Dataverse data access." | Docs: environments-overview; manage-flows-with-code |
| Capacity an API client can see | `flowrun` rows "use Dataverse database storage capacity". When capacity runs out, run ingestion pauses and a `flowevent` row says `ElasticTableStorageCapacityReached`. Environments short of capacity may never have had ingestion turned on (`FlowRunTimeToLiveInSeconds` = 0) | Docs: L/power-automate/dataverse/cloud-flow-run-metadata [2026-10-29] |
| Requests an API client spends | Reading `flowrun` rows counts against Power Platform request limits; writing them (by the service) does not. Service-protection limits (section 4) are separate from those entitlements | Docs: cloud-flow-run-metadata; DP/api-limits [2026-10-29] |

Consequence: "does this environment have Dataverse, and may I read it" is the first thing a flow CLI must establish per environment, and three answers are normal: no database, a database the caller has no role in, and a Teams environment with no API at all. (Inferred)

---
## 2. Finding the host and signing in

### 2.1 Host forms

| Cloud or region | Web API host | Label |
|---|---|---|
| Form | `https://{org}.{region}.dynamics.com/api/data/v9.2/`. `{org}` is "the unique name that applies to your environment"; the region label is `crm` for North America, `crm2` South America, `crm7` Japan | Docs: DP/webapi/compose-http-requests-handle-errors [2026-10-30] |
| Public regions | NAM `crm`, SAM `crm2`, CAN `crm3`, EUR `crm4`, APJ `crm5`, OCE `crm6`, JPN `crm7`, IND `crm8`, GBR `crm11`, FRA `crm12`, ZAF `crm14`, UAE `crm15`, GER `crm16`, CHE `crm17`, NOR `crm19`, SGP `crm20`, KOR `crm21`, SWE `crm22`, all `.dynamics.com` | Docs: new-datacenter-regions |
| GCC | `crm9.dynamics.com` | Docs: same; L/power-platform/admin/powerapps-us-government [2026-12-10] (`*.crm9.dynamics.com`) |
| GCC High | `crm.microsoftdynamics.us` | Docs: both |
| DoD | `crm.appsplatform.us` | Docs: powerapps-us-government |
| China | `crm.dynamics.cn` | Docs: new-datacenter-regions |
| Germany (legacy) | `crm.microsoftdynamics.de` is still in the table | Docs: same |
| Two names for one org | Environment metadata carries `instanceUrl` (`https://contoso.crm.dynamics.com`) and `instanceApiUrl` (`https://contoso.api.crm.dynamics.com`). Microsoft's own sample signs in with the `.api.` form as the resource. Clients differ on which they use, and one accepts a paging link on either | Docs: authenticate-oauth (sample); Source: `research/mcp-power-automate/server/dataverse-client.ts:321-332` |
| Version in the path | "The current version is v9.2." Code written for `v9.0` "continues to work in future versions when you reference v9.0". New capabilities are not applied to earlier versions | Docs: compose-http-requests-handle-errors |

Never build the host from an org name and a guessed region. The table above is for validating a host that discovery or the user supplied: suffix-match it, do not substring-match it (section 11, issue 520). (Inferred)

### 2.2 Discovery

| Route | Request | Supported? | Limits | Label |
|---|---|---|---|---|
| Global Discovery Service | `GET https://globaldisco.crm.dynamics.com/api/discovery/v2.0/Instances?$select=ApiUrl,FriendlyName` (also `EnvironmentId`, `Id` = organization id, `UrlName`, `UniqueName`, `State`, `Region`, `TenantId`, `Version`, `IsUserSysAdmin`). GCC `globaldisco.crm9.dynamics.com`, GCC High `globaldisco.crm.microsoftdynamics.us`, DoD `globaldisco.crm.appsplatform.us`, China `globaldisco.crm.dynamics.cn` | **Yes, documented.** "the source of that data" for the Power Apps environment picker | Returns nothing when "the user's account is disabled", "an instance security group filters out the user", or "the user gains access by being a delegated administrator". Environments without a database have no Instance. Needs its own token; the page does not state the scope | Docs: DP/discovery-service [2026-08-22] |
| Regional discovery (`disco.crmN…/XRMServices/2011/Discovery.svc`) | | **Switched off** (reported 2021: "FCB 'EnableRegionalDisco' is disabled") | The .NET clone still carries the table | Community: ServiceClient issue 141; Source: `SC/Model/DiscoveryServers.cs:47-66` |
| BAP environment | `GET api.bap.microsoft.com/providers/Microsoft.BusinessAppPlatform[/scopes/admin]/environments/{id}?api-version=2020-10-01&$select=properties.linkedEnvironmentMetadata.instanceApiUrl` | The `2020-10-01` BAP API is "Generally available" (`power-automate-platform.md` section 1) | The admin form needs tenant-level admin rights; Terraform issue 1358 is exactly this. Needs the Power Apps audience | Source: `research/cli-microsoft365/src/utils/powerPlatform.ts:38-57`; `research/terraform-provider-power-platform/internal/services/solution/api_solution.go:400-438` |
| Power Platform API | `GET api.powerplatform.com/environmentmanagement/environments/{id}?api-version=…` and read `properties.linkedEnvironmentMetadata.instanceUrl` | List-for-user is documented as preview; this get-by-id shape was not checked against the reference | One client tries four field names in turn, which says its author was unsure of the shape | Source: `research/claude-power-automate/src/power_automate_cli/cli.py:111-132`; FA:55160-55185 |
| Flow service environment | `GET api.flow.microsoft.com/providers/Microsoft.ProcessSimple/environments/{id}` and read the same property | Unsupported surface | Used by Microsoft's plugin as the second of three sources (PPAPI, Flow RP, BAP) | Source: FA:55160-55185 |
| The 401 challenge | `GET {orgUrl}/api/data/v9.2/` with no token. The 401 carries `WWW-Authenticate: Bearer authorization_uri=https://login.microsoftonline.com/{tenantId}/oauth2/authorize, resource_id=…`. Gives the **tenant and the resource**, not the host | Used by Microsoft's .NET client and by `flowforger` | No sign-in needed. `flowforger`'s pattern matches only `login.microsoftonline.com`, so it fails in GCC High, DoD and China | Source: `SC/Auth/AuthorityResolver.cs:42-45`; `research/flowforger/packages/cli/src/init.ts:44-58` |
| User supplies the URL | Power Apps, Settings, Developer resources, "Web API endpoint" | Documented | The only route that needs no extra audience | Docs: compose-http-requests-handle-errors |

Recommendation: accept `--dataverse-url`, cache it per environment id, and discover it otherwise through the non-admin BAP or PPAPI read with the GDS as a second source. Report "environment has no Dataverse" and "you cannot see this environment's Dataverse" as different results. (Inferred)

### 2.3 Token audience and app registration

| Question | Answer | Label |
|---|---|---|
| Scope | "use a `<environment-url>/user_impersonation` scope for a public client. For a confidential client, use a scope of `<environment-url>/.default`." The token is per environment host: one token does not serve two orgs | Docs: authenticate-oauth |
| What clients send | `{url}/user_impersonation`: `flowforger`, the .NET client. `{url}/.default`: the Python SDK, Dataverse-skills (also for a public client), Terraform, `Microsoft-Power-Automate-CLI`. `az account get-access-token --resource {url}`: FlowAgent and `claude-power-automate` | Source: `research/flowforger/packages/cli/src/init.ts:86`; `SC/Auth/AuthProcessor.cs:117`; `PY/core/_auth.py:59-69`; `DS/scripts/auth.py:165-170`; `research/Microsoft-Power-Automate-CLI/powerautomate_cli/dataverse_client.py:189,220` |
| Does the user's own public-client app work? | **Yes, documented.** Register an app, add the delegated permission "Access Dynamics 365 as organization users" (`user_impersonation` on the "Dynamics CRM" resource, app id `00000007-0000-0000-c000-000000000000`). Native apps take a redirect URI. Whether a non-admin may consent was not found on the pages read | Docs: authenticate-oauth; app id Community (`flowforger`, per `power-automate-platform.md` 2.2) |
| What that token may do | Exactly what the signed-in user's **security roles in that environment** allow. The scope adds nothing and limits nothing: there is no read-only Dataverse scope | Docs: manage-flows-with-code ("A security role with the privileges required"); second sentence Inferred from there being one delegated permission |
| Sample app id | `51f81489-12ee-4a9e-aaae-a2591f45987d` with redirect `http://localhost` is Microsoft's sample registration: "The samples we provide are preconfigured with appropriate registration values… When you publish your own apps, you must use your own registration values." | Docs: authenticate-oauth; Source: `SC/Utils/DataverseConnectionStringProcessor.cs:26` |
| Microsoft's new CLI app | The Dataverse CLI (`@microsoft/dataverse` on npm) signs in with its own first-party app `0c412cc3-0dd6-449b-987f-05b053db9457`; the skills' Python reuses that app's token cache. `pac` uses another app and another cache, so a user signs in twice | Source: `DS/scripts/auth.py:75`, `DS/skills/dv-connect/SKILL.md:81-82`; Community: Dataverse-skills issue 77 |
| Service principal | Works only as an **application user** created in that environment and given a security role. "In an environment, you can only have one application user for each Microsoft Entra–registered application." Unlicensed. Delegated permissions are "not required for this server-to-server scenario" | Docs: L/power-platform/admin/manage-application-users [2026-10-08]; DP/use-single-tenant-server-server-authentication [2026-09-02] |
| How an application user gets a role | In the Power Platform admin center: Environment, Settings, Users + permissions, Application users, New app user, pick a business unit and security roles. A managed identity's application id is accepted. No API route was found on the pages read | Docs: manage-application-users |
| Application users and security groups | "All your application users can run in any environments that are secured with a security group without being a member of the security group." | Docs: same |
| An app not created in Entra for this tenant | Terraform keeps a constant for it: `0x8004f510` | Source: `research/terraform-provider-power-platform/internal/constants/constants.go:274` |
| Impersonation | `CallerObjectId: {Entra object id}` (preferred) or legacy `MSCRMCallerID: {systemuserid}`. The caller needs `prvActOnBehalfOfAnotherUser` (the Delegate role). Effective rights are the **intersection** of both users'. `createdonbehalfby` and `modifiedonbehalfby` record the real caller | Docs: DP/webapi/impersonate-another-user-web-api [2026-11-25] |
| Roles named for flow work | Environment Maker and Basic User hold the environment-variable-definition privileges by default. Changing a flow's owner needs `prvChangeOwnerIdOfWorkflow`. Flow owners need read on `flowrun` or their runs are not stored | Docs: L/power-apps/maker/data-platform/environmentvariables [2026-10-20]; L/power-automate/change-cloud-flow-owner [2026-12-16]; cloud-flow-run-metadata |

What `doctor` can check without writing: `GET WhoAmI` (identity and organization id), then a `$top=1` read of each table the CLI uses, recording 200, 403 or 404 for each. (Inferred)

---
## 3. Web API mechanics

### 3.1 Requests

| Topic | Rule | Label |
|---|---|---|
| Headers on every request | `Accept: application/json`, `OData-MaxVersion: 4.0`, `OData-Version: 4.0`, `If-None-Match: null`. JSON bodies need `Content-Type: application/json`. "the Web API only supports JSON" | Docs: compose-http-requests-handle-errors |
| Methods | `GET` read and functions; `POST` create and actions; `PATCH` update **or upsert**; `DELETE`; `PUT` for one property or for table definitions | Docs: same |
| Success statuses | 200 with a body; 204 for create, update and delete without one; 201 for a create with `Prefer: return=representation` (200 for a PATCH with it); 304 for an unchanged conditional read | Docs: same |
| Create returns the id in a header | `OData-EntityId: {orgUrl}/api/data/v9.2/workflows({workflowid})`. The Python SDK also accepts `OData-EntityID` and `Location` | Docs: manage-flows-with-code; Source: `PY/data/_odata.py:227` |
| Query options | `$select`, `$filter`, `$expand`, `$orderby`, `$top`, `$count`. **`$skip` is not supported.** Lookups are read as `_ownerid_value` and written as `ownerid@odata.bind: "systemusers({id})"` | Docs: DP/webapi/query/page-results [2026-10-30]; manage-flows-with-code |
| URL length | 32,768 characters; 65,536 inside `$batch`. Over it: 400 with `0x80060888`. One path segment is at most 260 characters, so pass long function parameters by alias (`Fn(P=@a)?@a='…'`) | Docs: compose-http-requests-handle-errors |
| Annotations | `Prefer: odata.include-annotations="*"` adds formatted values, lookup target names, and extra error detail. With it a conditional read never answers 304 | Docs: same; DP/webapi/perform-conditional-operations-using-web-api [2026-10-30] |
| Other `Prefer` values | `odata.maxpagesize=N`, `return=representation`, `respond-async` (Background operations, preview), `odata.track-changes`, `odata.continue-on-error` (in `$batch`). Combine with commas | Docs: compose-http-requests-handle-errors; DP/webapi/execute-batch-operations-using-web-api [2026-10-27] |
| Stale caches | `Consistency: Strong` forces the latest metadata, labels and permissions, at "a small performance penalty". Useful within 30 seconds of a change | Docs: compose-http-requests-handle-errors |
| State changes | "When you update the `statecode` property, always set the desired `statuscode`." Without it the default status for that state is set | Docs: DP/webapi/update-delete-entities-using-web-api |

### 3.2 Paging and counts

| Topic | Rule | Label |
|---|---|---|
| Default page | "each request might return up to 5,000 table rows" | Docs: page-results |
| Page size | `Prefer: odata.maxpagesize=N`, 1 to 5,000; larger is ignored. Use the same value on every page | Docs: same |
| Next page | `@odata.nextLink`, with an encoded `$skiptoken` (the paging cookie). "Don't change the @odata.nextLink URL value or append any query options to it." Page until no link comes back | Docs: same |
| `$top` | Limits the total. "Don't use `$top` with the `Prefer: odata.maxpagesize` request header. If you include both, `$top` is ignored." | Docs: same |
| Order | Give a deterministic `$orderby` that ends in the primary key; otherwise pages can repeat or skip rows. "Paging works best going forward." | Docs: same |
| `$count=true` | `@odata.count` is capped: "up to 5,000 for standard tables and 500 for elastic tables". To tell "exactly the cap" from "more", ask for the annotations `Microsoft.Dynamics.CRM.totalrecordcount` and `…totalrecordcountlimitexceeded`. Without `$count=true` the first is `-1` | Docs: DP/webapi/query/count-rows [2026-10-30] |
| `/$count` | `GET workflows/$count` answers a bare number as `text/plain`; the same cap applies | Docs: same |
| Exact totals | `RetrieveTotalRecordCount` gives "a snapshot within the past 24 hours" | Docs: same |
| Elastic tables | Two pages disagree: page-results says a page of up to 5,000 for "both standard and elastic tables"; the annotations table says "For elastic tables, the page size limit is 500" | Docs: page-results v compose-http-requests-handle-errors, both [2026-10-30] |

A count can therefore be a floor, not a total. Anything the CLI prints as "N flows" must come from paging to the end, or say "at least". (Inferred)

### 3.3 Conditional requests, upsert, keys

| Topic | Rule | Label |
|---|---|---|
| ETag | Every row comes back with a weak `@odata.etag` such as `W/"84172786"`. "Client code shouldn't give any meaning to the specific value" | Docs: perform-conditional-operations-using-web-api |
| Optimistic concurrency | `If-Match: {etag}` on `PATCH` or `DELETE`. A stale tag gives **412** (`ConcurrencyVersionMismatch`, `0x80060882`) | Docs: same; DP/reference/web-service-error-codes [2026-01-10] |
| Per table | It works only where `EntityDefinitions(LogicalName='workflow')?$select=IsOptimisticConcurrencyEnabled` is true. The value for `workflow` is not on any page read. FlowAgent reads it before every write and refuses if it is not a boolean | Docs: same; Source: FA:53704-53726 |
| **PATCH is an upsert** | A `PATCH` to a key that does not exist **creates the row** unless `If-Match: *` is sent, in which case it is 404. `If-None-Match: *` makes it create-only (412 if the row exists) | Docs: same; DP/webapi/update-delete-entities-using-web-api |
| The documented flow update | Sends `If-Match: *`: safe against creating, blind to concurrent edits | Docs: manage-flows-with-code |
| Alternate keys | `table(key='value')` addresses a row by an alternate key; values with quotes or other special characters need care. Elastic tables use `table(id={guid},partitionid='{value}')` | Docs: DP/use-alternate-key-reference-record [2026-10-30]; DP/use-elastic-tables [2026-10-30] |
| Duplicate detection | Off by default for API writes. `MSCRM.SuppressDuplicateDetection: false` turns it on; a hit is 412 `DuplicateRecord` (`0x80040237`). Not relevant to the flow tables unless someone has written rules for them | Docs: compose-http-requests-handle-errors; web-service-error-codes |
| Solution header | `MSCRM.SolutionUniqueName: {uniquename}` on a create or update associates the component with that unmanaged solution. Microsoft's reference calls this "a better option" than `AddSolutionComponent` | Docs: compose-http-requests-handle-errors; DP/webapi/reference/addsolutioncomponent [2026-09-15] |
| Other `MSCRM.*` headers | `MSCRM.MergeLabels`, `MSCRM.BypassCustomPluginExecution` (needs `prvBypassCustomPlugins`), `MSCRM.BypassBusinessLogicExecution`, `MSCRM.SuppressCallbackRegistrationExpanderJob` (skips triggering flows during bulk writes), `MSCRM.SessionToken` (elastic tables) | Docs: compose-http-requests-handle-errors |

### 3.4 Batches, actions, asynchronous work

| Topic | Rule | Label |
|---|---|---|
| `$batch` | Up to 1,000 requests, no nested batches, `multipart/mixed`. Headers on the batch do not apply to its parts. Without `Prefer: odata.continue-on-error` it stops at the first failure and the batch's error is that request's error; with it the batch is 200 and failures are inside | Docs: execute-batch-operations-using-web-api |
| Change sets | Atomic: all or nothing, the equivalent of `ExecuteTransaction`. `Content-ID` values let later parts refer to earlier ones as `$1` | Docs: same |
| Elastic tables in a change set | "these operations succeed but aren't atomic. In the future, these operations throw an error." | Docs: DP/elastic-tables [2026-10-30] |
| Actions and functions | Unbound: `POST /ExportSolution`. Bound: `POST workflows({id})/Microsoft.Dynamics.CRM.CancelAllCloudFlowRuns`. Functions are `GET` with parameters, preferably aliased | Docs: DP/webapi/use-web-api-actions [2026-10-30]; `power-automate-platform.md` section 5 |
| System jobs | `asyncoperations({id})`. `statecode`: 0 Ready, 1 Suspended, 2 Locked, 3 Completed. `statuscode`: 0 Waiting For Resources, 10 Waiting, 20 In Progress, 21 Pausing, 22 Canceling, **30 Succeeded, 31 Failed, 32 Canceled** | Docs: DP/reference/entities/asyncoperation [2026-09-17] |
| Who polls how | Terraform polls `asyncoperations({id})` until `completedon` is set, then reads the import result separately | Source: `research/terraform-provider-power-platform/internal/services/solution/api_solution.go:240,335` |
| Timeouts | Microsoft's sample client uses a two-minute HTTP timeout. One community server's README states that "Dataverse itself cancels any operation after 2 minutes". The Python SDK defaults to 120 s for writes and **10 s for reads**. The .NET client's default surfaced as 100 s and as 2- and 4-minute channel timeouts in issues | Docs: authenticate-oauth (sample); Community: `rededis/dataverse-mcp-server` README, ServiceClient issues 464, 280, 64; Source: `PY/core/_http.py:78-87` |

---
## 4. Service-protection limits

| Topic | Detail | Label |
|---|---|---|
| Scope | Per user, per web server, evaluated on a five-minute sliding window. "Most environments have more than one web server. Trial environments allocate only a single web server." "Dataverse applies the same limits to all users", application users included | Docs: api-limits |
| Limit 1, requests | 6,000 in 300 seconds. `0x80072322` (`-2147015902`), "Number of requests exceeded the limit of 6000 over time window of 300 seconds." | Docs: same |
| Limit 2, execution time | 1,200 seconds of combined execution in 300 seconds. `0x80072321` (`-2147015903`). "Batch operations, importing solutions, and highly complex queries can be very demanding" | Docs: same |
| Limit 3, concurrency | 52 "or higher" concurrent requests. `0x80072326` (`-2147015898`). Unlike the other two it "returns an error immediately" | Docs: same |
| The numbers are defaults | "These limits can change and might vary between different environments." | Docs: same |
| Response | **429** with `Retry-After` as "number of seconds". The wait grows if the client keeps pressing | Docs: same |
| Diagnostic headers | `x-ms-ratelimit-burst-remaining-xrm-requests`, `x-ms-ratelimit-time-remaining-xrm-requests`. "Don't depend on these values to control how many requests you send." | Docs: same |
| Plug-in time counts | Work done by plug-ins that a request triggers is added to that request's execution time | Docs: same |
| Batches do not hide requests from entitlements | "Entitlement limits are based on CRUD operations and accrue whether or not they're included in a batch operation." | Docs: same |
| Not the same as Power Platform requests | "These limits aren't related to entitlement limits." Entitlements are the per-licence daily numbers in `power-automate-platform.md` section 6 | Docs: same |
| Other throttles in the error catalogue | `0x80072329` "Too many Dataverse instances accessed within the cooldown period {0} hours"; `0x80072327` "Too many concurrent requests detected"; `0x80048544` and relatives, "This query is throttled as it negatively impacts the database health" (leading wildcards, computed columns) | Docs: web-service-error-codes |
| Dataverse search | A different API (`api/search`) with a limit of one request per second per user. Not used by a flow client | Docs: api-limits |
| Solution operations | One at a time per environment: `0x80071151` `SolutionConcurrencyFailure`, "The solution installation or removal failed due to the installation or removal of another solution at the same time." Reported to arrive as **503**, not 429 | Docs: web-service-error-codes; Community: `terraform-provider-power-platform-bugs.md` issue 413 |

**What the SDKs do on 429**

| Client | Behaviour | Label |
|---|---|---|
| Microsoft's documented sample | Retries transient errors and 429; waits `Retry-After` parsed with `int.Parse`, else 2^n seconds | Docs: api-limits |
| .NET ServiceClient | Up to 10 retries, 5 s base pause (`ApiOperationRetryCountOverride`, `ApiOperationRetryDelayOverride`). On 429 with one of the three codes: wait `Retry-After` (parsed as a number of seconds), else 5 s + 2^n. Never retries 401. Retries 502. The 503 branch sets a flag and then falls through to `return false`, so at this commit a 503 is **not** retried on the Web API path, and the body is parsed as JSON before the status is examined | Source: `SC/Model/ConfigurationOptions.cs` (defaults), `SC/ConnectionService.cs:2436-2500` |
| Python SDK | **Does not retry 429.** It retries only network exceptions: 5 attempts, 0.5 s × 2^n, for every method including `POST`. A 429 is raised as `HttpError` with `is_transient` (429, 502, 503, 504) and `retry_after` (integer seconds, or dropped if not an integer) | Source: `PY/core/_http.py:56-57,105-139`, `PY/core/_error_codes.py:81`, `PY/data/_odata.py:170-193` |
| Dataverse-skills | Tells agents twice that on 429 the "SDK retries automatically". The SDK source above does not | Source: `DS/skills/dv-data/SKILL.md:365`, `DS/skills/dv-query/SKILL.md:293` |
| Terraform provider | Retries 401, 408, 425, 429, 499 and 5xx for every method, at most 10 times; accepts both `Retry-After` forms | `terraform-provider-power-platform-bugs.md` section 4 |
| `rededis/dataverse-mcp-server` | Waits `Retry-After`, holds all other requests while it waits, caps the wait per request (default 15 s) and the attempts | Community: its README |
| `flowforger`, `claude-power-automate`, `mcp-power-automate`, `Microsoft-Power-Automate-CLI`, `cli-microsoft365` (pp commands) | No retry found on the Dataverse path | Source: files cited in section 10 |

Rules for the CLI: honour `Retry-After` as delta-seconds and as an HTTP-date; while one request is waiting send no other to that host; retry reads only; cap attempts and total wait and report both; keep concurrency per host far below 52 (a CLI needs perhaps 4). (Inferred)

---
## 5. Error shape

| Topic | Detail | Label |
|---|---|---|
| Envelope | `{"error":{"code":"…","message":"…"}}`. Of `code`: "This code is not related to the http status code and **is frequently empty**". When present it is a hex string such as `0x80040265` | Docs: compose-http-requests-handle-errors |
| The same code, two spellings | Web API bodies carry hex (`0x80072322`); the .NET fault and the .NET client's comparisons use the signed decimal (`-2147015902`) | Docs: api-limits; Source: `SC/ConnectionService.cs:2461,2473-2476` |
| More detail on request | With `Prefer: odata.include-annotations="*"` the error object gains `@Microsoft.PowerApps.CDS.ErrorDetails.OperationStatus`, `…SubErrorCode`, `@Microsoft.PowerApps.CDS.HelpLink`, `@Microsoft.PowerApps.CDS.TraceText` and `@Microsoft.PowerApps.CDS.InnerError.Message`. Plug-in authors can set the sub-code and the trace text | Docs: compose-http-requests-handle-errors |
| `innererror` | The Python SDK reads `error.innererror.message` and appends it, because the outer message can omit the field at fault | Source: `PY/data/_odata.py:137-160` |
| Request ids | The Python SDK sends `x-ms-client-request-id` and `x-ms-correlation-id`, and reports `x-ms-service-request-id` (or `x-ms-request-id`) and `traceparent` from the answer | Source: `PY/data/_odata_base.py:123-124`, `PY/data/_odata.py:163-190` |
| 401 | Names listed: `BadAuthTicket`, `ExpiredAuthTicket`, `InsufficientAuthTicket`, `InvalidAuthTicket`, `InvalidUserAuth`, `MissingCrmAuthenticationToken`, `MissingCrmAuthenticationTokenOrganizationName`, `RequestIsNotAuthenticated`, `TamperedAuthTicket`, `UnauthorizedAccess`, `UnManagedInvalidSecurityPrincipal`. A 401 may have **no body** (issue 117) | Docs: same; Community: ServiceClient issue 117 |
| 403 | `AccessDenied`, `AttributePermissionReadIsMissing`, `CannotActOnBehalfOfAnotherUser`, `CrmSecurityError`, `InvalidAccessRights`, `PrincipalPrivilegeDenied`, `PrivilegeDenied` and others. `PrivilegeDenied` is `0x80040220` with the template "{5} {2}(Id = {3}) is missing {0} privilege on {1} entity(OTC={4})": **the message names the missing privilege**, the code does not | Docs: same; web-service-error-codes |
| 404 | "when the resource doesn't exist". `ObjectDoesNotExist` is `0x80040217` | Docs: same |
| 404 v no access to a row | Not settled by the pages read. The status table puts privilege failures under 403 and absence under 404, which suggests Dataverse tells the two apart, unlike SharePoint. Whether a row the caller holds no access to answers 403 or 404 must be observed | Inferred |
| 405 | `CannotDeleteDueToAssociation`, `InvalidOperation`, `NotSupported`, or a wrong method for the resource | Docs: same |
| 412 | `ConcurrencyVersionMismatch`, `DuplicateRecord` | Docs: same |
| 413, 429, 501, 503 | Payload too large; service protection; not implemented; unavailable | Docs: same |
| A disabled user | Reported as an operation error naming the `SystemUserId` and "is disabled" | Community: ServiceClient issue 71 |
| An HTML body | A sign-in page (`text/html`) has come back where a fault was expected, after a token expired | Community: ServiceClient issue 536 (open) |
| Admin-only mode | An environment in administration mode answered with a bare "forbidden" that did not say why | Community: ServiceClient issue 135 |
| Localisation | The documented sample shows formatted values in the user's format. Messages follow the user's or organization's language; one report shows a server refusing a hard-coded English language code in a German-only environment. Classify by `code` and status. Since `code` can be empty, status alone must be enough to choose an exit code | Docs: manage-flows-with-code (sample); Community: Dataverse-skills issue 113; last sentence Inferred |

**Codes that matter for flows and solutions** (all Docs: web-service-error-codes [2026-01-10]; the HTTP status each arrives with is not on that page)

| Code | Name | Message | Meaning for the CLI |
|---|---|---|---|
| `0x80060468` | `InvalidFlowProcessClientData` | Flow clientdata is in invalid format. Details: "{0}". | The `clientdata` string is malformed or missing a part |
| `0x80060466` | `CannotUpdateActiveModernFlow` | Cannot update property "{0}" on a published Modern Flow process. | Some columns cannot change while the flow is on. Which ones is not documented |
| `0x80060490` | `FlowContainsResourceContainerOrIdUpdate` | The workflow payload contains resource container or id which are not valid for update. | Do not send `resourceid`, `resourcecontainer` or ids back in an update |
| `0x80060467`, `0x80097376` | `FlowServiceClientError`, `FlowServiceServerError` | Flow client (server) error returned with status code "{0}" and details "{1}". | Dataverse called the flow service (for example on activation) and is relaying its 4xx or 5xx. The real cause is in the details |
| `0x80060464` | `ModernFlowProcessesNotEnabled` | Creation of Modern Flow processes is not enabled. | |
| `0x80090444` | `ConnectionReferenceFlowLimit` | Connection reference '{0}' is already associated with '{1}' flows. The limit is '{2}' flows for performance reasons. | A connection reference can serve only so many flows; the number is in the message |
| `0x80095005` | `ConnectionReferenceNotFound` | Failed to find connection references with logical name(s) '{0}'. | `clientdata` names a reference that does not exist here |
| `0x80095004` | `EnvironmentVariableNotFound` | Failed to find environment variables with schema name(s) '{0}'. | |
| `0x80060474`, `0x80060475` | `MissingDependentConnectorsForModernFlow`, `FailedToFindDependentConnectorsForModernFlow` | Missing custom connectors for the flow | |
| `0x80071151` | `SolutionConcurrencyFailure` | See section 4 | Busy, not broken |
| `0x8004F024` | `CannotUpdateManagedSolution` | Cannot update solution '{0}' because it is a managed solution. | |
| `0x80048040` | `ImportSolutionManagedToUnmanagedMismatch` | Already installed unmanaged; package is managed | |
| `0x8004F00C` | `CannotAddWorkflowActivationToSolution` | Cannot add Workflow Activation to solution. | `type` 2 rows are not components |
| `0x80040265` | `IsvAborted` | ISV code aborted the operation. | A plug-in refused the write |
| `0x80040216`, `0x80060891` | (not looked up) | Described by Dataverse-skills as transient metadata-cache errors after a schema change: wait and retry | Source: `DS/skills/dv-metadata/SKILL.md:369-373` |

`CannotStartUnpublishedSolutionFlow` is a **flow-service** code, not a Dataverse one: FlowAgent sees it when starting a solution flow through the flow service and then activates through Dataverse instead (FA:54330-54345, Source).

---
## 6. Flows in Dataverse

### 6.1 The `workflow` row

Entity set `workflows`, table type Standard, ownership UserOwned, primary key `workflowid`, primary name `name`. Docs: DP/reference/entities/workflow [2026-09-17] unless another page is named.

| Column | Type | Values and meaning for a cloud flow | Notes |
|---|---|---|---|
| `category` | Choice | 0 Workflow, 1 Dialog, 2 Business Rule, 3 Action, 4 Business Process Flow, **5 Modern Flow**, 6 Desktop Flow, 7 AI Flow | Filter `category eq 5`. Every prior-art client does |
| `modernflowtype` | Choice | 0 PowerAutomateFlow, 1 CopilotStudioFlow, 2 M365CopilotAgentFlow | Category 5 is therefore not only maker-built flows. No client read filters on it |
| `type` | Choice | 1 Definition, 2 Activation, 3 Template | Send 1. Classic workflows have a second row of type 2 per activation; whether cloud flows do is not stated. Filter `type eq 1` to be safe (Inferred) |
| `statecode` | State | 0 Draft (off), 1 Activated (on), 2 Suspended | manage-flows-with-code says the same |
| `statuscode` | Status | 1 Draft, 2 Activated, 3 `CompanyDLPViolation` | Only one Suspended reason exists as a code; the rest is text in `suspensionreasondetails` (500 characters) |
| `clientdata` | Memo, max 1,073,741,823 | "A string-encoded JSON of the flow definition and its connectionReferences" | 6.2. `clientdataiscompressed` exists, "For Internal Use Only" |
| `workflowid` | Guid | Primary key. "The unique identifier for a cloud flow across all imports" | The reference page says only "Unique identifier of the process" |
| `workflowidunique` | Guid | "The unique identifier for this installation of the flow" | The reference page says "For internal use only" |
| `resourceid` | Guid | "For internal use only" | `flowforger` treats it as the flow-service id (6.3) |
| `uniquename` | String 256 | "Unique name of the process" | Not used by any client read |
| `name`, `description` | String | Display name; description | Names are not unique: `flowforger` fetches `$top=2` to detect a duplicate (`research/flowforger/packages/dataverse-sdk/src/index.ts:92-101`, Source) |
| `primaryentity` | EntityName, required | `none` for cloud flows | Docs: manage-flows-with-code |
| `ownerid` | Owner | "The user or team who owns the flow" (how-to page); the reference lists the target `systemuser` | Read as `_ownerid_value` |
| `ismanaged` | Bool | Installed by a managed solution | Read-only |
| `iscustomizable` | ManagedProperty | Whether a managed flow may be changed here | FlowAgent selects it (FA:51440-51458, Source) |
| `solutionid`, `componentstate`, `overwritetime` | | Layering columns. `componentstate`: 0 Published, 1 Unpublished, 2 Deleted, 3 Deleted Unpublished | `solutionid` is **not** "the solution this flow is in" (6.6) |
| `modifiedon`, `createdon`, `_modifiedby_value`, `_createdby_value` | | | The documented sample shows `createdby` = SYSTEM for a flow |
| `connectionreferences` | Memo 100,000 | "Connection References related to this workflow" | Format not documented. Separate from the copy inside `clientdata` |
| `definition`, `inputs`, `outputs`, `metadata`, `createmetadata`, `dependencies`, `claims`, `credentials` | Memo | Present; no client reads them for cloud flows | `credentials`: "Credentials related to this workflow". Never `$select` it into output without knowing what it holds (Inferred) |
| `licensee`, `licenseentitledby`, `billingcontext`, `planverified`, `throttlingbehavior`, `flowgroup` | | Licensing. `throttlingbehavior`: 0 None, 1 TenantPool, 2 CopilotStudio | |
| `suspensionreasondetails` | Memo 500 | Why the service turned it off | |
| `runas`, `mode`, `scope`, `ondemand`, `triggeron…`, `xaml` | | Classic-workflow columns | Ignore for category 5 |

Messages on the table that a flow client would call: `Create`, `Retrieve`, `RetrieveMultiple`, `Update`, `Delete`, `Assign` (a `PATCH` of `ownerid`), `SetState` (a `PATCH` of `statecode` and `statuscode`), `GrantAccess`, `ModifyAccess`, `RevokeAccess`, `RetrieveSharedPrincipalsAndAccess`, `RetrievePrincipalAccess`, `ListConnectionReferences`, `CancelAllCloudFlowRuns`, `RetrieveUnpublished`, `RetrieveUnpublishedMultiple`. Also listed, for other categories or undocumented: `ExecuteWorkflow`, `CreateWorkflowFromTemplate`, `InitializeModernFlowFromAsyncWorkflow`, `install`, `RunDesktopFlow`. (Docs)

Related tables seen in the relationship list: `flowrun`, `flowevent`, `flowlog`, `flowaggregation`, `flowtriggerinstance`, `flowcapacityassignment`, `workflowmetadata`, `workflowbinary`, `componentversion`, `flowsession` (desktop-flow runs; out of scope). (Docs)

### 6.2 `clientdata`

The documented shape, as sent on create (Docs: manage-flows-with-code):

```json
{
  "properties": {
    "connectionReferences": {
      "shared_commondataserviceforapps": {
        "runtimeSource": "embedded",
        "connection": {},
        "api": { "name": "shared_commondataserviceforapps" }
      }
    },
    "definition": {
      "$schema": "https://schema.management.azure.com/providers/Microsoft.Logic/schemas/2016-06-01/workflowdefinition.json#",
      "contentVersion": "1.0.0.0",
      "parameters": {
        "$connections": { "defaultValue": {}, "type": "Object" },
        "$authentication": { "defaultValue": {}, "type": "SecureObject" }
      },
      "triggers": { "manual": { "type": "Request", "kind": "Button", "inputs": { "schema": { "type": "object", "properties": {}, "required": [] } } } },
      "actions": { "List_rows": { "type": "OpenApiConnection", "inputs": {
        "host": { "apiId": "/providers/Microsoft.PowerApps/apis/shared_commondataserviceforapps", "connectionName": "shared_commondataserviceforapps", "operationId": "ListRecords" },
        "parameters": { "entityName": "accounts", "$select": "name", "$top": 1 },
        "authentication": "@parameters('$authentication')" } } }
    }
  },
  "schemaVersion": "1.0.0.0"
}
```

| Point | Detail | Label |
|---|---|---|
| It is a string | The column holds JSON as text. The request body is therefore JSON inside a JSON string | Docs |
| A bound reference | The page's .NET sample shows the populated form: `"connection": {"name": "shared-commondataser-…", "connectionReferenceLogicalName": "crdcb_sharedcommondataserviceforapps_109ea"}`, plus `"impersonation": {}` | Docs |
| Where an action names its connection | `inputs.host.connectionName` holds the **key** of an entry in `connectionReferences`, not a connection id. Some stored flows use `host.connectionReferenceName` instead. FlowAgent detects which of the two the stored definition uses and writes the same one back "instead of assuming one" | Docs for the first; Source: FA:53921-53943 |
| `authentication` in action inputs | The documented create sample **includes** `"authentication": "@parameters('$authentication')"`. `power-automate-platform.md` section 5 records FlowAgent's rule that the definition must not carry it (`WorkflowRunActionInputsInvalidProperty`). The two are different routes (Dataverse row v flow service) or one of them is stale. See section 13 | Docs v Community |
| Extra keys | FlowAgent writes `properties.displayName` into `clientdata` when a rename accompanies an update. So `properties` can hold more than the two documented keys, and a rewrite that keeps only those two can drop something | Source: FA:53743 |
| Read shape v write shape | Not documented. The page shows one shape for both. The evidence that they differ comes from the flow-service route, where a read returns the runtime form (`prior-art.md` section 7, row 3). Whether a Dataverse read of `clientdata` returns exactly what was written is open question 9 | Inferred |
| Empty references | One client creates flows with `"connectionReferences": {}` and a definition that needs no connector | Source: `research/mcp-power-automate/server/dataverse-solutions.ts:293-300` |

**What each client sends when it changes `clientdata`**

| Client | Read | Change | Write | Label |
|---|---|---|---|---|
| FlowAgent | `workflows({id})?$select=clientdata`, keeping `@odata.etag` | Parse; replace `properties.definition` (normalised to the stored host key) and, when asked, the references; keep every other key | `PATCH` `{clientdata}` with `If-Match: {etag}` when the table enforces concurrency, with its own `x-ms-client-request-id`. On 412 it re-reads: a changed tag is `FlowWriteConflict`; an **unchanged** tag is `FlowWritePreconditionRejected` and nothing is retried | Source: FA:53683-53770, 50956-51021 |
| `claude-power-automate` | `workflows({id})` with `clientdata` | Parse; set `properties.definition` and `properties.connectionReferences` from a local file; keep other keys; re-serialise with **sorted keys** and compact separators | `PATCH` `{clientdata}` with **no `If-Match` at all** | Source: `research/claude-power-automate/src/power_automate_cli/cli.py:202-204,736-743` |
| `flowforger` | Not needed | Regenerates the whole `{properties:{connectionReferences,definition},schemaVersion}` from TypeScript source | `PATCH` `{clientdata}` with `If-Match: *` | Source: `research/flowforger/packages/emitter-logicapps/src/index.ts:2562-2568`, `packages/dataverse-sdk/src/index.ts:103-108`, `packages/cli/src/push.ts:109` |
| `ryanmichaeljames/dataverse-mcp` | Server-side GET | "literal string replace" of a connection reference logical name inside `clientdata` | PATCH | Community: its README |

Three of the four can lose data: no `If-Match` means a `PATCH` to a mistyped id is an upsert (3.3) and a concurrent edit is overwritten; whole regeneration drops unknown keys; a literal replace can hit a string inside an expression. Sorting keys changes the stored text, which makes later diffs against the designer's output noisy; whether the service minds key order is not known. (Inferred)

### 6.3 Three ids

| Id | Where it lives | Who treats it as what | Label |
|---|---|---|---|
| `workflowid` | Primary key; stable across imports | The id in `OData-EntityId` after a create; what PPAPI calls `workflowId` | Docs: manage-flows-with-code |
| `workflowidunique` | Per installation | FlowAgent: when `workflows({flowId})` is 404, it looks up `workflowidunique eq {flowId}`. `flowforger`: the flow-service id is `resourceid`, "or workflowidunique for an older row without one" | Source: FA:54122-54138, 56705-56722; `research/flowforger/packages/dataverse-sdk/src/index.ts:67-74` |
| `resourceid` | "For internal use only" | See above | |
| Flow-service flow `name` | `api.flow.microsoft.com/…/flows/{name}` | The flow-service object carries `properties.workflowEntityId` (the Dataverse `workflowid`) and `properties.workflowUniqueId`. FlowAgent uses those when present and falls back to trying the flow id as each Dataverse id in turn | Source: FA:54127,54134,56711,56717 |

So two Microsoft-adjacent clients map ids differently, and both carry a fallback. The CLI should resolve a flow to a record `{workflowid, workflowidunique, resourceid, flowServiceName}` once, show all of them in `--json`, and never pass one where another is expected. Which one equals the flow-service name is open question 8.

### 6.4 Documented operations

All Docs: manage-flows-with-code [2026-12-05].

| Operation | Request | Answer | Notes |
|---|---|---|---|
| List | `GET workflows?$filter=category eq 5 and statecode eq 1&$select=…&$top=1` | 200 | The page's example is one row; it says only "To retrieve more records, remove the TopCount limit" and nothing about paging |
| Create | `POST workflows` with `category: 5`, `name`, `type: 1`, `primaryentity: "none"`, `clientdata`, optional `description` | 204 and `OData-EntityId` | "The `statecode` of all flows created this way are set to 0 (Draft or 'Off')." Not idempotent |
| Update | `PATCH workflows({id})` with only the properties to change; `If-Match: *` | 204 | The sample changes `description`, `ownerid@odata.bind` and `statecode` in one request |
| Turn on or off | `PATCH` `{"statecode": 1}` or `{"statecode": 0}` | 204 | The sample sends `statecode` alone. The general rule (3.1) says to send `statuscode` too; every client that does this sends `1,2` and `0,1` |
| Delete | `DELETE workflows({id})` | 204 | |
| List who it is shared with | `RetrieveSharedPrincipalsAndAccess` function | | No worked example for flows |
| Share, change, unshare | `GrantAccess`, `ModifyAccess`, `RevokeAccess` actions | | "Share a cloud flow like any other Dataverse record" |
| Export | `POST ExportSolution` `{"SolutionName": "…", "Managed": false}` | 200 with `ExportSolutionFile` (base64) | Whole solution only |
| Import | `POST ImportSolution` `{"OverwriteUnmanagedCustomizations": true, "CustomizationFile": "…"}` | 204 | See section 7 |

Not on the page: activation errors, publish v draft, run, cancel, the callback URL, run-only users, version history, adding an existing flow to a solution.

### 6.5 State, ownership, sharing

| Topic | Detail | Label |
|---|---|---|
| Activation is a remote call | The error catalogue has `FlowServiceClientError`: "Flow client error returned with status code "{0}" and details "{1}"". Turning a flow on makes Dataverse call the flow service, which validates the definition and registers triggers. A refused activation leaves the row at `statecode` 0 | Docs for the code; the rest Inferred |
| Who may turn it on | "the user turning on the flow needs to own or have permission to use all the connections in the flow" | Docs: L/power-apps/maker/data-platform/create-connection-reference [2026-01-09] |
| Activation as a fallback | FlowAgent starts a flow through the flow service and, on `CannotStartUnpublishedSolutionFlow`, `PATCH`es `{statecode: 1, statuscode: 2}` in Dataverse | Source: FA:54330-54345 |
| Activation by hand | `flowforger activate --state <statecode> --status <statuscode>` passes numbers through; `claude-power-automate` sends the fixed pairs | Source: `research/flowforger/packages/cli/src/index.ts:372`; `research/claude-power-automate/src/power_automate_cli/cli.py:206-208` |
| Some columns are locked while on | `CannotUpdateActiveModernFlow`, "Cannot update property "{0}" on a published Modern Flow process." Which properties is not documented | Docs: web-service-error-codes |
| Change owner | `PATCH` `{"ownerid@odata.bind": "systemusers({id})"}`. Needs `prvChangeOwnerIdOfWorkflow`. "After the change of ownership completes, the original owner and the new owner become co-owners." A service principal's application user can be the owner | Docs: manage-flows-with-code; change-cloud-flow-owner |
| Share | `POST GrantAccess` with `Target` (the row, with `@odata.type`) and `PrincipalAccess` `{Principal: {systemuserid, @odata.type: "Microsoft.Dynamics.CRM.systemuser"}, AccessMask: "ReadAccess, WriteAccess, …"}`. The principal may be a user, team or organization | Docs: DP/security-sharing-assigning [2026-09-02] for the shape with another table; the `workflow` target Inferred |
| Co-owner v run-only | Which `AccessMask` the portal writes for a co-owner, and how run-only users are stored, is on no page read. No clone shares a flow through Dataverse | Not established |
| Run rows are not shared | "FlowRun records are assigned to a specific owner… the concept of shared FlowRun records for shared flows currently isn't supported." A co-owner reading `flowruns` may see nothing for a flow they co-own | Docs: cloud-flow-run-metadata; last sentence Inferred |

### 6.6 Solutions, layers, and flows that are not there

| Topic | Detail | Label |
|---|---|---|
| Non-solution flows | No row. `workflows` will not list them and nothing in Dataverse can read or change them. Whether **every** flow in an environment with a database has a row (for example after the "create in solutions by default" setting) is open question 7 | Docs: manage-flows-with-code ("Don't assume that they apply to every flow listed under My flows") |
| The setting | Organization column `enableflowsinsolutionbydefault` ("Cloud flows in Dataverse solutions by default") | Source: `DS/skills/dv-admin/SKILL.md:51` |
| Membership | A flow is in a solution when a `solutioncomponents` row has `objectid eq {workflowid}` and `componenttype eq 29`. FlowAgent: `solutioncomponents?$select=solutioncomponentid&$filter=objectid eq {id} and componenttype eq 29&$expand=solutionid($select=solutionid,uniquename,friendlyname,ismanaged)`. A flow can be in several | Source: FA:51477-51482; Docs: DP/reference/entities/solutioncomponent [2026-09-17] (29 = Workflow) |
| A wrong way | `workflows?$filter=category eq 5 and _solutionid_value eq {solutionId}`. `solutionid` on `workflow` is a plain Guid layering column, not a lookup and not membership | Source: `research/Microsoft-Power-Automate-CLI/powerautomate_cli/client.py:920-923`; judgement Inferred from the column reference |
| Add an existing solution-aware flow | `POST AddSolutionComponent` `{ComponentId: {workflowid}, ComponentType: 29, SolutionUniqueName, AddRequiredComponents: false}`; optional `DoNotIncludeSubcomponents` | Docs: addsolutioncomponent; Source: `research/mcp-power-automate/server/dataverse-solutions.ts:302-327` |
| Add a non-solution flow | Portal: Add existing, Automation, Cloud flow, "Outside Dataverse" tab. "You can't add some non-solution cloud flows into a solution." Bulk: `Add-AdminFlowsToSolution`. No Web API call for this was found; since such a flow has no `workflowid`, `AddSolutionComponent` has nothing to point at (Inferred) | Docs: L/power-automate/create-flow-solution [2026-12-01] |
| What migration changes | "If that flow is then added into solution, it will continue to use connections initially." It moves to connection references only after an unmanaged export and import, or the flow checker's "Remove connections" action | Docs: create-connection-reference |
| Create inside a solution | `POST workflows` with header `MSCRM.SolutionUniqueName` | Source: `research/flowforger/packages/dataverse-sdk/src/index.ts:135-142`; `research/claude-power-automate/src/power_automate_cli/cli.py:237-240` |
| Layers | "All unmanaged solutions share a single unmanaged layer." Above the managed layers, "top wins" for everything except model-driven apps, forms and site maps | Docs: L/power-platform/alm/solution-layers-alm [2025-05-07] |
| Editing a managed flow | Any direct `PATCH` to a managed flow's row writes into the unmanaged layer (Inferred from the layering rules). FlowAgent refuses unless `forceManaged` is passed, warning that "your change will be overwritten on the next solution" update. The layering page implies the opposite risk as well: an unmanaged layer on top **hides** later managed updates unless the import overwrites unmanaged customizations. Both outcomes are bad; which occurs depends on the import options | Source: FA:51081; Docs: solution-layers-alm; conclusion Inferred |
| Removing the layer | A `RemoveActiveCustomizations` message exists (the catalogue has "Bulk Remove Active Customizations" errors). Its reference page was not read | Docs: web-service-error-codes; otherwise unverified |

### 6.7 `flowrun`

Entity set `flowruns`, **table type Elastic**, UserOwned, key `flowrunid`, primary name `name`. Docs: DP/reference/entities/flowrun [2026-09-17] and cloud-flow-run-metadata [2026-10-29].

| Column | Type | Meaning |
|---|---|---|
| `name` | String 100 | "Primary key and the logic app Id of the flow run": the run id the flow service uses |
| `workflowid` | **String** 100 | "Unique identifier of the workflow associated with this run" |
| `workflow` | Lookup to `workflow` | Read as `_workflow_value` |
| `resourceid` | String 100 | "Unique identifier of the runtime resource" |
| `starttime`, `endtime`, `durationinms` | | The how-to page calls duration "Time, in seconds"; the column is named milliseconds |
| `status` | String 100 | "Success, Failed, or Cancelled" |
| `triggertype` | String 100 | "Automated, Scheduled, or Manual" |
| `errorcode`, `errormessage` | String 100; Memo 20,000 | |
| `isprimary`, `parentrunid` | Choice 0/1; String | Child-flow runs point at the parent run's `name` |
| `partitionid` | String 100 | "Partition Id of this user in the elastic table instance" |
| `ttlinseconds` | Integer | When the row deletes itself |
| `modernflowtype`, `callingproducttype`, `callingproductrunid`, `conversationid`, `clienttrackingid` | | Copilot and agent callers |

| Topic | Detail | Label |
|---|---|---|
| No action data | No inputs, outputs or per-action rows. That needs the flow service | Docs (by absence) |
| Retention | 28 days by default (`organization.FlowRunTimeToLiveInSeconds` = 2,419,200; 14 days, 7 days, Disabled, or any number of seconds). 0 "stops all ingestion" | Docs |
| Completeness | "FlowRun records might be incomplete for many reasons." `flowevents` with `eventtype eq 'FlowRunIngestion'` signal known gaps through `eventcode`: `IngestionRateDataLoss`, `ElasticTableStorageCapacityReached`, `ElasticTablePartitionLimitReached`, `TtlSettingEqual0`, `IngestionDisabledByOrgSettings`, `isFlowRunIngestionECSDisabled`, `ElasticTableNoRoleForUser`, `FlowRunsEventLoadingFailed`, `FlowRunsTTlSettingFailedMessage`. "The lack of signals doesn't mean that the data set is complete." The stream "isn't transactional, and hence isn't 100 percent lossless" | Docs |
| The lossless view | "Flow execution history within flow details in the Power Automate portal is transactional, and therefore provides a lossless view of runs": the flow service | Docs |
| Partition | One per user; 20 GB each. The partition value is not stated; the owner's `systemuserid` is a guess | Docs; guess Inferred |
| Addressing one row | When a partition value was set, a row is `flowruns(flowrunid={guid},partitionid='{value}')` or `flowruns({guid})?partitionId='{value}'`. Without it "the lookup fails to locate the record" | Docs: DP/use-elastic-tables [2026-10-30] |
| Consistency | Reads straight after a write may be stale unless `MSCRM.SessionToken` carries the `x-ms-session-token` from the write. A read-only client can ignore this | Docs: elastic-tables |
| Counts | `$count` caps at 500 on an elastic table | Docs: count-rows |
| Joins | Elastic tables are positioned against "complex joins". Which `$expand` and link forms `flowruns` refuses was not established. Do not `$expand` from `flowruns`; fetch the `workflow` row separately | Docs for the positioning; rule Inferred |
| Filtering by flow | `workflowid eq '{guid}'` (a string, so quoted) or `_workflow_value eq {guid}`. Which is populated is open question 12 | Inferred from the column types |
| The table is writable | `Create`, `Update`, `Delete`, `DeleteMultiple` and `Assign` are all listed. The docs tell admins to shorten `ttlinseconds` on rows to free space | Docs |
| Supported alternative | PPAPI `flowRuns?workflowId=` reads the same data with a versioned contract | `power-automate-platform.md` 1.1 |
| Prior art | No clone reads `flowruns`. FlowAgent reads `flowsessions` for desktop flows only | Source: search of all clones for `flowruns` |

A run list from Dataverse is partial by nature: it must go through the CLI's completeness reporting and say why (retention, ingestion signals, ownership). (Inferred)

### 6.8 Versions and drafts

| Topic | Detail | Label |
|---|---|---|
| Feature | Solution-aware flows only. Drafts can be saved "even with errors"; publishing makes changes live. "Draft records expire after six (6) months, and published records expire after 12 months." Restore creates a new draft | Docs: L/power-automate/drafts-versioning [2026-12-02] |
| Storage | A `componentversion` table exists: **table type Virtual**, entity set `componentversions`, related to `workflow` by `workflow_componentversions`, columns `componentversionname`, `component`, `operation`, `changesummary`, `systemchangesummary`, `restoredfromversion`. A second, `componentversionnrddatasource`, is also related to `workflow` | Docs: DP/reference/entities/componentversion [2026-09-17]; workflow reference |
| API | Not documented for flows. Being virtual, the table may refuse filters or paging that a standard table accepts. `RetrieveUnpublished` on `workflow` and `componentstate` 1 (Unpublished) suggest where a draft lives | Inferred |
| Effect on writes | A `PATCH` of `clientdata` on an activated flow: does it publish at once, or create a draft? Not documented. `CannotUpdateActiveModernFlow` shows that at least some updates are refused while on | Open question 10 |

---
## 7. Solutions, connection references, environment variables

### 7.1 Tables

| Table (entity set) | Key and name | Columns that matter | Label |
|---|---|---|---|
| `solution` (`solutions`) | `solutionid`; `uniquename` (65), `friendlyname` | `version`, `ismanaged`, `isvisible`, `_publisherid_value`, `_parentsolutionid_value` (set only for a patch), `installedon`. Organization-owned | Docs: DP/reference/entities/solution [2026-09-17] |
| `solutioncomponent` (`solutioncomponents`) | `solutioncomponentid` | `_solutionid_value`, `objectid`, `componenttype`, `rootcomponentbehavior` (0 include subcomponents, 1 do not, 2 shell only), `rootsolutioncomponentid`. **Read-only**: rows change only through `AddSolutionComponent`, `RemoveSolutionComponent`, `UpdateSolutionComponent` | Docs: solutioncomponent reference |
| `connectionreference` (`connectionreferences`) | `connectionreferenceid`; `connectionreferencelogicalname` (200), `connectionreferencedisplayname` | `connectorid` ("Id of the Public/Shared Connector", for example `/providers/Microsoft.PowerApps/apis/shared_sharepointonline`), **`connectionid`** ("Id of the connection in API hub"), `_customconnectorid_value`, `statecode` (0 Active, 1 Inactive), `promptingbehavior` (0 prompt on import, 1 skip), `ismanaged`, owner | Docs: DP/reference/entities/connectionreference [2026-09-17] |
| `environmentvariabledefinition` (`environmentvariabledefinitions`) | `environmentvariabledefinitionid`; `schemaname` (100), `displayname` | `type` (100000000 String, …01 Number, …02 Boolean, …03 JSON, …04 Data Source, **…05 Secret**), `defaultvalue` (2,000), `secretstore` (0 Azure Key Vault, 1 Microsoft Dataverse), `isrequired`, `_parentdefinitionid_value`. User-owned | Docs: DP/reference/entities/environmentvariabledefinition [2026-09-17] |
| `environmentvariablevalue` (`environmentvariablevalues`) | `environmentvariablevalueid`; `schemaname` | `value` (2,000), `_environmentvariabledefinitionid_value`. No owner: "Permission… is inherited from the parent" definition. "The interface only allows creation of one value per definition" | Docs: DP/reference/entities/environmentvariablevalue [2026-09-17]; environmentvariables |

Component types: 29 Workflow (flows), 380 and 381 appear in the list beside 300, 371 and 372, and are the environment-variable definition and value in common usage; the labels for 380 and 381 were not captured, and the type number for a connection reference was not found on the page. Read `componenttype` from an existing `solutioncomponents` row before relying on a number other than 29. (Docs for 29; rest Inferred)

### 7.2 How the binding works

| Link | Mechanism | Label |
|---|---|---|
| Flow action to reference key | `inputs.host.connectionName` (or `connectionReferenceName`) names a key in `clientdata.properties.connectionReferences` | 6.2 |
| Reference key to connection reference row | That entry's `connection.connectionReferenceLogicalName` equals a `connectionreferencelogicalname` | Docs: manage-flows-with-code |
| Connection reference row to connection | The row's `connectionid` holds the connection's name in the connector hub. Rebinding is a `PATCH` of `connectionid` on the row. It changes **every** flow and app that uses that reference | Docs: connectionreference reference; second and third sentences Inferred |
| Why | "During solution import into a target environment, a connection is provided for all the connection references so any referencing flows can be turned on automatically after the import completes." | Docs: create-connection-reference |
| Limit | A reference serves a limited number of flows (`ConnectionReferenceFlowLimit`; the number is only in the error text) | Docs: web-service-error-codes |
| Sharing | "OAuth connections can only be explicitly shared with a user representing a service principal." | Docs: create-connection-reference |
| Listing | `connectionreferences?$select=connectionreferenceid,connectionreferencelogicalname,connectionreferencedisplayname,connectorid,connectionid,statecode&$filter=statecode eq 0`. `flowforger` omits `connectionid`, so it cannot show what a reference is bound to; FlowAgent selects it | Source: `research/flowforger/packages/dataverse-sdk/src/index.ts:222-225`; FA:51274-51279 |
| `ListConnectionReferences` | A message on `workflow`. No request shape was found | Docs: workflow reference |

### 7.3 Actions

| Action | Parameters | Answer | Notes | Label |
|---|---|---|---|---|
| `AddSolutionComponent` | `ComponentId`, `ComponentType`, `SolutionUniqueName`, `AddRequiredComponents`, optional `DoNotIncludeSubcomponents` | | "You can only use this method when the solution component already exists." Only for unmanaged solutions | Docs: addsolutioncomponent |
| `ExportSolution` | `SolutionName` (the unique name), `Managed`, and optional `Export…Settings` flags; `TargetVersion` is "Deprecated. Do not use." | `ExportSolutionFile`, base64, in the response body | Synchronous: the whole zip in one JSON answer, inside the two-minute window | Docs: DP/webapi/reference/exportsolution [2026-09-15] |
| `ExportSolutionAsync` | | `ExportSolutionAsyncResponse` | "Exports a solution using an asynchronous job." How the file is fetched afterwards was not read | Docs: DP/webapi/reference/exportsolutionasync [2026-09-15] |
| `StageSolution` | `CustomizationFile` | `StageSolutionResults` with validation results and a `StageSolutionUploadId` | Reported to answer 200 with a failure inside (`terraform-provider-power-platform-bugs.md`, issue 348) | Docs: DP/webapi/reference/stagesolution [2026-09-15]; L/power-platform/alm/solution-async [2025-05-07] |
| `ImportSolution` | `OverwriteUnmanagedCustomizations`, `PublishWorkflows`, `CustomizationFile`, `ImportJobId`, … | 204 | Synchronous | Docs: manage-flows-with-code |
| `ImportSolutionAsync` | The same, plus `ComponentParameters` (entities `connectionreference` with `connectionreferencelogicalname`, `connectorid`, `connectionid`; and `environmentvariablevalue` with `schemaname`, `value`), `SolutionParameters` (`StageSolutionUploadId`), `HoldingSolution`, `AsyncRibbonProcessing`, `LayerDesiredOrder` | An async operation id and an import job key | The way to bind references and set variable values at import | Docs: DP/webapi/reference/importsolutionasync [2026-09-15]; solution-async |
| `PublishWorkflows` | | | Two pages differ. The flows page: "Indicates if classic Dataverse workflows are activated on import. This setting doesn't apply to other types of flows." The action reference: "whether any processes (workflows) included in the solution should be activated after they are imported". Terraform sends `true` | Docs v Docs; Source per `terraform-provider-power-platform-bugs.md` section 4 |
| `CloneAsPatch`, `CloneAsSolution`, `DeleteAndPromote` | | | Listed on `solution`. Not needed for flow work | Docs: solution reference |
| `RetrieveSolutionImportResult` | `ImportJobId` | | Terraform calls it on **v9.0** while everything else is v9.2 | Source: `research/terraform-provider-power-platform/internal/services/solution/api_solution.go:335` |

**Deployment settings file** (the format `pac solution create-settings` writes and the build tools read):

```json
{
  "EnvironmentVariables": [ { "SchemaName": "contoso_SiteUrl", "Value": "" } ],
  "ConnectionReferences": [ { "LogicalName": "contoso_sharedsharepointonline_1a2b3", "ConnectionId": "", "ConnectorId": "/providers/Microsoft.PowerApps/apis/shared_sharepointonline" } ]
}
```

Docs: L/power-platform/alm/conn-ref-env-variables-build-tools [2025-07-29]; key names from the page, values illustrative. It maps one to one onto `ComponentParameters`. The .NET client had a request to support it (issue 210, closed).

### 7.4 Environment variables and secrets

| Topic | Detail | Label |
|---|---|---|
| Value v default | "A defined value is used even if a default value is also present." Values live in a separate row and "are also separated into separate JSON files within the exported solution.zip" | Docs: environmentvariables |
| Values travel in exports | "You can remove the value from your solution before exporting… won't get exported". So unless removed, **the current value is in the zip**. Microsoft's advice: "Should I include the value in my solution? No." | Docs: same |
| In a managed solution | The value is "an unmanaged customization", visible only through the Default solution | Docs: same |
| No validation, no cache | "Validation of environment variable values happens within the user interfaces… but not within Dataverse." A CLI that sets a value is the only check there is | Docs: same |
| Secret type | The value is a **reference** to an Azure Key Vault secret, not the secret. "Currently, Azure Key Vault is the only secret store that is supported", although the column also has a "Microsoft Dataverse" option. The secret is fetched at run time through the `RetrieveEnvironmentVariableSecretValue` action, and "the secrets aren't available… generally via the API" | Docs: L/power-apps/maker/data-platform/environmentvariables-azure-key-vault-secrets [2026-01-09] |
| What can leak | (1) A non-secret variable holding a credential, which many tenants have: its `value` and `defaultvalue` are plain text in the table and in every export. (2) The Key Vault path of a secret variable (subscription, vault and secret names). (3) A run's history, if the action that fetched the secret did not have secure outputs on. (4) `clientdata` itself: hard-coded keys in HTTP actions and trigger schemas | Inferred from the above |
| Prior art | `claude-power-automate` reads definitions with `$expand=environmentvariabledefinition_environmentvariablevalue($select=value,environmentvariablevalueid)`, shows a placeholder for type-5 values, refuses to set one from a literal, and sets other values by `PATCH` of the value row or `POST` with `EnvironmentVariableDefinitionId@odata.bind`. `flowforger` and `mcp-power-automate` list both tables | Source: `research/claude-power-automate/src/power_automate_cli/cli.py:283-338,471-500`; `research/flowforger/packages/dataverse-sdk/src/index.ts:202-219` |

The CLI should redact `value` and `defaultvalue` of every variable by default in traces, and treat an exported solution zip as a file that may contain secrets. (Inferred)

---
## 8. Reads a CLI would want

Paths are relative to `{orgUrl}/api/data/v9.2/`. Every list needs `Prefer: odata.maxpagesize`, an `$orderby` ending in the key, and paging to the end. "Docs" in the label column means the table and columns are documented, not that this exact query was run by anyone.

| Purpose | Request | Label | Caveats |
|---|---|---|---|
| Who am I | `WhoAmI` | Source: `DS/skills/dv-data/SKILL.md:104` | Gives user id, business unit id, organization id |
| May I read flows here | `workflows?$select=workflowid&$filter=category eq 5&$top=1` | Inferred | 403 = no role; 404 on the host = wrong URL |
| List cloud flows | `workflows?$select=workflowid,workflowidunique,resourceid,name,statecode,statuscode,ismanaged,modernflowtype,modifiedon,createdon,_ownerid_value&$filter=category eq 5 and type eq 1&$orderby=name,workflowid` | Docs (columns); `type eq 1` Inferred | Never select `clientdata` in a list: `flowforger` does, for every flow, in one unpaged request (`dataverse-sdk/src/index.ts:160-165`). Only flows with a row |
| Flows that are on, off, suspended | add `and statecode eq 1` (or 0, 2) | Docs | |
| One flow with its definition | `workflows({id})?$select=name,statecode,statuscode,ismanaged,modifiedon,clientdata` | Docs; Source: FA:53701 | Keep `@odata.etag`. Do not send `Prefer: odata.include-annotations` if a later conditional read is planned |
| Flow by flow-service id | `workflows({id})`, and on 404 `workflows?$filter=workflowidunique eq {id}&$top=2`, then `resourceid eq {id}` | Source: FA:54122-54138; third step Inferred | Require exactly one match |
| Flow by name | `workflows?$filter=category eq 5 and name eq '{escaped}'&$select=workflowid,name&$top=2` | Source: `flowforger` `index.ts:92-101` | Double single quotes in the value. More than one row is "ambiguous", not "first wins" |
| Why it is off | `…?$select=statecode,statuscode,suspensionreasondetails` | Docs | `statuscode` 3 = DLP; other reasons are text only |
| Owner | `workflows({id})?$select=_ownerid_value&$expand=ownerid($select=…)` or a second read of `systemusers({id})?$select=fullname,internalemailaddress,azureactivedirectoryobjectid,isdisabled` | Docs (columns); Inferred | `isdisabled` is the nearest thing to "orphaned" |
| Who it is shared with | `RetrieveSharedPrincipalsAndAccess(Target=@t)?@t={'@odata.id':'workflows({id})'}` | Docs name the function; the URL form is Inferred | Unknown how co-owner and run-only appear |
| Solutions | `solutions?$select=solutionid,uniquename,friendlyname,version,ismanaged,installedon&$filter=isvisible eq true&$orderby=uniquename,solutionid` | Source: `research/cli-microsoft365/src/m365/pp/commands/solution/solution-list.ts:47` | PnP sends this to **v9.0** |
| Solution by unique name | `solutions?$filter=uniquename eq '{escaped}'&$top=2` | Source: `flowforger` `index.ts:170-173` | |
| Flows in a solution | `solutioncomponents?$select=objectid&$filter=_solutionid_value eq {sid} and componenttype eq 29`, then the workflow rows by id | Source: `flowforger` `index.ts:180-195` | `flowforger` builds one `$filter` of `or` terms for all ids, which can exceed the URL limit; chunk it |
| Solutions a flow is in | `solutioncomponents?$select=solutioncomponentid&$filter=objectid eq {wid} and componenttype eq 29&$expand=solutionid($select=uniquename,friendlyname,ismanaged)` | Source: FA:51477-51482 | Includes the Default and Active solutions |
| Connection references | `connectionreferences?$select=connectionreferenceid,connectionreferencelogicalname,connectionreferencedisplayname,connectorid,connectionid,statecode,ismanaged&$filter=statecode eq 0` | Source: FA:51274-51279 | An empty `connectionid` is an unbound reference: flows using it cannot be turned on |
| References a flow uses | Parse `clientdata.properties.connectionReferences[*].connection.connectionReferenceLogicalName`, then look each up | Docs (shape) | The `connectionreferences` column on `workflow` may answer this more cheaply; format unknown |
| Environment variables | `environmentvariabledefinitions?$select=environmentvariabledefinitionid,schemaname,displayname,type,defaultvalue&$expand=environmentvariabledefinition_environmentvariablevalue($select=value,environmentvariablevalueid)` | Source: `claude-power-automate` `cli.py:283-299` | Redact. Type 5 values are Key Vault paths |
| Runs of a flow | `flowruns?$select=name,status,starttime,endtime,durationinms,triggertype,errorcode,errormessage,isprimary,parentrunid&$filter=_workflow_value eq {wid} and starttime ge {t}&$orderby=starttime desc` | Docs (columns); Inferred (query) | Elastic: test the filter, the order and paging. Partial by nature. Runs of flows the caller does not own may be invisible |
| Run-history health | `flowevents?$select=eventcode,eventtype,createdon&$filter=eventtype eq 'FlowRunIngestion' and createdon ge {t}`; `organizations?$select=flowruntimetoliveinseconds` | Docs (names); column casing Inferred | Lets the CLI say why a run list is short |
| Does `workflow` honour `If-Match` | `EntityDefinitions(LogicalName='workflow')?$select=IsOptimisticConcurrencyEnabled` | Docs; Source: FA:53704 | Cache per environment |
| A system job | `asyncoperations({id})?$select=statecode,statuscode,completedon,message,friendlymessage` | Docs (status values); other columns Inferred | |
| Flows per connector | none in Dataverse without parsing every `clientdata` | | PPAPI `flowActions` does this server-side |

---
## 9. Writes and hazards

| Write | Call | Hazards | Reversible | Label |
|---|---|---|---|---|
| Update the definition | `PATCH workflows({id})` `{"clientdata": "…"}` | **Lost update** unless `If-Match: {etag}`. **Accidental create** if neither `If-Match` form is sent and the id is wrong (3.3). **Dropped keys** if `clientdata` is rebuilt and not merged. The 412 can be spurious: FlowAgent has a code for "precondition rejected but the tag is unchanged". May be refused while the flow is on. May or may not create a draft. Writes an unmanaged layer on a managed flow | Only from version history (12 months) or the CLI's own backup | 6.2, 6.6, 6.8 |
| No ETag available | If `IsOptimisticConcurrencyEnabled` is false or the row came back without a tag | Do what FlowAgent does: refuse a planned write, or send `If-Match: *` only with an explicit override and compare `modifiedon` before and after | | Source: FA:53704-53726; rule Inferred |
| Turn on | `PATCH` `{"statecode": 1, "statuscode": 2}` | A remote validation and trigger registration. It can fail on connections, licences, DLP or the definition, and **leaves the flow off**. The error may be a relayed flow-service error. 204 means the row changed, so read `statecode` back; whether the trigger is registered is a flow-service fact | Yes | 6.5; last clause Inferred |
| Turn off | `PATCH` `{"statecode": 0, "statuscode": 1}` | In-flight runs continue (`power-automate-platform.md` 3.3). A flow that other flows call as a child stops serving them | Yes | |
| Update then turn on, in one request | The documented sample does it | If activation fails, was the rest applied? Not documented. Send them as two writes and read back between | | Inferred |
| Create | `POST workflows` | Not idempotent: a retry after a timeout makes a second flow with the same name. Created off. Without `MSCRM.SolutionUniqueName` it lands in the default solution | Delete it | Docs |
| Delete | `DELETE workflows({id})` | Cancels runs. Whether the flow service's 21-day restore covers a Dataverse delete is untested (`power-automate-platform.md` question 28). A managed flow cannot be deleted this way (Inferred). Canvas apps that call the flow break on publish | Unknown | Docs: L/power-automate/overview-solution-flows [2026-11-25] for the last point |
| Change owner | `PATCH` `ownerid@odata.bind` | Changes whose licence and quota the flow runs under; the old owner stays as co-owner; `flowrun` rows already written stay with the old owner | Yes | Docs: change-cloud-flow-owner; last clause Inferred |
| Share, unshare | `GrantAccess`, `RevokeAccess` | A co-owner can use the flow's embedded connections. The right `AccessMask` is unknown | Yes | 6.5 |
| Rebind a connection reference | `PATCH connectionreferences({id})` `{"connectionid": "…"}` | Affects every flow and app on that reference, at once. A connection of the wrong connector, or one the flow owner cannot use, breaks them. Flows may need turning off and on to pick it up (not established) | Yes, if the old id was recorded | 7.2 |
| Set an environment variable value | `PATCH environmentvariablevalues({id})` or `POST` with a bind | No server validation. Takes effect for flows at their next run or their next save, which is not documented. One value row per definition: check before `POST` | Yes, if the old value was recorded | 7.4 |
| Add to a solution | `AddSolutionComponent` | `AddRequiredComponents: true` can pull in far more than the flow | `RemoveSolutionComponent` | 7.3 |
| Import a solution | `StageSolution`, then `ImportSolutionAsync` | Changes every component in the package. Overwrites unmanaged customizations when asked. One solution operation at a time per environment. Can exceed the execution-time limit. Flows arrive off unless their references are bound | **No** | 7.3; `terraform-provider-power-platform-bugs.md` |
| Cancel all runs | `workflows({id})/Microsoft.Dynamics.CRM.CancelAllCloudFlowRuns` | Unbounded | **No** | `power-automate-platform.md` section 5 |
| Delete run rows, change TTL | `DELETE flowruns(…)`, `PATCH organizations` | Destroys history for everyone | **No** | 6.7 |

Irreversible, or reversible only from the CLI's own record: a `clientdata` overwrite on a flow past its version history; a solution import; cancel-all; a delete if restore does not apply; any rebinding or variable change made without first saving the old value. The CLI's write path should save the row (`clientdata`, `statecode`, `modifiedon`, ETag) before every write, as FlowAgent does for the flow service. (Inferred)

---
## 10. Prior art: how each client talks to Dataverse

All Source at the commits in section 0 unless marked. "None found" means a search of the Dataverse code path found nothing, not that every line was read.

| Client | Discovery of the host | Sign-in and scope | Paging | Retry and 429 | ETag | Errors | Flow tables touched |
|---|---|---|---|---|---|---|---|
| FlowAgent (`power-platform-skills`, Microsoft) | PPAPI environment, then flow service, then BAP; reads `linkedEnvironmentMetadata.instanceUrl` (FA:55160-55185) | Azure CLI token per resource | Lists use `$top`; no `nextLink` loop found on Dataverse lists | None found on the Dataverse path | **Yes.** Reads `IsOptimisticConcurrencyEnabled`, sends the row's tag, diagnoses a 412 by re-reading (FA:53683-53770) | Named error classes; a 4xx on write triggers a check for drifted references | `workflows` (read, `PATCH clientdata`, state), `solutioncomponents`, `solutions`, `connectionreferences`, `ExportSolution`, `ImportSolution`; `flowsessions`, `flowmachines` for desktop |
| `flowforger` | None. URL from config; tenant from the 401 challenge, public cloud only (`packages/cli/src/init.ts:44-58`) | Device code, its own app, `{url}/user_impersonation` | **None.** One request per list; `clientdata` selected for every flow (`packages/dataverse-sdk/src/index.ts:56-58,160-165`) | None | `If-Match: *` on `PATCH` (`:103-108`) | `Dataverse {status}: {body text}` (`:45`) | `workflows` (list, create, patch, state), `solutions`, `solutioncomponents`, `environmentvariabledefinitions`, `environmentvariablevalues`, `connectionreferences` |
| `claude-power-automate` | PPAPI environment, four candidate fields; `--dataverse-url` override (`src/power_automate_cli/cli.py:111-143`) | Azure CLI token per resource | Follows `@odata.nextLink` or `nextLink`; **no host check**; token chosen by a `resource` argument (`:410-427`) | None; 60 s timeout | **No `If-Match` at all** on `PATCH` (`:202-204`) | First 2,000 characters of the body (`:429-460`) | `workflows` (list, get, create with `MSCRM.SolutionUniqueName`, patch, state), `environmentvariable*` (masks type 5 and refuses to set one, `:43-52,314-318`), `solutions` |
| `mcp-power-automate` | PPAPI `environments/{id}?$expand=properties.linkedEnvironmentMetadata`, then BAP (`server/dataverse-client.ts:205-253`) | Tokens captured from a signed-in browser, picked by host | Follows `nextLink` **only if its host equals** the org's `instanceUrl` or `instanceApiUrl` host (`:321-332,423-443`) | None found | None found | 401 and 403 both reported as "session expired" (`:184`) | `workflows` (create in a solution), `solutions`, `solutioncomponents`, `AddSolutionComponent` (`server/dataverse-solutions.ts:293-366`) |
| `Microsoft-Power-Automate-CLI` | None: `DATAVERSE_URL` in `.env` | Client secret, or username and password (ROPC); `{url}/.default` (`powerautomate_cli/dataverse_client.py:189,220`) | None | None | None | `HTTP {status}: {text}` | `workflows` filtered by `_solutionid_value` (wrong, 6.6), `solutioncomponents`, `solutions` |
| `cli-microsoft365` (`pp` commands) | BAP `…/environments/{id}?api-version=2020-10-01&$select=properties.linkedEnvironmentMetadata.instanceApiUrl`, admin form with `--asAdmin` (`src/utils/powerPlatform.ts:38-57`) | Its own sign-in; token by resource | Shared `odata.getAllItems` helper follows `nextLink` (`src/m365/pp/commands/dataverse/dataverse-table-list.ts:47`) | The shared request layer's (see `cli-microsoft365-flow-bugs.md`) | None found | Shared | **No flow tables.** `solutions`, `publishers`, `EntityDefinitions`, table rows. Calls `v9.0` and `v9.1` paths (`src/m365/pp/commands/solution/solution-list.ts:47`). Its `flow` commands use the flow service only |
| `terraform-provider-power-platform` | BAP **admin** environment, `linkedEnvironmentMetadata.instanceUrl` (`internal/services/solution/api_solution.go:400-438`) | `https://{host}/.default`; many credential types | `data_record`: asks for the total-count annotations (`internal/services/data_record/odata.go:34`); no `nextLink` loop found there | Retries 401, 408, 425, 429, 499, 5xx for every method; both `Retry-After` forms (see its bug document) | Reads `@odata.etag` into a struct (`data_record/dto.go:8`); no `If-Match` found | Typed errors; `0x80071151` and `0x8004f510` as constants | No `workflow` code. `solutions`, `StageSolution`, `ImportSolutionAsync`, `asyncoperations`, `RetrieveSolutionImportResult` (v9.0), any table through `data_record` |
| Python SDK (`PowerPlatform-DataverseClient-Python`, Microsoft, MIT) | None: `base_url` required | Any Azure `TokenCredential`; `{url}/.default` (`PY/core/_auth.py:59-69`) | Follows `@odata.nextLink` (also `odata.nextLink`); sets `Prefer: odata.maxpagesize` on request (`PY/data/_odata.py:563-627`); a repeated-link guard on the SQL path only (`:676-692`) | Network exceptions only, all methods; **429 raised, not retried** (section 4) | `If-Match: *` on every update and delete (`PY/data/_odata_base.py:717,779,858`); reads the row tag into `Record.etag` and never sends it | Structured `HttpError`: status, code, inner message, request ids, `retry_after`, `is_transient` | None. General rows, tables, files, SQL-style queries |
| .NET ServiceClient (Microsoft) | Global Discovery (`SC/ConnectionService.cs:204`); authority from the 401 challenge (`SC/Auth/AuthorityResolver.cs:42-45`); host allow-list by **substring** (`SC/Utils/Utils.cs:259-281`) | MSAL: interactive, secret, certificate, external token function; `{resource}/user_impersonation` | SOAP paging cookie; Web API passthrough leaves paging to the caller | Section 4 | `RowVersion` and `ConcurrencyBehavior`; issue 296 shows it was once dropped | `DataverseOperationException`; body parsed as JSON before the status is checked | None specific. `UseWebApi` defaults to false, so most calls go to the SOAP organization service |
| Dataverse-skills (Microsoft; agent skill text plus a Python sign-in script) | User supplies the URL; `pac org list` suggested | Wraps the `@microsoft/dataverse` CLI and its app; script chain is secret, certificate, Azure CLI, interactive or device code; `{url}/.default` (`DS/scripts/auth.py:165-170`). Stores a refresh token in a plain file on hosts with no keychain | Tells agents to follow `@odata.nextLink` | Says the SDK retries 429; it does not | Not covered | A short table of five hex codes | **Explicitly none**: "Power Automate flows — use the maker portal or the Power Automate Management API" (`DS/skills/dv-overview/SKILL.md:33`). Solutions, tables, rows, security roles; the remote MCP endpoint at `{url}/api/mcp` |

Not cloned; one line each from the repository description and README through the GitHub API (Community):

| Repository | Licence, last push, stars | What it is | Relevance |
|---|---|---|---|
| `microsoft/Dataverse-MCP` | MIT, 2026-07-10, 68 | "labs for the Dataverse Remote MCP server". Not the server's source | None for design |
| `mwhesse/dataverse-mcp` | MIT, 2025-08-15, 24 | TypeScript; schema operations (tables, columns, relationships, option sets) with a client secret | No flow features found in the README |
| `rededis/dataverse-mcp-server` | MIT, 2026-12-23, 8 | TypeScript; records, schema, picklists. README documents its 429 handling: wait `Retry-After`, hold every other request meanwhile, cap wait and attempts; and a two-minute server limit | The clearest statement of a throttling policy in any prior art |
| `ryanmichaeljames/dataverse-mcp` | MIT, 2026-11-14, 3 | Python on the Microsoft Python SDK. Has `flows` (list, enable, disable), `connections` (connection references), `variables`, solution export and import, a tool that swaps a connection reference name inside `clientdata` by string replace. Writes and deletes are off unless enabled; an allow-list of environment hosts can be made mandatory "so a bearer token is never minted for an unapproved host" | The only non-cloned project that manages flows through Dataverse; worth cloning if more evidence is wanted |

**Rust and Go.** Search only (GitHub repository search for `dataverse language:Rust`, `dataverse language:Go`, `dynamics365 web api language:Rust`, `powerplatform dataverse client language:Go`; crates.io search for `dataverse`). Nothing was opened.

| Found | Facts from the listing |
|---|---|
| `MortenRoemer/powerplatform-dataverse-service-client` (crate of the same name) | Rust, MIT, "Unofficial Rust implementation", 2 stars, about 12,000 downloads, last updated 2024-08-09 |
| crate `powerplatform-dataverse-client` | "Unofficial Rust sdk for the Microsoft Dataverse (Power Platform) Web API", 44 downloads, 2026-03-28 |
| `MortenRoemer/dataverse-fake-webapi` | "server offering a fake dataverse web api to test your code against", 2023 |
| `norpie/dataverse` | "A suite of Microsoft Dataverse tooling written in Rust", no licence shown, 0 stars |
| crates `drasi-source-dataverse`, `d365-odata-mcp` | A change-feed source plugin; an MCP server |
| `stevesaemmang/dataverse_ci` | Go, MIT, 2021: export and import solutions in CI |
| The Terraform provider | The only substantial Go client for Dataverse found |

No Rust or Go client with flow support was found, and none looks maintained enough to depend on. Many hits for "dataverse" are the unrelated research-data repository software of the same name. The planned CLI writes its own small client, as `spo` did. (Inferred)

**Where the clients disagree**

| Question | Positions |
|---|---|
| Which id is the flow-service id | `resourceid`, else `workflowidunique` (`flowforger`) v `workflowEntityId` from the flow service, else try both Dataverse ids (FlowAgent) |
| `If-Match` on a `clientdata` write | exact tag (FlowAgent) v `*` (`flowforger`, Docs sample, Python SDK) v nothing (`claude-power-automate`) |
| Merge or replace `clientdata` | merge into the stored object (FlowAgent, `claude-power-automate`) v regenerate (`flowforger`) v string replace (`ryanmichaeljames`) |
| Solution membership | `solutioncomponents` type 29 (FlowAgent, `flowforger`, `mcp-power-automate`) v `workflow.solutionid` (`Microsoft-Power-Automate-CLI`) |
| Host property | `instanceUrl` (FlowAgent, Terraform) v `instanceApiUrl` (PnP) v either (`claude-power-automate`, `mcp-power-automate`) |
| Scope | `/user_impersonation` (Docs for public clients, `flowforger`, .NET) v `/.default` (Python SDK, skills, Terraform) |
| Paging link trust | same-host check (`mcp-power-automate`) v none (`claude-power-automate`, Python SDK) |
| API version | v9.2 (all but one) v v9.0 and v9.1 (PnP; Terraform for one function) |
| Solution header | `MSCRM.SolutionUniqueName` (Docs, `flowforger`, `claude-power-automate`) v `MSCRM.SolutionName` (Dataverse-skills, in two places; reported not to work) |

---
## 11. Lessons from the three issue trackers

Evidence codes as in section 0: **V** seen in the clone's current source, **C** closed with a fix named in the issue or release notes, **R** report only. Classification is mine, from titles and condensed bodies.

### 11.1 Counts

| Class | ServiceClient (351) | Python SDK (28) | Dataverse-skills (43) |
|---|---|---|---|
| Sign-in, tokens, tenant | 31 | 0 | 8 |
| Retry, throttling, affinity | 11 | 0 | 1 |
| Timeouts and long requests | 12 | 0 | 0 |
| Host validation and discovery | 4 | 0 | 2 |
| Error reporting | 17 | 0 | 2 |
| Concurrency, upsert, keys, URL building | 12 | 3 | 0 |
| Headers, impersonation, request ids | 12 | 0 | 1 |
| Paging and truncation | 1 | 2 | 0 |
| Solutions and metadata | 2 | 5 | 3 |
| Bulk size | 0 | 1 | 0 |
| **In scope** | **102** | **11** | **17** |
| Out of scope | 249 | 17 | 26 |

Out of scope, as one class. ServiceClient: 249 issues about the .NET product, not the service. By title keyword, about 70 are packaging, assembly loading, target frameworks and platforms (the largest single theme in the tracker), 8 are on-premises, and the rest are the SDK's object model (LINQ, early-bound types, serialisation, cloning, dependency injection), feature requests and questions. This split is by keyword and was not checked by reading. Python SDK: 17 feature requests, documentation and packaging. Dataverse-skills: 26 about skill wording, agent behaviour, the npm CLI's installation and features. None of these classes teaches anything about Dataverse.

### 11.2 Sign-in, tokens, tenant

| Issue | Symptom | Cause or handling | Ev. | Rule |
|---|---|---|---|---|
| SC 536 (open), 102, 67, 60 | After about an hour a long-running client gets 401, or an **HTML sign-in page** | The token expired and was not renewed before the request | R (536); C (others) | Check expiry before every request. Treat a non-JSON body as an authentication failure only when the status says so, and never print it |
| SC 528 (open), 336, 5, 135 | "forbidden with client authentication scheme 'Anonymous'" for causes as different as a wrong secret, no application user, and an environment in admin-only mode | One message for many causes | R | On 401 and 403 list the possible causes, as `spo` does. Say "no application user or no security role in this environment" among them |
| SC 494 (open) | A token request went to the wrong tenant when one process used two tenants | Authority cached per process, not per connection | R | Key every cached token by tenant, client id, host and account |
| SC 514 (open) | A secret-based connection with the secret missing tried to open a browser | Fallback to interactive sign-in | R | A non-interactive credential never falls back to an interactive one |
| SC 475, 252 | "Need a non-empty authority" | Authority discovery from the 401 challenge failed and the error did not say so | C | When the challenge has no `authorization_uri`, say that, with the host |
| SC 468, 377, 161 | Token function called many times per request | No cache between calls | C | One token per host until near expiry |
| SC 162 | Requests sent with an **empty bearer token** | A regression | C | Test: no request leaves without a non-empty token for exactly that host |
| DS 108, 63, 117, 86 | Device code blocked by Conditional Access; repeated prompts; one auth record reused across tenants | | R | Offer browser sign-in first; store per tenant |
| DS 170, 109 | macOS broker failures in the npm CLI | | R | Do not depend on a broker |
| DS 77 | Two sign-ins, two caches (Dataverse CLI app and `pac`) | Two first-party apps | V (`DS/skills/dv-connect/SKILL.md:79-82`) | One app registration for every audience the CLI needs |

### 11.3 Retry, throttling, timeouts

| Issue | Symptom | Cause or handling | Ev. | Rule |
|---|---|---|---|---|
| SC 511 | **Infinite retries** after 1.2.6: a permanent error retried until the caller cancelled | Retry counter not applied on one path. Release notes for 1.1.32 already list "Fix for endless retry loop": it happened twice | C | One retry budget per request, counted in one place, with a test that a permanent error is sent once |
| SC 47; release note | `Retry-After` ignored and the default used; later "parse RetryAfter header as seconds instead of hours" | Header handling | V (`SC/ConnectionService.cs:2473-2493` now parses seconds) | Test both header forms and an absurd value. Cap the wait |
| SC 508 | Cancellation ignored during a retry delay | A sleep that did not watch the token | C | Ctrl-C must interrupt a wait |
| SC 442 | Blocking sleep in the retry path | | C | |
| SC 367 | 502 not retried because the check compared message text | Classify by text | V (source still tests for "SQL" in a message, `:2461-2466`) | Classify by status and code only |
| SC 490 (open) | Database failover error "should be retried later" not retried | Unknown code | R | Unknown errors on reads may be retried; on writes never |
| SC 342 | Every retry logged as an error | | C | Retries are verbose output, not errors |
| SC 530 (open) | Bulk writes slowed sharply with no 429 | Unknown | R | Slowness is not always signalled. Report elapsed time; do not infer throttling |
| SC 119 | Wanted control of the affinity cookie | Requests stick to one web server, which is the unit the limits are counted on | C | A CLI should keep default cookie behaviour and low concurrency |
| SC 464 (open), 289, 281, 280, 343, 439, 370 | Client timeouts at 100 s, 2 and 4 minutes; long transactions cut off; a reporter cites a two-minute server limit | Several unrelated client defaults | R | One documented timeout per request class. Solution import and export use the async actions. After a write times out, **read back; do not resend** |
| DS 26 | A metadata `PATCH` answered 503 with a label-cache lock error | Server-side contention after a schema change | R | 503 on a write is "outcome unknown" |

### 11.4 Host validation and discovery

| Issue | Symptom | Cause or handling | Ev. | Rule |
|---|---|---|---|---|
| SC 520 (open) | Valid sovereign-cloud hosts refused | Hard-coded host list | V (`SC/Utils/Utils.cs:259-281`) | Keep the suffix list in one place, with section 2.1 as its test |
| (same code) | The check is `Contains`, so `contoso.dynamics.com.example.net` would pass | Substring match | V | **Suffix-match on a dot boundary.** This decides where a token is sent |
| SC 141 | Regional discovery stopped working | Microsoft switched it off | V (list still in `SC/Model/DiscoveryServers.cs`) | Use Global Discovery or the environment APIs only |
| SC 352 | Asked how to get org name and region from a URL | | C | Do not parse meaning out of a host name |
| DS 116, 129 | Work done in the wrong environment; no reachability check first | The agent picked up another profile | R | Print the environment name and host in every plan; `doctor` checks reachability |

### 11.5 Error reporting

| Issue | Symptom | Cause or handling | Ev. | Rule |
|---|---|---|---|---|
| SC 96, 117, 137 | "Error reading JObject from JsonReader" hid the real failure | Body parsed as JSON unconditionally; a 401 has no body | V (`SC/ConnectionService.cs:2447`) | Parse the body only after checking status and content type; an empty or HTML body is a normal case |
| SC 263, 111, 88, 37, 45 | `NullReferenceException` or a generic message in place of the server's error | Error path assumed fields exist | C | Every field of the error body is optional, `code` included |
| SC 101, 209 | No request or activity id on errors; request id not sent | | C | Send a client request id; print the service's id on every failure |
| SC 452 (open), 437 (open), 470 | The same fault reported differently by different routes | | R | Tests per route; do not assume one error shape |
| SC 71 | "The user with SystemUserId … is disabled" | A real state | R | Recognise by code when one is seen; otherwise pass the message through |
| DS 113 | "language code 1033 is not a valid language" in an environment whose base language is German | Labels must use the organization's base language; messages are localised | R | Never match message text; never assume English |
| DS 48 | "Already exists" detected by matching a string | | R | Use the code (`0x80040237`) or check first |

### 11.6 Concurrency, upsert, keys, URLs

| Issue | Symptom | Cause or handling | Ev. | Rule |
|---|---|---|---|---|
| SC 149 | An update of a non-existent id **created a record** | `PATCH` without `If-Match` is an upsert | C; Docs agree | Every update sends `If-Match` (a tag, or `*`). Test that an update of a missing id is 404 |
| SC 296 | Optimistic concurrency silently not applied | The row version was dropped before the request | C | Test that the tag read is the tag sent |
| SC 231, 244, 61 to 63, 50 | Keys with a single quote, or numeric keys, built into broken URLs | String interpolation | C | One function builds `table(key)` and one escapes OData string literals (double the quote, then percent-encode). PnP still interpolates unescaped |
| SC 205 | Delete by alternate key failed | | C | |
| SC 104 | A supplied id ignored on create | | C | |
| PY 75, 77 | Lower-casing every key broke `@odata.bind` | Navigation property names are case-sensitive (`EnvironmentVariableDefinitionId@odata.bind`), column names are lower case | C | Send names exactly as the metadata gives them |
| PY 74 | "sql query parameter is not supported" on some tables | | R | |

### 11.7 Paging, bulk, headers, solutions

| Issue | Symptom | Cause or handling | Ev. | Rule |
|---|---|---|---|---|
| PY 157 | Results silently stopped at 5,000 rows | First page returned as the whole | C | Never return a page as the whole (`Completeness`) |
| PY 210 (open) | A query with a row limit followed `nextLink` and ignored the limit | | V (a repeated-link guard exists, `PY/data/_odata.py:676-692`; the limit is not enforced there) | Enforce the caller's limit client-side; stop on a repeated link |
| SC 188 | "more records" flag always false for one response type | | C | Decide "more" from the link, not a flag |
| PY 156 | Bulk messages not chunked; server limit about 1,000 | | R | |
| SC 266 | `SuppressDuplicateDetection=false` not sent | Falsy value dropped | C | A header whose meaning is in its value must be sent when false |
| SC 33, 419, 438 | Impersonation and custom headers lost on a cloned client | | C | Per-request headers come from one place |
| SC 223 | Bypass-plugin flag not honoured | Needs a privilege | C | |
| DS 149 (open) | `MSCRM.SolutionName` did not add the component to the solution | The documented header is `MSCRM.SolutionUniqueName` | V (`DS/skills/dv-metadata/SKILL.md:43`, `dv-solution/SKILL.md:138-145`) | After a create that names a solution, **read `solutioncomponents` back** |
| SC 210 | No deployment-settings support on import | | C | Support the documented settings file |
| SC 318 | `PublishAllXml` answer failed to deserialise | | C | |
| PY 212; DS 171 | Elastic table creation silently produced a Standard table; elastic tables unsupported | | R | Elastic tables are a separate case everywhere |
| PY 194, 202; DS 119 | Metadata updates need `PUT` with `@odata.type`, not `PATCH` | | C | Not needed for flow work |
| DS 160 | The MCP proxy crashed on concurrent requests | | R | |
| DS 115 | An update check to the public npm registry on every command | | R | No network call the user did not ask for |

### 11.8 Highest-value rules

1. **Every `PATCH` carries `If-Match`.** Without it Dataverse may create a row (SC 149; Docs).
2. **Suffix-match hosts on a dot boundary** before sending a token, and check every paging link the same way (SC 520 and the `Contains` check; `claude-power-automate`).
3. **One retry budget, reads only, both `Retry-After` forms, interruptible, capped** (SC 511, 47, 508; the Python SDK's retry of `POST` on network errors is the anti-pattern).
4. **After a write whose answer was lost, read back; never resend** (timeouts class; DS 26).
5. **The error body is optional in every part**: empty, HTML, no `code` (SC 96, 117, 536; Docs).
6. **Classify by status and hex code, never by text** (SC 367; DS 113, 48).
7. **Never return a page as the whole; counts are capped at 5,000 and 500** (PY 157; Docs).
8. **Escape OData literals and build keys in one place** (SC 231, 244; PnP).
9. **Read back solution membership after a create** (DS 149).
10. **Tokens are keyed by tenant, client, host and account; non-interactive never falls back to interactive** (SC 494, 514).

---
## 12. Design consequences

### 12.1 Which surface for which operation

| Operation | Use | Why | Fallback |
|---|---|---|---|
| Does the environment have Dataverse; what is its host | PPAPI or BAP environment read (non-admin form) | The only place an environment id maps to a host | Global Discovery; `--dataverse-url` |
| List flows | **Flow service** for "all my flows"; **Dataverse** for solution flows | Dataverse cannot see non-solution flows; the flow service cannot be the supported choice. A complete inventory needs both, joined on the ids of 6.3 | PPAPI `cloudFlows` where a versioned contract matters more than columns |
| Read one definition | Dataverse `clientdata` for a solution flow | Documented, has an ETag, has stable ids | Flow service for non-solution flows |
| Run history | Flow service | Dataverse `flowrun` is lossy, capped by retention, owner-scoped and has no action detail | PPAPI `flowRuns` (supported, same data as `flowrun`); Dataverse `flowruns` only as a cross-check |
| Why a run list is short | Dataverse `flowevents`, `organizations` | The only place ingestion gaps are recorded | |
| Solutions, membership, connection references, environment variables | **Dataverse** | They exist nowhere else | |
| Connections themselves | Power Apps API (`power-automate-platform.md` section 4) | Dataverse holds only the reference and a connection id | |
| Update a definition | Dataverse `PATCH` with the exact ETag, for solution flows | The only route with a concurrency check. FlowAgent prefers it for another reason too: it avoids the flow service's validation trouble with connection names | Flow service for non-solution flows, with read-compare-write |
| Turn on or off | Dataverse `PATCH statecode,statuscode`, then read back | Documented | Flow service `start` and `stop` for non-solution flows |
| Owner, sharing | Dataverse for solution flows | Documented | Flow service for non-solution flows |
| Export and import | Dataverse solution actions, async forms | Documented and current; the flow-service package route is for non-solution flows only | |
| Trigger callback URL, resubmit, cancel one run | Flow service | No Dataverse equivalent | |
| Flows using a connector | PPAPI `flowActions` | Server-side; Dataverse would need every `clientdata` | |

### 12.2 Client rules that follow

| Rule | Reason |
|---|---|
| Dataverse is a third host class with its own token per org host. A `ReadRoute` or `WriteRoute` names the org; the host comes from discovery, validated against the suffix table | 2.1, 11.4 |
| A paging link must be on the same host and under the same entity set path; send it unchanged | 3.2 |
| Every list sets `Prefer: odata.maxpagesize` and an `$orderby` ending in the key, and reports completeness | 3.2 |
| Do not send `Prefer: odata.include-annotations="*"` by default. Ask for the two count annotations when counting, and for the error annotations in `--verbose` | 3.1, 5 |
| `flowruns` gets its own code path: no `$expand`, cap 500 on counts, partition-aware single reads, always "partial" | 6.7 |
| 404 on a `workflows({id})` read means "not a solution flow, or no such flow, or hidden": fall through to the other ids and then to the flow service before saying "missing" | 6.3 |
| A Dataverse 403 names the missing privilege in its message. Show the message; classify by status and code | 5 |
| Declare a `Need` per command in Dataverse terms: table and privilege (for example read on `workflow`), not a scope | 2.3 |
| Redact `clientdata`, `value`, `defaultvalue`, `credentials` and exported solution files from traces by default | 7.4 |
| Writes: save the row first; exact ETag; one send; read back `modifiedon`, `statecode` and the tag; never retry | 9, 11.8 |
| Refuse writes to a managed flow unless forced, and say what a new unmanaged layer does | 6.6 |

### 12.3 Open questions for a live tenant

Reads only unless marked. Numbers are referred to above.

| # | Question |
|---|---|
| 1 | Which scope forms yield a working token for a public client (`{url}/user_impersonation`, `{url}/.default`), and must the resource be `instanceUrl` or `instanceApiUrl`? |
| 2 | Can a non-admin consent to "Access Dynamics 365 as organization users" for their own app registration? |
| 3 | What scope does Global Discovery need, and does it list a plain maker's environments? |
| 4 | Do the non-admin BAP and PPAPI environment reads return the instance URL to a maker? Which field names? |
| 5 | A row the caller has no access to: 403 or 404? A 401: with what body? An environment in administration mode: what status and code? |
| 6 | Is `IsOptimisticConcurrencyEnabled` true for `workflow`? Does a stale `If-Match` give 412 with `0x80060882`? Can the spurious 412 FlowAgent guards against be reproduced? (the second and third are writes; test environment only) |
| 7 | In an environment with Dataverse, does every cloud flow have a `workflow` row, or only those created in or added to a solution? Compare a flow-service list with `workflows`. |
| 8 | For a solution flow, which of `workflowid`, `workflowidunique`, `resourceid` equals the flow-service `name`? What do `workflowEntityId` and `workflowUniqueId` hold? |
| 9 | Does `clientdata` read back byte-for-byte as written? Which keys sit under `properties` besides `definition` and `connectionReferences`? Do stored definitions carry `authentication` in action inputs, and `connectionName` or `connectionReferenceName`? |
| 10 | (write) A `PATCH` of `clientdata` on an activated flow: applied at once, saved as a draft, or refused with `CannotUpdateActiveModernFlow`? Does key order matter? |
| 11 | (write) A failed activation: status, code, body, and the state the row is left in. |
| 12 | `flowruns`: is `workflowid` or `_workflow_value` populated; do `$filter`, `$orderby=starttime desc` and paging work; is the page 500 or 5,000; what is the `partitionid` value; which `status` strings occur (`Success` or `Succeeded`); is a running run present? |
| 13 | Does a co-owner see `flowruns` for a flow they do not own? What `AccessMask` does a portal co-owner hold; how do run-only users appear? |
| 14 | The form of `Retry-After` on a real 429. Do not provoke one; record it if seen. |
| 15 | The language of error messages for a user whose language is not English, and how often `error.code` is empty. |
| 16 | Is `componentversions` queryable by flow, and what does a row hold? |
| 17 | (write) After rebinding a connection reference, do flows need turning off and on? |
| 18 | The `componenttype` numbers for a connection reference and for environment-variable definitions and values, read from existing `solutioncomponents` rows. |
| 19 | Do cloud flows have `type eq 2` (activation) rows? Do Copilot Studio flows (`modernflowtype` 1, 2) appear under `category eq 5`? |
| 20 | Does the default environment have a database in this tenant, and does a deleted solution flow appear in the flow service's restore window? |

---
## 13. Where this differs from the other documents

| Document and place | What it says | What was found here |
|---|---|---|
| `power-automate-platform.md`, sources | Cites `L/power-automate/web-api` | That address now redirects to `L/power-automate/manage-flows-with-code` [2026-12-05]; same content |
| same, section 5 (definition must not carry `authentication` in action inputs; Community, from FlowAgent) | | Microsoft's documented Dataverse create sample includes `"authentication": "@parameters('$authentication')"` and `host.connectionName`. The rule may hold for the flow-service route only, or the sample may be stale. Open question 9 |
| same, run status values (`Succeeded`, `Running`, `Failed`, `Cancelled`, from the flow service) | | The Dataverse `flowrun.status` column is a free string documented as "Success, Failed, or Cancelled". Do not share one enum across the two surfaces until seen |
| same, `flowrun` columns | Lists `workflowid` | `workflowid` on `flowrun` is a **string**; the lookup is a separate column, `workflow`. `resourceid` there is a string too. `durationinms` is described on one page as seconds |
| same, 3.1, flow-service `name` "may equal either" Dataverse id (Inferred) | | Two clients give two different mappings, and a third column, `resourceid`, is involved (6.3). Still unsettled, but now with named candidates |
| same, section 5, the Docs sample's `If-Match: *` "overwrites blindly" | Correct | Add: it also prevents an accidental create, and one prior-art client sends no `If-Match` at all, which Docs say makes the `PATCH` an upsert |
| same, section 6, limits 6,000 / 20 minutes / 52 | Correct | Add: "These limits can change and might vary between different environments", and the concurrency limit is "52 or higher" |
| same, 2.6, Dataverse domains (from Terraform constants) | Correct | Confirmed by Docs (2.1) |
| same, Dataverse for Teams and developer-environment dates | Agree | The environments page adds: no new ones since 2026-11-15, and suspension dates |
| `prior-art.md`, `claude-power-automate` follows paging links without a host check | Agree | Confirmed at `cli.py:410-427` |
| `prior-art.md` | Does not cover the three Microsoft Dataverse projects | They add no flow support: Dataverse-skills excludes flows in so many words, and neither SDK has flow-specific code. What they add is section 10 and section 11 |
| `terraform-provider-power-platform-bugs.md`, `0x80071151` | Agree | Its name is `SolutionConcurrencyFailure`, with the documented message in section 4 |
| `cli-microsoft365-flow-bugs.md` | No conflict | PnP's Dataverse commands still call `v9.0` and `v9.1`, and build `$filter` strings without escaping quotes |
| Entity reference v how-to page (both Microsoft) | | `workflowidunique` is "For internal use only" on one and "the unique identifier for this installation of the flow" on the other; `PublishWorkflows` is described two ways; elastic page size is given as 5,000 and as 500 |
| Dataverse-skills v Python SDK (both Microsoft) | | The skills say the SDK retries 429 automatically; the SDK raises it |

---
## 14. Not confirmed

- Everything labelled Inferred, and every query in section 8 not marked Docs or Source as a whole request. None was run.
- The HTTP status that accompanies each code in the section 5 table.
- Whether `IsOptimisticConcurrencyEnabled` is true for `workflow`.
- Component type numbers other than 29.
- The request shapes of `RetrieveSharedPrincipalsAndAccess`, `ListConnectionReferences`, `RetrieveUnpublished`, `ExportSolutionAsync` (how the file is fetched) and `RemoveActiveCustomizations`.
- That a direct `PATCH` to a managed flow creates an unmanaged layer, and which import options then win.
- The scope for Global Discovery, and whether a non-admin can consent to the Dynamics permission.
- How application users are created by API, if they can be.
- The current behaviour of the .NET ServiceClient: the clone is at least three releases behind the published package.
- The split of the 249 out-of-scope ServiceClient issues, which is by title keyword.
- The four un-cloned MCP servers and every Rust and Go project: descriptions and READMEs only.
- Whether the two-minute server-side limit is documented by Microsoft; it was seen in a sample's client timeout and in community text.
