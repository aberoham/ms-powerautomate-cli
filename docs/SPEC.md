# `ms-powerautomate-cli` (`pauto`): specification and implementation plan

Status: draft 0.2, 2026-12-28. Revised after two independent reviews of draft 0.1 (section 13).
Nothing is built. Nothing here has been seen on a live tenant, so **no claim about the service is
Observed**.

Target repository: `github.com/aberoham/ms-powerautomate-cli`, MIT licence. Binary: `pauto`, a working
name (section 12.1, D1). Sibling of `ms-spo-cli` (`spo`), `ms-entra-cli` (`entra`),
`ms-purview-cli` (`purview`) and `ms-teams-cli` (`teams`).

**Version 1 is read-only.** It sends no request that changes a tenant. Section 7 is the contract a
write must meet before one is added, after version 1.

**Evidence labels.** Every claim about the service carries one of these, as in `spo`:

| Label | Meaning |
|---|---|
| **Observed** | Seen in a live call and recorded in `docs/api-notes.md`. None yet |
| **Docs** | Microsoft documentation |
| **Community** | Another project's source, issue tracker or documentation |
| **Derived** | Inferred from the above |
| **Assumption** | Not checked. Section 12 says which check settles it |

A label says where a claim came from. It does not say the claim was verified: a documented
operation can still rest on an unverified reading of how it behaves. Anything the design *depends
on* is listed in section 12.2 with the question that settles it, whatever its label.

**Issue references.** `m365#N` is pnp/cli-microsoft365 (read at `e824287b9`). `tf#N` is
microsoft/terraform-provider-power-platform (`2f60a6e16`). `pp#N` is microsoft/power-platform-skills,
whose Power Automate plug-in is called FlowAgent below. `sc#N` is
microsoft/PowerPlatform-DataverseServiceClient. `rcb#N`, `civ#N` and `wals#N` are
rcb0727/powerplatform-mcp-docs, civala-ai/power-automate-mcp-server and
Wals-pro/claude-power-automate. `R-NN` is a rule in section 9.

**Supporting research**, with sources for the facts used here:
[platform](research/power-automate-platform.md), [prior art](research/prior-art.md),
[Dataverse for flows](research/dataverse-for-flows.md),
[cli-microsoft365 flow bugs](research/cli-microsoft365-flow-bugs.md) (59 issues) and
[Terraform provider bugs](research/terraform-provider-power-platform-bugs.md) (170 issues).

---

## 1. Purpose, audience, non-goals

### 1.1 Purpose

`pauto` inspects Power Automate cloud flows from a terminal, for people and for agents. It must be
useful to whoever is signed in, and it must say plainly what that identity can and cannot see.

It answers three kinds of question, in this order of priority:

1. **What can I do here?** Identity, the hosts that accept it, the environments it can reach
   (`doctor`).
2. **What is there?** Environments, flows of both kinds, their definitions, connections, owners.
3. **What happened?** Runs, the actions of a run, what each received and returned, trigger history.

A fourth, **change it**, comes after version 1, one planned and approved write at a time.

### 1.2 Personas

| Persona | Typical situation |
|---|---|
| **Maker** | Owns or co-owns some flows in the default environment. Most are not in a solution |
| **Solution developer** | Works in a development environment with Dataverse; flows live in solutions |
| **Dataverse System Administrator** | A security role in one environment's Dataverse. Reads every `workflow` row there |
| **Power Platform administrator** | Tenant role. Reaches every environment through the administrative routes, which exist for some operations and not for others |
| **App, management application** | A service principal registered as a management app: tenant administration with no finer grain (Docs) |
| **App, application user** | A service principal with a security role in one environment's Dataverse |

A real account is often a mixture. The tool never infers a persona from a role name. It reports
capabilities one by one (section 6).

### 1.3 Non-goals

- **Any write, in version 1.**
- **Writing flows**, ever. No designer, no DSL, no action-level editing. FlowAgent and `flowforger`
  do that.
- **Creating flows, importing solutions, creating connections, starting or resubmitting a flow.**
  A create cannot be retried safely, an import changes every component in a package, an OAuth
  connection needs a consent page, and a started run does real work that cannot be undone.
- **Desktop flows**, machines and machine groups. Another API family (Docs).
- **Copilot Studio and agent flows.** They share the `workflow` table (`modernflowtype` 1 and 2,
  Docs), so they are listed and marked, and nothing more.
- **Approvals, DLP policy, environment lifecycle, Power Apps.**
- **A general Dataverse client.** Dataverse is reached for the handful of tables flows need.
- **A generated command for every API.**
- **National clouds** in version 1 (section 5.2).
- **Borrowed sign-ins.** No Microsoft first-party client id, no token taken from `az`, `pac` or a
  browser. Three surveyed tools borrow an id, and one that reuses the Azure CLI's session returned
  a token for the wrong tenant's account (wals PR 2).
- **Telemetry.** None, ever. Microsoft's plug-in writes tenant and user ids by default.

---

## 2. Background

### 2.1 Why the API looks like this

