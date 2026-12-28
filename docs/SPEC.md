# `ms-powerautomate-cli` (`pauto`): specification and implementation plan

Status: draft 0.1, 2026-12-28, for review. Nothing is built. Nothing here has been seen on a live
tenant, so **no claim about the service is Observed**.

Target repository: `github.com/aberoham/ms-powerautomate-cli`, MIT licence. Binary: `pauto`, a working
name (section 12.1, D1). Sibling of `ms-spo-cli` (`spo`), `ms-entra-cli` (`entra`),
`ms-purview-cli` (`purview`) and `ms-teams-cli` (`teams`).

**Evidence labels.** Every claim about the service carries one of these, as in `spo`:

| Label | Meaning |
|---|---|
| **Observed** | Seen in a live call and recorded in `docs/api-notes.md`. None yet |
| **Docs** | Microsoft documentation |
| **Community** | Another project's source, issue tracker or documentation |
| **Derived** | Inferred from the above |
| **Assumption** | Not checked. Section 12 says which check settles it |

The research uses Docs, Community or Source, Inferred and Search. Here Source counts as Community,
Inferred as Derived, and anything the design *depends on* is an Assumption whatever its origin,
until a live call has shown it.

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

`pauto` inspects Power Automate cloud flows from a terminal, for people and for agents, and later
makes a small number of planned changes to them. It must be useful to whoever is signed in, and it
must say plainly what that identity can and cannot see.

It answers four kinds of question, in this order of priority:

1. **What can I do here?** Identity, the hosts that accept it, the environments it can reach
   (`doctor`).
2. **What is there?** Environments, flows of both kinds, their definitions, connections, owners.
3. **What happened?** Runs, the actions of a run, what each received and returned, trigger history.
4. **Change it**, one planned and approved write at a time.

### 1.2 Personas

| Persona | Typical situation |
|---|---|
| **Maker** | Owns or co-owns some flows in the default environment. Most are not in a solution |
| **Solution developer** | Works in a development environment with Dataverse; flows live in solutions |
| **Environment admin** | System Administrator role in one environment's Dataverse; can see every flow there |
| **Power Platform administrator** | Tenant role. Sees every environment through the admin routes, but must make themselves an owner to change a flow (Docs) |
| **App, management application** | A service principal registered as a management app: tenant administration with no finer grain (Docs) |
| **App, application user** | A service principal with a security role in one environment's Dataverse |

A real account is often a mixture. The tool never infers a persona from a role name. It reports
capabilities one by one (section 6).

### 1.3 Non-goals

- **Writing flows.** No designer, no DSL, no action-level editing. FlowAgent and `flowforger` do
  that. `pauto` reads a definition faithfully and, late, can put one back.
- **Creating flows, importing solutions, creating connections** in v1. A create cannot be retried
  safely, an import changes every component in a package, and an OAuth connection needs a consent
  page.
- **Starting a flow** in v1. It runs real work with real connections and cannot be undone.
- **Desktop flows**, machines and machine groups. Another API family (Docs).
- **Copilot Studio and agent flows.** They share the `workflow` table (`modernflowtype` 1 and 2,
  Docs), so they are listed and marked, and nothing more.
- **Approvals, DLP policy writes, environment lifecycle, Power Apps.**
- **A general Dataverse client.** Dataverse is reached for the handful of tables flows need.
- **A generated command for every API.**
- **National clouds** in v1. The cloud table (section 5.2) has a row for each, marked unverified,
  and only the public row is enabled.
