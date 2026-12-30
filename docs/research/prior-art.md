# Prior art: tools that talk to Power Automate

Surveyed 2026-12-28 for a planned Rust command-line client, `ms-powerautomate-cli`.

## Summary

- **Nothing fills the slot.** There is no maintained, scriptable, cross-platform command-line client
  for Power Automate cloud flows. Two small projects are command-line clients.
  `adbertram/Microsoft-Power-Automate-CLI` has six commits, no tests, no licence file, and most of
  its flow commands omit the `api-version` parameter. `Wals-pro/claude-power-automate` is better
  made and has the right shape (pull, diff, verify, deploy), but it is a 1,500-line beta written in
  one day as a helper for an AI agent's skills, it needs the Azure CLI, and it pages only some of
  its lists.
- **The activity is in MCP servers for AI agents.** At least a dozen appeared in 2026. The most
  capable are Microsoft's own FlowAgent (shipped as a 2.9 MB bundle with no source), the closed
  `powerautomate-mcp` (rcb0727) and the hosted Flow Studio MCP. All three are write-first tools aimed
  at a model, not at a shell pipeline.
- **Microsoft's `pac` CLI gained three read-only flow commands in September 2026**
  (`pac power-automate list-cloud-flows | list-flow-actions | list-flow-runs`). They are admin-scoped,
  preview, and cover solution-aware flows held in Dataverse. `pac` still cannot read a definition,
  read a run's actions, or touch a non-solution flow.
- **Three API surfaces are in play**, and every tool picks a different mix:
  1. the unsupported but universal `api.flow.microsoft.com` (`Microsoft.ProcessSimple`,
     `api-version=2016-11-01`);
  2. the Dataverse `workflows` table (`category eq 5`, `clientdata`) — the only surface Microsoft
     documents for writing flows;
  3. the newer per-environment Power Platform API
     (`{prefix}.{shard}.environment.api.powerplatform.com/powerautomate/...`, `api-version=1`).
- **The same four defects recur everywhere**: lists that stop at the first page and say nothing;
  flow-definition writes that drop or mangle `connectionReferences`; host names guessed from an
  environment id; and tokens in plaintext files, often obtained with a borrowed Microsoft client id.

## Method and labels

Each claim carries one of four labels.

| Label | Meaning |
|---|---|
| **Source** | Read in a clone. A path of the form `research/<clone>/<file>:<line>` follows. |
| **Docs** | Read on a page that was opened during the survey. The page is named. |
| **Search** | Taken from a search result summary or a repository description only. Not opened in full. |
| **Inferred** | A conclusion drawn from the above. Not observed. |

Inside a tool's section, a statement with a file reference is **Source** unless it says otherwise.
Nothing in any clone was run, built or installed, and no tenant was contacted. All behaviour of the
service described here is therefore second-hand: it is what a tool's code assumes or what its
maintainers wrote down. Treat every such statement as an assumption until it is seen on a live
tenant.

Repository metadata (licence, language, last push, stars) comes from `gh api repos/<owner>/<repo>`
on the survey date.

## Contents