| When | What happened | What it left behind |
|---|---|---|
| 2016 | Microsoft Flow, built on the Azure Logic Apps engine | The workflow definition language, `api-version=2016-11-01`, the resource provider name `Microsoft.ProcessSimple` |
| 2016 on | Calls went through Azure Resource Manager | Clients that still ask for an ARM token (cli-microsoft365 does today) |
| 2019 | Renamed Power Automate; flows could live in Common Data Service solutions | Two kinds of flow. A solution flow is a row in the `workflow` table |
| 2020 | Common Data Service renamed Dataverse | `crm.dynamics.com` hosts for a product no longer called CRM |
| 2023-12 | "Calling Power Automate through ARM is no longer supported", tenant by tenant (Community, m365#5715) | `api.flow.microsoft.com` as the host every client uses |
| 2024-06 | Admin flow list v1 withdrawn region by region (Community, m365#6096) | A v2 list that returns less |
| 2025-06 | Power Platform API gained three documented flow reads (Docs) | The only supported, versioned flow API. Read-only |
| 2026 | FlowAgent ships, calling a per-environment host that Learn does not document | Twenty issues from deriving that host from an environment id |

Nothing was replaced; each layer was added to the last. One flow can be reached through the flow
service, Dataverse and the Power Platform API, each with its own host, token, identifier, paging
and error format. **Most defects in existing clients sit at the joins**, and this design
concentrates there.

**The central fact.** Microsoft documents three flow reads on `api.powerplatform.com` and the
Dataverse `workflow` table for solution flows. Flows outside solutions, action inputs and outputs,
trigger history and the co-owner and run-only roles as the portal shows them are reachable only on
`api.flow.microsoft.com`, of which Microsoft says: "Customers can use the unsupported APIs at
`api.flow.microsoft.com` at their own risk" (Docs). Microsoft's own plug-in uses that surface for
nearly everything (Community). `pauto` uses it too, says so in its output, and keeps a supported
route wherever one exists.

### 2.2 Prior art

| Tool | Strength | Why not just use it |
|---|---|---|
| CLI for Microsoft 365, `flow` commands | Pages every list; has admin forms; active | Delegated and public cloud only. Asks for an ARM token. Retries writes without limit. `flow set` patches with no prior read. 14 of 59 defect reports are a wrong host, audience or version |
| `pac power-automate` (preview) | Microsoft's, versioned | Three read-only admin commands over the three documented reads |
| PowerApps administration PowerShell | Widest admin coverage | Windows PowerShell 5 only (Docs). No run history |
| FlowAgent (microsoft/power-platform-skills) | Broadest; ETag binding, backups, read-back | A server for AI agents, not a CLI. Needs Node and `az login`. Stops at five pages with a debug line. Telemetry on by default |
| `flowforger` | Best open Dataverse client for flows, about 2,000 tests | An authoring tool. Sees only flows with a Dataverse row |
| Wals-pro/claude-power-automate | `pull`, `diff`, `verify`, `deploy` with backup and read-back | Beta helper for an agent. Acts as whatever account `az` holds. Run lists unpaged. No ETag |
| Eight open servers for agents | Many routes tried on live tenants | Write first. Eight of nine return page one as the whole. Borrowed client ids, plain-text tokens |

Two findings shape the design:

- **Endpoints are withdrawn tenant by tenant.** Three withdrawals in three years, each
  unreproducible by maintainers for weeks (m365#3207, #5715, #6096). A route here is data with a
  label and a date, and an error names the route.
- **A host built from an identifier is the largest single cause of failure** in Microsoft's own
  tool: 20 of its 45 flow issues (pp#254 and others). `pauto` never builds a host from an id.

---

## 3. Command reference

### 3.1 Global flags

With the prefix `PAUTO_` for the matching variable: `--json`, `--results-only`, `--plain`,
`--select`, `--account`, `--env`, `--limit N`, `--page-size N`, `--verbose`, `--timeout`,
`--no-input`, `--trace DIR`, `--wrap-untrusted`, `--ca-bundle FILE`, `--force` (overwrite a local
file only), `--version`, `--help`.

Version 1 has no `--yes`, `--dry-run`, `--expect-digest` or `--no-write`, because it has nothing to
approve. They arrive with the first write (section 7).

`PAUTO_CONFIG_DIR` moves the configuration. **No variable or flag changes a fixed endpoint.** One
flag, `--dataverse-org URL`, names a Dataverse organisation for a sign-in that cannot discover it;
section 5.3 says what that is allowed to do.

**The environment** is a positional argument or `--env`. `env default <env>` stores one for
reads. Human output opens by naming the environment a command read.

### 3.2 Command classes

| Class | Network | Changes |
|---|---|---|
| **local** | none | local files only |
| **auth** | identity platform | local credentials |
| **read** | `GET`, plus the listed read-only `POST`s of section 4.4 | nothing in the tenant |

### 3.3 Exit codes and the result envelope

| Code | Meaning |
|---|---|
| 0 | Success within the scope the output states |
| 1 | Failure, including argument errors and refusals. Nothing useful was read |
| 4 | Finished, but incomplete, lossy or unresolved. The output is printed whole with `outcome` |
| 130 | Interrupted |

Codes 3 and 5 of the siblings are reserved for writes and waits and are unused in version 1.

JSON is one envelope:

```json
{
  "results": [],
  "count": 0,
  "outcome": {
    "complete": true,
    "limited": false,
    "lossy": false,
    "unresolved": 0,
    "flows_confirmed": 0,
    "reasons": [],
    "sources": {
      "flow-service":       {"status": "read", "pages": 1, "items": 0, "covers": "flows you own or that are shared with you"},
      "dataverse":          {"status": "not-applicable", "reason": "no-database"},
      "power-platform-api": {"status": "not-requested"}
    }
  }
}
```

- A source's `status` is `read`, `failed`, `stopped-early`, `not-applicable` (the environment has no
  database), `not-consented` (this sign-in was never given that resource) or `not-requested`.
- `covers` says what that source can contain for this caller. **No list claims to be every flow in
  an environment** except `admin flow list`, and that one says what its route omits.
- Errors are `{"error": {"code", "status", "message", "route", "request_ids"}}`.
- `--results-only` prints `results` alone on standard output. It cannot hide an outcome: when the
  exit code is 4 the `outcome` goes to standard error (R-36).
- An empty list is `[]`, never silence (m365#5646). Output mode never changes what a command does
  (m365#5583). Columns are a view; JSON is the data, with nothing copied to a second place.
- Times are UTC, RFC 3339. `--since` is inclusive and `--until` exclusive. An unknown status or
  state is kept as the service sent it, beside `unknown`.

**When the exit code is 4, and when it is not** (R-14, R-15, R-26):

| Situation | Exit | `outcome` |
|---|---|---|
| Every requested source read to its end | 0 | `complete: true` |
| The environment has no Dataverse database | 0 | Dataverse `not-applicable`; the header says solution data does not exist there |
| A resource this sign-in was never given | 0 | `not-consented`, and the header of every list says what is therefore absent |
| `--limit N` stopped the list | 0 | `limited: true` |
| One requested source failed, another answered | 4 | the survivor's rows, the failure, `complete: false` |
| A source stopped after some pages | 4 | the rows read, `stopped-early` |
| Every requested source failed before any row | 1 | the errors |
| A combined inventory holds rows it could not match across surfaces | 4 | `unresolved: n` |
| A run list from the Dataverse copy or the Power Platform API | 4 | `lossy: true`, unless `--accept-lossy` |
| `--since` is earlier than the source keeps | 4 | reason `beyond-retention` |
| A name matched while a list was incomplete | 1 | refused: the match cannot be called unique |

### 3.4 Naming a target

- `<env>`: an environment id or an exact display name. An id is an **opaque string**: the default
  environment's is `Default-<guid>`, not a GUID (Community, m365#7678). Several matches are an
  error listing ids.
- `<flow>`: a typed reference, a bare id, an exact display name, or a pasted portal address.

  | Form | Looked up as |
  |---|---|
  | `service:<id>` | the flow-service name |
  | `workflow:<id>` | Dataverse `workflowid` |
  | `unique:<id>`, `resource:<id>` | Dataverse `workflowidunique`, `resourceid` |
  | a bare id | the flow-service name on the flow service, and `workflowid` on Dataverse, each on its own surface and never crossed |
  | a portal address | its environment id and flow id, the latter as a bare id |

  A bare id found on both surfaces, in two records that no stated link joins, is an error that
  shows both (R-18). Names are not unique (Community), so two matches are an error listing both,
  never "first wins".
- `<run>`: an opaque string. Run ids are about 33 upper-case letters and digits, not GUIDs
  (Community, rcb#7).
- An empty value is refused before sign-in.
- GUIDs are parsed as 8-4-4-4-12 hexadecimal and nothing stricter (m365#7678).
- **Every identifier is percent-encoded once**, when a request is built, as a path segment or a
  query value. A value containing `/`, `?`, `#` or `..` cannot change the path. Tests assert the
  exact outgoing address.

### 3.5 Commands

"Surface" is where the request goes: **F** the flow service, **D** Dataverse, **P** the Power
Platform API, **A** the Power Apps API, **C** a content link, which carries no token. "From" is
the phase in section 11.

#### Identity

| Command | Class | Surface | From |
|---|---|---|---|
| `version` | local | | 0 |
| `auth login --client-id ID --tenant-id ID [--resources LIST] [--access read\|admin-read] [--device-code] [--dataverse-org URL]` | auth | | 1 |
| `auth add-resource NAME`, `auth refresh`, `auth status`, `auth list`, `auth default <email>`, `auth logout` | auth/local | | 1 |
| `doctor`, `doctor --env <env>`, `doctor --for "<command>"` | read | F, P, D | 1 |

#### Looking

| Command | Class | Surface | From |
|---|---|---|---|
| `env list`, `env get <env>`, `env default [<env>]` | read, local | P, else F | 1 |
| `flow list <env> [--source service\|dataverse\|ppapi\|all] [--state on\|off\|suspended]` | read | F, D, P | 1 |
| `flow get <env> <flow>` (state, ids, owner, trigger kind, why it is off) | read | F, D | 1 |
| `flow definition <env> <flow> --out FILE [--raw]` | read | D, else F | 1 |
| `flow diff <env> <flow> FILE` | read | D, else F | 1 |
| `run list <env> <flow> [--source service\|dataverse\|ppapi] [--status S] [--since T] [--until T] [--accept-lossy]` | read | F, D, P | 2 |
| `run get <env> <flow> <run>` | read | F | 2 |
| `run actions <env> <flow> <run> [--repetitions ACTION]` | read | F | 2 |
| `run content <env> <flow> <run> <action> [--repetition N] --input\|--output --out FILE` | read | F, C | 2 |
| `trigger list <env> <flow>`, `trigger history <env> <flow> <trigger>` | read | F | 2 |
| `solution list <env>`, `solution flows <env> <solution>` | read | D | 3 |
| `connref list <env>`, `envvar list <env> [--show-values]` | read | D | 3 |
| `connection list <env>` | read | P, else A | 3 |
| `flow connections <env> <flow>` (references, and whether each is bound and healthy) | read | F, D, P or A | 3 |
| `flow owners <env> <flow>` | read | F, D | 3 |

**`flow list`.** The default source is `service` when this sign-in has the flow service, and
`dataverse` otherwise. The header and `outcome.sources` say which kind of flow the chosen source
cannot contain. `--source all` reads every source the sign-in has and joins them (section 8); it is
built last in phase 1, after the live session has shown how the join can be made (Q7, Q12). `--state`
matches a flow whose state on **any** source it was read from is the one asked for.

**The flow service list is more than one request** (Community; Assumption, Q7b). A plain list omits
solution flows unless `include=includeSolutionCloudFlows` is sent (m365#2585), and personal and
shared flows have been read as two filtered queries whose results were once merged wrongly
(m365#6171). `flow list --source service` sends the personal and the shared query, each with the
inclusion flag, tracks each to its end separately, and removes duplicates by flow-service name. If
the live session shows that one unfiltered request returns the same set, it becomes one request.

**`run list`** reads the flow service by default. Microsoft calls the run history in the portal
"transactional" and "lossless" (Docs); that the flow-service endpoint is that same view is an
Assumption (Q16b). The service keeps runs 30 days from their start (Docs), and every list states
the window, so that an empty list is not read as "it never ran".

`--source dataverse` reads the Dataverse `flowrun` copy, and `--source ppapi` the documented flow
runs route, which is believed to read the same table (Derived). They exist for a sign-in without
the flow service. Microsoft says of that copy that it "isn't 100 percent lossless", that it holds
28 days by default, and that "the lack of signals doesn't mean that the data set is complete"
(Docs). Rows are not shared with co-owners, so a co-owner may see none for a flow they co-own, and
a role with wider read rights sees more (Docs for the first half). **Such a list always exits 4**
with `lossy: true`, with the retention setting and any ingestion gaps recorded in `flowevents`
when those can be read. `--accept-lossy` is the caller's statement that they know, and turns that
one reason into exit 0.

**`run actions`** returns actions in the order they started, with the service's own order kept in
`--json`. One surveyed tool found failed actions returned alphabetically, and a container reporting
`ActionFailed` for a failure inside it (Community). When a run list is empty, the message points to
`trigger history`, where a trigger that never fired shows.

**`flow definition`** needs `--out`, because a definition can hold what a maker typed into an
action. It writes a versioned envelope (section 4.9) and **warns**, on a best effort, when a value
looks like a secret (section 7.5). It removes nothing. `flow diff` compares a saved envelope with
the flow as it is now and prints what differs, by JSON path, without printing values unless
`--show-values` is given.

#### Administration

Everything that uses an administrative route lives under `admin`, so the route and the role are
visible in the command. No other command falls back to an admin route (m365#3709: the service has
an admin form for some calls and not for others).

| Command | Class | Surface | From |
|---|---|---|---|
| `admin flow list <env> [--deleted] [--details]` | read | F (v2) | 4 |
| `admin flow get <env> <flow>`, `admin flow owners <env> <flow>` | read | F | 4 |
| `admin flow uses <env> --connector NAME` (which flows call a connector) | read | P | 4 |
| `admin run list <env> <flow>` | read | F | 4 |

The v2 admin list returns less than a maker's list: Microsoft's connector reference says "only the
identifying information", without the definition (Docs for the connector; Community for the route).
`admin flow list` says what it left out. `--details` reads each flow in turn, after printing how
many requests that is.

**Not in version 1:** any write; the trigger address (`listCallbackUrl` returns a credential); the
flow checker, which is a `POST` of a definition; the tenant inventory query.

---

## 4. Architecture

### 4.1 Which sibling to follow

**`spo` is the template**, and through it `purview`. `spo` already has what this tool needs most:
several hosts with a token each, a route list that owns the host, reads that are `POST`s, and a
completeness type. Three things are new here: one of the hosts is unsupported, one host differs
per environment and has to be discovered and bound, and one object lives on two surfaces under
different identifiers.

### 4.2 Crate layout

The layout once every read phase is built. Each file arrives with its first use.

```text
src/
  main.rs, lib.rs, cli.rs     as spo: execute() and execute_with(Env) -> Outcome
  env.rs                      endpoints, store, clock, streams, browser, interrupt
  auth.rs  token.rs           browser and device code; TokenProvider keyed by Resource
  cloud.rs                    the cloud table: authority, hosts, audiences. The only source of origins
  secrets.rs config.rs origin.rs redact.rs trace.rs output.rs
  error.rs                    the error classifier (section 4.6)
  ids.rs                      EnvironmentId, FlowRef, RunId, OrgBinding
  odata.rs                    ODataLiteral, ODataExpr
  capability.rs               Need, Capability, have/missing/unknown (section 6)
  routes.rs                   ReadRoute, ReadPost: every request the tool can send
  paging.rs                   one loop, one strategy per surface (section 4.8)
  http.rs                     the one transport: origin check, retry, bounds, tracing
  files.rs                    the one way a file is written (section 7.5)
  surface/
    flow.rs                   api.flow.microsoft.com, maker and admin forms
    dataverse.rs              the org host: workflows, flowruns, solutions, references, variables
    ppapi.rs                  api.powerplatform.com
    powerapps.rs              connections, only if needed
  model/  wire.rs definition.rs inventory.rs
  commands/                   one file per noun; doctor.rs
contrib/                      create-pauto-app.sh, install.sh, fetch-research.sh
tests/                        cli.rs, flows/, regressions.rs, routes.rs, fixtures/, support/, fixture_lint.rs
```

**Reuse.** Copy `origin`, `redact`, `trace`, `env`, `secrets`, `config`, `output`, `odata` and the
test support from `spo` nearly unchanged. Copy `auth`, `token`, `http` and `capability` and adapt
them. Record this in `NOTICE`. No shared crate yet, for the reason `spo` gives. `safety.rs` is not
copied until a write exists.

**One manifest.** The commands, their `Need`s, their routes and the rule each test protects are
declared once and checked against each other by a test, so that a command cannot exist without a
phase, a route without a command, or a rule without a test (the draft 0.1 of this document had all
three faults).

### 4.3 Requests can only come from a list

`routes.rs` holds every method and path as enum variants. A test asserts that the set holds no
method but `GET` and the listed `ReadPost`s, and another scans the source for HTTP calls made
outside `http.rs` and for host or api-version literals outside `cloud.rs` and `routes.rs`
(m365#6297: two ARM addresses written out in a command were missed by a host move for nine months).

**A route is one row of data** (R-05, R-06):

| Field | Example |
|---|---|
| Resource | `FlowService` |
| Path template | `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs` |
| API version | `2016-11-01` |
| Form | maker, or admin (`/scopes/admin/`). A route has an admin form only if the service does |
| Caller kinds accepted | delegated; app-only; app-only as a management app |
| Paging strategy | one of section 4.8's |
| Page size | the parameter and the largest value known to be accepted |
| Empty answer | whether 204 means an empty list on this route |
| Support | supported, or unsupported |
| Evidence | Observed, Docs, Community or Assumption, with the date of the last check |

`--verbose` prints the row a request used. An error names the route, so that "Microsoft may have
withdrawn this" can be said with the facts a maintainer needs.

### 4.4 Two request kinds

| Kind | Examples | Retry |
|---|---|---|
| `ReadRoute` | any `GET` | yes |
| `ReadPost` | none in version 1 | |

A `ReadPost` variant builds its own fixed, typed body. None takes an address, an action name or
JSON from the caller. A variant is added with the command that needs it and with evidence that the
call changes nothing and may be repeated. The flow checker does not qualify yet: it sends a
definition to the service, and nothing read shows what the service does with it.

### 4.5 Transport rules

- **Origins.** A request goes only to an origin that `cloud.rs` allows: `https`, port 443, no
  credentials in the address. Redirects are disabled. The fixed hosts are exact. A Dataverse host
  comes from an `OrgBinding` (section 5.3) and must also match a suffix of the cloud table **on a
  dot boundary**. Microsoft's .NET client tests with a substring match (`Utils.cs:259-281`,
  Community), which `crm.dynamics.com.example.net` passes.
- **No host is built from an identifier** (R-07). Not the per-environment Power Platform host that
  FlowAgent derives, and not `{id}.crm.dynamics.com` (rcb#6). If the per-environment host becomes
  necessary, it is read from the environment record and checked like a Dataverse host (Q9).
- **Content links carry no token.** An action's `inputsLink` and `outputsLink` are signed
  addresses. Sending `Authorization` with one fails with
  `DirectApiRequestHasMoreThanOneAuthorization` (Community). Which hosts serve them is not known:
  one reported form is `{env}.environment.api.powerplatformusercontent.com` (rcb#12), and others
  may exist. **The allow-list is written from what the live session finds (Q11), not before**, and
  a link on any other host is refused and named. The fetch is `https`, port 443, no redirect, with
  a size limit and a timeout. The links are **secrets**: registered with the redactor, never
  printed or traced.
- **Retries.** Three attempts on connection errors, 429, 502, 503 and 504, honouring `Retry-After`
  in both forms up to 60 s, otherwise exponential back-off with jitter. The wait can be
  interrupted. Never without a limit (m365 `request.ts:202`; tf#1246: 401 retried for ever;
  sc#511). While one request to a host waits out a `Retry-After`, no other request goes to that
  host.
- **Reads are sequential by default.** A command that makes one request per flow or per action
  says how many before it starts.
- **Headers.** `User-Agent: ms-powerautomate-cli/<version>`. A fresh `x-ms-client-request-id` on
  every request. The service's own ids (`x-ms-request-id`, `x-ms-service-request-id`,
  `x-ms-correlation-id`, `traceparent`, whichever came back) are kept and printed with every
  error. Dataverse requests send `OData-Version: 4.0` and `OData-MaxVersion: 4.0`, and do not ask
  for every annotation.
- **Limits.** 8 MiB per JSON body. A definition and an action's content may be larger and are
  streamed to a file (pp#302: a definition cut at a fixed size). Every request has a timeout.
- **TLS and proxies.** One HTTP client. System trust store plus `--ca-bundle`. No flag disables
  verification.
- **Check status, then content type, then parse** (R-13). A sign-in or proxy page with HTTP 200 is
  an error. It does not quote the page.

### 4.6 Errors

The classifier is keyed by **route, HTTP status, structured error code and authentication
challenge**, in that order of precedence. It **never uses message text**: users and tenants are
localised, and three of the surveyed clients decide on English substrings. The service's message is
shown, sanitised, as a supplement. What the classifier does not recognise stays `Unknown`, with the
status, the code and the request ids.

**Every part of an error body is optional** (R-12). The flow service has sent
`{"error": "<string>"}` where an object was expected (m365#5715). Dataverse documents that
`error.code` "is frequently empty", and a 401 can have no body or a page of HTML (Docs). The
Power Platform API documents no body for 401, 403 or 500.

| Error | Recognised by | Message must say | Evidence |
|---|---|---|---|
| `NotFoundOrHidden` | 404 | missing, **or** hidden from this identity, **or** not on this surface | Derived |
| `NoDataverse` | the environment record shows no database; or a 404 from a Power Platform API flow read **for an environment already resolved** | this environment has no Dataverse database | Docs |
| `AccessDenied` | 403 | the identity, the host, and the likely causes of section 6.4 | |
| `PrivilegeDenied` | Dataverse 403 | the service's own message, which names the missing privilege | Docs |
| `NotAnOwner` | code `ConnectionAuthorizationFailed` on a management call | you are not an owner of this flow or cannot use its connections | Community (m365#2449); Microsoft lists the code for runs, Q6 |
| `EndpointWithdrawn` | code `ArmEndpointDeprecatedForNewClients`, and codes added as they are observed | Microsoft may have withdrawn this route; the route row | Community |
| `Throttled` | 429; Dataverse `0x80072322`, `0x80072321`, `0x80072326` | how long was waited | Docs |
| `SolutionBusy` | 503 with `0x80071151` | another solution operation is running in this environment | Docs |
| `ConsentRequired` | `AADSTS65001` | which resource, and who can consent | Community |
| `ResourceNotOnRegistration` | `AADSTS650057` | the app registration lacks a permission on that resource | Community (rcb#4) |
| `ResourceNotInTenant` | `AADSTS650052` | the tenant has no service principal for that resource; the command that creates one | Community (rcb#13) |
| `ClaimsChallenge` | 401 or 403 with a claims challenge | Conditional Access wants a new sign-in | |

Two things are decided before a request and not from an answer:

- **The caller kind.** Each route declares the kinds it accepts, and the token about to be sent is
  checked first (R-04). The service's own answer to an app-only token on a delegated route is a
  sentence about a missing header (m365#1048), which this tool does not parse.
- **The environment.** A command resolves its environment first, and "environment not found" comes
  from that step. The service has answered a wrong environment name and a wrong cloud with the
  same sentence about not being permitted to make flows (m365#4165, #2795). A lookup that failed is
  not proof the environment is absent.

### 4.7 Identifiers and literals

- `EnvironmentId`, `RunId` and connection names are opaque strings. Nothing validates them as GUIDs.
- `FlowRef` records **which** identifier it holds: the flow-service name, `workflowid`,
  `workflowidunique` or `resourceid` (section 8). A function that needs one kind cannot be given
  another, and an identity is always scoped to a tenant and an environment.
- `ODataLiteral` (a value) and `ODataExpr` (a filter the user wrote) are different types. A quote
  in a value is doubled in one place (m365#4011; sc#231). Dataverse keys are built in one place.
- A name or an id from the service never becomes a file name. Every command that writes a file
  takes `--out`, decided before the first request (m365#3404, #6215).

### 4.8 Paging and completeness

One loop holds the budget, the page ceiling, the repeated-link check and the completeness report
(R-14). **How a next page is asked for is a strategy chosen by the route**, because the surfaces
disagree:

| Surface | Strategy | Rules |
|---|---|---|
| Dataverse | follow `@odata.nextLink` | The link is sent **unchanged**; Microsoft says not to alter it or add options (Docs). Its host must be the bound organisation's (either of its two host forms, Q4) and its path the same entity set. `Prefer: odata.maxpagesize` is sent on every page. **`$top` is never sent with it**: with both, `$top` is ignored (Docs). `--limit` is applied by the tool. `$orderby` ends in the key |
| Flow service | follow `nextLink` | **Same origin and same collection, or stop.** The query is sent as received, never re-encoded. A link that names another host ends the list with exit 4 and says so |
| Power Platform API | per route | `$top` and `$skip` where documented (environments), a continuation token where documented, and `nextLink` if one appears. Microsoft lists "paging is introduced to existing collections" as a non-breaking change (Docs), so a route documented as unpaged is still read by the loop |

The flow service has answered with a `nextLink` on a regional host with a port,
`emea.api.flow.microsoft.com:11777`, for which no token can be had (m365#1114, in 2019).
cli-microsoft365 rewrote the host, later dropped the rewrite, and now follows any host. Nobody has
tested what the service does today. This tool neither rewrites nor follows: it stops, and Q10
decides whether one documented exception is needed.

- **Page size is per route.** The flow-service flows list is reported to refuse `$top` above 50
  with `InvalidTopInQueryString` (Community, rcb changelog), and an admin list of thousands of
  flows timed out at the gateway with no size and worked at 250 (m365#5697). `--page-size`
  overrides the route's value, and a gateway timeout says so.
- **204 is an empty list only on a route that says so.** The Power Platform API flow reads do
  (Docs).
- A count from the service is never trusted over the rows. Dataverse counts stop at 5,000, and at
  500 on the elastic `flowrun` table (Docs).
- `--verbose` prints pages and items read for each constituent request, so that "it returned 5 of
  many" can be reported with facts (m365#5981, never explained).
- A token that expires during a long list is refreshed and the same page asked for again.

### 4.9 Definitions

A definition is the thing people will keep and compare. Three formats, never mixed:

| Format | Made by | Holds |
|---|---|---|
| **raw** | `flow definition --raw` | The bytes of the service's answer, unchanged. From Dataverse that is a row whose `clientdata` is itself JSON in a string (Docs) |
| **envelope** | `flow definition` | `{"format": "pauto.flow/1", "read_at", "tenant", "environment", "source", "ids", "state", "definition", "connection_references", "other"}`, with `clientdata` decoded, keys sorted and indented, for `diff` |
| **backup** | a write, after version 1 | section 7 |

- **The envelope says where it came from**: the surface, the route and the identifiers. The two
  surfaces may store a flow in different shapes: FlowAgent's issues describe a runtime shape
  (`host.connectionName`, `authentication`) and a design shape (`host.connectionReferenceName`)
  (Community, pp#287, #346), while Microsoft's own Dataverse sample carries `authentication` and
  `host.connectionName` (Docs). Which is stored where is not settled (Q14). The tool records and
  never converts.
- **Unknown keys survive.** Keys of `clientdata` beside `definition` and `connectionReferences` go
  into `other`, untouched.
- **Duplicate keys, and a number that does not survive a round trip, are an error**, not silently
  resolved.
- **Never in a list.** A list never selects `clientdata`. `flowforger` selects it for every flow in
  one unpaged request (Community).

---

## 5. Authentication and configuration

### 5.1 App registration

The tool ships **no client id**. Each tenant registers its own single-tenant public client, as with
the siblings. `contrib/create-pauto-app.sh` does this with a dry run by default, and a one-page
request states the permissions and why, for a user to send to an administrator. Both are written
in phase 0, because the registration is worth starting before the code is ready.

| Resource | Application id | Delegated permissions | Label |
|---|---|---|---|
| Power Automate ("Microsoft Flow Service") | `7df0a125-d3be-4c96-aa54-591f83ff541c` | `Flows.Read.All`, `Activity.Read.All` | Community for the names: no Microsoft page lists them (Q1). Expect to need an administrator's consent |
| Power Platform API | `8578e004-a5c6-46e7-913e-12f58912df43` | `EnvironmentManagement.Environments.Read`, `PowerAutomate.Flows.Read`, `Connectivity.Connections.Read`, `Connectivity.Connectors.Read` | Docs |
| Dataverse ("Dynamics CRM") | `00000007-0000-0000-c000-000000000000` | `user_impersonation` | Docs for the permission; Community for the id |
| PowerApps Service | `475226c6-020e-4fb2-8a90-7a972cbfc1d4` | `User`. Deferred: added only if the live session shows `connection list` cannot be served by the Power Platform API | Docs |

The registration script asks for no write permission. `Flows.Manage.All` is not requested in
version 1.

### 5.2 Signing in

**One request to the identity platform can name the scopes of one resource only** (Derived from
the reviewers' knowledge of Entra; `AADSTS28000` otherwise). So sign-in is a sequence, and the
draft 0.1 of this document, which asked for several at once, could not have worked.

1. **Choose.** `--resources` names any of `flow-service`, `power-platform-api`, `dataverse`. The
   default is all three. `--access` is `read` or `admin-read`.
2. **Sign in once, interactively**, for the first chosen resource, plus `openid`, `profile` and
   `offline_access`. The browser with PKCE is the default and `--device-code` the alternative (D7).
3. **Redeem the refresh token silently for each other resource.** A resource that answers
   `ConsentRequired` gets one more interactive prompt if input is allowed, and is otherwise
   recorded.
4. **Verify each token with one read** on its own host. The same tenant and the same account
   object id must come back every time, or the sign-in fails.
5. **Record each resource** as `have`, `declined`, `not-on-registration`, `not-in-tenant`,
   `challenged` or `untried`. The sign-in succeeds when at least one resource is `have`, and says
   what the others mean for the commands.

**Dataverse is different**: its token is for one organisation's host, which is not known until an
environment is. At sign-in the tool does not ask for one unless `--dataverse-org` was given. The
first Dataverse command in an environment redeems the refresh token for that organisation, with
the same rules as step 3. A sign-in for Dataverse alone therefore needs `--dataverse-org`.

**Scopes depend on the grant** (Docs for Dataverse):

| Grant | Scope form |
|---|---|
| Browser or device code | Named delegated scopes of one resource, such as `{orgUrl}/user_impersonation`. Never `.default`: on an app holding scopes consented one by one it failed with `AADSTS650051` (Community) |
| Certificate, app-only (phase 5) | `{resource}/.default`, which is the only form the grant accepts. No refresh token and no user scopes |

- The authority is tenant-specific. `common` fails for the flow audience with `AADSTS50059`
  (Community, civ#6).
- The flow audience ends in a slash, and clients differ on `//Flows.Read.All` against
  `/Flows.Read.All`. The spelling is a field of the cloud table, settled by Q2, not a constant in
  code.
- A failed sign-in never looks like success. It carries the `AADSTS` code when the identity
  platform gave one, and otherwise says which step failed: the network, the browser, the store or
  an answer that could not be read (R-01).

**Three things a user must be told at sign-in.**

1. **Each resource is optional.** A tenant may consent to the two supported resources and refuse
   the flow service. The tool then works with solution flows and lossy run lists. A tenant may
   consent to the flow service alone, and the tool then sees the user's flows and no solutions.
2. **Dataverse has no read-only permission.** `user_impersonation` gives the tool everything the
   user's security roles allow in that environment (Docs).
3. **The access level is a setting of this tool, not a limit on the token.** `admin-read` adds no
   permission: an administrative route answers according to the caller's role. In version 1 the
   tool can send no write whatever the level. **It is not containment.** Anything running as the
   same user can read the same credential. To give an agent read-only access, give it a
   registration without write permissions and an account whose Dataverse role is read-only;
   `docs/auth.md` and `SKILL.md` say so.

### 5.3 Hosts, clouds and the Dataverse organisation

```rust
pub enum Resource { FlowService, PowerPlatformApi, PowerApps, Dataverse(OrgBinding) }
```

- Tokens are cached by cloud, authority, tenant, client, account object id, credential kind and
  resource, and for Dataverse by the organisation's exact host (R-03; sc#494: a cache keyed too
  coarsely served one tenant's token to another). A test asserts that no token is ever sent to
  another resource's host.
- A replaced refresh token is stored atomically, and two processes refreshing at once do not lose
  it. A failure on one resource leaves the others signed in. A store that cannot be read is an
  error of its own, not "not signed in".

**An `OrgBinding` ties a Dataverse organisation to an environment.** A suffix check shows that a
host is Microsoft's. It does not show whose organisation it is, or that it belongs to the
environment a command named, and one `workflowid` can exist in two environments (it is the id
"across all imports", Docs).

| How the binding was made | What it holds | What it allows |
|---|---|---|
| **Discovered** | tenant, environment id, the host from that environment's record, and the organisation id from `WhoAmI` on that host | everything |
| **Named** by `--dataverse-org`, and found in an environment record the caller can read | the same | everything |
| **Named**, and no environment record confirms it | tenant, host, organisation id; no environment | Dataverse commands only, with output headed "organisation, not tied to an environment". No join with the flow service (R-37) |

- The host comes from the environment record's `linkedEnvironmentMetadata`, read through the Power
  Platform API, else the flow service. That record may give two forms, `instanceUrl` and
  `instanceApiUrl` (Docs), and both are kept as hosts of the one organisation. Which fields a maker
  is given is Q4. The Power Platform API's environment list is marked preview (Docs); the BAP
  route is the documented alternative and would need the PowerApps resource.
- An environment with no database has no organisation, and every Dataverse command says so.

**The cloud table** has one row per cloud with separate columns for the sign-in authority, each
service host and each audience (m365#6093: GCC signs in at the public authority and uses its own
hosts). `auth login --cloud` accepts `public` alone in version 1. The other rows are written from
the research, each cell labelled, cells the research could not fill left empty, and the row
refused with a message that says it is unverified. **A GCC tenant cannot be told from a public one
at sign-in**, since both use the same authority; its first service call fails, and the error names
that possibility.

### 5.4 App-only (phase 5)

Three kinds of caller are allowed different things, and a 403 does not say which is missing
(tf#388, #969, #1328).

| Caller | Flow service | Power Platform API | Dataverse |
|---|---|---|---|
| Delegated user | yes | yes | by security role |
| Service principal, management application | Microsoft says of the administration cmdlets that flow ones work "where a license isn't required" (Docs). One author reports that an app cannot see personal flows (Community) | role assignment, in preview (Docs) | no, unless also an application user |
| Service principal, application user in the environment | no (Derived) | no (Derived) | by security role |

Phase 5 supports the third kind, because it is scoped to one environment:
`auth login --certificate PATH --client-id … --tenant-id … --dataverse-org URL`. PEM (PKCS#8) only;
the key's path is stored, not its contents; a key file others can read is refused; the
certificate's expiry is shown by `auth status`. **The tool never registers a management
application**, and `doctor` says what one is before a user makes one.

### 5.5 Storage and configuration

- Credentials live only in the operating system's store, one item per account and registration,
  with the access level and the per-resource record inside that item, not in `config.json`. The
  keyring service name is `pauto`. **There is no plain-file fallback.** Where no store is available
  (a headless Linux host), sign-in fails and says which package provides one (rcb#2, #5; D8).
- `config.json` holds no secret: accounts, the default account, a default environment per account,
  and a schema version. Modes 0600 and 0700, atomic writes. An account key is bound to one `tid`
  and `oid`.
- Precedence: a flag, then a `PAUTO_` variable, then the configuration.
- `auth logout` removes the credential and that account's defaults.

---

## 6. Capabilities: "what can I actually do?"

Built first, as in `spo`. We do not know which kind of account the first live machine will have,
nor which resources its tenant will consent to.

### 6.1 Rules of the permission model

1. **Delegated access is the intersection** of what the app was granted and what the user can do.
2. **A flow is visible to its owners.** An owner, a co-owner and a run-only user can each do
   different things (Docs). A flow outside a solution cannot change owner at all: "the owner is
   part of the flow identity" (Docs).
3. **Administration is per operation.** Administrative forms exist for listing, reading, enabling,
   disabling, removing, restoring and owner roles (Docs, the administration connector and cmdlets).
   To change a flow's content, "an administrator … must first make themselves an owner or co-owner"
   (Docs). Run detail, cancel and resubmit had no administrative form when cli-microsoft365's
   maintainers looked (Community, m365#3709).
4. **A co-owner can use the flow's embedded connections**, which keep the rights of whoever made
   them (Docs). A list of owners is therefore a list of who can reach that data.
5. **Dataverse rights are security roles in one environment.** Rights over the environment do not
   give access to its data (Docs). A row a role hides is not a row that does not exist: the tool
   never concludes that a flow is outside a solution because its row could not be read.
6. **Policy can override permission.** A data loss prevention policy suspends a flow within 24
   hours; a premium flow whose owner lost the licence is turned off after 14 days if nothing is
   done (Docs).
7. **A new environment may refuse its creator for some minutes**, or return an incomplete record
   (tf#452, #1199). A 403 there is not a verdict.

### 6.2 What each persona can read

D is documented, C is community, I is inferred, ? is not established. The live checks replace all
but D.

| Operation | Maker | Dataverse System Administrator | Power Platform administrator | Application user |
|---|---|---|---|---|
| Own and shared flows, flow service | yes C | yes C | yes C | no I |
| Every flow in an environment | no I | Dataverse rows only I | admin v2 list C | Dataverse rows only I |
| Flows outside solutions | own C | no I | admin routes C | no I |
| A definition | owned C | solution flows I | admin get, less detail C | solution flows I |
| Run history with action content | owned C | ? | run list only C | no I |
| Run history, Dataverse copy | rows they own D | by role I | by role I | by role I |
| Solutions, references, variables | by role D | yes D | by role D | by role D |
| The three documented flow reads | ? (Q8) | ? (Q8) | yes D | no I |

### 6.3 `doctor`

`doctor` never writes. Each line is `have`, `missing` or `unknown`, with its evidence, and
**"unknown" is not "missing"**.

```text
Identity:  alex@contoso.example, delegated, access level: read
Cloud:     public

SECTION      CHECK                    STATUS   EVIDENCE
Hosts        flow service             have     token, 58 min. Unsupported by Microsoft
Hosts        power platform api       have     token, 58 min
Hosts        dataverse                unknown  depends on the environment: doctor --env <env>
Environments list                     have     3 environments, from the power platform api
Commands     flow list                have     flow service: flows you own or that are shared with you
Commands     admin flow list          unknown  not tried: access level read does not use it
```

`doctor --env <env>` adds: whether the environment has a database and how its organisation was
bound; a token for that host; `WhoAmI`; whether the caller may read `workflow`, `flowrun`,
`flowevent`, `solution`, `connectionreference` and the environment variable tables; whether
`workflow` enforces ETags; whether the flow service lists flows there; whether `flowrun` retention
is on, and for how long.

Every command declares its needs as data (`Need`) beside its definition, written with the command
and not afterwards. A `Need` has **alternatives**, and says for each whether it serves the whole
request or part of it: `flow list` is whole with the flow service and Dataverse, and part with
either. A Dataverse need names a table and a privilege, not a scope. `doctor`, `--help`, the 403
message and `docs/auth.md` are generated from it.

### 6.4 Explaining a refusal

A 403 lists only the causes that fit the evidence, in this order: the access level is too low; no
consent for that resource; this route needs a signed-in user; not an owner of the flow; no security
role in the environment, with the privilege Dataverse named; an administrative route without the
role; a new environment still being prepared; Conditional Access. It never claims certainty the
response does not support.

### 6.5 Elevation is always explicit

When an administrator cannot read a flow's runs, the tool **says so and stops**. It never suggests
a command that would make them an owner, and it has none.

---

## 7. Writes, after version 1

Version 1 sends none. This section is the bar a write must clear, written now so that the read
design does not have to be bent later. Both reviewers of draft 0.1 found the write design the
weakest part, and they were right.

### 7.1 Before any write is built

1. **A change to `AGENTS.md`.** It says today: never try a write on a live tenant. A write phase
   needs the maintainer to name an environment made for the purpose, and to change that rule.
2. **No probing of writes from a read-only session.** Draft 0.1 asked whether a read-only scope
   refuses `start`, `stop` and `resubmit`. To find out is to attempt one, and if the guess is wrong
   it succeeds. That question is answered only in the named environment.
3. **Each write is its own pull request**, with its route, its live check and its entry here.

### 7.2 The contract

- **Plan, approve, send once, reconcile.** As in `spo`: preflight reads, a `WritePlan`, approval,
  an `ApprovedWrite` that only `safety.rs` can make, one send.
- **The digest binds everything that matters**: a version of the plan format, cloud, tenant, client,
  account object id, access level, environment, organisation id, route and api-version, the
  resolved identifiers of the target, the request bytes, the conditional headers, and a fingerprint
  of the state the plan was made from. It is computed again after the last preflight read, and a
  difference stops the write.
- **The environment is always given explicitly.** A stored default is never used for a write.
- **Five outcomes**, not three:

  | Outcome | Meaning | Exit |
  |---|---|---|
  | `not_sent` | refused, declined, or the connection could not be opened | 1 or 3 |
  | `rejected_unchanged` | the service refused, and a read shows the target as it was | 1 |
  | `applied` | a read shows the intended state | 0 |
  | `partially_applied` | the service refused or failed, and a read shows something changed | 4 |
  | `unknown` | the answer was lost, or the read could not tell | 4 |

  **Every answer is followed by a read, a 4xx included.** FlowAgent records a rejected save that
  still changed the connection references. The original error is kept beside what the read found.
- **A conditional request or none.** A Dataverse `PATCH` or `DELETE` carries `If-Match` with the
  exact ETag from the plan. Without `If-Match` a Dataverse `PATCH` is an upsert and can create a
  row (Docs). Microsoft's sample sends `If-Match: *`, which overwrites other people's edits; this
  tool never does, and there is no `--force`. A table that does not enforce tags, or a row that
  came back without one, means the write is not offered there.
- **412 is two things.** `0x80060882` is a changed row; `0x80040237` is a duplicate (Docs).
  FlowAgent also guards against a 412 where the tag turns out unchanged. All three are read again
  and none is retried.
- **No unconditional replacement.** The flow service documents no `If-Match` on `PATCH`. Reading
  again just before sending still leaves a race, so a flow-service route that replaces or deletes
  is not offered until a precondition is shown to work there.
- **Each operation defines its own proof**: the statuses that mean accepted, the read that
  reconciles, the predicate for success, the deadline, and what stays ambiguous. A row whose
  `statecode` is 1 is not a trigger that registered; a 404 after a delete may be a hidden row.
- **Approval follows the consequence, and the highest tier that applies wins.**

  | Consequence | Examples | Approval |
  |---|---|---|
  | Reversible, starts nothing | disable | `y` or `--yes` |
  | Can start work, grant access to data, or cannot be undone | enable, a co-owner, delete, cancel | type the target; `--yes` only with `--expect-digest` |
  | Reaches other flows or apps | rebinding a reference, an environment variable | as above, and refused when the tool cannot list everything it reaches |

  `--expect-digest` protects against a plan that drifted. It does not protect against an agent
  that holds write credentials and runs the dry run itself, and the documentation says so.
- **A managed flow's definition is not changed or deleted.** Depending on the import options, a
  direct edit is either overwritten by the next import or hides it (Docs). Turning a managed flow
  on or off is ordinary and is allowed.
- **Values never arrive as arguments.** A value to be written comes from a file, standard input or
  a prompt that does not echo, so that it is not in the shell's history before the tool can
  protect it.
- **A backup is called a backup only for what it can restore.** For a flow outside a solution with
  no version history (Docs), a saved definition is a record, not a way back, until a tested restore
  exists. It cannot bring back cancelled runs or a connection's credentials.

### 7.3 Candidates, in the order they would be considered

| Write | What must be known first |
|---|---|
| `flow disable` (Dataverse, solution flows) | Q13: that `workflow` enforces ETags. Whether `statecode` must be sent with `statuscode` (every client sends both; Microsoft's sample sends one) |
| `flow enable` | The answer and the row's state after a failed activation |
| `run cancel` | The statuses of cancel on a real and a missing run; how a cancelled run reads back |
| Co-owners | Which `AccessMask` the portal writes for a co-owner, and how a principal is named on each surface. No page read says, and no surveyed tool shares a flow through Dataverse |
| Definition update | Q14. Whether a `PATCH` of an active flow applies, saves a draft or is refused |
| Rebinding a reference, setting a variable | A query that lists every flow and app that depends on one. None is known |
| Delete, restore | Whether the service's 21-day restore covers a flow deleted through Dataverse |

Not candidates: create, run, resubmit, cancelling every run of a flow, changing the owner, solution
import, connection create or delete, deleting run rows.

### 7.4 Untrusted content

Names, descriptions, action names, action inputs and outputs, definition literals, connector
names, suspension reasons, run error messages and the service's error messages are all written by
someone else.

- **Terminal output is always sanitised**: control sequences and bidirectional formatting
  characters are removed or shown escaped.
- **`--json` keeps service data in fields of its own.** The tool never puts the service's text
  into a field that suggests a command to run.
- **`--wrap-untrusted`** wraps every such value in a tag that carries a random value made for that
  run, so that text inside a flow's description cannot close it. `SKILL.md` tells agents to set
  `PAUTO_WRAP_UNTRUSTED=1`.

### 7.5 Secrets and files

- **The redactor** knows tokens, content links, trigger addresses and their `sig` values. It runs
  before an error is built and before a trace is written.
- **A trace holds an allow-list of fields**: method, route, status, timings, request ids, counts.
  It never holds a response body, a query value, a definition, a variable's value or an action's
  content, and there is no flag that makes it (R-27).
- **The Dataverse `credentials` column is never selected** by any route.
- **Environment variable values are masked** unless `--show-values` is given. A variable of the
  secret type holds a Key Vault reference, shown as a reference (Docs).
- **A run's inputs and outputs are other people's data**: mail, files, records. `run content`
  writes to the file the user named and prints nothing of it to the terminal.
- **The secret warning is a best effort** and says so. It looks for JWTs; `sig=`, `code=` and
  `client_secret` in addresses and bodies; `AccountKey=` and `SharedAccessSignature`; Basic
  credentials; and literal values of headers named `Authorization`, `x-api-key`, `api-key`,
  `x-functions-key` or `Ocp-Apim-Subscription-Key` (wals#1, m365#6418).
- **One function writes files** (R-38): a private temporary file beside the destination, created
  exclusively with mode 0600, streamed with a size limit, checked, then renamed. An existing file
  is never replaced without `--force`. A symbolic link at the destination is refused. Interruption
  and a full disk leave nothing behind. Trace directories and their files are 0700 and 0600.

---

## 8. Data model

- `wire.rs` types tolerate unknown and missing fields and keep the raw JSON. The admin and the
  maker answer for a flow are different types: the admin one has `definitionSummary` and no
  `definition` (m365#2984). A missing field and a null field are kept apart.
- **One flow, four identifiers.**

  | Identifier | Where | Note |
  |---|---|---|
  | flow-service `name` | `api.flow.microsoft.com/…/flows/{name}` | What the portal address shows |
  | `workflowid` | Dataverse primary key | "across all imports" (Docs); what the Power Platform API calls `workflowId` |
  | `workflowidunique` | Dataverse | "this installation" on one Microsoft page, "internal use" on another |
  | `resourceid` | Dataverse | "internal use"; `flowforger` treats it as the flow-service name |

  Two clients close to Microsoft map these differently, and both carry a fallback that tries one
  id as another (Community). This tool does not.
- **The join.** Two records are the same flow only when the service says so: the flow-service
  record's `properties.workflowEntityId` equals a Dataverse `workflowid` in the bound organisation
  (Community; Assumption, Q12). Whether the list answer carries that field, or only the answer for
  one flow, is not known (Q12).
  - `flow list --source all` merges records joined that way into one row with `seen_on`.
  - A record on either surface with no stated link stays a row of its own, marked
    `identity: unresolved`. `outcome.unresolved` counts them, `count` counts rows and
    `outcome.flows_confirmed` counts joined flows, and the exit code is 4.
  - Within one surface there are no duplicates (R-15).
  - **`--source all` is released only when Q12 has an answer that makes the join work for an
    ordinary environment.** Until then the single sources are the product.
- **State.** `on`, `off`, `suspended`, `deleted`, per source, with the raw value and the reason
  text. The only suspension reason with a code is the data loss prevention one (Docs).
- **Run status is two enums.** The flow service says `Succeeded`, `Running`, `Failed`, `Cancelled`
  (Community). The Dataverse copy is documented as "Success, Failed, or Cancelled" in a free
  string (Docs). They are not unified until seen (Q16).
- **Owners.** A principal's id, its type, the role (`Owner`, `CanEdit`, `CanView`) and the surface
  that said so. The flow service's permissions list gives no display name (Community). For a
  solution flow the owner is a Dataverse user, not an Entra object (m365#5373), and Dataverse says
  whether that user is disabled. For a flow outside a solution the tool has no directory to ask,
  so whether a principal still exists is `unknown`, always, and the output says why.
- **A missing action status is "unknown".** `flowforger` reports a missing action as `Skipped` and
  a missing trigger status as `Succeeded` (Community).

**Dataverse queries.** These rules are part of the routes (Docs for the columns; the queries
themselves are Assumptions until run):

| Read | Rule |
|---|---|
| Cloud flows | `category eq 5`. Also `type eq 1`, so that activation rows, if cloud flows have them, are not counted (Q7) |
| Kind of flow | `modernflowtype` is selected and shown. A row that is not 0 is listed and marked, and `flow definition` says what it is |
| Solutions a flow is in | `solutioncomponents` with `componenttype eq 29`, never `workflow.solutionid`. A flow can be in several. Ids are asked for in chunks, not one long filter |
| A flow moved into a solution | may still use direct connections and not references (Docs) |
| Runs of a flow | `flowrun` is an elastic table. Its `workflowid` is a **string**, and the lookup is `_workflow_value`; which is filled is Q16. No `$expand`. A single row needs its `partitionid` |
| Connection references | an empty `connectionid` is an unbound reference |

---

## 9. What past bugs demand

### 9.1 What was read

| | cli-microsoft365 flow commands | Terraform provider | FlowAgent and the agent servers | Dataverse clients |
|---|---|---|---|---|
| Issues reviewed | 59 | 170 | 45 and 42 | 422, of which 130 in scope |
| Not relevant here | 1 | 51 | 13 | 292 |
| Cause confirmed in a diff or source | 28 | 25 | not counted | not counted |

The rest rest on commit or pull-request titles, or on the report alone. No fix diff was read for
the Terraform provider or the Dataverse clients. The classes are judgement calls.

**Four patterns stand out.**

1. **The address of a request was written in the command**, so each host move was a text
   replacement that broke or missed something else: three of seven host fixes in cli-microsoft365.
2. **Microsoft's own tool derived a host from an identifier**, and 20 of its 45 issues followed.
3. **A read and a write of the same flow use different shapes**, and a verbatim round trip was
   refused across several releases (pp#287 to #392).
4. **Part was passed off as whole** in nearly every client: page one of a list, a cut definition,
   a cached answer in place of an error.

### 9.2 Rules, each with a named test

`tests/regressions.rs` has one test per rule, named `r05_route_owns_host_and_audience` and so on.
A rule's test is written in the pull request that first makes the behaviour reachable. A rule may
not be dropped without editing this table.

| Rule | Requirement | From | PR |
|---|---|---|---|
| R-01 | A failed sign-in never looks like success. It carries the `AADSTS` code when there is one, and otherwise names the step | civ#6; rcb#3 | 1.3 |
| R-02 | The tool acts as the account it names. No borrowed token | wals PR 2 | 1.3 |
| R-03 | A token is keyed by cloud, tenant, client, account, credential kind and resource, and never reaches another host | sc#494; m365#2573 | 1.3 |
| R-04 | A route refuses a caller kind it does not accept, before sending | m365#1048, #3894 | 1.2 |
| R-05 | The route owns host, audience, api-version and admin form. No such literal elsewhere | m365#2091, #2398, #2923, #6297 | 1.2 |
| R-06 | `--as-admin` does not exist. Admin forms are separate commands, only where the service has one | m365#3709 | 4.1 |
| R-07 | No host is built from an identifier | pp#254 and 19 more; rcb#6 | 1.1 |
| R-08 | A paging link is followed only on the first request's origin and collection, with its query unchanged. Otherwise the list stops and exits 4 | m365#1114; `odata.ts:40` | 1.2 |
| R-09 | A host from an answer is matched by suffix on a dot boundary, `https` and port 443, before any token | sc#520; `Utils.cs:259` | 1.1 |
| R-10 | A content link is fetched with no `Authorization`, from an observed allow-list, and is redacted | m365#1051; rcb#12 | 2.5 |
| R-11 | Errors are classified by route, status and code; tests use a German error body | sc#367 | 1.2 |
| R-12 | An error body that is a string, empty, HTML or without a code is still an error with request ids | m365#5715; sc#96, #117 | 1.2 |
| R-13 | HTML or text with status 200 is an error, and is not quoted | tf#474 | 1.2 |
| R-14 | A list reaches its end, or was limited by the caller and says so, or exits 4. An empty list is `[]` | m365#776, #2458, #5646 | 1.2 |
| R-15 | No duplicates within a surface. Each constituent request is tracked to its own end. Records join across surfaces only on a link the service states | m365#6171, #2585 | 1.5, 1.8 |
| R-16 | A count from the service never replaces the rows | Docs (5,000 and 500) | 1.2 |
| R-17 | Retry is bounded, both `Retry-After` forms, interruptible, and holds other requests to that host | m365 `request.ts:202`; tf#1246; sc#511 | 1.2 |
| R-18 | A `FlowRef` cannot be used as another kind of id. A bare id is tried on each surface as that surface's own id, never crossed | m365#7695; rcb#7 | 1.1 |
| R-19 | An environment or run id that is not a GUID is accepted, and cannot change a path | m365#7678; rcb#7 | 1.1 |
| R-20 | A quote in a name survives a filter; nothing from the service becomes a file name | m365#4011, #3404 | 1.1 |
| R-21 | A definition of 10 MiB comes back whole, byte for byte with `--raw` | pp#302; ninihen1#4 | 1.7 |
| R-22 | Unknown keys of `clientdata` appear in the envelope's `other`, unchanged | `flowforger`; pp#392 | 1.7 |
| R-23 | A missing status is `unknown`, never a guessed value; an error is never replaced by cached data | `flowforger`; kaael1 | 2.3 |
| R-24 | 404 is worded "missing, hidden, or not on this surface". An unreadable Dataverse row never means "not in a solution" | pp#301 | 1.6 |
| R-25 | "No Dataverse" is told apart from "no such flow" and from "no such environment" | Docs | 1.4 |
| R-26 | A run list from the Dataverse copy or the Power Platform API exits 4 as lossy, gaps found or not | Docs | 2.6 |
| R-27 | `--verbose` and `--trace` contain no token, link, address, body or value. There is no flag that adds them | wals#1; m365#6418 | 1.2, and again with each new secret |
| R-28 | An exported definition that holds a secret-shaped value produces a warning | wals#1 | 1.7 |
| R-29 | The route list holds no method that changes a tenant | this design | 1.2 |
| R-30 | `$top` is never sent with `Prefer: odata.maxpagesize` | Docs | 1.2 |
| R-31 | Run actions are returned in start order | ninihen1 skills | 2.3 |
| R-32 | `flowrun` is read with no `$expand`, and its flow id is compared as the column's own type | Docs | 2.6 |
| R-33 | Solution membership comes from `solutioncomponents`, type 29, in chunks | `flowforger`; adbertram | 3.1 |
| R-34 | A variable's value is masked unless asked for, and never traced | Docs | 3.2 |
| R-35 | Output mode never changes control flow | m365#5583 | 1.2 |
| R-36 | `--results-only` and `--select` cannot hide an exit-4 outcome | this review | 1.2 |
| R-37 | A Dataverse organisation that no environment record confirms is never joined to the flow service | this review | 1.4 |
| R-38 | A file is written through a private temporary file, never over an existing one without `--force`, never through a link | m365#6215; `spo` | 1.7 |

The rules for writes of draft 0.1 are now section 7.2 and get their tests with the first write.

### 9.3 Defects that look present in those projects today

Found by the research agents reading source, not by running anything. **None was re-checked by
hand** for this draft; PR 0.1 re-reads each before this table is kept. Reporting them upstream is
a decision for the maintainer (D5).

| Project | Defect |
|---|---|
| m365 | 429 and 503 are retried forever, writes included (`src/request.ts:202-214`) |
| m365 | `flow remove` tests `rawRes.statusCode`, which the HTTP library does not set, so a missing flow is never detected (`flow-remove.ts:57`) |
| m365 | `flow export` does not check the status of `exportPackage` (`flow-export.ts:150-156`) |
| m365 | `flow set` sends a `PATCH` with no prior read and no `If-Match` (`flow-set.ts:85-100`) |
| m365 | `nextLink` is followed to any host (`src/utils/odata.ts:40-42`) |
| m365 | `pa app remove` turns every 403 into "does not exist" (`app-remove.ts:77`) |
| Terraform | No list call follows a next link anywhere under `internal/` |
| Terraform | A 404 from a polling address counts as `Succeeded` for every operation (`internal/api/lifecycle.go:125-130`) |
| Terraform | After `ImportSolutionAsync` a stale response is checked, so a 403 or 404 passes (`internal/services/solution/api_solution.go:221-253`) |
| .NET Dataverse client | The host allow-list is a substring test (`Utils.cs:259-281`) |

---

## 10. Testing, documentation and release

**Testing** follows `spo`.

- `execute_with(Env)` runs whole commands in-process. The flow service, the Power Platform API,
  two Dataverse organisations, a content host, identity and a "foreign" host are **separate mock
  servers**, so a request or a token on the wrong host fails the test. A request that no test
  expected answers 418 **and fails the test even if the code swallows the 418**. Exact addresses
  are mounted, query included. Tests never use the real credential store.
- **Persona suites.** Each read command runs against the same fixture environment as a maker, a
  Dataverse administrator, a platform administrator and an application user, and with each
  resource's consent missing in turn. Expected statuses come from `docs/api-notes.md` once observed.
- **Required failure suites:**
  - exact paths, query encoding, scopes, methods and headers for every route;
  - a token that expires between two pages; a store update that fails; an account that changes
    between two resources; a claims challenge;
  - the same `workflowid` in two organisations; a flow on both surfaces with and without a stated
    link; an unconfirmed organisation;
  - a failure after each page and after each constituent request of an inventory;
  - a full disk, an interrupted write, a symbolic link at the destination, an existing file;
  - a planted secret in every place a body can reach: standard output, standard error, a trace, an
    error, JSON, malformed JSON and HTML;
  - a missing field, a null field, an unknown enum value.
- Property tests cover OData literals, id parsing, path encoding, the suffix match and `sanitize`.
- Only synthetic data: `contoso.example` people, `contoso.crm.dynamics.com`, and
  `00000000-0000-4000-8000-…` ids. The public-data lint is copied from `spo` and given this
  project's allow-list: Microsoft's service hosts, the four application ids of section 5.1, and
  GitHub. It refuses any other `*.dynamics.com` organisation and any `Default-<guid>` that is not
  synthetic.

**Documentation:** `man/pauto.1`, `README.md`, `AGENTS.md`, `SKILL.md`, `docs/auth.md`,
`docs/command-reference.md`, `docs/troubleshooting.md`, `docs/api-notes.md`, and `docs/routes.md`,
generated from the route table with each row's support and evidence.

**CI and release** are copied from `spo`: Linux, macOS and Windows; `clippy -D warnings`;
`cargo deny`; the lint workflow; signed and notarised macOS builds; the Homebrew tap. Versions stay
pre-releases until the first live session is done.

**New dependencies** beyond `spo`'s: none expected.

---

## 11. Implementation plan

Each pull request carries its tests and documentation and ends with the standard checks. A step
marked **live** needs a machine with access to a tenant, and is read-only.

**Thin reads go to the live machine before what depends on them is built.** Draft 0.1 built a
whole phase and asked its questions afterwards. Here each phase builds the plain reads, takes them
to a tenant, and only then builds the parts that rest on an Assumption.

### Phase 0: scaffold

- **0.1 Skeleton.** Manifest, `version`, `Env`, errors, output, config, redactor, `files.rs`, the
  public-data lint, CI, `NOTICE`. Re-read each line of section 9.3 in source.
- **0.2 Registration.** `contrib/create-pauto-app.sh`, the request for an administrator,
  `docs/auth.md`. A registration can be asked for from this point.

### Phase 1: identity, environments, flows

- **1.1 Identifiers and origins.** `ids.rs`, `odata.rs`, `cloud.rs`, the suffix match. R-07, R-09,
  R-18 to R-20.
- **1.2 Transport.** Routes as data, the manifest test, retries, `paging.rs`, the classifier, the
  result envelope, trace. R-04, R-05, R-08, R-11 to R-14, R-16, R-17, R-27, R-29, R-30, R-35, R-36.
- **1.3 Sign-in.** The sequence of section 5.2, the credential store, every `auth` command. R-01
  to R-03.
- **1.4 Environments.** `env list`, `env get`, `env default`, `OrgBinding`, `doctor` with the
  `Need` of each command. R-25, R-37.
- **1.5 Plain flow reads.** `flow list --source service`, `dataverse` and `ppapi`; `flow get`, on
  one surface at a time. R-15 within a surface.
- **1.6 Live session A.** Section 11.1. Then: the request matrix for the flow-service list, and
  R-24.
- **1.7 Definitions.** `flow definition`, `flow diff`. R-21, R-22, R-28, R-38.
- **1.8 The combined inventory**, only if Q12 allows a join. R-15 across surfaces.

**Release v0.1.0.**

### Phase 2: run forensics

- **2.1** `run list` from the flow service, `trigger list`, `trigger history`.
- **2.2 Live session B:** paging and filters of runs (Q10, Q17), the shape of actions, the hosts
  of content links and what a secure input looks like (Q11), `flowruns` (Q16).
- **2.3** `run get`, `run actions`, repetitions (R-23, R-31). **2.4** The content allow-list, from
  what B found. **2.5** `run content` (R-10). **2.6** The Dataverse and Power Platform API run
  sources (R-26, R-32).
- **2.7 Live:** compare a run with the portal, for a flow with a loop, a child flow and a failure.

**Release v0.2.0.**

### Phase 3: what a flow depends on

- **3.1** `solution list`, `solution flows` (R-33). **3.2** `connref list`, `envvar list` (R-34).
  **3.3 Live session C:** how a maker reads connections, and what
  `RetrieveSharedPrincipalsAndAccess` returns for a flow shared in the portal.
  **3.4** `connection list`, `flow connections`. **3.5** `flow owners`.

**Release v0.3.0.**

### Phase 4: administration

- **4.1** `admin flow list`, `get`, `owners`, `--deleted` (R-06). **4.2** `admin flow uses`.
  **4.3** `admin run list`. **4.4 Live**, as a Power Platform administrator.

### Phase 5: app-only

- **5.1** Certificate sign-in as an application user. **5.2** `doctor` for apps. **5.3 Live.**

**Release v1.0.0**: the read-only contract, stable.

### After version 1

Writes, one at a time, under section 7.

### 11.1 Live session A

Read-only. It needs the build of 1.5 and a registration.

1. **The registration**, with whichever of the three resources the tenant will consent to. Record
   which were refused and with what code: that is a finding.
2. Clone, `cargo test`, `cargo build --release`.
3. `pauto auth login --client-id … --tenant-id …`, once with the browser and once with
   `--device-code`.
4. `pauto doctor`. **This tells us which resources and which persona we have.**
5. `pauto env list`, then `pauto doctor --env` for the default environment, one with Dataverse,
   and one the account cannot open.
6. `flow list` with each single `--source`, and `flow get`, for a flow in a solution and one
   outside, each with `--json --verbose`.
7. Record answers to section 12.2 in `docs/api-notes.md`: status codes, field names and types.
   **Never** copy names, addresses, ids or counts from the tenant, and never commit a trace.

A question the account or the tenant cannot answer **stays an Assumption**. A session does not
turn every label into Observed.

| If `doctor` shows | Do next |
|---|---|
| Flow service and Dataverse | 1.7, 1.8, then phase 2 |
| Flow service only | 1.7, then phase 2. The join and phase 3 can be built but not checked |
| Supported resources only | 1.7, then 2.6 before 2.1, then phase 3 |
| A Power Platform administrator | Phase 4 after phase 2 |
| No delegated consent, but an application user | Bring phase 5 forward |

---

## 12. Decisions, open questions and risks

### 12.1 Decisions for the maintainer

| | Question | Proposed |
|---|---|---|
| D1 | Name of the binary | `pauto`. `flow` is the binary of a widely installed type checker, `pa` is two letters with other meanings, `pac` is Microsoft's. One reviewer would keep it; the other prefers `automate` or `paflow`, as nearer the siblings' plain product names. Check Homebrew and crates.io before it is fixed |
| D2 | Use the unsupported flow service at all? | Yes, labelled, with supported routes kept beside it. Without it the tool cannot see flows outside solutions or what a run did |
| D3 | Writes in version 1? | No. One reviewer advised a read-only version 1. The other would keep disable, enable, cancel and resubmit, and defer the rest. This draft takes the first view, and excludes resubmit altogether, for the reason it excludes run |
| D4 | Is there a test environment, and which resources will the tenant consent to? | Not known. No write is built without a named environment |
| D5 | Report the defects of section 9.3 upstream? | As `spo` decided: no, the focus is this project |
| D6 | A default environment for reads (`env default`)? | Yes, for reads only |
| D7 | Browser or device code by default? | Browser. `spo` defaults to device code, but Conditional Access often blocks it (one reviewer; not found in the research) |
| D8 | A plain-file credential store where the system has none? | No. Two surveyed tools have one |

### 12.2 Questions only a live tenant can answer

Each has the read that answers it and what the tool does until it is answered. The research lists
more: 29 for the flow service and 20 for Dataverse.

| | Question | Session | Until answered |
|---|---|---|---|
| Q1 | Does a public client holding only `Flows.Read.All` and `Activity.Read.All` get a token the flow service accepts? Can a user consent without an administrator? Is `Activity.Read.All` needed to read runs? | A | Ask for both; expect an administrator |
| Q2 | Which scope spelling does Entra accept for the flow audience? Does device code need "Allow public client flows"? Docs and one community record disagree | A | The spelling is data |
| Q4 | Which environment read gives a maker the Dataverse host, under which field names? Does a Dataverse next link use `instanceUrl` or `instanceApiUrl`? | A | `--dataverse-org` |
| Q5 | Can a user consent to Dataverse `user_impersonation` on their own registration? | A | Expect an administrator |
| Q6 | Which status and code does each surface give for: unknown flow, someone else's flow, unknown environment, an environment without access, one without Dataverse? | A | 404 is "missing, hidden or elsewhere" |
| Q7 | In an environment with Dataverse, does every cloud flow have a `workflow` row? Do cloud flows have `type eq 2` rows? | A | Never infer "not in a solution" |
| Q7b | Is the unfiltered flow-service list the union of the personal and shared lists with the inclusion flag? | A | Send both |
| Q8 | Do the three documented reads include flows outside solutions? Do they page? What does a maker get? | A | `--source ppapi` states it may be solution flows only |
| Q9 | Does the environment record name a per-environment host for flows? | A | Use `api.flow.microsoft.com` only |
| Q10 | Does a flow-service `nextLink` name another host? Default and largest page size for flows and for runs? | A, B | Stop and exit 4 |
| Q11 | Which hosts serve `inputsLink` and `outputsLink`, how long do the links live, and what does a secure input look like? | B | `run content` is not built |
| Q12 | Does a flow-service list carry `workflowEntityId`, or only a single read? What do it and `workflowUniqueId` hold, against the three Dataverse ids? | A | No combined inventory |
| Q13 | Is `IsOptimisticConcurrencyEnabled` true for `workflow`? (a metadata read) | A | No write |
| Q14 | Which keys sit in `clientdata` beside `definition` and `connectionReferences`, and which shape do stored actions have on each surface? | A | Record, never convert |
| Q16 | `flowruns`: which column holds the flow id, do filter, order and paging work, what is the page size, which status strings occur, and can a co-owner see rows? | B | Always lossy |
| Q16b | Does the flow-service run list match the portal's history for the same flow? | B | The window is stated; equivalence is not claimed |
| Q17 | Which run filters does the flow service accept beyond `status` and `startTime`? | B | Offer those two |
| Q18 | Does the flow service send `Retry-After`? Is any message localised? Record if seen; never provoke | any | Back off without it |
| Q19 | What does `RetrieveSharedPrincipalsAndAccess` return for a flow shared in the portal as co-owner and as run-only? | C | `flow owners` reads the flow service for roles |
| Q20 | Do Copilot Studio flows appear under `category eq 5`, and with which `modernflowtype`? | A | Mark anything not 0 |

Questions that need a write (the statuses of start, stop and cancel; whether a `PATCH` of an
active flow applies; whether the flow service honours `If-Match`; whether restore covers a
Dataverse delete) are not asked until section 7.1 is satisfied.

### 12.3 Risks

| Risk | Response |
|---|---|
| Microsoft withdraws or changes the flow service, tenant by tenant | Routes are data with evidence and a date; errors name the route; a supported alternative beside each where one exists; `docs/routes.md` |
| Microsoft moves the flow service to the per-environment host only | Q9. Read the host from the environment record. Never derive it |
| No administrator will consent to an unsupported resource | The supported-only mode of section 5.2, stated honestly as smaller |
| Dataverse consent cannot be narrowed to reading | No write route exists in version 1; the documentation says what real containment needs |
| An inventory is trusted but incomplete | `covers` on every source; exit 4 for unresolved or failed; never "these are all your flows" |
| A run list is read as the full history | State the window and the source on every list; the Dataverse copy always exits 4 |
| Exported definitions carry secrets into a repository | `--out` is required; the warning of R-28; nothing in traces |
| An agent is misled by text in a flow's name, a description or a run's output | Section 7.4; and no write exists for it to be talked into |
| The supported reads turn out to be for administrators only | Q8. Then the supported-only mode serves solution developers through Dataverse and nobody else |
| The research itself is wrong | It was written by agents and sampled, not verified. Every dependency has a question |

### 12.4 Dates to watch

| Date | Change |
|---|---|
| 2027-01-15 | Unmanaged developer environments begin to be deleted; recovery turns solution flows off (Docs) |
| April 2027, in phases | Per-user Power Platform request limits replace per-flow ones, so flows not throttled before may be (Docs) |
| 2027-10-30 | Dataverse for Teams environments begin to be deleted (Docs) |
| Unknown | The Power Platform API holds `PowerAutomate.Flows.Write`, which no documented endpoint needs yet. A supported write may be coming, and would change section 7 |

---

## 13. Review history

**Draft 0.1** was reviewed on 2026-12-28 by Codex and by agy (Gemini), independently and without
sight of each other. Codex returned 42 findings and the verdict "revise before implementation";
agy returned 20, six of them blockers. They agreed on nearly everything that mattered. Their
quotations from the research were checked before this draft and held.

**What draft 0.2 changed because of them:**

| Finding | Change |
|---|---|
| A first "read-only" session would have attempted `start`, `stop` and `resubmit` to see whether a read scope refused them | Removed. Section 7.1 |
| One sign-in request cannot name several resources; the scope rule was wrong for certificates | Section 5.2 is now a sequence, with scopes by grant |
| `--dataverse-url` could point a command at another environment's organisation, and contradicted "no flag changes an endpoint" | `OrgBinding`, section 5.3; R-37 |
| The flow-service list is several requests, and the draft never said which | Section 3.5; Q7b |
| An unmatched flow was "listed twice" while a rule said "no duplicates"; a bare id was tried as any kind of id | Typed references, section 3.4; the join and its release gate, section 8 |
| An environment without Dataverse, and a sign-in without one resource, would exit 4 on every list | The table of section 3.3 |
| A run list from Dataverse could exit 0 because no gap was recorded | It always exits 4; `--accept-lossy` |
| Paging was treated as one protocol, and the host of a link was rewritten on the strength of a 2019 workaround | Section 4.8: a strategy per surface, and stop instead of rewrite |
| The classifier promised to ignore message text and then matched three messages | Section 4.6 |
| Evidence was overstated in several places: the lossless run history, who sees `flowrun` rows, what an administrator may change, the 21-day restore, the Dataverse application id | Corrected where each claim stands |
| `--trace-bodies` contradicted the redaction rule; exports could overwrite files | Removed; `files.rs`, R-38 |
| Commands and flags with no phase, rules with the wrong phase, a file copied from `spo` that `spo` does not have | One manifest, section 4.2; the plan reordered so that questions are asked before what depends on them |
| The write design: no conditional delete, an undefined force, a 4xx called "plain failure" that can change a tenant, tiers that put enable below cancel | Writes left version 1. Section 7 is the contract |

**Where the reviewers differed, and what was done:** on writes in version 1 and on the name (D1,
D3).

**Not taken:**

- *Treat 429 on a write as "nothing happened"* (agy). Section 7.2 reads after every answer.
- *Encrypt backups with a key in the keyring* (agy). Backups left with writes; to be decided then.
- *A limit of about four concurrent requests per host* (agy). Not found in the research as cited.
  Reads are sequential by default.
- *A policy file outside an agent's control* (agy). Section 5.2 says what containment needs and
  does not pretend to supply it.

Draft 0.2 has not been reviewed.