- **Borrowed sign-ins.** No Microsoft first-party client id, no token taken from `az`, `pac` or a
  browser. Three surveyed tools borrow an id, and one tool that reuses the Azure CLI's session
  returned a token for the wrong tenant's account (wals PR 2).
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
| 2024-06 | Admin flow list v1 withdrawn region by region (Community, m365#6096) | A v2 list that returns identifiers only |
| 2025-06 | Power Platform API gained three documented flow reads (Docs) | The only supported, versioned flow API. Read-only |
| 2026 | FlowAgent ships, calling a per-environment host that Learn does not document | Twenty issues from deriving that host from an environment id |

Nothing was replaced; each layer was added to the last. One flow can be reached through the flow
service, Dataverse and the Power Platform API, each with its own host, token, identifier, paging
and error format. **Most defects in existing clients sit at the joins**, and this design
concentrates there.

**The central fact.** Microsoft documents three flow reads on `api.powerplatform.com` and the
Dataverse `workflow` table for solution flows. Everything else — flows outside solutions, action
inputs and outputs, trigger history, owners, resubmit, cancel — exists only on
`api.flow.microsoft.com`, of which Microsoft says: "Customers can use the unsupported APIs at
`api.flow.microsoft.com` at their own risk" (Docs). Microsoft's own plug-in uses that surface for
nearly everything (Community). `pauto` uses it too, says so in its output, and keeps a supported
route wherever one exists.

### 2.2 Prior art

| Tool | Strength | Why not just use it |
|---|---|---|
| CLI for Microsoft 365, `flow` commands | Pages every list; has admin forms; active | Delegated and public cloud only. Asks for an ARM token. Retries writes without limit (`request.ts:202-214`). `flow set` patches with no prior read. 14 of 59 defect reports are a wrong host, audience or version |
| `pac power-automate` (preview) | Microsoft's, versioned | Three read-only admin commands over the three documented reads |
| PowerApps administration PowerShell | Widest admin coverage | Windows PowerShell 5 only (Docs). No run history |
| FlowAgent (microsoft/power-platform-skills) | Broadest; ETag binding, backups, read-back | A server for AI agents, not a CLI. Needs Node and `az login`. Stops at five pages with a debug line. Telemetry on by default |
| `flowforger` | Best open Dataverse client for flows, about 2,000 tests | An authoring tool. Sees only flows with a Dataverse row. Drops keys of `clientdata` it does not know |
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

As in `spo`, with the prefix `PAUTO_`: `--json`, `--results-only`, `--plain`, `--select`,
`--account`, `--verbose`, `--timeout`, `--no-input`, `--no-write`, `--yes`, `--dry-run`,
`--expect-digest`, `--trace DIR`, `--wrap-untrusted`, `--ca-bundle FILE`, `--version`, `--help`.
`--no-write` refuses a write before anything is sent. No variable stands for `--yes`.

`PAUTO_CONFIG_DIR` moves the configuration. No variable or flag changes an endpoint.

**The environment** is a positional argument or `--env`. `env default <env>` may store one for
reads. A write always shows the environment in its plan, and the plan's digest covers it. Human
output opens by naming the environment a command acted on.

### 3.2 Command classes

| Class | Network | Changes |
|---|---|---|
| **local** | none | local files only |
| **auth** | identity platform | local credentials |
| **read** | `GET`, plus the listed read-only `POST`s of section 4.4 | nothing in the tenant |
| **write** | preflight reads, then exactly the approved request | the tenant |

### 3.3 Exit codes and output

The same as `spo` and `purview`:

| Code | Meaning |
|---|---|
| 0 | Success, or `--dry-run` |
| 1 | Failure, including argument errors and refusals |
| 3 | Write not applied: not confirmed, declined, or digest mismatch |
| 4 | Finished but incomplete or unverified. The output is printed whole with `outcome.reasons` |
| 5 | Wait deadline reached; `resume` says how to continue |
| 130 | Interrupted |

JSON is `{"results": …, "count": …}`, and errors are `{"error": {"code", "status", "message"}}`.
An empty list is `[]`, never silence (m365#5646). Output mode never changes what a command does
(m365#5583). Columns are a view; JSON is the data, with nothing copied to a second place
(m365#4444).

**Every result names its source.** A flow, a run or an owner carries `source`: `flow-service`,
`dataverse` or `power-platform-api`. A value that one surface gave and another did not is never
merged without saying so (m365#5372).

### 3.4 Naming a target

- `<env>`: an environment id or an exact display name. An id is an **opaque string**: the default
  environment's is `Default-<guid>`, not a GUID (Community, m365#7678). Several matches are an
  error listing ids.
- `<flow>`: an id, or an exact display name. Names are not unique (Community), so two matches are
  an error listing both, never "first wins". A pasted portal address is accepted, and only its
  environment and flow ids are taken from it.
- `<run>`: an opaque string. Run ids are about 33 upper-case letters and digits, not GUIDs
  (Community, rcb#7).
- An empty value is refused before sign-in.
- GUIDs are parsed as 8-4-4-4-12 hexadecimal and nothing stricter (m365#7678).

A flow has up to four identifiers (section 8). `flow get` prints all it could learn.

### 3.5 Commands

"Surface" is where the request goes: **F** the flow service, **D** Dataverse, **P** the Power
Platform API, **A** the Power Apps API, **C** a content link, which carries no token. "From" is
the phase in section 11.

#### Identity

| Command | Class | Surface | From |
|---|---|---|---|
| `version` | local | | 0 |
| `auth login [--browser] [--access read\|write\|admin-read\|admin]` | auth | | 1 |
| `auth refresh`, `auth status`, `auth list`, `auth default <email>`, `auth logout` | auth/local | | 1 |
| `doctor`, `doctor --env <env>`, `doctor --for "<command>"` | read | F, P, D | 1 |

#### Looking

| Command | Class | Surface | From |
|---|---|---|---|
| `env list`, `env get <env>` | read | P, else F | 1 |
| `flow list <env> [--source all\|service\|dataverse] [--state on\|off\|suspended]` | read | F, D | 1 |
| `flow get <env> <flow>` (state, ids, owner, trigger kind, why it is off) | read | F, D | 1 |
| `flow definition <env> <flow> [--out FILE]` | read | D, else F | 1 |
| `flow owners <env> <flow>` | read | F, D | 3 |
| `flow connections <env> <flow>` (references, and whether each is bound and healthy) | read | F, D, A | 3 |
| `run list <env> <flow> [--status S] [--since T] [--until T]` | read | F | 2 |
| `run get <env> <flow> <run>` | read | F | 2 |
| `run actions <env> <flow> <run> [--repetitions ACTION]` | read | F | 2 |
| `run content <env> <flow> <run> <action> --input\|--output --out FILE` | read | F, C | 2 |
| `trigger list <env> <flow>`, `trigger history <env> <flow> <trigger>` | read | F | 2 |
| `solution list <env>`, `solution flows <env> <solution>` | read | D | 3 |
| `connref list <env>`, `envvar list <env>` | read | D | 3 |
| `connection list <env>` | read | P, else A | 3 |

`flow list` with `--source all`, the default, reads both surfaces and joins them (section 8). If
one of the two could not be read, the list is printed with what was found, says which surface is
missing and why, and exits 4. Naming a source asks for that source alone, and the output says
which kind of flow it cannot contain.

`run list` reads the flow service because that view is the one Microsoft calls lossless (Docs).
The service keeps runs for 30 days from their start (Docs), and the output says so, so that an
empty list is not read as "it never ran". `--source dataverse` and `--source ppapi` exist for a
sign-in that has no consent for the flow service. Both read the Dataverse `flowrun` copy, which
Microsoft describes as "not 100 percent lossless", holds 28 days by default and shows only rows the
caller owns (Docs). Such a list is marked `lossy`, carries the ingestion gaps recorded in
`flowevents` when they can be read, and exits 4 when any are found.

`flow definition` writes sorted, indented JSON holding the definition, the connection references,
the state, every identifier and the shape it was read in (section 8). It **warns** when a value
looks like a secret: a JWT, a `sig=` query value, a header named `Authorization` or `x-api-key`
with a literal value (wals#1, m365#6418). It never removes anything.

#### Administration

Everything that needs an administrative route lives under `admin`, so the route and the role are
visible in the command. No other command falls back to an admin route (m365#3709: the service has
an admin form for some calls and not for others).

| Command | Class | Surface | From |
|---|---|---|---|
| `admin flow list <env> [--deleted]` | read | F (v2) | 4 |
| `admin flow get <env> <flow>`, `admin flow owners <env> <flow>` | read | F | 4 |
| `admin flow uses <env> --connector NAME` (which flows call a connector) | read | P | 4 |
| `admin run list <env> <flow>` | read | F | 4 |

The v2 admin list returns identifiers only (Docs). `admin flow list` says so and does not call
`get` once per flow unless `--details` is given, with a count of the requests it will make.

#### Writes

| Command | Surface | Recovery | From |
|---|---|---|---|
| `flow disable <env> <flow>`, `flow enable <env> <flow>` | D, else F | the reverse command | 6 |
| `run cancel <env> <flow> <run>` | F | **none** | 6 |
| `run resubmit <env> <flow> <run>` | F | **none** | 6 |
| `flow owner add`, `flow owner remove` (co-owners only) | D, else F | the reverse command | 7 |
| `flow update <env> <flow> --from FILE` | D, else F | the backup written before the write | 7 |
| `connref bind <env> <reference> <connection>` | D | plan records the earlier connection | 7 |
| `envvar set <env> <name> --value V` | D | plan records the earlier value | 7 |
| `admin flow restore <env> <flow>` | F | delete again | 7 |
| `flow delete <env> <flow>` | D, else F | 21 days, by an administrator (Docs) | 7 |

**Not offered in v1:** create, run, the trigger address (`listCallbackUrl` returns a credential),
regenerating a trigger key, cancelling every run of a flow, changing the owner, solution export
and import, connection create and delete, deleting run rows or changing their retention.

---

## 4. Architecture

### 4.1 Which sibling to follow

**`spo` is the template**, and through it `purview`. `spo` already has what this tool needs most:
several hosts with a token each, a route list that owns the host, reads that are `POST`s, a
completeness type and writes that are read back. Three things are new here: one of the hosts is
unsupported, one host differs per environment and has to be discovered, and one object lives on
two surfaces under different identifiers.

### 4.2 Crate layout

The layout once every phase is built. Each file arrives with its first use.

```text
src/
  main.rs, lib.rs, cli.rs     as spo: execute() and execute_with(Env) -> Outcome
  env.rs                      endpoints, store, clock, streams, browser, interrupt
  auth.rs  token.rs           device code, PKCE; TokenProvider keyed by Resource
  cloud.rs                    the cloud table: authority, hosts, audiences. The only source of origins
  secrets.rs config.rs origin.rs redact.rs trace.rs output.rs poll.rs
  error.rs                    the error classifier (section 4.6)
  ids.rs                      EnvironmentId, FlowRef, RunId, OrgHost
  odata.rs                    ODataLiteral, ODataExpr
  capability.rs               Need, Capability, have/missing/unknown (section 6)
  routes.rs                   ReadRoute, ReadPost, WriteRoute: every request the tool can send
  http.rs                     the one transport: origin check, retry, bounds, tracing
  surface/
    flow.rs                   api.flow.microsoft.com, maker and admin forms
    dataverse.rs              the org host: workflows, flowruns, solutions, references, variables
    ppapi.rs                  api.powerplatform.com
    powerapps.rs              connections
  model/  wire.rs definition.rs inventory.rs
  commands/                   one file per noun; doctor.rs
  safety.rs                   WritePlan, approval, ApprovedWrite, Verified, the backup
contrib/                      create-pauto-app.sh, install.sh
tests/                        cli.rs, flows/, regressions.rs, routes.rs, fixtures/, support/, fixture_lint.rs
```

**Reuse.** Copy `origin`, `redact`, `trace`, `env`, `secrets`, `config`, `output`, `poll`, `odata`
and the test support from `spo` nearly unchanged. Copy `auth`, `token`, `http`, `capability` and
`safety` and adapt them. Record this in `NOTICE`. No shared crate yet, for the reason `spo` gives.

### 4.3 Requests can only come from a list

`routes.rs` holds every method and path as enum variants. A test asserts the exact set of write
routes, and another scans the source for HTTP calls made outside `http.rs` and for host or
api-version literals outside `cloud.rs` and `routes.rs` (m365#6297: two ARM addresses written out
in a command were missed by a host move for nine months).

**A route is one row of data** (R-05, R-06):

| Field | Example |
|---|---|
| Resource | `FlowService` |
| Path template | `/providers/Microsoft.ProcessSimple/environments/{env}/flows/{flow}/runs` |
| API version | `2016-11-01` |
| Form | maker, or admin (`/scopes/admin/`). A route has an admin form only if the service does |
| Caller kinds accepted | delegated; app-only; app-only as a management app |
| Support | supported, or unsupported |
| Evidence | Observed, Docs, Community or Assumption, with the date of the last check |

`--verbose` prints the row a request used. An error names the route, so that "Microsoft may have
withdrawn this" can be said with the facts a maintainer needs.

### 4.4 Three request kinds

| Kind | Examples | Retry |
|---|---|---|
| `ReadRoute` | any `GET` | yes |
| `ReadPost` | the flow checker (`checkFlowErrors`, `checkFlowWarnings`), the Power Platform API resource query | yes; each variant carries a note showing why it changes nothing |
| `WriteRoute` | everything else | **never**, only through `ApprovedWrite` |

`listCallbackUrl` and `regenerateAccessKey` are `POST`s that reveal or replace a credential. Both
are absent from the list in v1.

### 4.5 Transport rules

- **Origins.** A request goes only to an origin that `cloud.rs` allows. Redirects are disabled.
  The fixed hosts are exact. A Dataverse host comes from an environment record and must match a
  suffix of the cloud table **on a dot boundary** before a token is asked for it. Microsoft's .NET
  client tests with a substring match (`Utils.cs:259-281`, Community), which
  `crm.dynamics.com.example.net` passes.
- **No host is built from an identifier** (R-07). Not the per-environment Power Platform host that
  FlowAgent derives, and not `{id}.crm.dynamics.com` (rcb#6). If the per-environment host becomes
  necessary, it is read from the environment record and checked like a Dataverse host (Q9).
- **A paging link gives a path and a query, never a host** (R-08). The flow service has answered
  with a `nextLink` on a regional host with a port, `emea.api.flow.microsoft.com:11777`, for which
  no token can be had (m365#1114). The link's path must be the collection of the first request.
  It is then sent to the route's own host. A Dataverse `@odata.nextLink` must name the same org
  host and entity set and is sent unchanged. Whether the first of these still happens is Q10.
- **Content links carry no token.** An action's `inputsLink` and `outputsLink` are signed
  addresses. Sending `Authorization` with one fails with
  `DirectApiRequestHasMoreThanOneAuthorization` (Community). The host must match the content
  suffix of the cloud table; one reported form is
  `{env}.environment.api.powerplatformusercontent.com` (rcb#12; Assumption, Q11). The links are
  **secrets**: registered with the redactor, never printed or traced.
- **Retries, reads only.** Three attempts on connection errors, 429, 502, 503 and 504, honouring
  `Retry-After` in both forms up to 60 s, otherwise exponential back-off with jitter. The wait can
  be interrupted. Never without a limit (m365 `request.ts:202`; tf#1246: 401 retried for ever;
  sc#511).
- **Writes** are sent once. A timeout, 408, 429, 5xx or unreadable success leaves the outcome
  unknown, and a read follows to find out what happened. The result is then `unverified` whatever
  that read shows. Any other 4xx, or a connection that could not be opened, is a plain failure.
- **Dataverse solution operations run one at a time** in an environment, and the next is answered
  503 with code `0x80071151` (tf#413). On a read that is a wait. On a write it is "busy, nothing
  sent twice".
- **Headers.** `User-Agent: ms-powerautomate-cli/<version>`. A fresh `x-ms-client-request-id` on
  every request, printed with every error. Dataverse requests send `OData-Version: 4.0`,
  `OData-MaxVersion: 4.0` and `Prefer: odata.maxpagesize=…`, and do not ask for every annotation.
- **Limits.** 8 MiB per JSON body, except a definition, which may be larger and is streamed to a
  file (pp#302: a definition cut at a fixed size). Every request has a timeout.
- **TLS and proxies.** One HTTP client. System trust store plus `--ca-bundle`. No flag disables
  verification.
- **Check status, then content type, then parse** (R-13). A sign-in or proxy page with HTTP 200 is
  an error that quotes its first bytes.

### 4.6 Errors

The classifier uses the HTTP status and the service's code. It **never uses message text**: users
and tenants are localised, and three of the surveyed clients decide on English substrings.

**Every part of an error body is optional** (R-12). The flow service has sent
`{"error": "<string>"}` where an object was expected (m365#5715). Dataverse documents that
`error.code` "is frequently empty", and a 401 can have no body or a page of HTML (Docs). The
Power Platform API documents no body for 401, 403 or 500.

| Error | Recognised by | Message must say |
|---|---|---|
| `NotFoundOrHidden` | 404 | missing, **or** hidden from this identity, **or** not on this surface |
| `NoDataverse` | 404 from the Power Platform API flow reads | this environment has no Dataverse database (Docs), not "no such flow" |
| `AccessDenied` | 403 | the identity, the host, and the likely causes of section 6.4 |
| `NotAnOwner` | `ConnectionAuthorizationFailed`, or 403 naming a connection | you are not an owner of this flow or cannot use its connections (m365#2449) |
| `PrivilegeDenied` | Dataverse 403 | the service's own message, which names the missing privilege |
| `WrongCallerKind` | "The x-ms-client-scope header must not be null or empty" as a code, or the declared caller kind checked before sending | this route needs a signed-in user (m365#1048) |
| `EndpointWithdrawn` | `ArmEndpointDeprecatedForNewClients` and codes like it; an unknown api-version | Microsoft may have withdrawn this route; the route row and request id |
| `Throttled` | 429; Dataverse `0x80072322`, `0x80072321`, `0x80072326` | how long was waited |
| `SolutionBusy` | 503 with `0x80071151` | another solution operation is running in this environment |
| `Changed` | 412 | the flow changed since the plan; run it again |
| `FlowIsOff` | `WorkflowTriggerIsNotEnabled` | the flow is off |
| `ConsentRequired` | `AADSTS65001`, `AADSTS650057`, `AADSTS650052` | which resource, and who can consent |
| `ClaimsChallenge` | 401 or 403 with a claims challenge | Conditional Access wants a new sign-in |

The codes come from other projects' source and issues (Community) and are confirmed in PR 1.9.
`WrongCallerKind` is the one place where the only evidence is a message, so the tool does not wait
for it: each route declares the caller kinds it accepts, and the token about to be sent is checked
first (R-04).

### 4.7 Identifiers and literals

- `EnvironmentId`, `RunId` and connection names are opaque strings. Nothing validates them as GUIDs.
- `FlowRef` records **which** identifier it holds: the flow-service name, `workflowid`,
  `workflowidunique` or `resourceid` (section 8). A function that needs one kind cannot be given
  another.
- `ODataLiteral` (a value) and `ODataExpr` (a filter the user wrote) are different types. A quote
  in a value is doubled in one place (m365#4011; sc#231). Dataverse keys are built in one place.
- A name never becomes a file name. `--out` is decided before the first request, and a default
  file name is built from the id (m365#3404, #6215).

### 4.8 Paging and completeness

- One paging function serves every list. It follows links under the rule of section 4.5, stops on
  a repeated link or the page ceiling, and then reports exit 4 and `complete: false` (R-14).
- Every list sends an explicit page size. An admin list of thousands of flows timed out at the
  gateway without one, and worked at 250 (m365#5697). On a gateway timeout the error says the page
  size can be lowered.
- Dataverse lists send `$orderby` ending in the key, so pages do not overlap.
- The Power Platform API answers **204 for an empty list** (Docs). That is `[]`.
- Its policy lists "paging is introduced to existing collections" as a non-breaking change (Docs),
  so an unpaged route is read by the paging function all the same.
- A count from the service is never trusted over the rows. Dataverse counts stop at 5,000, and at
  500 on the elastic `flowrun` table (Docs).
- `--limit N` is the only way to ask for fewer, and the output says that it was limited.
- `--verbose` prints pages and items read, so that "it returned 5 of many" can be reported with
  facts (m365#5981, never explained).

### 4.9 Definitions

A definition is the thing people will keep, compare and, later, send back. Four rules:

- **Bytes first.** The answer is kept as received. `flow definition --raw` writes it unchanged.
  The default output is the same JSON with keys sorted, for `diff`.
- **The shape is recorded.** The flow service returns actions in a runtime shape
  (`host.connectionName`, `authentication`), and the Dataverse save wants a design shape
  (`host.connectionReferenceName`) (Community, pp#287, #346, rcb#15). Microsoft's Dataverse sample
  contradicts part of that (Docs). The file says which surface it came from, and `flow update`
  refuses a file whose shape does not suit the surface it would write to. Q14 settles the rest.
- **Unknown keys survive.** `clientdata` is merged into, never rebuilt. `flowforger` rebuilds it
  and drops what it does not know (Community).
- **Never in a list.** A list never selects `clientdata`.

---

## 5. Authentication and configuration

### 5.1 App registration

The tool ships **no client id**. Each tenant registers its own single-tenant public client, as with
the siblings. `contrib/create-pauto-app.sh` does this with a dry run by default, and a one-page
request states the permissions and why, for a user to send to an administrator.

| Resource | Application id | Delegated permissions by `--access` | Label |
|---|---|---|---|
| Power Automate ("Microsoft Flow Service") | `7df0a125-d3be-4c96-aa54-591f83ff541c` | `read`: `Flows.Read.All`, `Activity.Read.All`. `write`: adds `Flows.Manage.All` | Community. No Microsoft page lists these (Q1) |
| Power Platform API | `8578e004-a5c6-46e7-913e-12f58912df43` | `EnvironmentManagement.Environments.Read`, `PowerAutomate.Flows.Read`, `Connectivity.Connections.Read`, `Connectivity.Connectors.Read` | Docs |
| Dataverse ("Dynamics CRM") | `00000007-0000-0000-c000-000000000000` | `user_impersonation` | Docs |
| PowerApps Service | `475226c6-020e-4fb2-8a90-7a972cbfc1d4` | `User`, only if `connection list` must fall back to the Power Apps API | Docs |

All levels add `openid`, `profile` and `offline_access`.

**Three things a user must be told at sign-in.**

1. **Each resource is optional.** A tenant may consent to the two supported resources and refuse
   the flow service. The tool then works with solution flows and lossy run lists, and `doctor`
   shows exactly that. A tenant may consent to the flow service alone, and the tool then sees
   every flow the user owns and no solutions.
2. **Dataverse has no read-only permission.** `user_impersonation` gives the tool everything the
   user's security roles allow in that environment (Docs). The `admin` levels add no permission
   either: an administrative route answers according to the caller's role.
3. **So the access level is enforced by the tool**, before any network call, and recorded with the
   credential. It is a safety catch, not a security boundary, and `auth status` says so.

### 5.2 Hosts and tokens

```rust
pub enum Resource { FlowService, PowerPlatformApi, PowerApps, Dataverse(OrgHost) }
```

- One refresh token redeems each, after its own consent. Tokens are cached by resource, and for
  Dataverse by org host. A test asserts that no token is ever sent to another resource's host.
- Tokens are keyed by tenant, client, account and resource (sc#494: a cache keyed too coarsely
  served one tenant's token to another).
- The authority is tenant-specific. `common` fails for the flow audience with `AADSTS50059`
  (Community, civ#6).
- Scopes are asked for by name, not as `.default`, which failed with `AADSTS650051` on an app
  holding incrementally consented scopes (Community). The exact spelling Entra accepts for the
  flow audience is Q2.
- **The cloud table** has one row per cloud with separate columns for the sign-in authority and
  each service host (m365#6093: GCC signs in at the public authority and uses its own hosts). The
  public row is enabled. The other rows are filled from the research, marked unverified, and
  refused in v1 with a message that says so.
- **The Dataverse host of an environment** comes from that environment's record
  (`linkedEnvironmentMetadata.instanceApiUrl` or `instanceUrl`), read through the Power Platform
  API or the flow service. `--dataverse-url` at `auth login` or on a command overrides it, for a
  sign-in that can reach neither. An environment with no database has no host, and every Dataverse
  command says so. Which fields a maker is given is Q4.
- Failure on one resource does not end the session; `doctor` shows it.
- A sign-in ends with a verified call, or fails with the `AADSTS` code.

### 5.3 App-only (phase 5)

Three kinds of caller are allowed different things, and a 403 does not say which is missing
(tf#388, #969, #1328).

| Caller | Flow service | Power Platform API | Dataverse |
|---|---|---|---|
| Delegated user | yes | yes | by security role |
| Service principal, management application | partly: "where a license isn't required" (Docs). Reported not to see flows outside solutions (Community) | role assignment, in preview (Docs) | no, unless also an application user |
| Service principal, application user in the environment | no | no | by security role |

Phase 5 supports the third kind first, with a certificate, because it is scoped to one environment.
**The tool never registers a management application**, and `doctor` says what one is before a user
makes one: tenant administration with no finer grain (Docs).

### 5.4 Storage

As in `spo`: credentials only in the operating system's store, one item per account and
registration, `config.json` without secrets, modes 0600 and 0700, atomic writes, and an account
key bound to one `tid` and `oid`. The keyring service name is `pauto`. Backups of definitions
(section 7.1) go under the configuration directory with mode 0600, and may hold whatever a maker
typed into an action.

---

## 6. Capabilities: "what can I actually do?"

Built first, as in `spo`. We do not know which kind of account the first live machine will have,
nor which resources its tenant will consent to.

### 6.1 Rules of the permission model

1. **Delegated access is the intersection** of what the app was granted and what the user can do.
2. **A flow is visible to its owners.** An owner, a co-owner and a run-only user can each do
   different things (Docs). A flow outside a solution cannot change owner at all: "the owner is
   part of the flow identity" (Docs).
3. **An administrator can see every flow and change none** until made an owner or co-owner (Docs).
   The admin routes are separate requests, and not every call has one (m365#3709).
4. **A co-owner can use the flow's embedded connections**, which keep the rights of whoever made
   them (Docs). Adding a co-owner is therefore a grant of access to data.
5. **Dataverse rights are security roles in one environment.** Rights over the environment do not
   give access to its data (Docs).
6. **Policy can override permission.** A data loss prevention policy suspends a flow within 24
   hours, and a lost licence turns one off after 14 days (Docs).
7. **A new environment refuses its creator for some minutes** (tf#452, #1199). A 403 there is not
   a verdict.

### 6.2 What each persona can do

D is documented, C is community, I is inferred. The live checks replace C and I.

| Operation | Maker | Environment admin | Platform admin | Management app | Application user |
|---|---|---|---|---|---|
| List own flows, flow service | yes C | yes C | yes C | partly D | no I |
| List every flow in an environment | no I | Dataverse rows only I | admin v2 list C | admin v2 list C | Dataverse rows only I |
| Flows outside solutions | own C | no I | admin routes C | reported no C | no D |
| Read a definition | owned C | solution flows I | admin get C | admin get I | solution flows I |
| Run history with action content | owned C | not established | run list only C | not established | no I |
| Run history, Dataverse copy | own rows D | by role I | by role I | no I | by role I |
| Solutions, references, variables | by role D | yes D | by role D | no D | by role D |
| Three documented flow reads | 403 or own, Q8 | Q8 | yes D | role assignment, preview D | no I |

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
Commands     flow list                unknown  depends on the environment
Commands     admin flow list          unknown  not tried: access level read does not use it
```

`doctor --env <env>` adds: whether the environment has a database and its host; a token for that
host; `WhoAmI`; whether the caller may read `workflow`, `flowrun`, `solution`,
`connectionreference` and the environment variable tables; whether the flow service lists flows
there; whether `flowrun` retention is on, and for how long.

Every command declares its needs as data (`Need`) beside its definition, with **alternatives**:
`flow list` needs the flow service or Dataverse. A Dataverse need names a table and a privilege,
not a scope. `doctor`, `--help`, the 403 message and `docs/auth.md` are generated from it.

### 6.4 Explaining a refusal

A 403 lists only the causes that fit the evidence, in this order: the access level is too low; no
consent for that resource; this route needs a signed-in user; not an owner of the flow; no security
role in the environment, with the privilege Dataverse named; an administrative route without the
role; a new environment still being prepared; Conditional Access. It never claims certainty the
response does not support.

Two messages of the service are translated, because they mislead: "You are not permitted to make
flows in this environment" has meant a wrong environment name and a wrong cloud (m365#4165, #2795).
The tool resolves the environment first and reports "environment not found" from that step.

### 6.5 Elevation is always explicit

When an administrator cannot read a flow's runs or change it, the tool **says so and stops**. It
never adds them as an owner on the way to something else.

---

## 7. Safety design

### 7.1 Plan, back up, approve, send, read back

As in `spo`: a write runs read-only preflight and builds a `WritePlan` (account, environment,
host, method, path, body, effects, warnings, SHA-256 digest). `--dry-run`, `--yes`, a prompt or
`--expect-digest` decides. Only `safety.rs` can create an `ApprovedWrite`, and only that can be
sent, once.

Two steps matter more here than in SharePoint.

**Back up before the write.** A flow outside a solution has no version history (Docs), so for it
the copy the tool saved is the only way back. Before `flow update`, `flow delete`, `connref bind`
and `envvar set`, the tool saves what it read (the definition and references, the state, the
modified time, the ETag; or the earlier connection or value) and prints the path. A write whose
backup could not be saved is not sent.

**Read back after the write** and report `verified`, `different` or `unverified`; the last two
exit 4. The service makes this necessary:

- a delete of a flow that does not exist answered 204, and a real delete answered 200 with an empty
  body (Community);
- turning a flow on is a remote validation that can fail and leave it off; 204 means the row
  changed, not that the trigger registered (Community);
- a rejected save still changed the connection references (FlowAgent's `partially_applied`);
- `StageSolution` fails with HTTP 200 (tf#348).

### 7.2 Rules for every write

1. **Pin the version.** A Dataverse `PATCH` sends `If-Match` with the ETag read in preflight.
   Without `If-Match` a Dataverse `PATCH` is an upsert and can create a row (Docs). Microsoft's own
   sample sends `If-Match: *`, which overwrites other people's edits; this tool never does. If the
   table does not enforce tags (`IsOptimisticConcurrencyEnabled`, Q13), the write is refused unless
   forced, and then the modified time is compared before and after.
2. **The flow service offers no documented `If-Match`** (Q15). There the tool reads the flow again
   just before sending and refuses if it differs from the plan.
3. **A failed check is not a "no".** Only a 404 means absent. cli-microsoft365's `flow remove`
   looks at a field its HTTP library does not provide, so a missing flow is never noticed.
4. **Send only what changes.** State is one request, a definition another, and never both in one,
   although Microsoft's sample does that: if activation fails, what happened to the rest is not
   documented.
5. **Never drop a connection reference.** `flow update` compares the references in the file with
   those in the flow and refuses a file that would remove one (pp#392).
6. **No hidden side effects.** Never add an owner, turn a flow off to edit it, add to a solution or
   rebind a reference on the way to something else.
7. **A managed flow is refused.** A direct change makes an unmanaged layer that later imports do
   not overwrite (Derived).
8. **Know what else a request changes.** An api-version once decided whether a rename made an
   environment Managed (tf#588). Each write route pins its version, and the read-back compares
   fields the user did not touch.

### 7.3 Approval by risk

| Risk | Examples | Approval |
|---|---|---|
| Reversible | disable, enable | `y` or `--yes` |
| Replaces or removes | `flow update`, `flow delete`, `connref bind`, `envvar set` | `y` or `--yes`, with the loss and the backup path stated |
| Changes who has access | owner add or remove | the plan lists **who gains or loses access, and to which connections**; `y` or `--yes` |
| Cannot be undone | `run resubmit`, `run cancel` | type the run id; `--yes` works only with `--expect-digest` |
| Affects more than one flow | `connref bind`, `envvar set` | the plan lists every flow that uses the reference or variable; as "cannot be undone" when it cannot list them |

`run resubmit` repeats every side effect of the original run with the original input (Community).
The plan says so in those words and names the trigger kind.

### 7.4 Untrusted content and secrets

As in `spo`: terminal sanitising, `--wrap-untrusted` for names, descriptions, action inputs and
outputs and error messages, and a redactor on every output including `--trace`.

The redactor also knows content links, trigger addresses and their `sig` values, and the values
of environment variables. A trace never holds `clientdata`, a variable's `value` or `defaultvalue`,
the `credentials` column, or the content of an action, unless `--trace-bodies` is given. Variable
values are masked in output unless `--show-values` is given, and a variable of the secret type
holds a Key Vault reference that is shown as a reference (Docs).

A run's inputs and outputs are **other people's data**: mail, files, records. `run content` writes
to a file the user named and prints nothing to the terminal by default.

---

## 8. Data model

- `wire.rs` types tolerate unknown and missing fields and keep the raw JSON. The admin and the
  maker answer for a flow are different types: the admin one has `definitionSummary` and no
  `definition` (m365#2984).
- **One flow, four identifiers.**

  | Identifier | Where | Note |
  |---|---|---|
  | flow-service `name` | `api.flow.microsoft.com/…/flows/{name}` | What the portal address shows |
  | `workflowid` | Dataverse primary key | "across all imports" (Docs); what the Power Platform API calls `workflowId` |
  | `workflowidunique` | Dataverse | "this installation" on one Microsoft page, "internal use" on another |
  | `resourceid` | Dataverse | "internal use"; `flowforger` treats it as the flow-service name |

  Two clients close to Microsoft map these differently, and both carry a fallback (Community). The
  tool resolves a flow once into a record of all four, shows them in `--json`, and **joins only on
  a link the service states**: the flow-service object's `properties.workflowEntityId` (Community;
  Assumption, Q12). Where no link is stated, a flow seen on both surfaces is listed twice and the
  output says the two could not be matched. It never guesses that one id equals another.
- **Inventory.** `flow list --source all` returns one row per flow with `seen_on`, the kind
  (in a solution or not), the state from each surface, and the owner's id from each surface.
- **State.** `on`, `off`, `suspended`, `deleted`, plus the raw value from each surface and the
  reason text. The only suspension reason with a code is the data loss prevention one (Docs).
- **Run status is two enums.** The flow service says `Succeeded`, `Running`, `Failed`, `Cancelled`
  (Community). The Dataverse copy is documented as "Success, Failed, or Cancelled" in a free
  string (Docs). They are not unified until seen (Q16).
- **Owners.** A principal's id, its type, the role (`Owner`, `CanEdit`, `CanView`) and the surface
  that said so. The flow service's permissions list gives no display name (Community). For a
  solution flow the owner is a Dataverse user, not an Entra object (m365#5373). "Orphaned" is not a
  flag anywhere: `flow owners` reports whether each principal is disabled or missing when it can
  tell, and `unknown` when it cannot.
- **A missing action status is "unknown".** `flowforger` reports a missing action as `Skipped` and
  a missing trigger status as `Succeeded` (Community).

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
A rule may not be dropped without editing this table.

| Rule | Requirement | From | PR |
|---|---|---|---|
| R-01 | A failed sign-in never looks like success; it carries the `AADSTS` code | civ#6; rcb#3 | 1.1 |
| R-02 | The tool acts as the account it names, and names it before a write. No borrowed token | wals PR 2 | 1.1 |
| R-03 | A token is keyed by tenant, client, account and resource, and never reaches another host | sc#494; m365#2573 | 1.2 |
| R-04 | A route refuses a caller kind it does not accept, before sending | m365#1048, #3894 | 1.3 |
| R-05 | The route owns host, audience, api-version and admin form. No such literal elsewhere | m365#2091, #2398, #2923, #6297 | 1.3 |
| R-06 | `--as-admin` does not exist. Admin forms are separate commands, only where the service has one | m365#3709 | 4.1 |
| R-07 | No host is built from an identifier | pp#254 and 19 more; rcb#6 | 1.2 |
| R-08 | A paging link supplies a path and a query, held to the first request's collection | m365#1114; `odata.ts:40` | 1.3 |
| R-09 | A host from an answer is matched by suffix on a dot boundary before any token | sc#520; `Utils.cs:259` | 1.2 |
| R-10 | A content link is fetched with no `Authorization`, from an allowed suffix, and is redacted | m365#1051; rcb#12 | 2.3 |
| R-11 | Errors are classified by status and code; tests use a German error body | sc#367 | 1.3 |
| R-12 | An error body that is a string, empty, HTML or without a code is still an error with a request id | m365#5715; sc#96, #117 | 1.3 |
| R-13 | HTML or text with status 200 is an error; so is a failure inside a 200 | tf#474, #348 | 1.3 |
| R-14 | Every list reaches the end or exits 4; an empty list is `[]`; 204 is empty | m365#776, #2458, #5646 | 1.3 |
| R-15 | A list built from two sources is their union, without duplicates, and says what each gave | m365#6171, #2585 | 1.6 |
| R-16 | A count from the service never replaces the rows | Docs (5,000 and 500) | 1.3 |
| R-17 | Retry is bounded, reads only, both `Retry-After` forms, interruptible | m365 `request.ts:202`; tf#1246; sc#511 | 1.3 |
| R-18 | A `FlowRef` cannot be used as another kind of id; ids are never assumed equal | m365#7695; rcb#7 | 1.5 |
| R-19 | An environment or run id that is not a GUID is accepted | m365#7678; rcb#7 | 1.5 |
| R-20 | A quote in a name survives a filter; a name never becomes a file name | m365#4011, #3404 | 1.5 |
| R-21 | A definition of 5 MiB comes back whole, byte for byte with `--raw` | pp#302; ninihen1#4 | 1.7 |
| R-22 | Unknown keys of `clientdata` survive a read and a write | `flowforger`; pp#392 | 7.2 |
| R-23 | A missing status is `unknown`, never a guessed value; an error is never replaced by cached data | `flowforger`; kaael1 | 2.2 |
| R-24 | 404 is worded "missing, hidden, or not on this surface", and the other surface is tried before saying so | pp#301 | 1.6 |
| R-25 | "No Dataverse" is told apart from "no such flow" | Docs | 1.6 |
| R-26 | A run list from the Dataverse copy is marked lossy and reports ingestion gaps | Docs | 2.4 |
| R-27 | `--verbose` and `--trace` contain no token, content link, trigger address or variable value | wals#1; m365#6418 | 1.3 |
| R-28 | An exported definition that holds a secret-shaped value produces a warning | wals#1 | 1.7 |
| R-29 | A write is sent once, whatever the answer | m365 `request.ts:202`; FlowAgent | 6.1 |
| R-30 | Every write is read back; an empty 2xx is not success | m365 `flow-remove.ts:57`; civ notes | 6.1 |
| R-31 | A Dataverse `PATCH` always carries `If-Match` with a real tag | sc#149; Docs | 6.1 |
| R-32 | A backup exists on disk before a replacing write is sent | FlowAgent | 7.2 |
| R-33 | `flow update` refuses a file that would remove a connection reference | pp#392; rcb#15 | 7.2 |
| R-34 | State and definition are never changed in one request | Docs sample | 6.2 |
| R-35 | Output mode never changes control flow | m365#5583 | 1.3 |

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
  the Power Apps API, two Dataverse orgs, a content host, identity and a "foreign" host are
  **separate mock servers**, so a request or a token on the wrong host fails the test. A request
  that no test expected answers 418.
- **Persona suites.** Each read command runs against the same fixture environment as a maker, an
  environment admin, a platform administrator and an application user, and with each resource's
  consent missing in turn. Expected statuses come from `docs/api-notes.md` once observed.
- **Shape fixtures** for both surfaces' answers for one flow, the admin and maker forms, and each
  odd error body of section 4.6.
- Property tests cover OData literals, id parsing, the suffix match and `sanitize`.
- Only synthetic data: `contoso.example` people, `contoso.crm.dynamics.com`, and
  `00000000-0000-4000-8000-…` ids. The public-data lint is copied from `spo` and extended to refuse
  any other `*.dynamics.com` org and any `Default-<guid>` that is not synthetic.

**Documentation:** `man/pauto.1`, `README.md`, `AGENTS.md`, `SKILL.md`, `docs/auth.md`,
`docs/safety.md`, `docs/command-reference.md`, `docs/troubleshooting.md`, `docs/api-notes.md`, and
`docs/routes.md`, generated from the route table with each row's support and evidence.

**CI and release** are copied from `spo`: Linux, macOS and Windows; `clippy -D warnings`;
`cargo deny`; the lint workflow; signed and notarised macOS builds; the Homebrew tap. Versions stay
pre-releases until the live checks of PR 1.9 are done.

**New dependencies** beyond `spo`'s: none expected in phases 0 to 4.

---

## 11. Implementation plan

Each PR carries its tests and documentation and ends with the standard checks. A PR marked **live**
needs a machine with access to a tenant. **Read-only phases come first.**

### Phase 0: scaffold

- **0.1 Skeleton.** Manifest, `version`, `Env`, errors, output, config, redactor, lint, CI,
  `NOTICE`. Re-read each line of section 9.3 in source.

### Phase 1: identity and first reads. *The build to take to the live machine*

- **1.1 Sign-in.** Device code and browser, credential store, access levels. R-01, R-02.
- **1.2 Cloud table and tokens.** Resources, suffix match, one refresh token. R-03, R-07, R-09.
- **1.3 Transport.** Routes as data, retries, paging, error classifier, trace. R-04, R-05, R-08,
  R-11 to R-14, R-16, R-17, R-27, R-35.
- **1.4 Environments.** `env list`, `env get`, discovery of the Dataverse host.
- **1.5 Identifiers.** `ids.rs`, `odata.rs`, target resolution. R-18 to R-20.
- **1.6 Flow reads.** `flow list` over both surfaces and the join, `flow get`. R-15, R-24, R-25.
- **1.7 Definitions.** `flow definition`. R-21, R-28.
- **1.8 `doctor`** and the `Need` of every command so far. App registration script, the
  administrator request, `docs/auth.md`.
- **1.9 Live checks.** Section 11.1. Results go into `docs/api-notes.md`, and labels here change.

**Release v0.1.0** (read-only).

### Phase 2: run forensics (read-only)

- **2.1** `run list`, with filters and paging. **2.2** `run get`, `run actions`, repetitions (R-23).
  **2.3** `run content` (R-10). **2.4** The Dataverse and Power Platform API run sources (R-26).
  **2.5** `trigger list`, `trigger history`. **2.6 live:** compare a run with the portal, for a
  flow with a loop, a child flow, a failure and secure inputs.

### Phase 3: what a flow depends on (read-only)

- **3.1** `solution list`, `solution flows`. **3.2** `connref list`, `envvar list`, with masking.
  **3.3** `connection list`. **3.4** `flow connections`. **3.5** `flow owners`. **3.6 live.**

### Phase 4: administration (read-only)

- **4.1** `admin flow list`, `get`, `owners`, `--deleted` (R-06). **4.2** `admin flow uses`.
  **4.3** `admin run list`. **4.4 live**, as a Power Platform administrator.

### Phase 5: app-only

- **5.1** Certificate sign-in as an application user. **5.2** `doctor` for apps. **5.3 live.**

### Phase 6: first writes

- **6.1** `safety.rs` with backup and read-back (R-29 to R-31). **6.2** `flow disable`, `flow enable`
  (R-34). **6.3** `run cancel`, `run resubmit`. **6.4 live**, on a flow made for the purpose in an
  environment the maintainer names.

### Phase 7: writes that replace

- **7.1** `flow owner add` and `remove`. **7.2** `flow update` (R-22, R-32, R-33). **7.3**
  `connref bind`, `envvar set`. **7.4** `flow delete`, `admin flow restore`. **7.5 live**, in a
  **test environment only**.

### 11.1 First session on the live machine

Everything here is read-only. Without an app registration and consent nothing works, so step 1 is
worth starting **before** the code is ready.

1. **Get a registration**, with whichever of the three resources the tenant will consent to.
   Record which were refused: that is a finding.
2. Clone, `cargo test`, `cargo build --release`.
3. `pauto auth login --client-id … --tenant-id …`
4. `pauto doctor`. **This tells us which resources and which persona we have.**
5. `pauto env list`, then `pauto doctor --env` for the default environment, one with Dataverse,
   and one the account cannot open.
6. `flow list` with each `--source`, `flow get` and `flow definition` for a flow in a solution and
   one outside, each with `--trace DIR`. Keep `DIR` outside the repository.
7. Record answers to section 12's questions in `docs/api-notes.md`: status codes, field names and
   types. **Never** copy names, addresses, ids or counts from the tenant, and never commit a trace.

| If `doctor` shows | Do next |
|---|---|
| Flow service and Dataverse | Phase 2, then 3 |
| Flow service only | Phase 2. Phase 3 can be built but not checked |
| Supported resources only | Phase 3, and 2.4 before 2.1 |
| A Power Platform administrator | Phase 4 after 2 |
| No delegated consent, but an application user | Bring phase 5 forward |

---

## 12. Decisions, open questions and risks

### 12.1 Decisions for the maintainer

| | Question | Proposed |
|---|---|---|
| D1 | Name of the binary | `pauto`. `flow` is the binary of a widely installed type checker, `pa` is two letters with other meanings, `pac` is Microsoft's. Alternatives: `automate`, `flows` |
| D2 | Use the unsupported flow service at all? | Yes, labelled, with supported routes kept beside it. Without it the tool cannot see flows outside solutions or what a run did |
| D3 | How far should writes go? | Phases 6 and 7 as listed. Never create, run, import, or cancel every run |
| D4 | Is there a test environment, and which resources will the tenant consent to? | Not known. Phase 6 does not ship without a named environment |
| D5 | Report the defects of section 9.3 upstream? | As `spo` decided: no, the focus is this project |
| D6 | A default environment for reads (`env default`)? | Yes. `spo` has no remembered site, but an environment id is a GUID nobody types twice |

### 12.2 Questions only a live tenant can answer

The research lists 29 questions for the flow service and 20 for Dataverse. These are the ones the
design depends on.

| | Question | PR |
|---|---|---|
| Q1 | Does a public client holding only `Flows.Read.All` and `Activity.Read.All` get a token the flow service accepts? Can a user consent without an administrator? | 1.9 |
| Q2 | Which scope spelling does Entra accept for the flow audience, and does device code need "Allow public client flows"? Docs and one community record disagree | 1.9 |
| Q3 | Does a read-only flow scope refuse `start`, `stop` and `resubmit`? Is `Activity.Read.All` needed for runs? | 1.9 |
| Q4 | Which environment read gives a maker the Dataverse host, and under which field names? | 1.9 |
| Q5 | Can a user consent to Dataverse `user_impersonation` on their own registration? | 1.9 |
| Q6 | Which status does each surface give for: unknown flow, someone else's flow, unknown environment, an environment without access, one without Dataverse? | 1.9 |
| Q7 | In an environment with Dataverse, does every cloud flow have a `workflow` row, or only those in a solution? | 1.9 |
| Q8 | Do the three documented reads include flows outside solutions? Do they page? What does a maker get? | 1.9 |
| Q9 | Does the environment record name a per-environment host for flows, so that it need never be derived? | 1.9 |
| Q10 | Does `nextLink` from the flow service name another host today? Default and largest page size for flows and runs? | 1.9 |
| Q11 | Which hosts serve `inputsLink` and `outputsLink`, how long do the links live, and what does a secure input look like? | 2.6 |
| Q12 | For a solution flow, which Dataverse id equals the flow-service name, and what do `workflowEntityId` and `workflowUniqueId` hold? | 1.9 |
| Q13 | Is `IsOptimisticConcurrencyEnabled` true for `workflow`? | 1.9 |
| Q14 | Does `clientdata` read back as written? Which keys sit beside `definition` and `connectionReferences`? Which shape do stored actions have? | 1.9, 7.5 |
| Q15 | Does the flow service honour `If-Match` on `PATCH`? | 7.5 |
| Q16 | `flowruns`: which column holds the flow id, do filter, order and paging work, which status strings occur, and can a co-owner see rows? | 2.6 |
| Q17 | Which run filters does the flow service accept beyond `status` and `startTime`? | 2.6 |
| Q18 | Does the flow service send `Retry-After`? Is any message localised? Record, never provoke | 1.9 |
| Q19 | Status and body of `start`, `stop`, `cancel`, `resubmit` and `DELETE`, for a real and a missing target | 6.4, 7.5 |
| Q20 | Does `admin flow restore` cover a flow deleted through Dataverse? | 7.5 |

### 12.3 Risks

| Risk | Response |
|---|---|
| Microsoft withdraws or changes the flow service, tenant by tenant | Routes are data with evidence and a date; errors name the route; a supported alternative beside each where one exists; `docs/routes.md` |
| Microsoft moves the flow service to the per-environment host only | Q9. Read the host from the environment record. Never derive it |
| No administrator will consent to an unsupported resource | The supported-only mode of section 5.1, stated honestly as smaller |
| Dataverse consent cannot be narrowed to reading | The access level, enforced by the tool; said plainly at sign-in |
| An inventory is trusted but incomplete | Exit 4; name the surface that was missing. Never "these are all your flows" from one surface |
| A run list is read as the full history | State the 30-day window and the source on every list |
| Exported definitions carry secrets into a repository | The warning of R-28; backups at mode 0600; nothing in traces |
| An agent is misled by text in a flow's name, a description or a run's output | `--wrap-untrusted`; writes need approval |
| A resubmit or an enable starts work nobody meant to start | The strictest approval tier; the plan names the trigger and what a backlog may do |
| The research itself is wrong | It was written by agents and sampled, not verified. Every dependency is an Assumption with a question |

### 12.4 Dates to watch

| Date | Change |
|---|---|
| 2027-01-15 | Unmanaged developer environments begin to be deleted; recovery turns solution flows off (Docs) |
| April 2027, in phases | Per-user Power Platform request limits replace per-flow ones, so flows not throttled before may be (Docs) |
| 2027-10-30 | Dataverse for Teams environments begin to be deleted (Docs) |
| Unknown | The Power Platform API holds `PowerAutomate.Flows.Write`, which no documented endpoint needs yet. A supported write may be coming |

---

## 13. Review history

Draft 0.1 has not been reviewed.