1. [Clones surveyed](#1-clones-surveyed)
2. [The two CLIs](#2-the-two-clis)
3. [MCP servers](#3-mcp-servers)
4. [flowforger: flows written in TypeScript](#4-flowforger-flows-written-in-typescript)
5. [Microsoft's own tools](#5-microsofts-own-tools)
6. [Tools not cloned](#6-tools-not-cloned)
7. [Recurring failures in the issue trackers](#7-recurring-failures-in-the-issue-trackers)
8. [Comparison table](#8-comparison-table)
9. [Endpoints seen, and who uses them](#9-endpoints-seen-and-who-uses-them)
10. [Gaps a new CLI could fill](#10-gaps-a-new-cli-could-fill)
11. [Which repositories deserve deeper study](#11-which-repositories-deserve-deeper-study)
12. [Not verified](#12-not-verified)

## 1. Clones surveyed

| Clone (`research/…`) | Upstream | Commit | Licence | Language | Last push | Stars |
|---|---|---|---|---|---|---|
| `Microsoft-Power-Automate-CLI` | adbertram/Microsoft-Power-Automate-CLI | `6119a6e` | none on GitHub; `pyproject.toml` says MIT; no LICENSE file | Python | 2025-12-02 | 2 |
| `claude-power-automate` | Wals-pro/claude-power-automate | `a9676c2` | MIT | Python | 2026-09-09 | 17 |
| `power-automate-mcp-server` | civala-ai/power-automate-mcp-server | `3e85c0c` | MIT | TypeScript | 2026-12-28 | 2 |
| `power-automate-mcp` | diogotoporcov/power-automate-mcp | `11fe865` | GPL-3.0 | Python | 2026-12-28 | 1 |
| `andrewcharlwood-power-automate-mcp` | andrewcharlwood/power-automate-mcp | `e1279b9` | MIT (`package.json` says ISC) | TypeScript | 2026-06-30 | 0 |
| `user-vik-power-automate-mcp-server` | user-vik/power-automate-mcp-server | `79a7ccd` | MIT | JavaScript | 2026-07-20 | 2 |
| `Mr-M-tastic-Power-Automate-MCP` | Mr-M-tastic/Power-Automate-MCP | `efd4b32` | MIT | TypeScript | 2026-06-29 | 1 |
| `PowerAutomate_MCP` | karenrebecag/PowerAutomate_MCP | `2ffa03a` | MIT | TypeScript | 2026-11-13 | 1 |
| `mcp-power-automate` | kaael1/mcp-power-automate | `841ec1f` | MIT | TypeScript | 2026-06-01 | 30 |
| `power-automate-mcp-skills` | ninihen1/power-automate-mcp-skills | `1827733` | MIT (skills only; the server is closed) | JavaScript | 2026-12-02 | 37 |
| `powerplatform-mcp-docs` | rcb0727/powerplatform-mcp-docs | `f5d0825` | "Community License 1.0", not an OSI licence | docs only | 2026-12-21 | 111 |
| `flowforger` | tomdam/flowforger | `4d17814` | Apache-2.0 | TypeScript | 2026-12-09 | 14 |
| `power-platform-skills` (shallow) | microsoft/power-platform-skills | `0d81f03` | MIT | JavaScript | 2026-12-28 | 1,268 |
| `powerplatform-cli-wrapper` | microsoft/powerplatform-cli-wrapper | `e6d3ef0` | MIT | TypeScript | 2026-12-14 | 31 |
| `terraform-provider-power-platform` (shallow) | microsoft/terraform-provider-power-platform | `2f60a6e` | MIT | Go | 2026-12-28 | 67 |
| `cli-microsoft365` | pnp/cli-microsoft365 | `e824287` | MIT | TypeScript | 2026-12-28 | 1,501 |

The clone of karenrebecag's repository is at a commit dated 2026-08-22, three months behind its last
push. Anything said about it below describes that older commit. The Wals-pro clone's newest commit
on the default branch is dated 2026-06-26; the later push is an unmerged pull request.

## 2. The two CLIs

### 2.1 adbertram/Microsoft-Power-Automate-CLI

A Python 3.8+ Typer application, entry point `powerautomate`
(`research/Microsoft-Power-Automate-CLI/pyproject.toml:48`). Six commits, the last in December 2025.
It is one of two projects found whose stated purpose matches the planned one.

**Commands** (`research/Microsoft-Power-Automate-CLI/powerautomate_cli/commands/`)

| | Commands |
|---|---|
| Read | `flow list`, `flow get`, `flow runs`, `flow run` (`flow.py:22,130,502,589`); `connector list`, `get`, `export` (`connector.py:24,89,472`); `connection list`, `get`, `test` (`connection.py:12,57,115`); `solution list`, `get`, `components`, `flows` (`solution.py`); `user list-app-users` (`user.py:224`); `openapi validate` (local) |
| Write | `flow create`, `update`, `delete`, `start`, `stop` (`flow.py:152,270,432,460,481`); `connector create`, `update`, `delete` (`connector.py:123,172,435`); `connection refresh`, `update`, `create`, `delete`, `recreate` (`connection.py:81,145,188,241,274`); `user create-app-user`, `assign-role` (`user.py:17,294`) |
| Absent | trigger a run, resubmit, cancel, owners or sharing, run actions, list environments |

**Hosts**

- `https://api.flow.microsoft.com/providers/Microsoft.ProcessSimple/environments/{env}/…` for flows
  and runs, with the header `x-ms-client-scope: full` (`client.py:62,68,87`).
- `https://api.powerapps.com/providers/Microsoft.PowerApps/apis` and `…/connections`,
  `api-version=2016-11-01`, `$filter=environment eq '{env}'` (`client.py:235,283,308,995`).
- `{DATAVERSE_URL}/api/data/v9.2/` for `solutions`, `workflows` (`category eq 5`),
  `solutioncomponents`, `systemusers`, `roles` (`client.py:733,920`; `dataverse_client.py:38`).
- `https://graph.microsoft.com/v1.0/applications` (`user.py:89`).

**Auth**

- Flow API: MSAL device code, silent first, with the user's own app registration and scope
  `https://service.flow.microsoft.com/.default` (`client.py:1258-1299`; `config.py:73`). No borrowed
  client id.
- Dataverse: client secret, else username and password (ROPC) from the environment
  (`dataverse_client.py:182-190,221`). The README says there is no password flow
  (`README.md:47,181`); the code has one.
- Token cache: plaintext MSAL cache at `~/.powerautomate_token_cache.bin`, default file permissions
  (`client.py:19-40`).

**Paging, retry, errors**

- No paging link is ever followed. `flow list` sends `$top=50` (`flow.py:25,44`).
- No retry, no handling of 429.
- Errors are flattened to the text `HTTP {status}: {body}` and then classified by substring:
  `"401" in str(e)` (`client.py:96,884`).
- Status lines and `[DEBUG]` output go to stdout with the JSON (`output.py:12`;
  `client.py:475-485`). An empty list prints an error and exits 0 (`flow.py:51`).

**Safety on writes**

- `flow update --definition-file` reads the flow, writes a backup to the working directory, asks for
  confirmation showing only name and state, then PATCHes the user's file as given
  (`flow.py:378-423`). No diff, no ETag, no read-back.
- `flow start` and `stop` PATCH `properties.state` rather than POST `/start`, with no confirmation
  (`flow.py:472,493`).
- `connection recreate` deletes the connection, then calls a create that the code itself expects to
  answer 403 (`connection.py:325-329`). The connection is lost.
- No dry run anywhere.

**Defects visible by reading**

- The generic `get`, `post`, `patch` and `delete` helpers never add `api-version`; only `runs` and
  `run` pass it (`client.py:71-215`; `flow.py:534,606`). **Inferred:** most flow commands are refused
  by the service.
- Any `--state` value other than the exact word `started` stops the flow (`flow.py:365`).
- The flow-audience token is sent to Dataverse and to Graph (`client.py:745,803,938`;
  `user.py:60,91`).
- The backup file name is built from process elapsed time, so two backups can collide
  (`flow.py:400`).
- OData filter values are interpolated unescaped (`client.py:740`; `user.py:332`).

**Quality.** No tests directory, although `pyproject.toml:69` configures pytest. No CI. The README
contains what look like a real solution id and a real default-environment id
(`README.md:632,722`).

**Adopt:** the split of surfaces by noun (flows and runs on the flow host, connectors and
connections on the PowerApps host, solutions on Dataverse); a backup before a definition update; the
list of read-only properties stripped before a connector PATCH (`client.py:636-661`).

**Avoid:** one token for several audiences; a plaintext cache; ROPC; substring error
classification; diagnostics on stdout; `$top` without a paging loop; a compound command whose first
step destroys something.

### 2.2 Wals-pro/claude-power-automate

A Python 3.10+ package, `power-automate-cli` 0.3.0, with entry points `power-automate` and `pa-ctl`
(`research/claude-power-automate/pyproject.toml:6-7,46-48`). Its only dependency is `requests`. The
CLI is one file of 1,513 lines, `src/power_automate_cli/cli.py`; the rest of the repository is
eight agent skills that tell a model how to use it. Six commits, all on 2026-06-26. It calls itself
beta and says its commands and output may change without notice (`CHANGELOG.md:7-8`).

**Commands** (`cli.py:1328-1448`). Every command requires `--profile`.

| | Commands |
|---|---|
| Read, solution-aware flows | `status`, `pull`, `backup`, `diff`, `verify`, `flows` (`--all-environments`, `--include-off`), `runs` (`--top`, `--all-environments`), `run-detail` |
| Read, any flow by id | `process-pull`, `process-diff`, `process-verify`, `process-runs`, `process-run-detail` |
| Read, environment | `environments`, `solutions`, `solution-components`, `env-vars`, `env-var-get` |
| Write | `deploy`, `create` (`--solution`, `--activate`), `start`, `stop`, `env-var-set`, `process-deploy` |
| Read in name, not in effect | `process-trigger-url` POSTs `listCallbackUrl` and prints the signed address (`cli.py:377-383,1069-1072`) |
| Absent | delete, owners or sharing, cancel, resubmit, trigger a run, connections, connectors, action inputs and outputs, loop repetitions |

**Hosts.** It uses all three flow surfaces and names each API version as a constant
(`cli.py:20-27`).

- Tenant-level Power Platform API, `api-version=2024-10-01`:
  - `https://api.powerplatform.com/environmentmanagement/environments[/{env}]`
    (`cli.py:112-115,154`), also used to discover the Dataverse address from
    `properties.linkedEnvironmentMetadata.instanceUrl`;
  - `https://api.powerplatform.com/powerautomate/environments/{env}/flowRuns?workflowId={flow}`
    (`cli.py:343-344`). This is the documented route behind `pac power-automate list-flow-runs`.
- `https://api.powerplatform.com/workflowsagent/environments/{env}/aiFlows/{flow}/runs/{run}/actions`
  with `api-version=2022-03-01-preview` (`cli.py:23,350-353`), for `run-detail`.
- Dataverse `{url}/api/data/v9.2/`: `workflows` with `category eq 5`, `workflows({id})` with
  `$select=…,clientdata`, `solutions`, `solutioncomponents`, `environmentvariabledefinitions` with
  the values expanded, `environmentvariablevalues` (`cli.py:169-338`).
- Classic flow API, for the `process-*` commands:
  `https://api.flow.microsoft.com/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}`,
  `/runs`, `/runs/{run}/actions`, `/triggers/{t}/listCallbackUrl`, `api-version=2016-11-01`
  (`cli.py:25-27,364-393`).
- Per-environment Power Platform API, for `process-deploy` only:
  `PATCH https://{prefix}.{shard}.environment.api.powerplatform.com/powerautomate/flows/{flow}`
  with `api-version=1`, a long `$expand`, and the query parameter
  `telemetryMetadata={"modifiedSources":"Portal"}` (`cli.py:395-401`). The host is derived from the
  environment GUID (`cli.py:554-564`), with no fallback.

**Auth.** No sign-in of its own, no client id, no app registration. It runs
`az account get-access-token --resource <resource>`, with `--tenant` when the profile gives one
(`src/power_automate_cli/auth.py:29-31`). Resources: `https://api.powerplatform.com/`,
`https://service.flow.microsoft.com/`, and the Dataverse address (`cli.py:24,26,200`). The
per-environment PATCH is sent with the flow-service token (`cli.py:362`). Tokens are held in memory
for the life of the process and never written; the cache has no expiry check (`auth.py:23-27,52`).
Profiles hold only ids and addresses (`src/power_automate_cli/config.py:38`).

**Paging, retry, errors**

- `_get_paged` follows `@odata.nextLink` or `nextLink` to the end, with no cap and no check that
  the link stays on the same host (`cli.py:410-427`). It is used for environments, Dataverse flows,
  solutions, components and environment variables.
- The three run lists and both run-action reads are single requests (`cli.py:340-375`). `--top`,
  default 20, is applied after sorting whatever the first answer held (`cli.py:1043-1045,1197-1199`).
  **Inferred:** a flow with more runs than one page shows only the first page, with no notice.
- `flows` lists only flows that are on unless `--include-off` is given (`cli.py:169-171`), and only
  flows with a Dataverse row.
- No retry and no handling of 429. Each request has a 60-second timeout (`cli.py:450`).
- A 204 on a list is turned into an empty list (`cli.py:451-452`).
- Any status of 400 or above becomes one error type whose message is the method, the address, the
  status and the first 2,000 characters of the body (`cli.py:455-457`). There is no classification.
- Exit codes: 1 for any failure; `diff` exits 2 when the flow differs, which is also the code the
  argument parser uses for a usage error; `verify` exits 1 on a difference (`cli.py:887,896,1507`).
- A scan of all environments collects a warning per refused environment and continues, and the
  warnings are in the JSON output (`cli.py:1099-1109,1145`).
- Output is sorted, indented JSON on stdout; warnings and errors go to stderr.

**Safety on writes**

- `deploy` reads the live flow, compares, and does nothing if the two match. Otherwise it writes a
  backup of the live artifact under `.power-automate-backups/<profile>/`, PATCHes `clientdata`,
  reads the flow again and compares it with the local file. It exits 1 if they differ
  (`cli.py:899-930`).
- The new `clientdata` is built by replacing `definition` and `connectionReferences` inside the
  existing object, so other keys survive (`cli.py:736-743`; test at `tests/test_cli.py:41`). Both
  keys must be present in the local artifact (`cli.py:726-733`).
- `--dry-run` on `deploy`, `create`, `start`, `stop`, `env-var-set` and `process-deploy`. For
  `deploy` it reports only the size of the new `clientdata`; the difference is shown by `diff`.
- No confirmation prompt. No `If-Match` header on any write (`cli.py:202-209`), so an edit made in
  the portal between the read and the PATCH is overwritten.
- `create` makes a draft flow (`category` 5, `type` 1), optionally inside a solution through the
  `MSCRM.SolutionUniqueName` header, and turns it on only with `--activate` (`cli.py:211-248`).
- `start` and `stop` PATCH `statecode` and `statuscode`, then print the state read back
  (`cli.py:206-209,1075-1081`).
- `env-var-set` refuses a secret-type variable and never prints the value (`cli.py:314-319,1312`).
  Secret values are masked on read unless `--reveal-secret` (`cli.py:493-498`).
- `process-deploy` builds a body of `connectionReferences`, `definition`, `displayName`,
  `environment` and `workflowEntityId`, and marks the change as coming from the portal
  (`cli.py:746-762`). It sets `workflowEntityId` to the flow's `name`. **Inferred:** for a
  non-solution flow that is not a Dataverse row id.

**Defects visible by reading**

- A paging link from an answer is fetched with the bearer token and no host check (`cli.py:421`).
- The token cache never expires; a long `--all-environments` scan can outlive its tokens
  (`auth.py:26-27`). **Inferred.**
- `runs --all-environments` makes one request per flow in every environment, in sequence
  (`cli.py:1178-1195`).
- Run and trigger ids are interpolated into paths unencoded (`cli.py:352,372,380`).
- The backup name has a resolution of one second (`cli.py:798-800`).
- The profile key is `flow_id` in the code and `default_flow_id` in the runbook
  (`config.py:38`; `docs/operations.md:26`).
- `process-deploy` derives a host from the GUID, the failure class that produced twenty issues for
  Microsoft's plugin (section 7).

**Quality.** 31 unit tests in `tests/test_cli.py`, all with a mocked session and token provider;
none touches a tenant. CI runs them on Python 3.10 to 3.12 (`.github/workflows/ci.yml`). One open
issue and one open pull request, both by contributors rather than users:

- Issue #1 asks for an opt-in `--redact` on `pull` and `backup`, because a secret that a maker
  typed into an action input is written verbatim into the pulled definition.
- Pull request #2 (unmerged, September 2026) adds a per-profile Azure CLI configuration directory,
  because one `az` session holds one account and a wrong session yields a token for the wrong
  identity; it also describes a fix to `--environment-id` handling.

**Adopt:** the verb set `pull`, `diff`, `verify`, `deploy`, with a no-op when nothing changed; the
merge into the existing `clientdata`; backup, write, read back, compare, and a failing exit code
when the read-back differs; named constants for every API version; the tenant-level
`powerautomate/environments/{env}/flowRuns` route, which is documented; warnings carried in the
JSON of a multi-environment scan; refusing to write a secret-type variable.

**Avoid:** depending on the Azure CLI being installed and on whichever account it holds; lists of
runs with no paging; `--top` applied after one page; listing only flows that are on by default; an
exit code shared between "differs" and "bad usage"; a write with no ETag; an unchecked paging link;
labelling a request as coming from the portal.

## 3. MCP servers

### 3.1 civala-ai/power-automate-mcp-server

TypeScript, npm `power-automate-mcp-server` 0.2.4, stdio or HTTP
(`research/power-automate-mcp-server/package.json:2-28`). 53 commits, June to December 2026. The
package metadata still names the former owner, `sapientsai` (`src/config.ts:134`).

**Tools** (`src/index.ts:102-110`)

| | Tools |
|---|---|
| Read (7) | `list_environments`, `list_flows`, `get_flow`, `list_flow_runs`, `get_flow_run`, `list_connections`, `list_flow_owners` |
| Write (9) | `enable_flow`, `disable_flow`, `create_flow`, `update_flow`, `delete_flow`, `cancel_flow_run`, `resubmit_flow_run`, `add_flow_owner`, `remove_flow_owner` |
| Absent | trigger a run (issue #3), run actions (`docs/api-notes.md:55`), Dataverse (a README stub only) |

**Hosts.** Only `https://api.flow.microsoft.com/providers/Microsoft.ProcessSimple`,
`api-version=2016-11-01` (`src/backend/flow-api/client.ts:14-15`): `/environments`,
`/environments/{env}/flows[/{flow}]`, `/start`, `/stop`, `/runs`, `/runs/{run}/cancel`,
`/triggers/{trigger}/histories/{run}/resubmit`, `/permissions[/{principalId}]`. Connections come
from a regional PowerApps host read out of the environment's
`properties.runtimeEndpoints["microsoft.PowerApps"]`, then
`{host}/providers/Microsoft.PowerApps/connections?api-version=2016-11-01&$filter=environment eq '{env}'`
(`src/backend/flow-api/connections.ts:43-90`).

**Auth.** MSAL device code by default, client secret optional
(`src/auth/token-manager.ts:100-135`). The client id is the user's own registration and has no
default (`src/config.ts:81-88`). Scope default `https://service.flow.microsoft.com/.default`; the
notes say the scopes that worked live were `…/Flows.Read.All` and `…/Flows.Manage.All`
(`docs/api-notes.md:38`). The tenant defaults to `common`, which the code warns usually fails for
this audience (`src/auth/token-manager.ts:127-131`; issue #6). The MSAL cache, refresh token
included, is plaintext JSON at `~/.cache/power-automate-mcp/token.json`, mode 0600
(`src/auth/token-cache.ts:26-32`).

**Paging, retry, errors.** No paging anywhere. `list_flows` returns the first page and filters by
owner on the client (`src/backend/flow-api/flows.ts:55-60`). Runs: `$top` default 20, and the
status filter is applied after `$top`, so "ten failed runs" means the failed ones among the latest
ten (`runs.ts:59-69`). No retry. Errors are classified by HTTP status only, and the service's error
body is captured but never shown (`src/backend/flow-api/client.ts:97-101`; `src/errors.ts:127-134`).

**Safety on writes.** One gate, `ENABLE_WRITE_OPS=true` (`src/tools/shared.ts:46-52`).
`update_flow` is a PATCH of only the fields passed: no prior read, no ETag, no backup, no read-back
(`flows.ts:137-155`). `delete_flow` requires `confirm: true`, which the calling model supplies
itself (`src/tools/flows.ts:226-230`).

**Other defects.** The bearer token is sent to a host taken from a response body, with no
allow-list (`connections.ts:46,87`). With no default environment, the first in the list is used
(`src/backend/index.ts:75`). HTTP mode shares one identity across all callers (issue #9).

**Quality.** About 32 unit tests; none touches the HTTP client. CI runs format, lint, typecheck,
test and build. `docs/api-notes.md` logs what was seen on a live tenant and what was not: the reads
and create, update and delete were seen on 2026-06-02; cancel, resubmit and the owner calls were
not (issue #5).

**Adopt:** no default client id; a notes file that separates seen from unseen; the regional
PowerApps host taken from `runtimeEndpoints`; a scope-probe diagnostic (`scripts/diag-auth.mjs`).

**Avoid:** unpaged lists; filtering after `$top`; discarding error bodies; a blind PATCH; a token
sent to a host learned from an answer.

### 3.2 diogotoporcov/power-automate-mcp (GPL-3.0)

**This is not a cloud-flow tool.** It drives the Power Automate *for desktop* Windows application
through UI Automation and makes no HTTP calls to any Microsoft service
(`research/power-automate-mcp/src/power_automate_mcp/automation/windows.py:24-25,1041-1052`). There
is no client id, scope or token store; it relies on the desktop app being signed in. Its 13 issues
ask for desktop actions (Excel, FTP, OCR), not service behaviour.

It is described here only for its design ideas, in our own words:

- One table gives every tool's strongest effect (local, observe, wait, add, change), and startup
  fails if that table and the tool registry disagree (`policy.py:47-148`). 84 tools; 67 are classed
  as changes, including many reads, because reading moves the UI or uses the clipboard.
- Three modes fixed at startup: full, read-only, headless (`modes.py:10-68`).
- An operator policy file can only remove permissions (`docs/access-policies.md`).
- A write whose outcome is uncertain returns a named "effect unknown" status and is not replayed
  (`lifecycle.py:90-103`).
- Oversize replies become a named status, not truncated data (`server.py:388-398`).
- 178 commits in ten days by one author; about 809 tests against a synthetic designer; CI with
  pinned actions.

**Adopt:** the effect table checked against the registry; a read-only mode enforced at dispatch; the
"unknown, do not replay" outcome. **Avoid:** allow and deny rules keyed on display names.

### 3.3 andrewcharlwood/power-automate-mcp

One 494-line TypeScript file (`research/andrewcharlwood-power-automate-mcp/src/index.ts`). Two
commits. No tests.

- **Tools.** Read: `list-environments`, `list-flows`, `get-flow`, `get-flow-definition`,
  `list-flow-triggers`, `list-runs`, `get-run`, `list-run-actions`, `list-connections`. Write:
  `create-flow`, `update-flow`, `enable-flow`, `disable-flow`, `delete-flow`, `run-flow`.
- **Hosts.** `https://api.bap.microsoft.com/providers/Microsoft.BusinessAppPlatform/environments?api-version=2020-06-01`
  (`:127`) and `api.flow.microsoft.com/providers/Microsoft.ProcessSimple/environments/{env}/flows…`
  including `/triggers/{t}/run` and `/runs/{r}/actions`.
- **Auth.** None of its own. It shells out to `az rest --resource` with
  `https://api.bap.microsoft.com/` or `https://service.flow.microsoft.com/` (`:45`). Nothing is
  stored. Request bodies pass through a temporary file.
- **Paging, errors.** First page only; `list-runs` defaults to `$top=20` (`:403`). Every failure
  becomes `az rest failed: <message>` (`:67`).
- **Writes.** No confirmation, dry run or read-back. `create-flow` defaults to `state: "Started"`
  (`:242`). `list-run-actions` returns signed content URLs to the model (`:457`).

**Adopt:** naming the two audiences explicitly; a strict character check on ids before building an
address. **Avoid:** shelling out for HTTP; creating flows already started.

### 3.4 user-vik/power-automate-mcp-server

One 762-line JavaScript file (`research/user-vik-power-automate-mcp-server/index.js`). One commit.
No tests. Small, but the most careful of the minor servers.

- **Tools.** Read, always: `list_environments`, `list_flows`, `get_flow`, `list_flow_runs`,
  `get_flow_run`. Write, only with `PA_MCP_MODE=write`: `run_flow`, `enable_flow`, `disable_flow`
  (`:261,583`). Delete, also needing `PA_MCP_ALLOW_DELETE=true`: `delete_flow` (`:704`).
- **Hosts.** Only `api.flow.microsoft.com/providers/Microsoft.ProcessSimple` (`:92`). `get_flow`
  sends `$expand=properties.connectionReferences,properties.definition` (`:484`).
- **Auth.** Seven modes through `@azure/identity` (`:22-30`). Interactive and device code default to
  the **Azure CLI's** client id, `04b07795-8ddb-461a-bbee-02f9e1bf7b46`, unless `AZURE_CLIENT_ID` is
  set (`:32,56,61`). Scope `https://service.flow.microsoft.com/.default` (`:90`). Tokens stay in
  memory (**Inferred**).
- **Paging, retry.** `list_flows` and `list_environments` ignore the paging link (`:434,460`).
  `list_flow_runs` returns it and accepts it back (`:512-521`). 429 only: three retries, honouring
  `Retry-After` up to 60 s (`:126-135`). Large payloads are cut with an explicit `_truncated` and
  `_totalChars` (`:200-210`).
- **Writes.** Delete is plan then apply: the plan reads the flow and issues a single-use ten-minute
  token bound to the tool, target and payload; apply sends `If-Match` (`:346-390,753`). Each write
  is logged to stderr with the caller's UPN (`:236-258`).
- **Defect.** A paging link supplied by the caller is fetched with the bearer token and no host
  check (`:512-514`).

**Adopt:** tiers of gating; a plan token bound to target and payload; a visible truncation marker.
**Avoid:** trusting a paging link; a borrowed client id as the default.

### 3.5 Mr-M-tastic/Power-Automate-MCP

TypeScript MCP server with agent-plugin scaffolding. Three commits. No tests.

- **Tools** (`research/Mr-M-tastic-Power-Automate-MCP/src/index.ts`). Read or local:
  `list_environments`, `list_flows`, `get_flow`, `list_runs`, `list_connectors`, `list_connections`,
  `sync_pull`, `validate_flow`, `add_connector_action`. Write: `update_flow`, `sync_push`,
  `turn_on_flow`, `turn_off_flow`, `resubmit_run`, `cancel_run`.
- **Hosts.** Everything on `api.flow.microsoft.com`, including
  `/providers/Microsoft.PowerApps/apis?$filter=environment eq '{env}'` (`src/api.ts:41-45`).
- **Auth.** MSAL authorization-code flow on a loopback listener at port 8400, with the Azure CLI's
  client id hard-coded (`04b07795-…`), overridable (`src/auth.ts:8-13`). Scope
  `https://service.flow.microsoft.com//user_impersonation`. Plaintext cache at
  `~/.pa-flow-mcp-token.json`, mode 0600 (`src/auth.ts:15,25`).
- **Paging, retry.** None.
- **Writes.** No confirmation, ETag or read-back. `update_flow` never passes connection references
  (`src/index.ts:86`).
- **Defects.** `listConnections` is the same call as `listApis`, so it returns connectors
  (`src/api.ts:42-43`). A pull overwrites local edits (`src/sync.ts:13`). `src/addsp.ts:12,15` is a
  live write script holding a hard-coded SharePoint site address.

**Adopt:** taking environment and flow ids from a pasted designer address (`src/session.ts:14-15`);
the pull, edit, validate, push working copy. **Avoid:** global session state; live scripts kept as
tests.

### 3.6 karenrebecag/PowerAutomate_MCP

TypeScript, stdio. At the surveyed commit: three commits, eight tests, none over HTTP.

- **Tools** (`research/PowerAutomate_MCP/src/server.ts`). Read: `list_environments`, `list_flows`,
  `get_flow`, `get_flow_runs`, `get_run_actions`. Write: `set_flow_state`,
  `create_or_update_flow`. No delete (`docs/SECURITY.md:41`).
- **Hosts.** Only `https://api.flow.microsoft.com` (`src/client/flow-api.ts:29,33`).
- **Auth.** A hand-written device-code flow with a hard-coded client id that cannot be overridden:
  `51f81489-12ee-4a9e-aaae-a2591f45987d`, the sample application id from Microsoft's Dynamics 365
  documentation (`src/auth/token.ts:40`). Scope
  `https://service.flow.microsoft.com//user_impersonation offline_access`. Only the refresh token
  is stored, in plaintext in the package directory (`src/auth/token.ts:94-98`).
- **Paging, retry.** None. The reported `count` is the page size.
- **Writes.** `set_flow_state` reads, previews unless `confirm: true`, posts, reads again and
  reports `changed` (`src/tools/set-flow-state.ts:41-70`). `create_or_update_flow` defaults to a dry
  run that only echoes the payload; the real write has no prior read, diff, ETag or read-back
  (`src/tools/create-or-update-flow.ts:58-68`).
- **Defect.** `get_run_actions` follows every signed content link in parallel with no host check
  (`src/tools/get-run-actions.ts:49-58,71`).

**Adopt:** a probe script that confirms route shapes before code depends on them
(`scripts/probe-endpoints.ts`); read-back after a state change. **Avoid:** a borrowed client id with
no override; secrets in the install directory; a dry run that shows no difference from the live
flow.

### 3.7 kaael1/mcp-power-automate (browser extension)

npm `@kaael1/mcp-power-automate` 1.0.0: a stdio MCP server with a local HTTP bridge, plus a Chromium
extension loaded unpacked (`research/mcp-power-automate/package.json:2-9`;
`extension/manifest.json`). 42 commits, March to May 2026.

**How it gets a token.** It has no sign-in of its own. The extension takes tokens from the maker
portal's session in five ways:

1. It reads the `Authorization` header of the portal's own requests to `*.api.flow.microsoft.com`
   and `*.api.powerplatform.com` (`extension/background.ts:921-933`).
2. It does the same for `api.bap.microsoft.com` and `*.dynamics.com` (`background.ts:836-884`).
3. A content script walks `localStorage`, `sessionStorage` and IndexedDB for anything shaped like a
   JWT (`extension/storage-capture.ts:116-292`).
4. A script in the page finds the portal's MSAL object and calls `acquireTokenSilent` with
   `forceRefresh` for seven scope sets, among them `https://service.flow.microsoft.com/.default`
   and `https://api.powerplatform.com/PowerAutomate.Flow.Read` (`extension/page-probe.ts:16-24,247-349`).
5. It patches `fetch` and `XMLHttpRequest` to copy any response holding a `definition` and
   `connectionReferences` (`page-probe.ts:179-245`).

Captured tokens are posted to `http://127.0.0.1:17373` and written as plaintext JSON under the
package's `data/` directory with no file mode set (`server/runtime-paths.ts:24-30`;
`server/store-utils.ts:55-57`). The Node server then makes its own requests with them.

**Tools** (24, `server/command-registry.ts:118-292`). Read: `list_flows`, `get_flow`,
`list_solutions`, `list_solution_components`, `list_environment_variables`, `preview_flow_update`,
`validate_flow`, `list_runs`, `get_run`, `get_run_actions`, `wait_for_run`. Write:
`apply_flow_update`, `revert_last_update`, `create_flow`, `create_flow_in_solution`, `clone_flow`,
`add_flow_to_solution`, `invoke_trigger`. The read or write label on each is metadata; nothing
enforces it (`server/tools.ts:72`).

**Hosts**

- Legacy: `https://api.flow.microsoft.com/` or a captured regional host,
  `providers/Microsoft.ProcessSimple/environments/{env}/flows…`, `api-version=2016-11-01`, including
  `checkFlowErrors`, `checkFlowWarnings` and `triggers/{t}/listCallbackUrl`
  (`server/power-automate-client.ts:59-60,1693-1701,1852`).
- Modern: the captured `https://<env-host>.api.powerplatform.com/powerautomate/flows/{flowId}`,
  `api-version=1`, GET and PATCH (`:58,342,1070-1083`).
- `https://api.powerplatform.com/environments/{env}?api-version=2022-03-01-preview` and
  `https://api.bap.microsoft.com/providers/Microsoft.BusinessAppPlatform/environments/{env}?api-version=2020-10-01`
  (`server/dataverse-client.ts:209-235`).
- Dataverse `api/data/v9.2/`: `solutions`, `solutioncomponents`, `workflows`,
  `environmentvariabledefinitions`; `POST workflows` with `category: 5`; `AddSolutionComponent`
  type 29 (`server/dataverse-solutions.ts:130,327,362-371`).

**Paging, retry, errors.** Flow API lists take the first page. Dataverse lists follow the paging
link, check its host and throw after 100 pages rather than truncate
(`server/dataverse-client.ts:319-342`). No retry. 401 and 403 both become "session expired"
(`server/errors.ts:118-130`). `get_flow` falls back from modern to legacy to a snapshot scraped
from the browser on any error, without always saying so (`power-automate-client.ts:709-727`).

**Safety on writes.** `preview_flow_update` gives a before and after diff; `validate_flow` calls the
service's check endpoints; apply is GET then PATCH and keeps the before state for one level of undo
(`:1046-1092`). No ETag. A caller passing `connectionReferences: {}` replaces the references
(`server/schemas.ts:52-55`). Any error on the modern path triggers the legacy PATCH, including an
error after the modern PATCH succeeded, so a flow can be written twice (`:1136-1140`).

**Other defects.** The local bridge has no authentication (`server/index.ts:59-67,234-246`).
`get_trigger_callback_url` is labelled a read but posts and returns a signed address
(`:1838-1865`).

**Quality.** About 64 tests with `fetch` mocked. No CI. The one issue reports that the published
npm package is 0.4.1 while the README describes 1.0.0 (issue #19).

**Adopt:** preview, validate with `checkFlowErrors` and `checkFlowWarnings`, apply, keep the before
state; the paging-link host check and the throw at the page cap; refusing managed solutions
(`server/dataverse-solutions.ts:183`). **Avoid:** taking tokens from a browser session; an
unauthenticated local port; fallback chains that repeat a write or substitute cached data.

### 3.8 ninihen1/power-automate-mcp-skills (Flow Studio MCP)

Agent skills for a closed, hosted service at `mcp.flowstudio.app`
(`research/power-automate-mcp-skills/skills/power-automate-mcp/references/MCP-BOOTSTRAP.md:6-8`).
The skills are MIT; the server is not published. 150 commits.

- **Auth.** An API key in an `x-api-key` header, or Microsoft sign-in through the service
  (`README.md:83-85,214-216`). **Inferred:** the service holds delegated access to the tenant, and
  every call passes through a third party. Which Microsoft APIs it calls is not stated.
- **Tools named.** Live reads: `list_live_environments`, `list_live_flows`, `get_live_flow`,
  `get_live_flow_versions`, `diff_live_flow`, `list_live_connections`, `get_live_flow_runs`,
  `get_live_flow_run_error`, `get_live_flow_run_action_outputs`. Live writes: `update_live_flow`,
  `set_live_flow_state`, `trigger_live_flow`, `resubmit_live_flow_run`, `cancel_live_flow_run`,
  `delete_live_flow`, `restore_live_flow`, `add_to_solution`, `create_live_connection`. Cached
  "store" reads for a paid tier: `list_store_flows`, `get_store_flow_runs`, `list_store_makers` and
  others.
- **Claims.** Action-level inputs and outputs, loop repetitions and child-flow detail
  (`README.md:26-39`). A daily tenant scan; per-run records only for monitored flows; a default
  window of seven days (`skills/power-automate-monitoring/SKILL.md:48-58,177-204`).
- **Controls.** Per-environment access of off, read or read-write; a delete lock on by default;
  delete needs the display name typed back (`skills/power-automate-mcp/SKILL.md:266-285`).

**Service behaviour the skills record** (`skills/power-automate-mcp/references/tool-reference.md`).
All of it is the vendor's claim:

- An empty run list does not mean a healthy flow. A failing or idle connector trigger records
  trigger histories and never becomes a run.
- Failed actions come back in alphabetical order, not run order. A container reports
  `ActionFailed`; the cause is the entry with a different code.
- State cannot be changed through the definition update.
- A solution flow lists every published version; other flows list only versions that ran.
- Listing connections without an environment filter answers 400 `MissingEnvironmentFilter`.
- A connection reference that no action uses is dropped on save.
- Button, PowerApps and Skills triggers have no callback address.
- Soft-deleted flows appear only in an admin listing.

**Issue #4** asks for a summary view because `get_live_flow` returned 159 KB for a 55-action flow.

**Adopt:** show trigger histories when runs are empty; a "never scanned is not no runs" status;
`truncated` with a matched count; the display name typed back before delete. **Avoid:** a third
party holding tenant tokens; unauthenticated download links for large run payloads.

**What it says about cleaning up** (read 2026-12-30, `skills/power-automate-governance/SKILL.md`; nothing was copied). It keeps a store that a scan fills,
with the last run and the rate of failures of each flow. For "archive candidates" it adds a point each for: created and modified at about the same time, a
name like test, demo, temp or copy, older than twelve months, off, no owners, no recent runs, fewer than five actions. It finds orphans by comparing the
owners with accounts that are disabled or deleted, and warns that some flows that look orphaned were made by the system.

### 3.9 rcb0727/powerplatform-mcp-docs (`powerautomate-mcp`)

Documentation for a closed-source npm package, `powerautomate-mcp`, that runs locally over stdio or
HTTP (`research/powerplatform-mcp-docs/plugin/.mcp.json`). 111 stars, the most of any community
project here. The licence changed in July 2026 from MIT to a "Community License" that forbids
selling it (`README.md:951`).

- **Scope.** "294 tools" in 26 groups (`README.md:7,46-58`). Flow reads: `list_flows`, `get_flow`,
  `preview_update`, `export_flow`, `get_flow_permissions`, `list_flow_versions`, `get_runs`,
  `get_run_actions`, `get_run_action_repetitions`, `diagnose_flow`, `validate_flow`. Flow writes:
  `create_flow`, `update_flow`, `delete_flow`, `toggle_flow`, `clone_flow`, `share_flow`,
  `restore_flow_version`, `run_flow`, `resubmit_run`, `cancel_run`, `cancel_all_runs`.
- **Auth.** The user's own Entra app registration, created by a setup wizard, with MSAL browser or
  device code (`README.md:111-193`). Delegated permissions on the Flow Service: `Flows.Read.All`,
  `Flows.Manage.All`, `Activity.Read.All`, `Approvals.Manage.All`. Tokens in DPAPI, Keychain or
  libsecret, with a 0600 file fallback (`README.md:896`).
- **Writes.** Destructive tools preview unless `confirm` is passed. `create_flow` creates flows
  already started.

**Service behaviour its changelog records** (`CHANGELOG.md`; the maintainer's claims):

- `GET …/Microsoft.ProcessSimple/environments/{env}/connections` answers 404; connections are in
  the PowerApps collection and list only what the caller can use (line 261).
- `…/flows/{id}/exportPackage` does not exist. Export is `listPackageResources` then
  `exportPackage` on the BAP host (line 586).
- The runs list serves at most 100 a page whatever `$top` says; actions and repetitions also page
  at 100 (lines 253, 257, 554).
- The flows list refuses `$top` above 50 with `InvalidTopInQueryString` (line 255).
- Run ids are upper-case alphanumeric, not GUIDs (line 1164).
- A Request trigger's `/run` answers 202 with an empty body and no run id (line 584).
- The service refuses to resubmit runs of button flows (line 542).

**Adopt:** least-privilege scope presets, with features the user did not consent to hidden; the
page caps above as limits to test; a separate validator for run ids; the OS keychain. **Avoid:**
shipping routes never tried live; a 294-tool surface.

## 4. flowforger: flows written in TypeScript

npm `flowforger` 0.7.0, a 27-package workspace
(`research/flowforger/packages/cli/package.json`). 34 commits; the repository is a mirror of a
private tree (`CONTRIBUTING.md:13`).

**What it is.** A compiler and a CLI. A `.ff.ts` class with decorators is parsed as a syntax tree,
not executed, into an intermediate form, and emitted as
`{ properties: { connectionReferences, definition }, schemaVersion }`
(`packages/dsl-native/src/transformer/index.ts:52,70`;
`packages/emitter-logicapps/src/index.ts:2562-2568`). That is the shape of Dataverse `clientdata`.
It also decompiles: `pull` and `generate-dsl` turn a live definition back into source, and `parity`
checks the round trip (`packages/cli/src/index.ts:1445-1449,1914-1956`). A local engine can execute
a flow on the user's machine against Graph, SharePoint and Dataverse.

**Commands** (`packages/cli/src/index.ts:306-475`)

| | Commands |
|---|---|
| Read | `pull` (`--id`, `--name`, `--all`, `--solution`), `diff` (exit 0 same, 1 different, 2 usage), `runs`, `run-show`, `init`, `sp-discover` |
| Local | `compile`, `validate`, `generate-dsl`, `parity`, `optimize`, `scopes`, `mcp` |
| Write | `push`, `activate`, and `run`, which performs connector actions for real unless mocked |
| Absent | delete, share, cancel, resubmit |

**Hosts**

- Dataverse `{baseUrl}/api/data/v9.2` (`packages/dataverse-sdk/src/index.ts:22`):
  `workflows?$filter=category eq 5`, `PATCH workflows({id})`, `POST workflows`, `solutions`,
  `solutioncomponents` (`componenttype eq 29`), `environmentvariabledefinitions`,
  `environmentvariablevalues`, `connectionreferences`.
- Flow API, for run history only: `api.flow.microsoft.com/providers/Microsoft.ProcessSimple/…?api-version=2016-11-01`
  with `environments`, `…/runs`, `…/runs/{run}?$expand=properties/trigger`, `…/runs/{run}/actions`,
  `…/actions/{name}/repetitions` (`packages/cli/src/flow-api.ts:43-160`).
- `https://graph.microsoft.com/v1.0`.
- Not used: BAP, `api.powerplatform.com`, `api.powerapps.com`.

**Auth.** MSAL public client, silent first, then device code (`packages/cli/src/auth.ts:560-621`).
The client id is the user's own registration, read from a config file
(`packages/cli/src/index.ts:170-189`). Scopes: `{dataverseUrl}/user_impersonation` and
`https://service.flow.microsoft.com/User` (`auth.ts:41-42`). Tokens may also be pasted by flag or
environment variable. The CLI's cache is AES-256-GCM at `~/.flowforger/token-cache.encrypted.json`
with only the key in the OS credential store, written 0600 by rename
(`packages/cli/src/token-cache.ts:28-45,161-201`). The VS Code extension keeps a plaintext cache
beside it (`packages/vscode-extension/src/auth.ts:69-70`).

**Paging, retry, errors.** The Flow API client follows `nextLink` for environments, run actions and
repetitions (`flow-api.ts:72-81`); the runs list is one page, `$top` default 20. The Dataverse
client never follows `@odata.nextLink` (`dataverse-sdk/src/index.ts:160-165`). **Inferred:**
`pull --all` stops at the default page size and its count is too low. No retry, no timeouts. Errors
are raw body text.

**Safety on writes.**

- `push` resolves its target by `--id`, then the id recorded in the source, then name, and refuses
  an ambiguous name (`packages/cli/src/flow-target.ts:63-68`; `push.ts:74-123`).
- The update is `PATCH workflows({id})` with a body of `{ clientdata }` and `If-Match: *`
  (`dataverse-sdk/src/index.ts:103-108`). The whole `clientdata` is regenerated from local source.
  `If-Match: *` gives no protection against a concurrent edit. No backup, confirmation or dry run.
- Read-back covers `statecode` and `statuscode` only (`index.ts:1691-1707`).
- If no connection reference is configured, the emitter invents a logical name of the form
  `new_<ref>_<8 hex>` (`emitter-logicapps/src/index.ts:2057,2087-2089`).
- **Inferred:** any `clientdata.properties` key other than the two emitted is dropped by a pull and
  push.

**Solution-aware only.** It reads the Dataverse `workflows` table and nothing else. **Inferred:** a
non-solution flow with no Dataverse row cannot be reached.

**Run history** is the deepest of any open-source tool here: runs, the trigger, every action with
inputs and outputs fetched through content links without an authorization header, and loop
repetitions rebuilt into a nested trace (`flow-api.ts:88-168`;
`packages/cloud-run/src/cloud-trace.ts:81-143`). `run --replay-run <id>` re-executes locally with
recorded outputs.

**Defects.** A content link's HTTP status is never checked, so an error body is returned as an
action's output (`flow-api.ts:88-102`). An action with no record is reported `Skipped`, and a
missing trigger status defaults to `Succeeded` (`cloud-trace.ts:99,134`). `pull --all` names files
by display name, so two flows with the same name overwrite each other
(`index.ts:1306-1307,1398`).

**Quality.** About 1,985 test cases in 175 files, with fake clients and no live tenant. CI on Linux
and Windows. No issues filed.

**Adopt:** target resolution with a refusal on ambiguity; `diff` with exit codes as the preview; a
`scopes` command; the encrypted cache; run-history depth. **Avoid:** lists that ignore the paging
link; `If-Match: *`; invented identifiers and statuses; unchecked content links.

## 5. Microsoft's own tools

### 5.1 microsoft/power-platform-skills, `plugins/power-automate` (FlowAgent)

Plugin version 3.2.15 (`research/power-platform-skills/plugins/power-automate/.claude-plugin/plugin.json`).
The engine exists only as `server/mcp.mjs`, a 2.9 MB bundle of 72,565 lines; its source is not in
the repository. Line numbers below are in that bundle and will not survive a release.
`references/cli-reference.md` documents the engine's own CLI (`node dist/cli.js`), not `pac`, and
says it needs a local build that the repository does not contain.

**Tools.** 62 registered (`server/mcp.mjs:70768-71892`).

| | Tools |
|---|---|
| Read (39) | `whoami`, `doctor`, `list_environments`, `resolve_environment`, `list_flows`, `get_flow`, `get_flow_context`, `preview_update`, `validate_flow`, `get_run_history`, `get_run_details`, `get_run_actions`, `get_run_action_content`, `get_run_action_repetitions`, `diagnose_run`, `get_past_trigger_inputs`, `list_connections`, `test_connection`, `list_connectors`, `get_connector`, `search_operations`, `get_operation_details`, `list_desktop_flows`, `list_machine_groups`, `list_backups`, `get_backup`, and others |
| Write (18) | `create_flow`, `update_flow`, `edit_flow`, `copy_flow`, `publish_flow`, `disable_flow`, `delete_flow`, `run_flow`, `cancel_run`, `resubmit_run`, `cancel_all_runs`, `pick_or_create_connection`, `fix_connection`, `delete_connection`, `invoke_operation`, `smoke_test`, `run_desktop_flow`, `restore_backup` |
| Session (5) | `reconnect`, `switch_account`, `set_current_env`, `set_current_flow`, `clear_current_flow` |

Sharing, admin listing, admin restore and solution export and import exist in the client class but
have no tool (`:56863-56962`).

**Hosts**

- **Per-environment Power Platform API**, the primary surface (`:51277-51300`). The host is
  `https://{prefix}.{shard}.environment.api.powerplatform.com`: the environment GUID with dashes
  removed, the last two hex characters as the shard (one in sovereign clouds), and `default`
  prefixed for `Default-` environments. `api-version=1`.
  - Flows: `/powerautomate/flows[/{id}]`, `/start`, `/stop`, `/runs`, `/runs/{run}`,
    `/runs/{run}/actions`, `/runs/{run}/actions/{a}/repetitions`, `/runs/{run}/cancel`,
    `/triggers/{t}/run`, `/triggers/{t}/listCallbackUrl`, `/triggers/{t}/histories/{run}/resubmit`.
  - Connectors: `/powerautomate/apis`, `/powerautomate/operations`.
  - Connections: `/connectivity/connections`, `/connectivity/connectors/{c}/connections/{n}`.
- **Classic fallback**: `https://api.flow.microsoft.com/providers/Microsoft.ProcessSimple/environments/{env}/…?api-version=2016-11-01`
  (`:51227,55961-55966`), used when the per-environment host does not resolve or answers 403
  `InsufficientCdsPermissions`. Listing environments always uses the classic host
  (`:53119-53122`).
- **Dataverse** `{instanceUrl}/api/data/v9.2/`: `workflows({id})?$select=clientdata`, `workflows`
  with `category eq 5` and `category eq 6`, `solutioncomponents`, `connectionreferences`,
  `flowsessions`, `flowmachinegroups`, and the actions `ExportSolution`, `ImportSolution`,
  `GrantAccess`, `RevokeAccess`, `CancelAllCloudFlowRuns`.
- BAP `https://api.bap.microsoft.com/providers/Microsoft.BusinessAppPlatform/environments/{id}?api-version=2021-04-01`
  (`:51535-51541`); `https://api.powerplatform.com/governance/userRoutingEnvironment?api-version=1`;
  Graph `/v1.0/users`.

**Auth.** It does not reuse `pac auth`.

- Flow, Dataverse, Graph and BAP tokens come from spawning
  `az account get-access-token --resource <resource>` (`:57334`). The default resource is
  `https://service.flow.microsoft.com` (`:57301`). The `/powerautomate/*` calls on the Power
  Platform API are sent with this flow-audience token (`:55858`).
- Connection management uses a separate MSAL public client with the default client id
  `9cee029c-6210-4654-90bb-17e6e9d36617`, overridable by `PA_CLIENT_ID`, and scope
  `https://api.powerplatform.com/.default` (`:15951,16020`). **Inferred:** that id is the Power
  Platform CLI's first-party client; the bundle does not name it.
- Tokens are cached as plaintext JSON, mode 0600, under a `flowagent/tokens` cache directory, keyed
  by a hash of resource, tenant and account (`:52614-52650,52811-52817`). No OS keychain.
- A listing aborts if the token's tenant or object id changes between pages (`:53140-53150`).
- Sovereign clouds: GCC and GCC High hosts are recorded (`gov.api.flow.microsoft.us`,
  `high.api.flow.microsoft.us`); for DoD it refuses to guess the flow audience (`:57581-57710`).

**Paging, retry, errors**

- `followPagination` follows `nextLink` for five pages by default and only writes a debug line when
  it stops early (`:51558-51575`). Listing environments uses 100 pages and throws "inventory is
  incomplete" (`:53167`).
- Flow listing checks that a `nextLink` stays on the same origin and path (`:53258-53268`).
- Two retries, 500 ms doubling, on 429 and on 500 and above (`:53025-53027`). The request helper
  retries on status whatever the method, so POST, PATCH and DELETE are retried
  (`:55852-55890`). `Retry-After` is not read by that helper; the string occurs in the bundle only
  inside the bundled MSAL library and one advice message.
- Some errors are classified by a pattern on message text (`:55936,53176,54329`).
- Writes report `not_applied`, `partially_applied` or `unknown`
  (`references/error-troubleshooting.md:65-79`).

**Safety on writes**

- For a solution flow, the engine reads `workflows.clientdata`, replaces `properties.definition`
  and PATCHes with an exact `If-Match` ETag, after first reading
  `EntityDefinitions(LogicalName='workflow')?$select=IsOptimisticConcurrencyEnabled`
  (`:53690-53760`).
- Confirmation uses MCP elicitation, a form the client must accept; a `confirmed: true` supplied by
  the model does not count (`references/mcp-confirmation.md`; `:70145-70180`). Gated: `delete_flow`,
  `cancel_all_runs`, `restore_backup`, `run_desktop_flow`, and `update_flow` or `edit_flow` only
  when they remove actions or triggers. Not gated: `create_flow`, `copy_flow`, `publish_flow`,
  `disable_flow`, `run_flow`, `resubmit_run`, `cancel_run`.
- `preview_update` issues a single-use token with a five-minute life (`:52311`).
- A local gzipped backup is taken before every update or delete (`README.md:115-139`).
- Flows in managed solutions are refused unless forced (`:56807`).
- `publish_flow` reads back and reports `started`, `not_started` or `unverified`
  (`:54348-54357`).

**Service behaviour its references record** (Microsoft's own notes, still unseen by us):

- A missing `$authentication` parameter causes a 500 `NullReferenceException`
  (`references/error-troubleshooting.md:7`).
- The management `/triggers/{t}/run` gives a null trigger body; the signed callback refuses a body
  for six trigger kinds (`references/error-troubleshooting.md:15-18`).
- An unknown expression function saves and fails only at run time
  (`references/definition-reference.md:243-256`).
- A connection reference's `source` is `Embedded` or `Invoker`; `Invoker` fails for runs started by
  the API (`references/connection-patterns.md:41-44,80`).
- "Power Automate's own version history is available only for solution flows"
  (`README.md:117-120`).

**Telemetry.** On by default (`references/telemetry.md`). Hooks send the skill name, versions and
session ids, and, when `pac auth who` supplies them, the Dataverse organisation id, the tenant id
and the user's object id (`scripts/lib/telemetry/lib/pac-auth.js:48-64`). The engine sends tool
name, outcome, duration, error code and environment id. Destination: Microsoft OneCollector
(`scripts/lib/telemetry/ikey.json`). Opt out with
`POWER_PLATFORM_SKILLS_TELEMETRY_POWER_AUTOMATE_OPTOUT=1`. Local mirror files persist when opted
out.

**Skills.** Eleven: `browse-flows`, `build-flow`, `create-flow`, `debug-flow`, `diagnose-flow`,
`manage-flows`, `manage-desktop-flows`, `route-environments`, `setup`, `telemetry`, `report-issue`.
The `process-intelligence` plugin concerns process mining and calls no flow API.

**Adopt:** the host derivation with the classic fallback; paging links held to the same origin and
path; the write-outcome vocabulary; reading `IsOptimisticConcurrencyEnabled` before trusting
`If-Match`; refusing to guess a sovereign audience; `whoami` comparing the token to the active
account.

**Avoid:** retrying writes; a silent five-page cap; text-pattern error classification; plaintext
token files; default-on telemetry carrying tenant and user ids; shipping a bundle without source.

### 5.2 microsoft/powerplatform-cli-wrapper

A TypeScript layer that spawns the closed `pac` binary for Azure DevOps and GitHub Actions
(`research/powerplatform-cli-wrapper/README.md:3-6`). Its build pins `Microsoft.PowerApps.CLI`
1.43.6 (`nuget.json`). 382 commits since 2020.

- **Verbs wrapped** (`src/actions/*.ts`): `solution` add-solution-component, check, clone, delete,
  export, import, online-version, pack, unpack, publish, version, upgrade; `admin` assign-group,
  assign-user, backup, copy, create, delete, reset, restore, set-governance-config; `data` export
  and import; `package deploy`; `pages` and `paportal` download and upload; `pipeline deploy`;
  `application install`; `catalog` install, submit, status; `org who`.
- **Flows.** No action wraps a flow verb. The only flow-relevant path is `solution import` with
  `--activate-plugins` and `--settings-file` (`src/actions/importSolution.ts:43-67`).
  **Inferred:** that is how connection references and activation are handled in pipelines.
- **Auth** (`src/pac/auth/authenticate.ts`): `pac auth create` with username and password, a
  service principal secret, managed identity, or workload federation for Azure DevOps or GitHub.
  Secrets are passed as command-line arguments (line 58).
- The only machine-readable signal from `pac` is its exit code; output is text lines
  (`src/CommandRunner.ts`).

**Adopt:** tests that assert the exact arguments. **Avoid:** secrets as arguments; treating
solution deployment as flow management.

### 5.3 microsoft/terraform-provider-power-platform

One paragraph; another document covers it. The provider has no flow resource or data source: its
services are environments, DLP policies, connections, solutions, tenant settings and the like
(`research/terraform-provider-power-platform/internal/services/`). It calls `api.bap.microsoft.com`
and `api.powerplatform.com`, never `Microsoft.ProcessSimple`. Its use here is the table of
sovereign-cloud hosts in `internal/constants/constants.go`, and the fact that flows reach a
Terraform-managed tenant only inside a solution.

### 5.4 pnp/cli-microsoft365, `src/m365/{flow,pa,pp}`

One paragraph; another document covers its defects. This is the closest thing to a general CLI with
flow coverage. The `flow` commands call `https://api.flow.microsoft.com`
(`research/cli-microsoft365/src/m365/base/PowerAutomateCommand.ts:7`) under
`/providers/Microsoft.ProcessSimple/`, `api-version=2016-11-01`, with a `scopes/admin/` variant
behind `--asAdmin`, and request the token for the audience `https://management.azure.com/`
(`src/Auth.ts:893`). Lists follow `nextLink` (`src/utils/odata.ts:40-42`) and requests retry on 429
and 503 (`src/request.ts:202`). `flow list` uses `scopes/admin/…/v2/flows` for admins and
`&include=includeSolutionCloudFlows` (`src/m365/flow/commands/flow-list.ts:108-118`). `flow set`
calls `checkFlowErrors` and `checkFlowWarnings` before it updates
(`src/m365/flow/commands/flow-set.ts:108-118`). `flow export` uses `listPackageResources` and
`exportPackage` on the BAP provider (`flow-export.ts:91,117`).

Command list:

| Group | Read | Write |
|---|---|---|
| `flow` | `environment get`, `environment list`, `get`, `list`, `export`, `owner list`, `recyclebinitem list`, `run get`, `run list` | `enable`, `disable`, `remove`, `set`, `owner ensure`, `owner remove`, `recyclebinitem restore`, `run cancel`, `run resubmit` |
| `pa` | `app get`, `app list`, `app export`, `app permission list`, `connector list`, `connector export`, `environment get`, `environment list` | `app consent set`, `app owner set`, `app permission ensure`, `app permission remove`, `app remove` |
| `pp` | `aibuildermodel get/list`, `copilot get/list`, `dataverse table get/list`, `dataverse table row list`, `environment get/list`, `gateway get/list`, `managementapp list`, `solution get/list`, `solution publisher get/list`, `tenant settings list`, `website get`, `website webrole list` | `aibuildermodel remove`, `copilot remove`, `dataverse table remove`, `dataverse table row remove`, `managementapp add`, `solution publish`, `solution remove`, `solution publisher add/remove`, `tenant settings set`, `website remove` |

It has no command for run actions, action inputs and outputs, loop repetitions, trigger histories
or connection references.

## 6. Tools not cloned

Short entries. Each says how far it was checked.

**`pac` CLI (closed source).** **Docs**, the command-group reference on Microsoft Learn, updated
2026-10-23. There is no `pac flow` group. Flows are reached three ways:

- Indirectly, through `pac solution` export, import, pack and unpack, and `pac connection`.
- `pac power-automate` (preview), three read-only admin commands: `list-cloud-flows`,
  `list-flow-actions`, `list-flow-runs`. Each maps to a Power Platform REST API operation of the
  same name. `list-cloud-flows` filters by `--workflow-id`, `--owner-id`, `--created-by` and date
  ranges; `list-flow-actions` can search by `--connector`, `--parameter-name` and
  `--parameter-value`; `list-flow-runs` requires `--workflow-id`. **Inferred** from the parameter
  names (workflow id, Dataverse owner id): these cover flows that have a Dataverse row.
- `pac workflows-agent` (preview), twelve commands on the reference page for data-subject requests
  on "M365 Copilot workflows": `get-flows`, `get-flow-runs-singleton`, `get-run-history-data`,
  `delete-flow`, `get-connections`, `get-approvals` and others, paged by a continuation token.
- `pac resource-query` (preview) queries "environments, apps, flows, and resources across the
  tenant".

**Docs**, the Power Platform developer blog post of 2026-09-17, "Power Platform CLI ❤️ Power
Platform API": 15 command groups and about 202 commands are generated from the Power Platform API
specification, which also drives the .NET and Python SDKs. They use the active `pac auth` profile.
`pac auth token` returns a token for endpoints the CLI lacks. The post's table gives
`workflows-agent` 16 commands; the reference page lists 12. The post names no `pac` version; a
search result attributes the groups to 2.12.2 (**Search**).

**`Microsoft.PowerApps.Administration.PowerShell` and `Microsoft.PowerApps.PowerShell`.** **Docs**,
"PowerShell support for Power Apps and Power Automate", updated 2026-12-18. Flow cmdlets:
`Get-AdminFlow`, `Enable-AdminFlow`, `Disable-AdminFlow`, `Remove-AdminFlow`,
`Get-AdminFlowOwnerRole`, `Set-AdminFlowOwnerRole`, `Remove-AdminFlowOwnerRole`,
`Get-AdminFlowUserDetails`, `Add-AdminFlowsToSolution`, `Get-AdminFlowWithHttpAction`,
`Add-AdminFlowPowerAppContext`, and the maker module's `Get-Flow` and `Get-FlowEnvironment`. They
require Windows PowerShell 5.x: the page says the modules "use .NET Framework, which is
incompatible with PowerShell 6.0 and later". Sign-in is `Add-PowerAppsAccount`, interactive or with
a username and password; `-Endpoint` selects `prod`, `usgov`, `usgovhigh`, `dod` or `china`. The
page shows no cmdlet for run actions or for reading a definition as a file. These modules are the
only first-party scriptable admin surface for non-solution flows, and they do not run on macOS or
Linux.

**PnP PowerShell (`pnp/powershell`, MIT, 928 stars).** **Search**: code search finds 19 C# files
that use `Microsoft.ProcessSimple`. Its flow cmdlets were not read. It is cross-platform and
maintained, and is the nearest scriptable alternative to the modules above.

**Power Platform API SDKs.** **Search**: Microsoft publishes `powerplatform-management` on PyPI and
`Microsoft.PowerPlatform.Management` on NuGet, generated monthly from the same specification as the
`pac` groups. The release notes list "List cloud flows", "List flow actions" and "List flow runs".
Method names were not checked. No Go or Rust SDK for the flow service was found.

**Official guidance.** **Docs**, "Work with cloud flows using code", updated 2026-12-05. It covers
solution-aware flows through the Dataverse `workflow` table: `category` 5 is a cloud flow and 6 a
desktop flow; `clientdata` is "a string-encoded JSON of the flow definition and its
connectionReferences"; `statecode` is 0 draft, 1 activated, 2 suspended. Flows created this way
start in draft. Sharing uses `GrantAccess`, `ModifyAccess` and `RevokeAccess`. The page says: "The
API at api.flow.microsoft.com isn't supported… These APIs are subject to change, so breaking
changes could occur." It also warns not to assume the operations apply to every flow under "My
flows".

**PowerDocu (`modery/PowerDocu`, MIT, C#, 663 stars, last push 2026-08-06).** **Docs**, its README.
A Windows GUI program that turns exported flow packages, `.msapp` files and solution zips into
Word, HTML or Markdown with diagrams. It reads files, not a live tenant, and signs in to nothing.
The README mentions no command-line mode.

**Flow Studio.** **Search**: a commercial product with a hosted MCP server (section 3.8), listed on
Microsoft's marketplace with a free starter tier, and a browser extension. Prices were not found.

**CoE Starter Kit (`microsoft/coe-starter-kit`).** `gh api` reports the repository archived.
**Search**: archived on 2026-07-02; Microsoft's documentation says the kit is no longer maintained
and that its core capabilities are now part of the Power Platform admin center. It was a set of
solutions that inventoried flows into Dataverse tables by running flows, not a client.

Its page on inactivity (Docs, dated 2026-12-19) says how far back to look, six months by default, and not by which time a flow is judged. The inventory
that takes its place has no last run, no state and no word on whether an owner is still there for cloud flows, and its owner column shows the creator
(Docs: power-platform/admin/inventory-schema, 2026-12-12, and power-platform-inventory, 2026-12-23).

**Browser extensions for flow JSON.** **Search**, store listings only:

- *Power Automate Tools* (Chrome, version 1.3): a Monaco editor for the definition with schema
  validation. Its listing says the token is not refreshed and the page must be reloaded.
  **Inferred:** it reuses the portal session's token.
- *Flow Studio Pro*: inspect and edit definition JSON, with local backups and a comparison.
- *AI Flow Editor for Power Automate* (Nodient, 2.4.0): JSON editor, action tree, diff, run
  history, "MCP bridge".

**Other repositories found by search**, none read beyond a description or the top of a README:

| Repository | What it says it is |
|---|---|
| excelano/paxc (MIT, Rust, 2 stars, 2026-12-24) | A compiler from a small language to a flow definition, with a decoder for exported flows. The only Rust project found. Offline; no API client. |
| balajiintech/PowerAutomateRunHistrory (no licence, Go, 2026-10-28) | Exports run history to the portal's CSV layout from `api.flow.microsoft.com`, with `--as-admin`. Its README says the Dataverse `flowrun` table holds run metadata only and that the API keeps runs for about 28 days. |
| prasadgd9022/power-automate-mcp (MIT, Python) | A local MCP server using `az login`, `api.flow.microsoft.com` and Dataverse; writes need `confirm=True`. |
| OwnOptic/power-platform-mcp (MIT, Python) | MCP server for flows and Copilot Studio agents with Azure CLI sign-in. |
| aaronba/PowerAutomate-skills (MIT, Python) | Agent skills for cloud flow management. |
| frankeluoregon/power-automate-mcp (no licence, Python) | Edits exported flow packages offline. |
| stefanstranger/logicappdocs (MIT, PowerShell, 61 stars, 2024) | Markdown and Mermaid documentation for Logic Apps and flows. |
| Hart365/PP-MD (MIT, 25 stars) | Windows desktop app: Markdown documentation from solution zips. |
| LinkeD365/Flow-Admin, LinkeD365/FlowToVisio, DynamicsNinja/FlowExecutionHistory (C#) | XrmToolBox plug-ins for flow owners, diagrams and run browsing. Windows only. |
| mbrg/power-pwn (MIT, Python, 1,278 stars), NTT-Security-Japan/pac2 (BSD-3-Clause) | Offensive security tooling that uses Power Automate. Relevant as a reminder of what a flow token allows. |

**What was searched.** `gh search repos` for: "power automate cli", "powerautomate cli", "power
automate mcp", "flow.microsoft.com api client", "power automate sdk", "power automate rust", "power
automate golang", "power automate python client", "power automate flow json editor extension",
"power automate toolkit chrome extension", "power automate export flows backup", "power automate
extension", "power automate actions", "power automate vscode", "powerautomate",
`topic:power-automate`, and "power automate" restricted in turn to Rust, Go, Python and PowerShell.
`gh search code` for `Microsoft.ProcessSimple` restricted to Rust, Go, Python and C#. The
PowerShell code search and a search for `powerautomate/flows environment.api.powerplatform.com`
were cut off by GitHub's rate limit or returned nothing.

Negative results (**Search**): no Rust or Go client library for the flow service. The Rust code
hits for `Microsoft.ProcessSimple` were all in one Teams client. The Rust repository
`alexipeck/power_automate_api` is a web service that flows call, not a client.

## 7. Recurring failures in the issue trackers

From `research/issues/mcp-servers.jsonl` (42 issues) and the 45 issues labelled `power-automate` in
`research/issues/pp-skills-all.jsonl` (42 closed, 3 open). `PP#n` is
microsoft/power-platform-skills; `RCB#n` is rcb0727/powerplatform-mcp-docs; `CIV#n` is
civala-ai/power-automate-mcp-server. The last two rows come from Wals-pro/claude-power-automate, whose
issue and pull request were read with `gh`. Thirteen of the 42 are diogotoporcov's desktop-action requests
and are not about the service.

| # | Failure class | Issues | What happened |
|---|---|---|---|
| 1 | **Host built from an environment id** | PP#254, 259, 271, 274, 276, 278, 281, 282, 283, 285, 292, 295, 296, 307, 308, 333, 395, 396, 400, 401; RCB#6 | Twenty of 45 Microsoft issues. The per-environment Power Platform API host was derived from the GUID. `Default-` environments, older environments and some regions have no such host, so every call failed with `ENOTFOUND`. Later, some tools split the last characters of the GUID into a bogus label (PP#395). RCB#6 is the same mistake for Dataverse: `{envId}.crm.dynamics.com` instead of the instance address from BAP. |
| 2 | **No fallback between surfaces** | PP#269, 285, 301 | The first fix for class 1 was not enough: those environments are served only by the classic regional flow API. PP#301: `list_flows` returned an empty list with no error, and `get_flow` answered 403 `InsufficientCdsPermissions`, for a flow visible in the portal. |
| 3 | **Solution-aware flows cannot be written back** | PP#287, 314, 342, 346, 360, 392; RCB#15 | A read returns actions in the runtime shape (`host.connectionName`, `authentication`); the Dataverse save needs the design shape (`host.connectionReferenceName`, no `authentication`). A verbatim read and write was always refused, ending in HTTP 500 (PP#346). PP#392: after a dozen good edits, every save failed because `connectionReferences` was left out of the PATCH. RCB#15: updating only a description failed on connection-reference validation. |
| 4 | **Advertised tools not implemented** | PP#289, 290, 294, 328, 344, 345, 361, 343 | `copy_flow`, `edit_flow`, `diagnose_run` and `resubmit_run` threw "is not a function" across several releases. PP#343: the bundle would not start. |
| 5 | **Large definitions** | PP#302, 324; ninihen1#4 | `get_flow` cut a large definition at a fixed size and pointed to a filter that did not exist (PP#302). A preview token expired before the update of a 145 KB definition could be sent (PP#324). A 55-action flow came back as 159 KB (ninihen1#4). |
| 6 | **Triggering a flow with inputs** | PP#280; CIV#3 | With a body, the tool used `listCallbackUrl`, which the service blocks for `Request` triggers (`ListCallbackUrlOperationBlocked`). Without a body the run succeeded with empty inputs. |
| 7 | **Consent, scopes and app registration** | RCB#2, 3, 4, 10, 13; CIV#6, 8 | The setup signed in for one audience and later failed silently on another (`AADSTS65001`, RCB#3). A second device-code prompt appeared for BAP, which was not on the registration (`AADSTS650057`, RCB#4). A tenant had no service principal for the Power Platform environment service (`AADSTS650052`, RCB#13). `common` as the tenant fails for the flow audience (`AADSTS50059`, CIV#6). |
| 8 | **Retired or wrong api-version** | RCB#16 | Every BAP admin call failed when `2022-03-01-preview` was retired. The error lists the versions the provider accepts. |
| 9 | **Identifier assumptions** | RCB#7; PP#396 | Run ids were validated as GUIDs; they are about 33 upper-case alphanumeric characters. Environment ids were resolved wrongly for the default environment. |
| 10 | **Run-content links** | RCB#12 | Input and output links resolve to `<env>.environment.api.powerplatformusercontent.com`, which was missing from an allow-list, so no action payload could be fetched and every failure was reported as "Unknown Error". |
| 11 | **Dataverse query options** | RCB#8 | `$orderby` and `$top` are refused on `EntityDefinitions`. |
| 12 | **Regions and sovereign clouds** | PP#347, 248 | Every call failed with `MacroRegionDerivationFailed` for location `asia` (open). GCC High was unsupported because commercial hosts were assumed (open). |
| 13 | **Keychain on Linux** | RCB#2, 5 | `libsecret` missing crashed setup; on KDE the cache failed silently. |
| 14 | **Unverified writes shipped** | CIV#4, 5 | Cancel, resubmit and the owner calls were never tried on a tenant; the owner PUT body is a guess. App-only sign-in was built and never run. |
| 15 | **Shared identity** | CIV#9 | Over HTTP, all callers share one Power Automate identity. |
| 16 | **Secrets inside exported definitions** | Wals#1 | A secret typed into an action input (a header, a Compose, a query string) is written verbatim into a pulled definition, and from there into a repository. Open. |
| 17 | **Wrong identity from a shared `az` session** | Wals PR#2 | One Azure CLI session holds one account. Working across tenants either fails (`AADSTS50020`) or, worse, returns a token for an account that happens to have access. Unmerged. |

## 8. Comparison table

"Deep" run history means actions with inputs and outputs and loop repetitions. "Admin scope" means
the `scopes/admin` routes or a tenant-wide listing.

| Tool | Surface used | Auth | Reads | Writes | Admin scope | Solution-aware flows | Run history depth | Maintained? |
|---|---|---|---|---|---|---|---|---|
| adbertram CLI | flow API, PowerApps API, Dataverse, Graph | device code, own app; secret or ROPC for Dataverse; plaintext cache | flows, runs, connectors, connections, solutions | flow, connector, connection CRUD; start, stop | no | lists them through Dataverse; writes through the flow API | runs only | No. Six commits, last 2025-12 |
| Wals-pro CLI | Dataverse, tenant PP API, flow API, per-environment PP API (one PATCH) | Azure CLI tokens; nothing stored | environments, flows, definitions, diff, runs, run actions, solutions, environment variables | deploy, create, start, stop, set environment variable | no (scans what the user can see) | yes, primary; other flows by id through `process-*` | run list and actions; no content, no repetitions; unpaged | Doubtful. Six commits in one day, 2026-06; one open PR |
| civala-ai | flow API; regional PowerApps host | device code or secret, own app; plaintext cache 0600 | environments, flows, runs, connections, owners | flow CRUD, enable, disable, cancel, resubmit, owners | no | not handled | runs only | Yes. Pushed on the survey date |
| diogotoporcov | none (desktop UI automation) | none | desktop flows | desktop flows | no | not applicable | none (local debug only) | Yes, but ten days old |
| andrewcharlwood | flow API, BAP | `az rest` | environments, flows, triggers, runs, run actions, connections | flow CRUD, enable, disable, run | no | not handled | actions, no content | No. Two commits |
| user-vik | flow API | seven modes; Azure CLI id by default; memory | environments, flows, runs | run, enable, disable, delete (gated) | no | not handled | runs only | No. One commit |
| Mr-M-tastic | flow API | auth code on loopback; Azure CLI id; plaintext cache 0600 | environments, flows, runs, connectors | update, on, off, resubmit, cancel | no | not handled | runs only | No. Three commits |
| karenrebecag | flow API | device code; Dynamics sample id; refresh token in plaintext | environments, flows, runs, run actions | state, create or update | no | not handled | actions with content, no repetitions | Some. Pushed 2026-11 |
| kaael1 | flow API, per-environment PP API, BAP, Dataverse | tokens taken from the browser session | flows, solutions, environment variables, runs, run actions | update, revert, create, clone, add to solution, trigger | no | yes, creates and adds to solutions | actions | Stalled since 2026-06 |
| Flow Studio MCP | not disclosed (hosted) | API key to a third party | flows, versions, connections, runs, action outputs, tenant store | update, state, trigger, resubmit, cancel, delete, restore | yes (paid store) | yes | deep, plus child flows | Yes (commercial) |
| rcb0727 `powerautomate-mcp` | flow API, PowerApps, BAP, Dataverse, Graph (source closed) | browser or device code, own app; OS keychain | flows, versions, permissions, runs, actions, repetitions | flow CRUD, toggle, clone, share, restore version, run, resubmit, cancel | yes | yes | deep | Yes (closed source) |
| flowforger | Dataverse; flow API for runs | device code, own app; encrypted cache | flows, solutions, runs, actions, repetitions | push, activate, local run | no | **only** solution-aware | deep, with local replay | Yes |
| Microsoft FlowAgent | per-environment PP API, flow API fallback, Dataverse, BAP, Graph | Azure CLI tokens; MSAL with the `pac` client id for connections; plaintext cache 0600 | 39 tools | 18 tools | client code only, no tool | yes, with ETag | deep | Yes. 45 flow issues since release |
| `pac` CLI | Power Platform API, Dataverse (closed) | `pac auth` profiles | cloud flows, flow actions, flow runs (preview, admin) | via solutions only | yes | yes; others apparently not | run list only | Yes |
| `pac` wrapper | spawns `pac` | `pac auth create` | none for flows | solution import and export | no | through solutions | none | Yes |
| Terraform provider | BAP, Power Platform API | several | none for flows | none for flows | yes | through solutions | none | Yes |
| CLI for Microsoft 365 | flow API, BAP, PowerApps, Dataverse | several; token for `management.azure.com` | environments, flows, export, owners, recycle bin, runs | enable, disable, remove, set, owners, restore, cancel, resubmit | yes, `--asAdmin` | included in lists by a flag | run and trigger output; no actions | Yes |
| PowerApps PowerShell modules | flow and BAP APIs (**Inferred**) | `Add-PowerAppsAccount`; Windows PowerShell 5 only | flows, owners, user details | enable, disable, remove, owners, add to solution | yes | can migrate flows into solutions | none shown | Yes |

## 9. Endpoints seen, and who uses them

Abbreviations: **AB** adbertram, **WP** Wals-pro, **CIV** civala-ai, **AC** andrewcharlwood, **UV** user-vik,
**MM** Mr-M-tastic, **KR** karenrebecag, **K1** kaael1, **FF** flowforger, **FA** Microsoft
FlowAgent, **M365** CLI for Microsoft 365, **RCB** rcb0727 (from its changelog only), **TF**
Terraform provider. `FLOW` stands for
`https://api.flow.microsoft.com/providers/Microsoft.ProcessSimple`, always with
`api-version=2016-11-01`.

**Classic flow API (unsupported)**

| Endpoint | Used by |
|---|---|
| `GET FLOW/environments` | CIV, UV, MM, KR, FF, FA, M365 |
| `GET FLOW/environments/{env}` (also `~default`) | CIV, M365 |
| `GET FLOW/environments/{env}/flows` | AB, CIV, AC, UV, MM, KR, K1, FA (fallback), M365 |
| `…/flows?$filter=search('personal'｜'team')`, `&include=includeSolutionCloudFlows` | M365 |
| `GET FLOW/scopes/admin/environments/{env}/v2/flows` | M365, FA (client code only) |
| `GET …/flows/{id}` (often `$expand=properties.connectionReferences,properties.definition`) | AB, WP, CIV, AC, UV, MM, KR, K1, FA, M365 |
| `POST …/flows` (create) | AB, CIV, AC, KR, K1, FA |
| `PATCH …/flows/{id}` | AB, CIV, AC, MM, KR, K1, FA, M365 |
| `DELETE …/flows/{id}` | AB, CIV, AC, UV, FA, M365 |
| `POST …/flows/{id}/start`, `/stop` | CIV, AC, UV, MM, KR, FA, M365 |
| `POST …/flows/{id}/checkFlowErrors`, `/checkFlowWarnings` | K1, M365 |
| `GET …/flows/{id}/triggers` | AC, FF, M365 |
| `POST …/triggers/{t}/run` | AC, UV, FA |
| `POST …/triggers/{t}/listCallbackUrl` | WP, FF, K1, FA |
| `GET …/flows/{id}/runs` | AB, WP, CIV, AC, UV, MM, KR, K1, FF, FA, M365 |
| `GET …/runs/{run}` | AB, CIV, AC, UV, K1, FF, FA, M365 |
| `GET …/runs/{run}/actions` | WP, AC, KR, K1, FF, FA |
| `GET …/runs/{run}/actions/{a}/repetitions` | FF, FA |
| `POST …/runs/{run}/cancel` | CIV, MM, FA, M365 |
| `POST …/triggers/{t}/histories/{run}/resubmit` | CIV, MM, FA, M365 |
| `GET｜PUT｜DELETE …/flows/{id}/permissions[/{principal}]` | CIV, FA, M365 |
| `GET FLOW/scopes/admin/environments/{env}/flows` (deleted flows), `…/flows/{id}/restore` | M365, FA (client code only) |
| `GET FLOW/environments/{env}/connections` | AC, KR (probe). RCB and CIV record that it answers 404 |
| `https://{geo}.api.flow.microsoft.com/…` (regional) | K1, FA (retry) |

**Per-environment Power Platform API**, `api-version=1`

| Endpoint | Used by |
|---|---|
| `https://{prefix}.{shard}.environment.api.powerplatform.com/powerautomate/flows[/{id}]` and the run, trigger, start and stop paths beneath it | FA; K1 (GET and PATCH of one flow, host captured from the browser); WP (PATCH of one flow, host derived) |
| `…/powerautomate/apis`, `/powerautomate/operations` | FA |
| `…/connectivity/connections`, `/connectivity/connectors/{c}/connections/{n}` | FA |
| `<env>.environment.api.powerplatformusercontent.com` (run content links) | RCB (issue 12) |

**Tenant-level Power Platform API and BAP**

| Endpoint | Used by |
|---|---|
| `https://api.powerplatform.com/environments/{env}?api-version=2022-03-01-preview` | K1 |
| `https://api.powerplatform.com/environmentmanagement/environments[/{env}]?api-version=2024-10-01` | WP |
| `https://api.powerplatform.com/powerautomate/environments/{env}/flowRuns?workflowId={flow}&api-version=2024-10-01` | WP; `pac power-automate list-flow-runs` (**Docs**) |
| `https://api.powerplatform.com/workflowsagent/environments/{env}/aiFlows/{flow}/runs/{run}/actions?api-version=2022-03-01-preview` | WP |
| `https://api.powerplatform.com/governance/userRoutingEnvironment?api-version=1` | FA |
| `https://api.bap.microsoft.com/providers/Microsoft.BusinessAppPlatform/environments` (`2020-06-01`, `2020-10-01`, `2021-04-01`) | AC, K1, FA, M365, TF |
| `…/Microsoft.BusinessAppPlatform/environments/{env}/listPackageResources`, `/exportPackage` (`2016-11-01`) | M365, RCB |
| `…/Microsoft.BusinessAppPlatform/scopes/admin/…` (policies, tenant settings) | M365, TF, RCB |

**PowerApps API (connectors and connections)**

| Endpoint | Used by |
|---|---|
| `https://api.powerapps.com/providers/Microsoft.PowerApps/apis[/{id}]` | AB, M365 |
| `https://api.powerapps.com/providers/Microsoft.PowerApps/connections` with `$filter=environment eq '{env}'` | AB |
| `{regional PowerApps host}/providers/Microsoft.PowerApps/connections` | CIV |
| `api.flow.microsoft.com/providers/Microsoft.PowerApps/apis` | MM |

**Dataverse Web API**, `api/data/v9.2`

| Endpoint | Used by |
|---|---|
| `GET workflows?$filter=category eq 5` | AB, WP, K1, FF, FA, M365 (`pp`) |
| `GET workflows({id})?$select=clientdata` | WP, FF, FA |
| `PATCH workflows({id})` (`clientdata`, `statecode`) | WP, FF, FA |
| `POST workflows` | WP, K1, FF |
| `solutions`, `solutioncomponents` (`componenttype eq 29`) | AB, WP, K1, FF, FA |
| `connectionreferences` | FF, FA |
| `environmentvariabledefinitions`, `environmentvariablevalues` | WP (reads and writes values), K1, FF |
| `AddSolutionComponent` | K1 |
| `ExportSolution`, `ImportSolution`, `GrantAccess`, `RevokeAccess`, `CancelAllCloudFlowRuns` | FA |
| `workflows?$filter=category eq 6`, `flowsessions`, `flowmachinegroups` (desktop flows) | FA |

**Other**

| Endpoint | Used by |
|---|---|
| `https://graph.microsoft.com/v1.0/…` | AB, FF, FA |
| `https://apihub.azure.com` (token audience for the `shared_logicflows` connector) | FA |

**Token audiences and scopes seen**

| Audience or scope | Used by |
|---|---|
| `https://service.flow.microsoft.com/.default` | AB, CIV, UV, FA and WP (through `az`), AC (through `az rest`) |
| `https://service.flow.microsoft.com//user_impersonation` | MM, KR |
| `https://service.flow.microsoft.com/User` | FF |
| `https://service.flow.microsoft.com/Flows.Read.All`, `Flows.Manage.All`, `Activity.Read.All` | CIV (notes), RCB |
| `https://management.azure.com/` for `api.flow.microsoft.com` | M365 |
| `https://service.powerapps.com/` for BAP and PowerApps | M365 |
| `https://api.bap.microsoft.com/` | AC |
| `https://api.powerplatform.com/.default` | FA (connections only); WP through `az`, for environments and runs |
| `{dataverseUrl}/user_impersonation` or `/.default` | AB, WP, FF, FA |

The Flow Service resource application id is `7df0a125-d3be-4c96-aa54-591f83ff541c`
(`research/power-automate-mcp-server/README.md:87`; `research/flowforger/packages/cli/src/auth.ts:104-115`).

**Client ids seen**

| Client id | What it is | Borrowed by |
|---|---|---|
| `04b07795-8ddb-461a-bbee-02f9e1bf7b46` | Azure CLI | UV (default), MM (default); AC, FA and WP use the `az` binary itself |
| `9cee029c-6210-4654-90bb-17e6e9d36617` | Power Platform CLI (**Inferred**) | FA, for connection management |
| `51f81489-12ee-4a9e-aaae-a2591f45987d` | Dynamics 365 documentation sample | KR, no override |
| the user's own registration | | AB, CIV, FF, RCB |

## 10. Gaps a new CLI could fill

None of the tools surveyed does these well.

1. **Lists that are complete, or say they are not.** Eight of the nine open flow-API clients take
   the first page of flows and present it as the whole. The Wals-pro CLI pages its Dataverse lists
   but not its run lists. FlowAgent stops at five pages with only a
   debug line. Only CLI for Microsoft 365 pages everything, and only kaael1's Dataverse client and
   FlowAgent's environment listing fail loudly at a cap. A client that follows every paging link,
   holds the link to the same host and collection, and exits with a distinct code when it stopped
   early would be the first.

2. **One inventory across both kinds of flow.** flowforger and `pac` see only flows with a
   Dataverse row. Most MCP servers see only what the flow API returns for the caller. The Wals-pro
   CLI lists through Dataverse and reaches other flows only when given an id. Nobody
   reports, for one environment, which flows are solution-aware, which are not, and which appear
   on one surface and not the other.

3. **Resolving an environment without guessing.** Twenty Microsoft issues came from deriving a host
   from a GUID. A CLI should discover, per environment, which surfaces answer and which Dataverse
   instance belongs to it, show that in `doctor`, and never construct a host it has not been told
   about.

4. **Run forensics as data.** Deep run history exists in flowforger, FlowAgent and the two closed
   products, in every case shaped for a model or a debugger. No tool gives a shell user: runs
   filtered by status and time, paged to the end; the actions of a run in execution order; inputs
   and outputs fetched from content links without a token and with the status checked; loop
   repetitions; trigger histories when there are no runs; and a stable JSON or CSV output. The
   retention limit (about 28 days according to one README) makes a faithful exporter useful by
   itself.

5. **Honest states.** flowforger reports a missing action as `Skipped` and a missing trigger status
   as `Succeeded`. kaael1 substitutes cached or scraped data on error. civala drops the service's
   error body. A CLI that keeps "unknown" apart from "absent", and "refused" apart from "expired",
   would be more trustworthy than any of them.

6. **Faithful export of a definition.** Nothing exports a flow in a form that is known to be
   byte-stable and suitable for `git diff`: definition, connection references, state, owners and
   the identifiers on both surfaces, with a stated shape (runtime or design). The Wals-pro CLI's
   `pull`, `diff` and `verify` come nearest: sorted JSON of the definition and connection
   references, for one flow at a time, without owners, and with any secret a maker typed into an
   action left in place (its issue #1).

7. **Sign-in that an administrator can approve.** Three servers borrow a Microsoft client id; one
   takes tokens from the browser; four keep tokens in plaintext files. Only rcb0727's closed server
   and flowforger's CLI use the OS credential store. A CLI with its own registration, the least
   scopes that work (`Flows.Read.All` and `Activity.Read.All` are the names to test), a per-command
   statement of what it needs, and keychain storage has no open-source equal here.

8. **Writes that cannot lose a connection reference.** If writes come at all, the record says what
   they need: read both shapes; refuse a write that would drop `connectionReferences`; use a real
   ETag where Dataverse enforces one; validate with `checkFlowErrors` first; send once and never
   retry; read back; and report an unknown outcome as unknown. FlowAgent approaches this, and
   it still retries writes and has six issues in this class. The Wals-pro CLI has the backup, the
   merge, the single send and the read-back, but no ETag, no validation call and no confirmation.

9. **Sovereign clouds and regions.** Only FlowAgent and the Terraform provider carry a table of
   government hosts, and FlowAgent's issue on GCC High is still open.

10. **Cross-platform admin reads.** The first-party admin cmdlets need Windows PowerShell 5. The
    `pac` flow commands are preview and admin-only. A single binary for macOS and Linux that lists
    flows, owners and deleted flows as an administrator is missing.

11. **No telemetry, no third party.** Microsoft's plugin sends tenant and user ids by default; Flow
    Studio routes everything through its own service.

12. **A single binary with its own sign-in.** The two tools nearest in spirit, FlowAgent and the
    Wals-pro CLI, both need the Azure CLI installed and act as whichever account it currently holds.
    The Wals-pro pull request shows where that leads: a token for the wrong tenant's identity.
    Showing which account and tenant a command will act as, before it acts, is missing everywhere
    except FlowAgent's `whoami`.

13. **Secrets in what is exported.** No tool scans or marks literal secrets in a definition before
    writing it to disk. A read-first CLI whose main product is exported definitions should at least
    warn.

## 11. Which repositories deserve deeper study

The brief asked for two or three; four are listed because the fourth is two files.

1. **microsoft/power-platform-skills, `plugins/power-automate/server/mcp.mjs`.** It is the largest
   single record of how the service behaves, written by its owner: the host derivation and its
   fallback, the Dataverse write path with ETag, the trigger rules, the sovereign hosts and the
   error codes. Its 45 issues are a ready-made regression list. Read the bundle with its issues
   side by side; the module markers make it navigable.

2. **tomdam/flowforger.** The best open, readable implementation of the Dataverse surface and of
   deep run history, with about two thousand tests, a careful token cache and a sensible command
   shape (`pull`, `diff`, `push`, `runs`, `run-show`). Its `flow-api.ts`, `cloud-trace.ts`,
   `dataverse-sdk` and `token-cache.ts` are each a few hundred lines. Its mistakes (no Dataverse
   paging, `If-Match: *`, invented statuses) are as instructive as its design.

3. **Wals-pro/claude-power-automate, `src/power_automate_cli/cli.py`.** The closest thing in shape
   to the planned CLI, and short enough to read in an hour. Its value is the command design
   (`pull`, `diff`, `verify`, `deploy` with a no-op, a backup and a checked read-back), its merge
   into the existing `clientdata`, and its use of the documented tenant-level Power Platform API
   routes for environments and run lists, which no other open tool uses. Each of those routes is an
   assumption to test first.

4. **rcb0727/powerplatform-mcp-docs, `CHANGELOG.md`, together with
   civala-ai's `docs/api-notes.md`.** Neither has source worth reading, but the two files are logs
   of routes tried against live tenants: page caps, routes that answer 404, run-id format, export
   in two steps, the scope names that worked. They are the cheapest way to draw up the list of
   assumptions a new CLI must test first.

After those, read `src/m365/flow` in CLI for Microsoft 365 for the admin routes.

## 12. Not verified

- **No service behaviour was observed.** Every statement about what the service does comes from
  code, a changelog, an issue or a documentation page.
- The source facts were gathered in several parallel reading passes. A sample was re-read
  afterwards (the FlowAgent client id, host derivation and retry loop; the adbertram `api-version`
  gap; the CLI for Microsoft 365 audience mapping; the desktop-only nature of diogotoporcov's
  server). The remaining line references were not individually re-checked.
- Line numbers in `server/mcp.mjs` are positions in a generated bundle.
- That `9cee029c-6210-4654-90bb-17e6e9d36617` is the Power Platform CLI's client id, and that
  `51f81489-12ee-4a9e-aaae-a2591f45987d` is the Dynamics documentation sample, are from memory, not
  from a page opened in this survey.
- The `pac` version that introduced the generated groups, and whether `pac power-automate` returns
  non-solution flows.
- Why the blog post gives `pac workflows-agent` 16 commands and the reference page lists 12.
- PnP PowerShell's flow cmdlets, the Power Platform SDK method names, and all three browser
  extensions were not opened beyond search results.
- Flow Studio's prices and the Microsoft APIs behind its service.
- Which host the PowerApps PowerShell modules call.
- The run-history retention period (28 days in one README; not found in Microsoft's documentation
  during this survey).
- karenrebecag's repository was pushed in November 2026; the clone is from August.
- The `gh search code` query for PowerShell hit GitHub's rate limit, and the search for the
  per-environment flow path returned nothing; other users of that surface may exist.
- OwnOptic/power-platform-mcp, prasadgd9022/power-automate-mcp and excelano/paxc were found by
  search and described from their READMEs only.
- Wals-pro/claude-power-automate was cloned after the first pass and its CLI source read in full.
  Its eight skill files were not read for service claims. Whether its
  `workflowsagent/…/aiFlows/…/runs/{run}/actions` route serves ordinary cloud flows was not
  established; Microsoft's reference describes that namespace as data-subject requests for "M365
  Copilot workflows".
