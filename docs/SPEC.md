# `ms-powerautomate-cli` (`paflow`): specification and implementation plan

Status: draft 0.4, 2026-12-28. Revised after two rounds of independent review, and then for the
maintainer's decisions (sections 12.1 and 13).
Phase 0, the skeleton and the registration request, is built. Nothing here has been seen on a live tenant, so **no claim about the service is
Observed**.

Target repository: `github.com/aberoham/ms-powerautomate-cli`, MIT licence. Binary: `paflow`, a working
name (section 12.1, D1). Sibling of `ms-spo-cli` (`spo`), `ms-entra-cli` (`entra`),
`ms-purview-cli` (`purview`) and `ms-teams-cli` (`teams`).

**Reads come first, and the first writes follow at once.** Release 0.1 sends no request that
changes a tenant. The next phase adds the two writes a clean-up needs, turning a flow off and
deleting one, under the contract of section 7. Every other write waits its turn there.

**Evidence labels.** Every claim about the service carries one of these, as in `spo`:

| Label | Meaning |
|---|---|
| **Observed** | Seen in a live call and recorded in `docs/api-notes.md`, with the date |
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

`paflow` inspects Power Automate cloud flows from a terminal, for people and for agents. It must be
useful to whoever is signed in, and it must say plainly what that identity can and cannot see.

It answers three kinds of question, in this order of priority:

1. **What can I do here?** Identity, the hosts that accept it, the environments it can reach
   (`doctor`).
2. **What is there?** Environments, flows of both kinds, their definitions, connections, owners.
3. **What happened?** Runs, the actions of a run, what each received and returned, trigger history.

A fourth, **change it**, starts as soon as the inventory can be trusted: first the writes that
clean up (turn off, delete), then the rest, one planned and approved write at a time.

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

- **Any write that section 7.3 does not list.**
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
- **National clouds** in version 1 (section 5.3).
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
nearly everything (Community). `paflow` uses it too, says so in its output, and keeps a supported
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
  tool: 20 of its 45 flow issues (pp#254 and others). `paflow` never builds a host from an id.

---

## 3. Command reference

### 3.1 Global flags

With the prefix `PAFLOW_` for the matching variable: `--json`, `--results-only`, `--plain`,
`--select`, `--account`, `--env`, `--verbose`, `--timeout`,
`--no-input`, `--trace DIR`, `--wrap-untrusted`, `--ca-bundle FILE`, `--force` (overwrite a local
file only), `--version`, `--help`.

`--limit N` and `--page-size N` are flags of list commands and have no variable, so that a list
is never cut short by something set elsewhere. A `--page-size` above a route's known largest value
is refused before sending.

The write flags arrive with the first write, in phase W (section 7): `--dry-run`, `--yes`,
`--expect-digest HEX`, `--accept-unconditional`, `--no-write`, `--backup-dir DIR`. **None of them
can be set by a variable**, except `PAFLOW_NO_WRITE=1`: nothing in an environment can approve a
write. `--no-write` lets a dry run through, which sends no change. An agent that had to lift it to show a
plan would have it lifted when it matters. `--accept-unconditional` and `--backup-dir` arrive with `flow delete`, the first write that needs them.

`PAFLOW_CONFIG_DIR` moves the configuration. **No variable or flag changes an endpoint.** A
Dataverse organisation that cannot be discovered is named as the target itself, `org:<host>`
(sections 3.4 and 5.3).

**`--no-input`** means that nothing prompts: no browser, no code to type, no question. `auth login`
refuses under it before any request, except with `--certificate`, which needs no person. `auth add-resource` first tries the silent way, which is often enough, and refuses
where a person would have to sign in. **No other command ever starts a
sign-in**, with or without the flag: a token is got silently, or the command says which `auth`
command to run (section 5.2, R-39).

**The environment** is a positional argument or `--env`. `env default <env>` stores one for
reads. Human output opens by naming the environment a command read.

### 3.2 Command classes

| Class | Network | Changes |
|---|---|---|
| **local** | none | local files only |
| **auth** | identity platform | local credentials |
| **read** | `GET`, plus the listed read-only `POST`s of section 4.4 | nothing in the tenant |
| **write** | one request from the write list, sent once by `safety.rs` | what its plan shows |

### 3.3 Exit codes and the result envelope

| Code | Meaning |
|---|---|
| 0 | Success within the scope the output states |
| 1 | Failure, including argument errors and refusals. Nothing useful was read |
| 4 | Finished, but incomplete, lossy or unresolved. The output is printed whole with `outcome` |
| 130 | Interrupted |

Code 3 is a write that was declined, or that nobody was there to approve. Code 5 of the
siblings is reserved for waits and is unused.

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
    "reasons": [],
    "sources": {
      "flow-service":       {"status": "read", "pages": 1, "items": 0, "covers": "flows you own or that are shared with you"},
      "dataverse":          {"status": "not-applicable", "reason": "the environment has no database"},
      "power-platform-api": {"status": "not-requested"}
    }
  }
}
```

- A source's `status` is `read`, `failed`, `stopped-early`, `not-applicable` (the environment has no
  database), `not-consented` (this sign-in was never given that resource), `sign-in-needed` (a
  token could not be got silently) or `not-requested`.
- `covers` says what that source can contain for this caller. **No list claims to be every flow in
  an environment** except `admin flow list`, and that one says what its route omits.
- Errors are `{"error": {"code", "status", "message", "route", "request_ids"}}`.
- `--results-only` prints `results` alone on standard output. It cannot hide scope. Whenever
  `outcome` is anything but plainly complete (a reason, a limit, or a source that is neither `read`
  nor `not-requested`), the `outcome` goes to standard error as one line of JSON (R-36).
- An empty list is `[]`, never silence (m365#5646). Output mode never changes what a command does
  (m365#5583). Columns are a view; JSON is the data, with nothing copied to a second place.
- Times are UTC, RFC 3339. `--since` is inclusive and `--until` exclusive. An unknown status or
  state is kept as the service sent it, beside `unknown`.

**How the exit code is decided** (R-14, R-15, R-26). Three steps, in this order, so that no two
rules can both apply.

*Step 1: the scope is fixed before any of the data asked for is read*, once the target is
resolved and the tokens are known to be had or not.

| Invocation | Required sources |
|---|---|
| `--source X` | X. If X is unavailable (not consented, a sign-in is needed, or Dataverse in an environment without a database) the command exits 1 before reading anything |
| no `--source` | the default source (section 3.5), required in the same way |
| `--source all` | the flow service and Dataverse. Dataverse in an environment without a database is `not-applicable` and is not required. A source this sign-in lacks **stays required** and becomes a reason |
| a command about one flow, one run or one file | the surface the resolver chose (section 3.4). There is no output without it: exit 1 |

*Step 2: reasons accumulate.* Each is independent, and all are reported.

| Reason | Raised when |
|---|---|
| `source-unavailable` | a required source of `all` is `not-consented` or `sign-in-needed` |
| `source-failed` | a required source failed before its first page |
| `stopped-early` | a source failed after at least one page, an empty page included; one constituent request of a source failed, at any point, while another of that source returned a page; a link or token repeated or could not be followed; the page ceiling was reached |
| `unresolved` | a combined inventory holds records whose links contradict each other (section 8) |
| `inherently-lossy` | a run list came from the Dataverse copy or the Power Platform API |
| `ingestion-gap` | that copy records a gap inside the window asked for |
| `beyond-retention` | `--since` is earlier than the source keeps |

`--accept-lossy` removes `inherently-lossy` and nothing else. `--limit` raises no reason: it sets
`limited: true` and `complete: false`, and is applied after duplicates are removed and after a join.
`complete` is true only when every required source was read to its end. When the retention of a
source cannot be read, `beyond-retention` is judged against the documented default and the
outcome says `retention: assumed-default`; a retention of 0 is reported as ingestion turned off.

*Step 3: the first row that matches decides.*

| | Condition | Exit |
|---|---|---|
| 1 | interrupted | 130 |
| 2 | refused: arguments; the source named by `--source X`, or the default source, is unavailable; a name matched while a list was incomplete | 1 |
| 3 | no required source completed a single page | 1, with the errors |
| 4 | any reason remains | 4, with everything that was read |
| 5 | otherwise | 0 |

Row 5 includes a `not-applicable` source and a limited list. Both are in `outcome`, and on standard error
under `--results-only` and `--plain`, as JSON. A person gets them there in words.

**A table for a person** shows times in whole seconds, cuts a name, a title or a reason to 60 characters, and leaves out a
column that says of every row that nothing is known. `--select` shows its columns whole. `--plain` and JSON lose nothing.

### 3.4 Naming a target

- `<env>`: an environment id, an exact display name, or `org:<host>`.
  - An id is an **opaque string**: the default environment's is `Default-<guid>`, not a GUID
    (Observed 2026-12-29). The Power Platform API gives that one no name, so a name that is not
    found is answered with the ids of the nameless. Several matches of a name are an error listing ids.
  - `org:<host>` names a Dataverse organisation directly, for a sign-in that cannot read
    environments. It reaches Dataverse commands only, is never stored as a default, and nothing
    read through it is joined to another surface (section 5.3, R-37).
- `<flow>`: one of these.

  | Form | Native surface | Looked up as |
  |---|---|---|
  | `service:<id>` | flow service | an id that the flow service answers to |
  | a portal address | flow service | as `service:`. Only the portal hosts of the cloud table are read. Its environment must be the one the command names, or the command is refused. An address inside a solution is refused too: which of the flow's ids it shows is not known (m365#7695) |
  | `workflow:<id>` | Dataverse | `workflowid` |
  | `unique:<id>`, `resource:<id>` | Dataverse | `workflowidunique`, `resourceid` |
  | a bare id | both | each surface's own id, as below |
  | an exact display name | the one `--source` names, else the default source of `flow list` for this target | a complete list of that surface. Names are not unique (Community), so two matches are an error listing both, never "first wins" |

- `<run>`: an opaque string. Run ids are about 33 upper-case letters and digits, not GUIDs
  (Community, rcb#7).
- An empty value is refused before sign-in.
- GUIDs are parsed as 8-4-4-4-12 hexadecimal and nothing stricter (m365#7678).
- **Every identifier is percent-encoded once**, when a request is built, as a path segment or a
  query value. A value containing `/`, `?`, `#` or `..` cannot change the path. Tests assert the
  exact outgoing address.

**Resolving a flow.** Every command declares the surface it needs the flow on. The resolver
returns a record that holds only identifiers the service itself supplied, each with the surface it
came from. **No id is ever tried as another kind of id** (R-18).

| The reference is native to | The command needs | What happens |
|---|---|---|
| the surface the command needs | | one read there |
| the flow service | Dataverse | Read the flow-service record; if it states `workflowEntityId`, read that row in the organisation bound to the environment; if it states none, refuse: "no Dataverse row is stated for this flow" |
| Dataverse | the flow service | Read the row, then ask the flow service with its `workflowid`, and require that the record states that same row (Q12, Observed 2026-12-29) |
| either | either (`flow get`, `flow definition`) | The reference's own surface. `--source` asks for the other one and follows the two rows above |
| either | `flow owners` asks both surfaces | The reference's own surface is read. The other is added only through the rows above, and is otherwise reported as not read |
| either | `flow connections` reads one definition | From the surface that `flow definition` would read. The Power Platform API adds the health |
| either | the surface a saved envelope names (`flow diff`) | That surface, by the rows above. `flow diff` has no `--source` |

**The Power Platform API is addressed by `workflowid`.** Microsoft's reference calls its parameter
`workflowId` and the research reads it as the Dataverse key (Docs for the name; Observed
2026-12-29 for the equality). So for references it counts as Dataverse: `run list --source dataverse` and
`--source ppapi` take `workflow:`, a bare id or a name, and refuse `service:`. The flow-service
run commands (`run list` by default, `run get`, `run actions`, `run content`, `trigger`) take
`service:`, a portal address, a bare id or a name, and a Dataverse reference by the rows above.

With `--source`, a bare id is an id of that surface. Without it, it is looked up on every surface **the
target has** and this sign-in can reach, **and every one of them must answer**. An `org:` target has Dataverse alone: there a bare id is a
`workflowid`, and the default source of every command is `dataverse`.

| Result | Outcome |
|---|---|
| found on one, 404 on the others | that record |
| found on both, and the flow-service record's link names that Dataverse row | one flow |
| found on both, without that link | refused, showing both |
| a surface failed in any way but 404 | refused: the id cannot be shown to be unambiguous. Give a typed reference |
| found on none | `NotFoundOrHidden` |

The administrative commands ask one route alone, which takes each kind of id by itself. They refuse an answer in which the id does not
stand, or stands as another kind than the one typed. Dataverse is not asked too, since an administrator may have no role there.

### 3.5 Commands

"Surface" is where the request goes: **F** the flow service, **D** Dataverse, **P** the Power
Platform API, **A** the Power Apps API, **C** a content link, which carries no token. "From" is
the phase in section 11.

#### Identity

| Command | Class | Surface | From |
|---|---|---|---|
| `version` | local | | 0 |
| `auth login --client-id ID --tenant-id ID [--resources LIST] [--access LEVEL] [--browser] [--dataverse-org URL] [--cloud public]` | auth | | 1; the levels `write` and `admin-write` from W and 4 |
| `auth login --certificate FILE --client-id ID --tenant-id ID --dataverse-org URL` (the application itself) | auth | D | 5 |
| `auth add-resource NAME [--env <env>]`, `auth refresh`, `auth status`, `auth list`, `auth default <account>`, `auth logout` | auth/local | | 1 |
| `doctor`, `doctor --env <env>`, `doctor --for "<command>"`, `doctor --probe NAME --env <env> [--flow <flow>] [--run <run>]` | read | F, P, D | 1 |

#### Looking

| Command | Class | Surface | From |
|---|---|---|---|
| `env list`, `env get <env>`, `env default [<env>]` | read, local | P, else F | 1 |
| `flow list <env> [--source service\|dataverse\|ppapi\|all] [--state on\|off\|suspended]` | read | F, D, P | 1 |
| `flow get <env> <flow> [--source service\|dataverse]` (state, ids, owner, trigger kind, why it is off) | read | F or D | 1 |
| `flow definition <env> <flow> --out FILE [--force] [--raw] [--source service\|dataverse]` | read | F or D | 1 |
| `flow diff <env> <flow> FILE [--show-values]` | read | F or D | 1 |
| `run list <env> <flow> [--source service\|dataverse\|ppapi] [--status S] [--since T] [--until T] [--accept-lossy]` | read | F, D, P | 2 |
| `run get <env> <flow> <run>` | read | F | 2 |
| `run cancel <env> <flow> <run>` | write | F | 8 |
| `flow update <env> <flow> --definition FILE` | write | D or F | 8 |
| `run actions <env> <flow> <run> [--repetitions ACTION]` | read | F | 2 |
| `run content <env> <flow> <run> <action> [--repetition NAME] --input\|--output --out FILE [--force]` | read | F, C | 2 |
| `trigger list <env> <flow>`, `trigger history <env> <flow> <trigger>` | read | F | 2 |
| `solution list <env>`, `solution flows <env> <solution>` | read | D | 3 |
| `connref list <env>`, `envvar list <env> [--show-values]` | read | D | 3 |
| `envvar set <env> <variable> --value-file FILE [--show-values]` | write | D | 8 |
| `connref bind <env> <reference> --connection ID` | write | D, and P for the connection | 8 |
| `connection list <env>` | read | P | 3 |
| `flow connections <env> <flow>` (references, and whether each is bound and healthy) | read | F or D, and P | 3 |
| `flow owners <env> <flow>` | read | F, D | 3 |

**`doctor --for "<command>"`** takes the words of a command as they would be typed, parses them
with the same parser, and evaluates that command's `Need` for that invocation without running it.

**`doctor --probe NAME`** runs one named, fixed set of read-only requests from the route list and
prints the **shape** of the answers and nothing that belongs to the tenant:

- field names and their types, and which were absent or null. A key that a maker chose (the name
  of an action, a trigger, a parameter or a connection reference) is printed as `<key>`;
- quantities only as `none`, `one` or `several`, never a count;
- values only of fields whose vocabulary the service defines (a status, a `type`, a
  `modernflowtype`), never free text, a name or an id;
- a comparison only as `equal`, `subset` or `differs`, or that a record without an id prevents it;
- in a stored definition, only keys that the tool knows. Another is told as `<another key>`, without what is
  below it;
- of a failure, its kind, its status and the service's code.

A probe that looks at one flow or one run takes `--flow` or `--run`, and prints neither.

A test feeds each probe a fixture full of planted names, ids and numbers and asserts that none
reaches the output. So a probe's output, and only that, may be copied into `docs/api-notes.md`.
Probes are how section 12.2's questions are asked before the command that depends on the answer
is built (section 11).

**`flow list`.** The default source is the first this sign-in has of `service`, `dataverse`,
`ppapi`. The header and `outcome.sources` say which kind of flow the chosen source cannot contain.
`--source all` reads the flow service and Dataverse and joins them (section 8). `--state` matches
a flow whose state on **any** source it was read from is the one asked for. A flow whose state is
missing or a new word stays in the list, as `unknown`.

**The flow service list is two requests** (Observed 2026-12-30, Q7b). A plain list was reported to omit
solution flows unless `include=includeSolutionCloudFlows` is sent (Community, m365#2585; not so on the test tenant), and personal and
shared flows have been read as two filtered queries, `$filter=search('personal')` and
`$filter=search('team')`, whose results were once merged wrongly (m365#6171). `flow list --source
service` sends both, each with the inclusion flag, and removes duplicates
by the row that a record states, else by its name. It reads each to its end, or, with `--limit` and without `--state`, until it has so many flows of both together. One of the two failing is `stopped-early`
with the other's rows. The probe `flow-list-variants` compares the two with the unfiltered
request, as sets: it lacked flows that were only shared, so one request does not replace two.

**`run list`** reads the flow service by default. Microsoft calls the run history in the portal
"transactional" and "lossless" (Docs); that the flow-service endpoint is that same view is an
Assumption (Q16b). The service keeps runs 30 days from their start (Docs), and every list states
the window, so that an empty list is not read as "it never ran".

`--source dataverse` reads the Dataverse `flowrun` copy, and `--source ppapi` the documented flow
runs route, which is believed to read the same table (Derived). They exist for a sign-in without
the flow service. Microsoft says of that copy that it "isn't 100 percent lossless", that it holds
28 days by default, and that "the lack of signals doesn't mean that the data set is complete"
(Docs). Microsoft says that shared run records for shared flows are not supported (Docs). What a
co-owner, or a role with wider read rights, then sees is not established (Q16). **Such a list
raises `inherently-lossy` and exits 4**, with the retention setting and any ingestion gaps
recorded in `flowevents` when those can be read. `--accept-lossy` is the caller's statement that
they know. It removes that one reason, and no other.

The copy lags: a run was in it some 10 to 25 minutes after its end (Observed 2026-12-29). With
`--source ppapi` a flow is given by its name or its row, and nothing but the Power Platform API is
asked, so that a sign-in with that alone can use it. That API ignores filters without a word, and
answers a flow id in capital letters with an empty list (both Observed 2026-12-29). So the id is sent
in small letters, the flow is looked up first, and `--status`, `--since` and `--until` are applied
here. It does not give the setting for retention, nor the gaps, so the outcome has `assumed-default` and no `gaps`.

A gap counts when it was noted after `--since`, even after `--until`: what is noted later can be of an
earlier run. When the notes could not be read, or not to their end and without a gap so far, `gaps` is missing, which is
not the same as empty. Notes that were read in part are the reason `stopped-early`.

**`run actions --repetitions`** takes an action in a loop or a loop. The service has two lists, `repetitions` for the one and
`scopeRepetitions` for the other. It answers alike for an action outside every loop and for one that is not there, so the
action itself is read first (Observed 2026-12-29).

The service can give an action in a loop the same start and end, however long its rounds took (Observed 2026-12-30). Less than a millisecond is
taken for the same (Assumption). A table shows `-` there, and JSON the 0 that it is.
Actions in one loop can also all have the end of the loop as their start, and stand before the action that holds them (Observed 2026-12-30). So where
two have one start, a note says that their order does not tell which ran first. A table for a person leaves the time of a skipped action empty.

**`run actions`** returns actions in the order they started, in every output mode, with the
service's own position kept as a field. One surveyed tool found failed actions returned
alphabetically, and a container reporting `ActionFailed` for a failure inside it (Community). When
a run list is empty, the message points to `trigger history`, where a trigger that never fired
shows.

**`flow definition`** needs `--out`, because a definition can hold what a maker typed into an
action. It reads the surface the reference is native to, or the one `--source` names. It writes a
versioned envelope (section 4.9) and **warns**, on a best effort, when a value looks like a secret
(section 7.5). It removes nothing. A row whose `modernflowtype` is confirmed as other than 0 is a
Copilot Studio or agent flow, and the export is refused as a non-goal; a row where the field is
missing is exported with a note that its kind is unknown.

**`flow diff`** compares a saved envelope with the flow as it is now, read from the same surface
as the envelope. It refuses an envelope from another tenant, environment, organisation or flow, or of a format
it does not know. It compares `content` alone, reports a change of state separately, and prints
what differs by JSON path, without values unless `--show-values` is given. A value that looks like a
secret is not shown even then, nor anywhere else in what is printed: this goes to a terminal or a log. A
change of name is a value too. Differences do not change the exit
code; `same` in the JSON says whether there are any.

#### Administration

Everything that uses an administrative route lives under `admin`, so the route and the role are
visible in the command. No other command falls back to an admin route (m365#3709: the service has
an admin form for some calls and not for others).

| Command | Class | Surface | From |
|---|---|---|---|
| `admin flow list <env> [--deleted] [--details] [--limit N]` | read | F (v2) | 4 |
| `admin flow overview <env> (--flow FLOW … \| --limit N)` | read | F, and D for the creators | 9 |
| `admin flow get <env> <flow>` | read | F | 4 |
| `admin flow owners <env> <flow>` | read | F and D | 4 |
| `admin flow uses <env> --connector NAME` (which flows call a connector) | read | P | 4 |
| `admin run list <env> <flow>` | read | F | 4 |
| `admin flow disable <env> <flow>` | write | D, or F for a flow without a row | 4 |
| `admin flow enable <env> <flow>` | write | D, or F for a flow without a row | 8 |
| `admin flow delete <env> <flow>` | write | D, or F for a flow without a row | 4 |
| `admin flow restore <env> <flow>` | write | F, for a flow without a row | 7 |
| `admin flow add-co-owner <env> <flow> --user ID` | write | F, for a flow with a row; read back from D too | 8 |
| `admin flow remove-co-owner <env> <flow> --user ID` | write | the same | 8 |
| `admin envvar set <env> <variable> --value-file FILE [--show-values]` | write | D | 8 |
| `admin connref bind <env> <reference> --connection ID` | write | D, and P for the connection | 8 |

The v2 admin list returns less than a maker's list: name, state, creator and times, and an empty summary for a flow that
does have a trigger (Observed 2026-12-29). `admin flow list` says what it left out, and tells a trigger as unknown.
It had every cloud flow that Dataverse had, and those without a row. The route ignores an option that it does not know.
`--deleted` shows only flows without a row in Dataverse, since the service shows no other.
`admin flow uses` never shows a parameter: the service sends what makers typed. `--details` reads each flow in turn, after printing, in the form for people, how
many requests that is.

**Writes** are listed in section 7.3, not here: `flow disable` and `flow delete` in phase W, the
rest later.

**Not planned:** the trigger address (`listCallbackUrl` returns a credential); the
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
  odata.rs                    ODataLiteral; ODataExpr with the first filter a user writes
  capability.rs               Need, Capability, have/missing/unknown (section 6)
  routes.rs                   ReadRoute, ReadPost, WriteRoute: every request the tool can send
  safety.rs                   from phase W: plans, approval, the one send, reconciliation
  paging.rs                   one loop, one strategy per surface (section 4.8)
  http.rs                     the one transport: origin check, retry, bounds, tracing
  files.rs                    the one way a file is written (section 7.5)
  surface/
    flow.rs                   api.flow.microsoft.com, maker and admin forms
    dataverse.rs              the org host: workflows, flowruns, solutions, references, variables
    ppapi.rs                  api.powerplatform.com
  model/  wire.rs definition.rs inventory.rs
  run.rs                      runs, actions and triggers of the flow service
  run_copy.rs                 the runs that Dataverse has a copy of
  solution.rs                 solutions, connection references and environment variables
  connection.rs               connections, what a flow uses them for, and who has a flow
  admin.rs                    what an administrator reads of other people's flows
  commands/                   one file per noun; doctor.rs
contrib/                      create-paflow-app.sh, install.sh, fetch-research.sh
tests/                        scripts/ for contrib/, cli.rs, flows/, regressions.rs, routes.rs, fixtures/, support/, fixture_lint.rs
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

`routes.rs` holds every method and path that reaches tenant data, as enum variants. A test asserts
that the read routes hold no method but `GET` and the listed `ReadPost`s, and that a `WriteRoute`
can be reached only through `safety.rs` (R-29). Another scans the source
for HTTP calls made outside `http.rs` and `auth.rs`, and for host or api-version literals outside
`cloud.rs` and `routes.rs` (m365#6297: two ARM addresses written out in a command were missed by a
host move for nine months).

**Sign-in is a second, smaller list.** The identity protocol needs `POST`s: the device
authorisation request and the token request. `auth.rs` sends them, and nothing else. They go only
to the cloud's authority, on paths fixed in `cloud.rs`, carry no tenant data, and have their own
retry rule: a token request is repeated only while the protocol says `authorization_pending` or
`slow_down` (R-40). They are not routes, and no command can add one.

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

`--verbose` prints the static row a request used: the template, never the address with its
identifiers and query values filled in. An error names the route, so that "Microsoft may have
withdrawn this" can be said with the facts a maintainer needs.

### 4.4 Three request kinds

| Kind | Examples | Retry |
|---|---|---|
| `ReadRoute` | any `GET` | yes |
| `ReadPost` | none yet | |
| `WriteRoute` | the writes of section 7.3, from phase W | never. Sent once, by `safety.rs` |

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
  `DirectApiRequestHasMoreThanOneAuthorization` (Community). **The allow-list holds the one form of
  host that was seen** (Q11, Observed 2026-12-29): the environment's id without its dashes, with a
  dot before its last two characters and `default` in front for the default environment, below
  `.environment.api.powerplatformusercontent.com`. Other
  forms may exist (rcb#12), and a link on any other host is refused and named. The fetch is
  `https`, port 443, no redirect, at most 256 MiB, with ten times the usual timeout. It goes through
  the one transport, without a token, and a refusal renews none. The links are **secrets**:
  registered with the redactor, never printed or traced. A trace has `/{signed}` for them.
- **Retries.** Three attempts on connection errors, 429, 502, 503 and 504, honouring `Retry-After`
  in both forms up to 60 s, otherwise exponential back-off with jitter. The wait can be
  interrupted. Never without a limit (m365 `request.ts:202`; tf#1246: 401 retried for ever;
  sc#511). While one request to a host waits out a `Retry-After`, no other request goes to that
  host.
- **A write is transmitted once.** None of the retries above applies to a `WriteRoute`: not a
  connection error, not 429, not a 5xx, and not the refresh-and-repeat after a 401. The token is
  checked to have minutes left before the send. A test counts transmissions under each failure.
- **Reads are sequential by default.** A command that makes one request per flow or per action
  says how many before it starts.
- **Headers.** `User-Agent: ms-powerautomate-cli/<version>`. A fresh `x-ms-client-request-id` on
  every request. The service's own ids (`x-ms-request-id`, `x-ms-service-request-id`,
  `x-ms-correlation-id`, `traceparent`, whichever came back) are kept and printed with every
  error. Dataverse requests send `OData-Version: 4.0` and `OData-MaxVersion: 4.0`, and do not ask
  for every annotation.
- **Limits.** 8 MiB per JSON body. 64 MiB where the answer holds a definition (section 4.9;
  pp#302: a definition cut at a fixed size). 256 MiB for an action's content, which is read whole before any of it is written, so that a
  broken download leaves no file. Every request has a timeout.
- **TLS and proxies.** One HTTP client. System trust store plus `--ca-bundle`. No flag disables
  verification.
- **Check status, then content type, then parse** (R-13). A sign-in or proxy page with HTTP 200 is
  an error. It does not quote the page.

### 4.6 Errors

The classifier is keyed by **route, HTTP status, structured error code and authentication
challenge**. It **never uses message text**: users and tenants are localised, and three of the
surveyed clients decide on English substrings. The service's message is shown, sanitised, as a
supplement. What the classifier does not recognise stays `Unknown`, with the status, the code and
the request ids.

**The most specific evidence wins**, in this order: a claims challenge; a structured code the
table knows; a status on a route that gives that status a meaning; the status alone. Evidence that
contradicts itself, such as a known code with a status it never comes with, is `Unknown`.
**Whether to retry is decided separately**, from the status and `Retry-After` alone (section 4.5);
the class is the name given to what remains when the retries are spent.

Dataverse writes one code two ways, hexadecimal in a body and signed decimal elsewhere (Docs);
both are read as the same number.

**Every part of an error body is optional** (R-12). The flow service has sent
`{"error": "<string>"}` where an object was expected (m365#5715). Dataverse documents that
`error.code` "is frequently empty", and a 401 can have no body or a page of HTML (Docs). The
Power Platform API documents no body for 401, 403 or 500.

| Error | Recognised by | Message must say | Evidence |
|---|---|---|---|
| `NotFoundOrHidden` | 404 | missing, **or** hidden from this identity, **or** not on this surface | Derived |
| `NoDataverse` | the environment record shows no database. A 404 from a Power Platform API flow read, for an environment already resolved, is worded "Microsoft documents this answer for an environment without a database" unless the record confirms it | this environment has no Dataverse database | Docs |
| `AccessDenied` | 403 | the identity, the host, and the likely causes of section 6.4 | |
| `PrivilegeDenied` | Dataverse 403 with code `0x80040220` (`PrivilegeDenied`) or `PrincipalPrivilegeDenied`, or `0x80042f09`: no role at all (Observed 2026-12-29) | the service's own message, which names the missing privilege. Any other Dataverse 403 is `AccessDenied`: administration mode, a disabled user and a missing application user all answer 403 and name no privilege (Docs, Community sc#135) | Docs |
| `NoFlowAccess` | code `ConnectionAuthorizationFailed` on a management call | there is no such flow, or you are not an owner of it or cannot use its connections | Observed 2026-12-29 for a flow that does not exist; Community for the rest (m365#2449) |
| `EndpointWithdrawn` | code `ArmEndpointDeprecatedForNewClients`, and codes added as they are observed | Microsoft may have withdrawn this route; the route row | Community |
| `Unauthorized` | 401 without a claims challenge | the token was refused: sign in again, or the identity is not a user of this environment | |
| `Throttled` | 429; Dataverse `0x80072322`, `0x80072321`, `0x80072326`, `0x80072327`, `0x80072329` | how long was waited | Docs |
| `SolutionBusy` | 503 with `0x80071151` | another solution operation is running in this environment | Docs |
| `VersionChanged` | Dataverse 412 with `0x80060882` | the row has changed since it was read | Observed 2026-12-29 |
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
| Dataverse | follow `@odata.nextLink` | The link is sent **unchanged**; Microsoft says not to alter it or add options (Docs). Its origin must be exactly the first request's, and its path the same entity set. If Q4 shows that a link can name the organisation's other host form, an exception is written then, with a token of that host's own. `Prefer: odata.maxpagesize` is sent on every page. **`$top` is never sent with it**: with both, `$top` is ignored (Docs). `--limit` is applied by the tool. `$orderby` ends in the key |
| Flow service | follow `nextLink`. With `--limit`, the second of the two lists is not read once the first gave enough | **Same origin and same collection, or stop.** The query is sent as received, never re-encoded |
| Power Platform API | per route | A continuation token or a `nextLink`, when the answer has one, is followed and wins over counting. Otherwise, on a route documented with `$top` and `$skip`, the offset moves by the number of rows **received**, not asked for, and the list ends only on a page with no rows. Microsoft lists "paging is introduced to existing collections" as a non-breaking change (Docs), so a route documented as unpaged is still read by the loop |

The flow service has answered with a `nextLink` on a regional host with a port,
`emea.api.flow.microsoft.com:11777`, for which no token can be had (m365#1114, in 2019).
cli-microsoft365 rewrote the host, later dropped the rewrite, and now follows any host. Nobody has
tested what the service does today. This tool neither rewrites nor follows: it stops, and Q10
decides whether one documented exception is needed.

- **Every strategy stops the same way.** A link or token seen before, a page that makes no
  progress, a link that names another host or collection, or the page ceiling ends the list as
  `stopped-early`, exit 4 (R-08). The Power Apps route, if it is ever enabled, gets its strategy
  in the change that enables it.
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
- A token near its expiry is refreshed before a page is asked for. A 401 is answered with **one**
  silent refresh and one repeat of that request, never more (tf#1246).
- A request for one row, a probe included, asks for a page of one with `Prefer:
  odata.maxpagesize=1`, not with `$top` (R-30).

### 4.9 Definitions

A definition is the thing people will keep and compare. Three formats, never mixed:

| Format | Made by | Holds |
|---|---|---|
| **raw** | `flow definition --raw` | The bytes of the service's answer, unchanged. From Dataverse that is a row whose `clientdata` is itself JSON in a string (Docs) |
| **envelope** | `flow definition` | `{"format": "paflow.definition/1", "read_at", "tenant", "environment" and, from Dataverse, "organisation", "source": {"surface", "route"}, "ids", "name", "state", "content"}` |
| **backup** | a write, before it replaces or removes | section 7 |

- **`content` is what the surface stored, decoded and otherwise untouched.** From Dataverse it is
  the whole of `clientdata`, which Microsoft's sample shows as `properties` (holding `definition`,
  `connectionReferences` and possibly more) beside `schemaVersion` (Docs). From the flow service it
  is the record's `properties`. **Every key stays at the depth it came from**, known or not (R-22).
  Keys are sorted and the text indented, so that two reads compare.
- **The envelope says where it came from.** The two surfaces may store a flow in different shapes:
  FlowAgent's issues describe a runtime shape (`host.connectionName`, `authentication`) and a
  design shape (`host.connectionReferenceName`) (Community, pp#287, #346), while Microsoft's own
  Dataverse sample carries `authentication` and `host.connectionName` (Docs). Which is stored
  where, for a flow with connections, is not settled (Q14). The tool records and never converts, and `flow diff` compares only
  envelopes of one surface.
- **`--raw` keeps the bytes of the answer,** also where the definition in it cannot be made an envelope. The
  answer as a whole must still be JSON that the tool can read, because that is how it knows that it is
  the right flow. The answer is read into
  memory and not into a second file, which would be one more copy of what a maker typed. The limit is
  64 MiB in place of the 8 MiB of section 4.5, because the answer that carries a definition is larger
  than the definition: `clientdata` arrives escaped inside a string.
- **Duplicate keys, and a number that does not survive a round trip, are an error** for the
  envelope, not silently resolved. `--raw` still works.
- **Never in a list.** A list never selects `clientdata`. `flowforger` selects it for every flow in
  one unpaged request (Community).

---

## 5. Authentication and configuration

### 5.1 App registration

The tool ships **no client id**. Each tenant registers its own single-tenant public client, as with
the siblings.

**Registration and consent change a tenant**: they create an application, a service principal and
permission grants. They are therefore not part of any read-only session, and an agent performs
them only on the tenant made for tests (D4). `contrib/create-paflow-app.sh` prints what would be
created and does nothing more without `--apply`. Everywhere but on that tenant, a person decides to
add it. A one-page request states the permissions and why, for a
user to send to an administrator. Both are written in phase 0, because a registration is worth
asking for before the code is ready. When a person signs in for the first time, Entra may record
their consent; that is their act, on the consent page.

| Resource | Application id | Delegated permissions | Label |
|---|---|---|---|
| Power Automate ("Microsoft Flow Service") | `7df0a125-d3be-4c96-aa54-591f83ff541c` | `Flows.Read.All` | Observed 2026-12-29: the tenant's service principal offers the name. No Microsoft page lists it. `Activity.Read.All` is not needed for runs (Q1, Observed 2026-12-30) and not asked for. Expect to need an administrator's consent |
| Power Platform API | `8578e004-a5c6-46e7-913e-12f58912df43` | `EnvironmentManagement.Environments.Read`, `PowerAutomate.Flows.Read`, `Connectivity.Connections.Read`, `Connectivity.Connectors.Read` | Docs |
| Dataverse ("Dynamics CRM") | `00000007-0000-0000-c000-000000000000` | `user_impersonation` | Docs for the permission; Community for the id |
| Microsoft Graph | `00000003-0000-0000-c000-000000000000` | `openid`, `profile`, `offline_access`: section 5.2 asks for them at sign-in, and Graph hosts them. No Graph request is ever sent | Docs |
| PowerApps Service | `475226c6-020e-4fb2-8a90-7a972cbfc1d4` | Not needed: the Power Platform API serves `connection list` (Observed 2026-12-29) | Docs |

**Write permission is asked for separately.** By default the registration request names read
permissions only. `--with-writes` adds `Flows.Manage.All` on the flow service (Community for the
name, Q1). Dataverse needs nothing more: `user_impersonation` already carries whatever the user's
roles allow. A registration without it still runs every read but those of an administrator.

**So is the administrative permission.** The administrative routes refuse the permissions above with
`UserImpersonationScopeMissing`, and take `User`, "Access Microsoft Flow as signed in user" (Observed 2026-12-29).
It allows everything that the person can do on the flow service. `--with-admin` adds it, and a sign-in
asks for it at the levels `admin-read` and `admin-write` alone.

**The script checks the names.** A dry run looks up each permission in the tenant. If the flow service
does not offer one, the script stops and prints the names it does offer, which answers that part of
Q1 before any code depends on it. `RESOURCES` leaves a resource out, because each is optional. A
service missing from the tenant is reported and never added.

**Public client flows are allowed on the registration.** Microsoft's pages disagree on whether device
code needs it: the identity platform's says yes, the Power Platform API's says no (Docs, both read
2026-12-28).

### 5.2 Signing in

**A token is for one resource.** A token request that names scopes of two resources fails
(`AADSTS28000`). An authorisation request may ask for consent to several at once, and a refresh
token can be redeemed for another resource the user may use (Observed 2026-12-29, where consent to
each existed). The other statements come from the reviewers' knowledge of Entra and from Microsoft's
pages as they cited them, not from the research. The design needs only the first: **tokens are acquired one resource
at a time.**

**Who is signed in comes from the sign-in, not from a service.** The account is the `tid` and
`oid` of the ID token validated at the interactive step. Every later token is redeemed from that
account's refresh token, and an interactive step that returns another `tid` or `oid` fails. The ID
token must be whole and current, and name this authority, tenant, registration and sign-in. Its
signature is not checked: it comes straight from the token endpoint over TLS. No
service read is asked to prove identity: Dataverse's `WhoAmI` returns a Dataverse user id, a
business unit and an organisation id, and they are kept as what they are.

1. **Choose.** `--resources` names any of `flow-service`, `power-platform-api`, `dataverse`. The
   default is all three. `--access` is `read`, `admin-read`, `write` or `admin-write` (point 3 below).
2. **Sign in interactively** for the first chosen resource whose host is known, plus `openid`,
   `profile` and `offline_access`. Dataverse qualifies only if `--dataverse-org` was given. Device
   code is the default, as in `spo`. `--browser` signs in with the system browser and PKCE, is
   tested as fully, and is what to use where Conditional Access blocks device code (D7).
3. **If that resource is refused** with a code that names the resource (`ConsentRequired`,
   `ResourceNotOnRegistration`, `ResourceNotInTenant`), record it and repeat step 2 with the next.
   A sign-in that was cancelled, or failed in any other way, ends the command: it is not a refusal
   of a resource.
4. **Redeem the refresh token silently for each other chosen resource.** One that needs consent
   gets one more interactive prompt, and is otherwise recorded.
5. **Check each token with one named read** on its own host. Three facts are kept apart: a token
   was issued; the host answered; the read was permitted. A token whose read was refused is still
   a token, recorded with what was refused.
6. **Record each resource.**

   | Stored | Meaning | A source in `outcome` then says |
   |---|---|---|
   | `have` | a token was issued | whatever its read did |
   | `declined`, `not-on-registration`, `not-in-tenant` | refused, with the code | `not-consented` |
   | `untried` | not chosen at sign-in | `not-consented` |
   | `challenged` | Conditional Access wants a new sign-in | `sign-in-needed` |
   | `deferred` | Dataverse, before an organisation is known | decided at first use |

The sign-in succeeds when at least one resource is `have`, and says what the others mean for the
commands.

**Dataverse is different**: its token is for one organisation's host, which is not known until an
environment is. At sign-in it is asked for only with `--dataverse-org`, and is otherwise
`deferred`. The first Dataverse command in an environment redeems the refresh token for that
organisation, silently. If that needs consent or a prompt, the command does not prompt. Where
Dataverse is required it exits 1 and names `paflow auth add-resource dataverse --env <env>`; in
`--source all` the source is `sign-in-needed`.

**Only `auth login` and `auth add-resource` ever prompt** (R-39). A token that expires during a
list is refreshed silently and the same page asked for again. If it cannot be, the list is
`stopped-early`.

**Scopes depend on the grant** (Docs for Dataverse):

| Grant | Scope form |
|---|---|
| Browser or device code | Named delegated scopes of one resource, such as `{orgUrl}/user_impersonation`. Never `.default`: on an app holding scopes consented one by one it failed with `AADSTS650051` (Community) |
| Certificate, app-only (phase 5) | `{resource}/.default`, which is the only form the grant accepts. No refresh token and no user scopes |

- The authority is tenant-specific. `common` fails for the flow audience with `AADSTS50059`
  (Community, civ#6).
- The flow audience ends in a slash, and clients differ on `//Flows.Read.All` against
  `/Flows.Read.All`. Entra accepts the second (Observed 2026-12-29). The spelling is a field of the
  cloud table.
- A failed sign-in never looks like success. It carries the `AADSTS` code when the identity
  platform gave one, and otherwise says which step failed: the network, the browser, the store or
  an answer that could not be read (R-01).

**Three things a user must be told at sign-in.**

1. **Each resource is optional.** A tenant may consent to the two supported resources and refuse
   the flow service. The tool then works with solution flows and lossy run lists. A tenant may
   consent to the flow service alone, and the tool then sees the user's flows and no solutions.
2. **Dataverse has no read-only permission.** `user_impersonation` gives the tool everything the
   user's security roles allow in that environment (Docs).
3. **What the access level limits, and what it does not.**

   | Level | Flow service scopes asked for | The tool then |
   |---|---|---|
   | `read` | the read scopes | plans no write and uses no administrative route |
   | `admin-read` | also `User` | also uses the administrative reads. Such a route answers by the caller's role. The token could make changes as well, and the tool plans none |
   | `write` | also `Flows.Manage.All` | plans writes to flows the caller owns |
   | `admin-write` | those of `write`, and `User` | uses the administrative reads, and plans writes to any flow that the role allows |

   Raising the level needs `auth login` again, and for `write` a registration made with
   `--with-writes` and consented to. On the flow service the level does decide which scopes the
   token holds. **On Dataverse it limits nothing**: `user_impersonation` is all there is.
   **It is not containment.** Anything running as the same user can read the same credential. To
   give an agent read-only access, give it a registration without write permissions and an
   account whose Dataverse role is read-only; `docs/auth.md` and `SKILL.md` say so.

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
"across all imports", Docs). A binding is made again in every run and is never stored.

| The target was | The binding holds | It allows |
|---|---|---|
| an environment whose record this sign-in can read | the token's tenant; the environment id; the host from that record; the organisation id from `WhoAmI` on that host, which must equal the one in the record when the record gives one (Q4) | everything |
| `org:<host>` | the token's tenant; the host; the organisation id from `WhoAmI`. **No environment** | Dataverse commands only. Output is headed "organisation, not tied to an environment". No join, no default, no flow-service or Power Platform API request (R-37) |

- **An environment and an organisation are never matched by the user's say-so.** For a command
  that names an environment, the host comes from that environment's record and from nowhere else.
  `--dataverse-org` at sign-in only says which organisation to get a token for; if an environment
  record later names another host for the environment in use, that host is used and the stored
  token is not sent to it.
- **An environment record that cannot be read is not permission to guess.** The Dataverse source
  is then `failed` for that command, and the message suggests `org:<host>`.
- The host comes from the environment record's `linkedEnvironmentMetadata` on the flow service, or
  from `url` on the Power Platform API. Both also give the organisation id, as `resourceId` and
  `dataverseId` (Observed 2026-12-29, as an administrator). That record may give two forms, `instanceUrl` and
  `instanceApiUrl` (Docs). One is used for every request of a run; which, and which fields a
  maker is given, is Q4. The Power Platform API's environment list is marked preview (Docs); the
  BAP route is the documented alternative and would need the PowerApps resource.
- An environment with no database has no organisation, and every Dataverse command says so. A
  Dataverse for Teams environment has a database and "API access: No" (Docs): it is reported as
  such, not as a failure, when the environment record lets the tool tell.

**The cloud table** has one row per cloud with separate columns for the sign-in authority, each
service host and each audience (m365#6093: GCC signs in at the public authority and uses its own
hosts). `auth login --cloud` accepts `public` alone in version 1, and any other name is refused with a message that says it is unverified. The other
rows are added when somebody can check them: until then their values stay in the research. **A GCC tenant cannot be told from a public one
at sign-in**, since both use the same authority; its first service call fails, and the error names
that possibility.

### 5.4 App-only (phase 5)

Three kinds of caller are allowed different things, and a 403 does not say which is missing
(tf#388, #969, #1328).

| Caller | Flow service | Power Platform API | Dataverse |
|---|---|---|---|
| Delegated user | yes | yes | by security role |
| Service principal, management application | Microsoft says of the administration cmdlets that flow ones work "where a license isn't required" (Docs). One author reports that an app cannot see personal flows (Community) | role assignment, in preview (Docs) | no, unless also an application user |
| Service principal, application user in the environment | no: it offers no application permission (Observed 2026-12-29) | no (Derived) | by security role (Observed 2026-12-29) |

Phase 5 supports the third kind, because it is scoped to one environment. **It is a separate
sign-in path, not a variant of section 5.2**: there is no user, no ID token and no refresh token.
The flow service offers no application permission at all (Observed 2026-12-29), so an application
has Dataverse and nothing else.

```text
paflow auth login --certificate app.pem --client-id <id> --tenant-id <id> --dataverse-org <url>
```

- **The input is one PEM file** with the certificate and its private key: RSA, PKCS#8, no password.
  A key alone has no expiry to show. A file in another form is refused with the `openssl` command
  that converts it. A client secret is not taken: it would have to be stored.
- **The path is stored, not the contents.** The file is read again whenever a token is needed. On
  Unix a file that its group or others can open is refused; on Windows nobody checks, and
  `docs/auth.md` says so. The lines of the key are registered with the redactor before they are
  parsed. A certificate that is out of date, or not valid yet, is refused before anything is sent.
- **Two things exist already**: the certificate is on the app registration, and the environment has
  an application user for it, with a security role. The tool makes neither. The refusal for each
  says which is missing.
- **The assertion** is a JSON Web Token signed with PS256, which names the certificate by its
  SHA-256 (Docs). Its audience is the token endpoint, and it lives ten minutes. One is made for
  each token request and never stored.
- **The account** is the tenant and the client id, and its name is the client id. The thumbprint is
  not part of it: a new certificate put in the same file is used for the next token, and the
  identity platform decides whether it is on the registration. An application and a person who
  signed in through the same registration are two accounts.
- **The access token is stored** as in section 5.5, until it expires. There is no refresh token: the
  next one is asked for with a new assertion, and the scope is `{resource}/.default`.
- **The target is `org:<host>`.** Environment records need a signed-in person, so an environment's
  name or id is refused with those words. Any organisation of the tenant may be named: each has its
  own application user, and `auth add-resource dataverse --dataverse-org <url>` checks another one.
- **The check is `WhoAmI`,** at sign-in. If it does not answer, nothing is saved: no person's
  effort is lost by it. It answers an application user that has no role yet (Observed 2026-12-29), so
  only `doctor --env org:<host>` shows that a role is missing.
- **It reads only.** Every other access level is refused with `--certificate`, and the routes that
  change something take a signed-in person. A write by an application waits for a reason.
- **There is no fallback to a delegated sign-in,** in either direction. A command that needs another
  service says that it needs a signed-in person.

`auth status` shows the path, the thumbprint and the expiry of the certificate, read from the file at
that moment. For an application `doctor` judges each command with an `org:<host>` target. `doctor --env org:<host>` checks what the application can read. **The tool never registers a management
application**, and `doctor` says what one is before a user makes one.

### 5.5 Storage and configuration

- Credentials live only in the operating system's store, one item per account and registration,
  with the access level and the per-resource record inside that item, not in `config.json`. An
  account is named by its sign-in name, or for an application by its client id. The
  keyring service name is `paflow`. **Nothing falls back to a file by itself.** On Linux it is the kernel's
  key store, which needs no package or desktop session and is empty after a restart (says the `keyring` library). Where no
  store is available, sign-in fails (rcb#2, #5).
- **A file store is an explicit choice** (D8), in the form `ms-teams-cli` has: `PAFLOW_TOKEN_STORE=file` keeps the credential under the
  configuration directory, directory 0700 and files 0600, unencrypted, and `auth status` and
  `doctor` say that it is in use.
- `config.json` has version 2 while an application is signed in, and else 1. An older `paflow` would look for that credential under
  another key, and leave it behind at a logout, so it has to refuse the file.
- `config.json` holds no secret: accounts, the default account, a default environment per account,
  and a schema version. Modes 0600 and 0700, atomic writes. On Windows the files sit in the
  user's profile and rely on its access list; the tool sets none, and `docs/auth.md` says so. An account key is bound to one `tid`
  and `oid`.
- Precedence: a flag, then a `PAFLOW_` variable, then the configuration.
- `auth logout` removes the credential and that account's defaults.
- **One lock covers `config.json` and the credentials.** Each change reads, changes and writes under
  it, and nothing is sent to a service while it is held. It is not under `PAFLOW_CONFIG_DIR`, which
  can differ between two processes that share a credential store.
- **A sign-in saves `config.json` first and the credential last,** and puts `config.json` back if the
  credential cannot be saved. `logout` removes the credential first, reads that it is gone (macOS can
  refuse a deletion without saying so), and then removes the name. A save that reports a failure
  counts as done if the stored value reads back equal.
- **An account records which store holds its credential.** With the other store in use every command
  that uses the credential refuses it, `logout` and `login` too: a logout that looks in the wrong place would report success
  and leave the credential.
- **A renewal replaces the stored refresh token only if that is still the one it redeemed.** If
  another process stored a newer one meanwhile, that one stays.
- Without a folder for the lock, nothing is changed.
- **A credential's key is a hash of a fixed length,** so no key can look like a chunk of another.
- Each `auth login` marks its credential with a random value that renewals keep. A command still
  running from an earlier sign-in cannot write over a later one.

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

D is Docs, C is Community, I is Derived, and ? is an Assumption with no source behind it. The live checks replace all
but D.

| Operation | Maker | Dataverse System Administrator | Power Platform administrator | Application user |
|---|---|---|---|---|
| Own and shared flows, flow service | yes C | yes C | yes C | no I |
| Every flow in an environment | no I | Dataverse rows only I | yes, Observed 2026-12-29 | Dataverse rows only, by role: Observed 2026-12-29 |
| Flows outside solutions | own C | no I | yes, Observed 2026-12-29 | no I |
| A definition | owned C | solution flows I | no: a summary, Observed 2026-12-29 | flows with a row, by role: Observed 2026-12-29 |
| Run history with action content | owned C | ? | run list only, Observed 2026-12-29 | no I |
| Run history, Dataverse copy | rows they own D | by role I | by role I | by role, Observed 2026-12-29 |
| Solutions, references, variables | by role D | yes D | by role D | by role, Observed 2026-12-29 |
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
Environments list                     have     lists environments, from the power platform api
Commands     flow list                have     flow service: flows you own or that are shared with you
Commands     admin flow list          unknown  not tried: access level read does not use it
```

`doctor --env <env>` looks at one environment instead, and only when the flag is typed: whether the environment has a database and how its organisation was
bound; a token for that host; `WhoAmI`; whether the caller may read `workflow`, `flowrun`,
`flowevent`, `solution`, `connectionreference` and the environment variable tables; whether
`workflow` enforces ETags; whether the flow service lists flows there; whether `flowrun` retention
is on, and for how long.

`doctor --env org:<host>` checks the Dataverse lines alone. `doctor` checks only what the build
it is part of can use: a table's line arrives with the first command that reads the table.

Every command declares its needs as data (`Need`) beside its definition, written with the command
and not afterwards. A `Need` is **evaluated for an invocation**: the source asked for, the target,
whether the environment has a database, and the resources this sign-in has. So `flow list` with
no `--source` needs any one of three resources, `flow list --source all` needs two unless the
environment has no database, and `flow list --source dataverse org:<host>` needs one. A Dataverse
need names a table and a privilege, not a scope. `doctor --for` sends nothing, so it does not know of a
database and judges `--source all` as where there is one. `doctor --for` refuses what the command itself would
refuse before it sent anything. `doctor`, `--help`, the 403 message and
`docs/auth.md` are generated from it.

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

## 7. Writes

Release 0.1 sends none. Phase W, straight after it, adds `flow disable` and `flow delete`, because
the first thing an inventory shows is what should be turned off or removed. This section is the
bar each write must clear. Both reviewers of draft 0.1 found the write design the weakest part,
and they were right; both advised against any write in version 1, and the maintainer decided
otherwise (D3). The contract below is what makes that decision safe enough.

### 7.1 Before a write is tried

1. **The tenant is one made for tests** (D4), and the flow is one this project made there, with a
   name that starts with `paflow-`. On any other tenant a write is tried only on a flow the
   maintainer made for the test, or one they name in that session, and an agent never picks a
   target. `AGENTS.md` says so.
2. **No write is probed from a read-only session.** Draft 0.1 asked whether a read-only scope
   refuses `start`, `stop` and `resubmit`. To find out is to attempt one, and if the guess is wrong
   it succeeds.
3. **Each write is its own pull request**, with its route, its tests, its live check and its entry
   in section 7.3.
4. **The route list keeps reads and writes apart** (R-29). A `WriteRoute` can be sent only by
   `safety.rs`, from an approved plan, once.

### 7.2 The contract

- **Plan, approve, send once, reconcile.** As in `spo`: preflight reads, a `WritePlan`, approval,
  an `ApprovedWrite` that only `safety.rs` can make, one send.
- **The digest binds everything that matters**: a version of the plan format, cloud, tenant, client,
  account object id, access level, environment, organisation id, route and api-version, the
  resolved identifiers of the target, the request bytes, the conditional headers, and a fingerprint
  of the state the plan was made from. It holds nothing that changes between two
  identical plans: no time, no request id. It is computed again after the last preflight read,
  which comes after the approval, and a difference stops the write.
- **The environment is always given explicitly,** as an argument, with `--env` or in the flow's address. A
  stored default is never used for a write, and neither is `PAFLOW_ENV`.
- **One outcome, derived from four facts** that are recorded separately: whether the request was
  delivered (no, yes, not known); the answer (none, accepted, refused); what a read afterwards
  shows (as before, as intended, something else, unreadable); and whether a change can be put
  down to this request. The first row that matches decides.

  | Delivered | Answer | The read shows | Outcome | Exit |
  |---|---|---|---|---|
  | no, `--dry-run` | | not read | `planned`: the plan and its digest are printed | 0 |
  | no | | not read | `not_needed`: it is as asked already | 0 |
  | no | | not read | `not_sent`: refused locally (`--no-write`, an access level too low, a digest that does not match, a refused plan) or no connection | 1 |
  | no | | not read | `not_sent`: declined at the prompt, or `--no-input` without `--yes` | 3 |
  | yes or not known | any | unreadable | `unknown` | 4 |
  | yes or not known | accepted or none | as intended | `applied` | 0 |
  | yes | refused | as intended | `changed_by_other`: it is as asked, and not by this request | 4 |
  | yes | refused | as before | `rejected_unchanged` | 1 |
  | yes | accepted | as before, at the operation's deadline | `not_applied` | 4 |
  | not known | none | as before | `unknown`: it may still arrive | 4 |
  | yes or not known | any | something else, attributable to this request | `partially_applied` | 4 |
  | yes or not known | any | something else, not attributable | `changed_by_other` | 4 |

  **An answer that says neither** is no answer: 408, a 5xx, a redirect, and a success that the route does not
  list. **A read follows every request that was or may have been delivered, a 4xx included.** FlowAgent
  records a rejected save that still changed the connection references. The original error is
  kept beside what the read found.
- **A conditional request or none.** A Dataverse `PATCH` or `DELETE` carries `If-Match` with the
  exact ETag from the plan. Without `If-Match` a Dataverse `PATCH` is an upsert and can create a
  row (Docs). Microsoft's sample sends `If-Match: *`, which overwrites other people's edits; this
  tool never does, and there is no `--force`. A table that does not enforce tags, or a row that
  came back without one, means the write is not offered there.
- **412 is two things.** `0x80060882` is a changed row; `0x80040237` is a duplicate (Docs).
  FlowAgent also guards against a 412 where the tag turns out unchanged. All three are read again
  and none is retried.
- **An unconditional replacement, for `flow update` alone.** The flow service documents no `If-Match`, and one that named no version of
  the flow was ignored (Observed 2026-12-29). This rule used to rule the replacement out. It was changed on 2026-12-30: a flow without a row has
  no other surface, the portal's editor can refuse to save one until unrelated connections are repaired (reported from use, not seen here), and a copy that restores the
  definition is saved first (Observed). It follows the next rule: a last read, the sentence in the plan, and `--accept-unconditional`.
- **An unconditional delete, stop or start is offered, and says what it is.** A flow without a row in Dataverse
  exists on the flow service alone, and much of the clean-up is there. For those operations
  the tool reads the flow again as the last thing before sending and stops if the fingerprint
  differs from the plan's. **A window remains, and its length is not known.** The plan says:
  "this request carries no precondition; a change made after the last read is not detected", and
  for a delete or a start the approval must acknowledge that sentence (`--accept-unconditional` beside
  `--yes`). A stop could turn off a flow someone had just turned on again; a delete could remove
  an edit newer than the saved copy.
- **Only the caller's own flow,** and for `flow update` also one without a row that the flow service names them a co-owner of. The owner of the row must be the user that `WhoAmI` names. On the flow service it
  is the owner that the record names or, without one, its creator. Someone else's flow, a team's included, is
  changed only by the commands below `admin`, at the access level `admin-write`.
- **The fingerprint** covers the flow's identifiers, the surface and the evidence that chose it,
  the owner, whether it is managed, its state, a hash of its whole stored content, and the ETag
  or modified time when the surface gives one. Evidence that is missing is a refusal, not a blank.
  Fields the service changes by itself (`licenseData` and `throttleData`) are left out, and so is the trigger's address, so
  that a digest from `--dry-run` still matches a moment later. Every other field counts, also one that this version
  does not know.
- **Each operation defines its own proof**: the statuses that mean accepted, the read that
  reconciles, the predicate for success, the deadline, and what stays ambiguous. A row whose
  `statecode` is 1 is not a trigger that registered; a 404 after a delete may be a hidden row.
- **Approval follows the consequence, and the highest tier that applies wins.**

  | Consequence | Examples | Approval |
  |---|---|---|
  | Reversible, starts nothing | disable | `y` or `--yes` |
  | Can start work, grant access to data, replaces content, or cannot be undone | enable, a co-owner, a definition, delete, cancel | type the target; `--yes` only with `--expect-digest` |
  | Reaches other flows or apps | rebinding a reference, an environment variable | as above, and refused when the tool cannot list everything it reaches |

  `--expect-digest` protects against a plan that drifted. It does not protect against an agent
  that holds write credentials and runs the dry run itself, and the documentation says so.
- **A managed flow's definition is not changed or deleted.** Depending on the import options, a
  direct edit is either overwritten by the next import or hides it (Docs). Turning a managed flow
  on or off is ordinary and is allowed.
- **Values never arrive as arguments.** A value to be written comes from a file, standard input or
  a prompt that does not echo, so that it is not in the shell's history before the tool can
  protect it.
- **A copy is saved before anything is replaced or removed**, and the write does not go ahead if
  the copy could not be written and read back. It is called a backup only for what it can
  restore. For a flow outside a solution with no version history (Docs), a saved definition is a
  record, not a way back, until a tested restore exists. It cannot bring back cancelled runs or a
  connection's credentials.
- **A connection reference is never removed** from a flow by an update, as far as `paflow` can tell. The flow service takes one away that no step uses. Where
  the flow as it is has one that no step uses in a form that `paflow` knows, the plan warns of that.
- **State and content are separate writes.** One request changes whether a flow is on or what it
  contains, never both.
- **No hidden preparation.** A write does only what its plan shows. The tool never makes the
  caller an owner, shares a connection or turns a flow off in order to do something else.
- **The plan names who gains access and which connections are reached.**

### 7.3 The writes, in order

**Phase W, the clean-up writes.**

| Write | Flow with a row in Dataverse | Flow without one | Approval | Known before it ships |
|---|---|---|---|---|
| `flow disable <env> <flow>` | Dataverse `PATCH` of the state, with `If-Match` | flow service `stop` | `y` or `--yes` | Observed 2026-12-29: Q13, `statecode` alone is enough and `paflow` sends both, and `stop` answers the same for a flow already off |
| `flow delete <env> <flow>` | Dataverse `DELETE` with `If-Match` | flow service `DELETE` | type the first eight characters of the flow's id, which the plan shows beside its name, owner and route; `--yes` only with `--expect-digest` | Observed 2026-12-29: both surfaces delete a flow that is on or off, and a deleted flow is 404 on both at once (`docs/api-notes.md`) |

**Which route.** A write never guesses the surface and never falls back to the other one.

| Route | Offered only when |
|---|---|
| Dataverse | the reference resolves to a `workflow` row that was read in the organisation bound to the environment; Q13 has shown that the table enforces ETags; the row came with one |
| flow service | the flow-service record was read, **and** there is positive evidence that the flow has no Dataverse row: the environment has no database, or every read of the record states no row (Q12) and a search of `workflow` there, by the flow's id as each of the three ids, answers in full with none |
| neither | the evidence is missing, unreadable or contradictory. An unreadable Dataverse row is not "outside a solution" (R-24). The plan is refused and says what could not be established |

The classification is made again in the last read before sending. A flow that is older than the database of its environment
has no row (Observed 2026-12-29). **A list in Dataverse leaves out what the caller may not read** (Docs), so the search alone proves
little for an administrator without a role there. It confirms what the flow service states, and the plan says "none that you can read".
A refused search refuses the change. The write scope of this route waits for a sign-in at the level `write` that a person has consented to (Q1).

**What is refused before a plan.**

- **A Dataverse row that is not an ordinary cloud flow.** The `workflow` table also holds classic
  workflows, business rules, business process flows, desktop flows and Copilot Studio flows
  (Docs). A write selects `category`, `type` and `modernflowtype` and goes ahead only on 5, 1 and
  0, or on a row where `modernflowtype` is there and empty, which the plan says (Q20). The same holds on the flow
  service wherever its record says what kind of flow it is.
- **A suspended flow.** `flow disable` does not touch it: writing a state over a suspension might
  clear the reason it was suspended. A flow already off is reported as such and nothing is sent.
- **An `org:` target on the flow-service route.** It has only Dataverse, so only the Dataverse
  route exists there; the digest holds the organisation's id.

**What proves each one.** Observed 2026-12-29: Dataverse accepts a disable with 204, and the flow service
with 200 and no body. For a delete it is 204 from Dataverse and 200 from the flow service, which answers 204 for a flow that was
deleted before. No other status counts as accepted.

| Operation | Route | Read back | Applied when | Deadline |
|---|---|---|---|---|
| disable | Dataverse | the row | `statecode` is 0 and the ETag moved | one read, then again for 30 s |
| disable | flow service | the record | its state is the stopped one | the same |
| delete | Dataverse | the row by key | accepted, **and** the read is 404 | the same |
| delete | flow service | the record | accepted, **and** the read is 404 | the same |

After a delete, a 404 alone proves nothing: it is also what a hidden flow answers. So a delete
whose answer was lost, followed by a 404, is `unknown`, reported as "no longer visible to you:
deleted or hidden", exit 4. `FlowSoftDeleted` from the flow service does say that the flow was deleted, and not by
whom: without an accepted answer that is `changed_by_other`. An accepted delete still readable at the deadline is `not_applied`.
The write outcomes of section 7.2 decide the exit code of a write; section 3.3's steps are for
reads.

- **A delete saves the stored content first**, after approval, to a private file that is never
  overwritten, under `--backup-dir` or the configuration directory's `backups/`. Its name is a
  time and a random value, nothing from the service. It holds `paflow.backup/1`: the envelope of
  section 4.9 beside the raw answer, with the secret warning of section 7.5. Nothing is written
  to disk between the last read and the send. The file is read back and its hash compared with
  the plan's before the last read; a mismatch ends the command. The report gives its path.
- **A delete needs the flow to be positively off** on the route's own surface, and no other surface
  that was read may say that it is on. On, suspended or unknown is refused: turn it off first. Two steps, two approvals, and the first shows whether
  anything depended on it.
- **A delete cancels runs that are in progress or waiting** (Docs). The plan says whether one was seen, by two reads of the
  flow service, one for each status, or that this could not be read. It is asked for the first plan alone, so that the
  last read before the change is that of the flow, and it decides nothing.
- **A delete says what may come back.** For a flow without a row the plan names `admin flow restore`, and says not to count on it: a flow that is
  made again has another id, another owner and no runs. A flow that had a row in Dataverse is not restored by the service (below), and the
  plan says so.
- **A managed flow is not deleted** (section 7.2), and "managed: unknown" is a refusal.
- **Below the access level `write` no plan is made**, not even with `--dry-run`. A write never
  starts a sign-in (section 5.2).
- **One flow at a time.** A clean-up of many is a loop over `flow list --json`, with each plan
  shown or each digest given. A batch form is considered once the single form has been used.
- **Someone else's flow** is changed by `admin flow disable` and `admin flow delete`, under the same contract. The
  administrative route finds the flow. **A flow with a row in Dataverse is then changed there,** with `If-Match`, and an
  administrator without a role in that organisation is refused by it. A flow without a row is changed by the
  administrative `stop` and `DELETE`, unconditionally as above. Those answered as the maker's do (Observed 2026-12-29).
  - The administrative route gives no definition of such a flow, so the copy saved before a deletion is only a summary, and
    the plan says so, and how to keep the definition: an owner or a co-owner saves it first with `flow definition`. Refusing would leave
    an administrator with no way to remove it.
  - The plan names the creator where the record states no owner.
  - Whether a flow has no row is established as in the table above.
- **The result says once what was done.** Without `--json`, the plan of a change goes to standard error. Once a request was sent, and unless it is interrupted,
  standard output gets one line with the result, the command and the flow, so that it can be kept without the plan.

**`admin flow restore <env> <flow>`** brings back a deleted flow. Built 2026-12-29.

- **It works for a flow without a row in Dataverse,** whoever deleted it and by whichever route. The flow comes back with its id, its name,
  its definition, its times and its runs, **turned off, also when it was on** (Observed 2026-12-29). Microsoft says that it is kept for 21
  days (Docs). **Some of ours were gone within hours:** not listed, and 404 to a restore (Observed 2026-12-29). Why is not known. A second `DELETE` did
  not do it. So no text of the tool promises that a flow can be brought back.
- **A flow that had a row is not restored.** It was tried for one deleted through Dataverse and one through the flow service, at once and after
  80 seconds: 500 `AzureResourceManagerServerError` each time, and no list has such a flow (Observed 2026-12-29). The environment had
  no recycle bin of Dataverse turned on; whether that one helps was not tried. So the ids of a row are refused.
- **Only the list shows a deleted flow.** By itself it is 404. So the plan is made from the row of the list, which has a name, a creator and times,
  and neither a definition nor a summary. The list must be read to its end and have the flow once.
- **A person approves with `y`, or `--yes`.** It starts nothing, and deleting the flow again undoes it. The request has no precondition. The service itself refuses
  a flow that is not deleted, with 409 `FlowNotInDeletedState`.
- `applied` means that the flow is found again and off.

**`admin flow delete --saved-definition <FILE>`.** Built 2026-12-29. An administrator who had the definition saved first
has two files that nothing connects: that one, and the copy of the deletion, which has no definition. The option names the first one in the
plan and in the result.

- **It takes the envelope of section 4.9,** `paflow.definition/1`, and nothing else: the bytes of `--raw` do not say which tenant they
  came from. So a flow whose definition only `--raw` can save (a duplicate key, a number that does not survive) cannot use the
  option. The file is read with the limit of `flow diff`. A path that is not a regular file is refused before it is
  opened, and checked again once it is open. A file that is swapped for a pipe in between can still make the command wait; nothing has been sent then.
- **Only for `admin flow delete`, and only where its copy would have no definition,** so for a flow without a row. For any other flow
  the option is refused, because the copy has the definition as it is now.
- **It must be of the same flow.** The file comes from the flow service. Its tenant, its environment and `ids.service` are there and are those of
  the plan. An id is compared only with the id of its own kind (R-18). A file that states a row is refused. **What `content` says of
  the environment, of who made the flow and when, must be there and must not differ,** so that a file put together from two flows is refused.
  `content.definition` is there. `content` has no id of the flow. Anything missing or different refuses the plan, exit 1. A name is not compared, since it can change.
- **It shows that the file is about this flow, not that it is true or current.** Anyone who can change the file can change what it
  says, so the plan says "a file that says it is of this flow", and when it says it was read. That time is printed only after it was
  parsed, in the tool's own form; one that is no time refuses the file. **The time of the flow's last change does not tell whether the file is
  old:** turning a flow off moves it (Observed 2026-12-29), and that has to come before a deletion.
- **The file is read before the flow, in both plans,** so that the read of the flow stays the last thing before the request. The digest covers the
  SHA-256 of the file. Its path is shown beside the target and is not in the digest. If the second read
  finds other bytes or fails, the result is `not_sent`, exit 1. What happens to the file after that read is not noticed.
- **It loosens nothing.** `--no-write`, for all but a dry run, and the access level refuse before the file is opened. The flow must be off, the approval is
  the same, and the copy is saved as before. The warning that the copy has no definition stays, and names the file instead of
  saying how to make one.
- **The file is only read.** It is not moved, changed or put into the copy, which would be a second place for the secrets in it.
  Those secrets, and a signed address of its trigger, go to the redactor when it is read. Nothing else of its content is printed.
- **`saved_definition`, with `path`, `sha256` and `read_at`, is in the plan,** and so in every result that has one, from a dry run to
  a change that failed. `saved_copy` stays beside it as it is. `doctor --for` does not open the file.

- **The kinds of its steps must be those that the service lists now,** as many of each. The summary for an administrator has the type of each
  trigger and action, those inside others too, without names or order, and follows a change at once. It agreed with the definition for every
  flow of the test tenant, with loops, branches and connectors among them (Observed 2026-12-29). This catches an old file, and not every one: the plan says that what the
  steps do was not compared. Where the service gives no summary, the plan says that nothing tells whether the file is old.

**`flow enable <env> <flow>`** and **`admin flow enable <env> <flow>`** turn a flow on. Built 2026-12-29.

- A row is changed by a conditional `PATCH` of `statecode` 1 and `statuscode` 2, and a flow without one by `start`, by the maker's route or
  the administrator's.
- **A failed activation changes nothing.** Dataverse answers 400 with `0x80060467`, and the row keeps its state, its version and its time.
  Seen with a connection reference without a connection and with a definition that the service finds invalid (Observed 2026-12-29).
- **On is not working.** A definition with a function that does not exist was turned on. The plan says so.
- **It can run at once:** a monthly recurrence did, on both services (Observed 2026-12-29). So the approval is the second tier of 7.2.
  What happens to events that came meanwhile is not known, and the plan does not speak of it.
- Only a flow that is plainly off is turned on: one that is suspended, or that one service calls on, is refused.
- The plan names the connections that the flow uses, or says that the service did not. Where the service says of one whether it is kept in the flow or is that of
  whoever starts it (Observed 2026-12-30), the plan does too: it decides as whom the flow acts.

**`flow update <env> <flow> --definition <file>`** replaces the definition of the caller's own flow. Built 2026-12-29, and run live 2026-12-30.

- **A flow with a row is changed there,** by a conditional `PATCH` of `clientdata`. It applies at once in both services, also while the flow is on, and the next
  run uses it. An old version gets 412 with `0x80060882`, and an invalid definition 400 with `0x80060467`, with nothing changed (Observed 2026-12-29).
- The file is an envelope of section 4.9 from the service that is changed, of the same tenant, place and flow. For Dataverse its `content` is sent whole.
  The name and the state in it are not.
- A connection reference that is there must be in the file unchanged. One may be added, and the plan names all that the flow will use.
- **A flow without a row is changed on the flow service,** by a `PATCH` that nothing guards (section 7.2), with `--accept-unconditional`. Built, and run live 2026-12-30.
  - The body is the definition of the file and the connection references **as they are in the flow,** with any that the file adds. An empty list that the service refused with 400 took them
    from the flow all the same (Observed 2026-12-30). So a step that uses a reference which neither side names is a refusal, and where neither says
    anything of references the field is left out, which keeps what is there.
  - Every reference of the flow must be in the file, but for how a connection looks. The file can add one that a step uses, so that one that was lost can be put back
    from the copy, and the plan names it. A file in which no step uses one any more is refused, because the service then
    takes it away, also when it is sent (Observed 2026-12-30). Where no step of the flow as it is names it either, in a form that `paflow` knows, the plan says that instead.
  - `applied` needs a read with exactly the definition and the references that were sent, and all the rest as before, but for what the service works out by itself.
    When the definition or the references came to be as asked and another part is not, it is `partially_applied`, or `changed_by_other` when the service refused
    or when nothing that was asked for is new. A refused request can move the time of the last
    change and nothing else (Observed 2026-12-30), and that is `rejected_unchanged`.
  - **A co-owner may do it** when the flow service's `permissions` name that person with `CanEdit`. The plan says that somebody else owns the flow. To be
    named is enough, whatever else is in the list. Not to be named counts only when the list is whole and each entry is understood. A share with a
    group does not count, because the answer does not tell who is in it. The service took such a request
    (Observed 2026-12-30, once, on a tenant that was not made for tests).
  - **No form for an administrator:** the administrative route answers 404 to a `PATCH` (Observed 2026-12-30).
- **The plan withholds the body.** It names up to 40 places that change, says how many there are, and gives the size and the SHA-256 of the body.
  The digest covers the body itself.
- `applied` needs a read with another version and exactly the content that was sent. Dataverse gives the same JSON back (Observed 2026-12-30, for
  definitions with a few steps). If it does not for a larger one, the result is `changed_by_other`, which has to be corrected here first.
- A flow that was made in Dataverse and never turned on answers 412 to its own version (Observed 2026-12-30). The result is `rejected_unchanged`
  with `VersionChanged`, though nobody changed it.

**`run cancel <env> <flow> <run>`** cancels one run of the caller's own flow. Built 2026-12-29.

- The flow is looked up as for every change, in Dataverse too where the environment has it. The run is on the flow service alone. There is no route for an administrator (404, Observed 2026-12-29).
- The approval is the end of the run's id, because the ids of one flow's runs begin alike. The fingerprint covers the flow, the run, its start and
  its status, and not how far it has got, which changes all the time. The plan says so.
- **The service guards it:** a run that has ended gets 400, and one that is cancelled already 200 (Observed 2026-12-29). So no unconditional request
  has to be accepted. `applied` needs a read that says `Cancelled`.

**`envvar set <env> <variable> --value-file <file>`** and **`admin envvar set`** give a variable another value in one environment. Built 2026-12-30.

- **Every flow that uses it gets the value.** The plan names up to 40 of them, counts the rest, and counts what the account may not read and what
  is no flow. Dataverse lists dependents without trimming them (Observed 2026-12-30). A list that did not come whole refuses the plan.
- `envvar set` refuses unless every dependent is a flow of the caller's own. `admin envvar set` needs `admin-write`, and Dataverse still
  decides whether the account may write the row.
- **`paflow` checks the type, because Dataverse does not** (Observed 2026-12-30): a number, `yes` or `no`, or JSON. It refuses an empty value, one over
  2000 characters, and a variable that is a secret, a data source or of an unknown type.
- **The value comes from a file,** at most one line end at its very end is dropped, and the plan withholds both values, and their size and hash,
  unless `--show-values` is given. The words of a refusal are left out always.
- A first value is a `POST`, which the service refuses if a value exists by then. Any other is a `PATCH` with `If-Match`. A value that is replaced is
  saved to a file first.
- The approval is the first eight characters of the variable's id, or `--yes` with `--expect-digest`. The digest covers the dependents.
- `applied` means that Dataverse holds the value under another version. A flow that is on takes it later, up to about a minute when tried,
  and the plan says so.

**`connref bind <env> <reference> --connection <id>`** and **`admin connref bind`** point a connection reference at another connection. Built 2026-12-30.

- **Every flow that uses it then works as the account of that connection.** Who uses it is found, shown and refused as for a variable.
- The connection has to be one that the caller has, of the connector that the reference is for, and not known to be broken. So the environment is named,
  and `org:<host>` is refused: Dataverse does not list connections.
- The fingerprint has the version of the reference and of each flow that uses it, and when the connection was last changed. Without that time, or with
  a list of connections that is not whole, nothing is planned.
- `PATCH` with `If-Match`. Dataverse refuses a connection that does not exist or is of another connector (Observed 2026-12-30).
- The approval is the first eight characters of the reference's id, or `--yes` with `--expect-digest`.
- No copy is saved: the plan and the result name the connection that it was bound to, and that is all that is replaced.
- `applied` means that Dataverse names the connection under another version. The flow service showed it at once when tried. That a run used it was not seen.

**`admin flow add-co-owner <env> <flow> --user <id>`** and **`admin flow remove-co-owner`** give one person a flow beside its owner, and take it
back. Built and run live 2026-12-30.

- **By `modifyPermissions` of the flow service,** in the administrators' form, with the role `CanEdit`. The service writes the share into Dataverse
  itself, with eight rights, and removes it there too (Observed 2026-12-29). `GrantAccess` in Dataverse would be the supported way. It shows as `CanEdit` too, but
  whether such a share is all that a co-owner needs was not tried.
- **This is the one change of a flow with a row that is not made in Dataverse.** It changes no content of the row, and the request takes no
  precondition. So it is approved as an unconditional deletion is, and the fingerprint covers the flow and everybody who has it, on both services.
  Both have to answer in full. A permission that names nobody counts too, with a digest of what its delegate holds, which is not shown.
- **The request names the flow as the flow service does.** With the id of the row it is 404, though every read takes that id (Observed 2026-12-30).
- **The plan names the person,** by the name that Dataverse has for the id. Somebody whom Dataverse does not know there, or without a name, is refused, and so
  are an application and, for adding, an account that is not plainly enabled. Somebody who left can be removed.
- **Only plain cases.** A co-owner is a person with `CanEdit` on the flow service and just those eight rights in Dataverse, the same person by both ids. The
  owner is refused, and so is anybody who has the flow in another way: a share with fewer rights is called `CanEdit` too.
- **For adding, Dataverse has to say which connections the flow uses,** or that it uses none.
- **No copy is saved before a co-owner is removed.** Nothing of the flow's content goes. The plan, which is in the result, has the person's id, and
  `add-co-owner` gives the same share again, unless the account is disabled by then.
- `applied` needs both services to show it, and everybody else as they were. A share that only one of them shows is waited for, and is
  `changed_by_other` at the deadline.
- **There is no form for makers,** and none for a flow without a row: with a person neither was tried. The requests of `paflow` itself,
  whose token has the permission `User` beside those for flows, were accepted (Observed 2026-12-30).

**Later, each when its question is answered.**

| Write | What must be known first |
|---|---|
| Co-owners of the caller's own flow, or of a flow without a row | The same with a person. The tenant made for tests has nobody else whose account may be used |

Not candidates: create, run, resubmit, cancelling every run of a flow, changing the owner, solution
import, connection create or delete, deleting run rows.

### 7.4 Untrusted content

Names, descriptions, action names, action inputs and outputs, definition literals, connector
names, suspension reasons, run error messages and the service's error messages are all written by
someone else.

- **Terminal output is always sanitised**: control sequences and bidirectional formatting
  characters are removed. JSON holds them as escapes, so nothing is lost.
- **`--json` keeps service data in fields of its own.** The tool never puts the service's text
  into a field that suggests a command to run.
- **`--wrap-untrusted`** puts every such value in JSON between markers that carry a random value made for that
  run, so that text inside a flow's description cannot close them. `SKILL.md` tells agents to set
  `PAFLOW_WRAP_UNTRUSTED=1`. **Everything is marked except what is known to be harmless:** a GUID, a time, one plain word in a field
  that holds a state or an id, what `covers` says in the `outcome`, and the code of a failed command. So a field that is new is marked until somebody has looked
  at it, and some of the tool's own sentences are marked too, because they name a flow.
  When a registered secret matches a part of a marker, nothing is printed: removing the secret would take the marker away. Not marked: the names of fields
  inside a definition, standard error apart from the scope of `--results-only`, tables, and files.

### 7.5 Secrets and files

- **The redactor** knows tokens, content links, trigger addresses and their `sig` values. It runs
  before an error is built and before a trace is written. The signatures of
  a record's links are registered as it arrives, and an address in a run's error message loses its
  query, whoever signed it.
- **A trace holds an allow-list of fields**: method, route, status, timings, request ids, counts.
  It never holds a response body, a query value, a definition, a variable's value or an action's
  content, and there is no flag that makes it (R-27).
- **The Dataverse `credentials` column is never selected** by any route.
- **Environment variable values are masked** unless `--show-values` is given. A variable of the
  secret type holds a Key Vault reference, shown as a reference (Docs).
- **A run's inputs and outputs are other people's data**: mail, files, records. `run content`
  writes to the file the user named and prints nothing of it to the terminal. Only HTTP 200
  counts as the whole of it. When the size is not the one that the record states, the file is kept
  and the command exits 4 with `stopped-early`. A long content, which the service keeps in a file
  of its own, is stated three bytes larger than it is sent (Observed 2026-12-29), and that passes.
  What the host of the contents says in a refusal is not shown, since it could be content. The host
  must be the one that belongs to the environment. What the maker
  hid has no address, and the command says so.
- **The secret warning is a best effort** and says so. It looks for JWTs; `sig=`, `code=` and
  `client_secret` in addresses and bodies; `AccountKey=` and `SharedAccessSignature`; Basic
  credentials; and literal values of headers named `Authorization`, `x-api-key`, `api-key`,
  `x-functions-key` or `Ocp-Apim-Subscription-Key` (wals#1, m365#6418).
- **One function writes files** (R-38): a private temporary file beside the destination, created
  exclusively with mode 0600 (on Windows it takes the folder's access list), streamed with a size limit, checked, then put in place by an
  operation that fails if the name exists (a hard link and unlink, or the platform's no-replace
  rename), so that there is no gap between checking and placing. An existing file is never
  replaced without `--force`. A symbolic link at the destination is refused. Interruption
  and a full disk leave nothing behind. Trace directories and their files are 0700 and 0600.

---

## 8. Data model

- `wire.rs` types tolerate unknown and missing fields and keep the raw JSON. The admin and the
  maker answer for a flow are different types: the admin one has `definitionSummary` and no
  `definition` (m365#2984). A missing field and a null field are kept apart.
- **One flow, four identifiers.**

  | Identifier | Where | Note |
  |---|---|---|
  | flow-service `name` | `api.flow.microsoft.com/…/flows/{name}` | In a list: the `workflowid` of a flow that was never on, else its `resourceid`. In a single read: whatever id was asked with (Observed 2026-12-29). It identifies nothing where there is a database |
  | `workflowid` | Dataverse primary key | "across all imports" (Docs); what the Power Platform API calls `workflowId` |
  | `workflowidunique` | Dataverse | "this installation" on one Microsoft page, "internal use" on another |
  | `resourceid` | Dataverse | "internal use"; `flowforger` treats it as the flow-service name |

  Two clients close to Microsoft map these differently, and both carry a fallback that tries one
  id as another (Community). This tool does not. **The flow service does it by itself:** it answers to
  the `workflowid`, the `workflowidunique` and the `resourceid` (Observed 2026-12-29). So a record
  from it is identified by the row it states, and the reference that the tool prints for it is
  `service:` with that `workflowid`, which never changes.
- **The join is between the flow service and Dataverse, and nothing else.** The Power Platform
  API's records carry the same `workflowid` (Observed 2026-12-29) and are shown by `--source ppapi` alone:
  they say nothing that the rows do not.

  Two records are the same flow only when the service says so: the flow-service record's
  `properties.workflowEntityId` equals a Dataverse `workflowid` in the organisation bound to that
  environment (Observed 2026-12-29, for every flow seen).

  | The flow-service record | Dataverse | The row |
  |---|---|---|
  | states a link, and that row was read | | one row, `seen_on` both; `join: confirmed` |
  | states a link, and that row cannot be read | | one row; `join: unreadable`. The rows that the list did not have are asked for by id, twenty in one request |
  | states no link | the environment has no database | one row; `join: not-applicable` |
  | states no link | a database exists | one row; `join: none-stated`. An ordinary flow outside a solution |
  | states a link | the environment is said to have no database | one row; `join: unresolved` |
  | none | a row that no flow-service record names | one row, `join: row-alone`. An ordinary flow that this caller does not own |
  | any | the other service was not read, or not to its end | one row; `join: not-read` |
  | two flows name one row, one flow name states two rows, or a link names a row that is not a cloud flow | | every record involved stays apart, marked `join: unresolved`. The service has several names for one flow, and those are no contradiction. This alone raises the reason `unresolved` |

  - Within one surface there are no duplicates (R-15).
  - **Why `--source all` is safe to give:** every flow-service record with a row stated its link, in the
    list (Observed 2026-12-29, as an administrator). Otherwise a flow could appear twice, as a
    `none-stated` record and as its own unnamed row.
- **State.** `on`, `off`, `suspended`, `deleted`, per source in `states`, with the raw value and the reason
  text. The only suspension reason with a code is the data loss prevention one (Docs).
- **Run status is two enums.** The flow service says `Succeeded`, `Running`, `Failed`, `Cancelled` and, of an action,
  `Skipped` (Observed 2026-12-29), and others (Community). The Dataverse copy is documented as "Success, Failed, or Cancelled" in a free
  string (Docs). It had `Succeeded`, `Failed` and `Cancelled`, the words of the flow service (Observed 2026-12-29), so one table reads both, and takes `Success` for `Succeeded`. Another word is `unknown`, beside the word itself.
- **Owners.** A principal's id, its type, the role (`Owner`, `CanEdit`, `CanView`) and the surface
  that said so. The flow service's permissions list gives no display name (Community). For a
  solution flow the owner is a Dataverse user, not an Entra object (m365#5373), and Dataverse says
  whether that user is disabled. Where Dataverse is not there or does not say it, `disabled` is null and whether a principal still exists is unknown.
  A share in Dataverse has rights (`access`) and no role, and the flow service does not show it (Observed 2026-12-29). So
  `flow owners` needs both services, and is not complete with one. With `org:<host>`, or without a database, there is only one to ask. One principal is one row where both state the same Entra id.
  For a flow without a row in Dataverse, where the environment has a database, Dataverse is asked who the people are: their names, and whether each account is
  disabled. That adds to the list and is not needed for it to be whole, and it says for how many it does not know that.
- **`admin flow overview`** is for the question what can go. For each chosen flow it has the state, what starts it, the last run, how many of the newest ten
  failed (`failed` or `timed-out`) or have a status that is not known, and whether Dataverse has the creator as disabled. It costs two requests a flow, so the flows are chosen: by id, or the first
  N of the list. A name is refused, because each would cost a read of the whole list. It tells facts and gives no score: another tool adds points for age, a
  name like "test" and few actions (`research/prior-art.md`), and those are guesses. A flow without a run in 30 days is not called unused. The last run is the one that started last. Runs that start
  less than a second apart may come in any order (Assumption; seen for less than a millisecond). `mixed` says that such runs are not all known to have ended like the
  last one: one ended differently, has an unknown status, or may not be among the ten. Which of them are counted among the ten is then chance. If the runs do not come newest first otherwise, the last one is not known, nor is it when there are more than the ten and all ten started
  together, which shows no order. Runs that could
  not be read are `null`, and the result is then not whole. The creator is not always the owner: `admin flow owners` shows those.
- **The health of a connection** is `connected` when the service says `Connected` of every part, `not-connected` when it says another word of any part,
  `none` when there is no connection, `not-visible` when the whole list of this account lacks it, and otherwise `unknown`.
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
| Runs of a flow | `flowrun` is an elastic table. Its `workflowid` is a **string**, and the lookup is `_workflow_value`. Both hold the row of the flow (Observed 2026-12-29), and the lookup is the one asked by. No `$expand`: there is no property for the flow. A single row needs its `partitionid` |
| Environment variables | `set_by` says whether this environment has a value, the default counts, or neither. It is `unknown` when not every value could be read |
| Connection references | an empty `connectionid` is an unbound reference (Observed 2026-12-29: `null`) |
| The solution `Default` | has every flow of the environment as its parts, so being in it says nothing (Observed 2026-12-29). A part whose row cannot be read may be a flow, or a classic workflow: it counts as `unresolved` |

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
| R-08 | A paging link is followed only on the first request's exact origin and collection, with its query unchanged. A link elsewhere, a link or token seen before, a page without progress, or the page ceiling stops the list with exit 4 | m365#1114; `odata.ts:40` | 1.2 |
| R-09 | A host from an answer is matched by suffix on a dot boundary, `https` and port 443, before any token | sc#520; `Utils.cs:259` | 1.1 |
| R-10 | A content link is fetched with no `Authorization`, from an observed allow-list, and is redacted | m365#1051; rcb#12 | 2.5 |
| R-11 | Errors are classified by route, status and code; tests use a German error body | sc#367 | 1.2 |
| R-12 | An error body that is a string, empty, HTML or without a code is still an error with request ids | m365#5715; sc#96, #117 | 1.2 |
| R-13 | HTML or text with status 200 is an error, and is not quoted | tf#474 | 1.2 |
| R-14 | A list reaches its end, or was limited by the caller and says so, or exits 4. An empty list is `[]` | m365#776, #2458, #5646 | 1.2 |
| R-15 | No duplicates within a surface. Each constituent request is tracked to its own end. Records join across surfaces only on a link the service states | m365#6171, #2585 | 1.5 within a surface; 1.8 across |
| R-16 | A count from the service never replaces the rows | Docs (5,000 and 500) | 1.2 |
| R-17 | Retry is bounded, both `Retry-After` forms, interruptible, and holds other requests to that host | m365 `request.ts:202`; tf#1246; sc#511 | 1.2 |
| R-18 | A `FlowRef` cannot be used as another kind of id. A reference crosses surfaces only through a stated link. A bare id is accepted only when every surface answered | m365#7695; rcb#7 | 1.1 the types; 1.5 the resolver |
| R-19 | An environment or run id that is not a GUID is accepted, and cannot change a path | m365#7678; rcb#7 | 1.1 |
| R-20 | A quote in a name survives a filter; nothing from the service becomes a file name | m365#4011, #3404 | 1.1 the filter; 1.7 file names |
| R-21 | A definition of 10 MiB comes back whole, byte for byte with `--raw` | pp#302; ninihen1#4 | 1.7 |
| R-22 | Unknown keys of a stored definition stay in the envelope's `content`, at the depth they came from | `flowforger`; pp#392 | 1.7 |
| R-23 | A missing status is `unknown`, never a guessed value; an error is never replaced by cached data | `flowforger`; kaael1 | 1.5; 2.3 for actions |
| R-24 | 404 is worded "missing, hidden, or not on this surface". An unreadable Dataverse row never means "not in a solution" | pp#301 | 1.2 the wording; 1.5 the lookup |
| R-25 | "No Dataverse" is told apart from "no such flow" and from "no such environment" | Docs | 1.4 environments; 1.5 flows |
| R-26 | A run list from the Dataverse copy or the Power Platform API exits 4 as lossy, gaps found or not. `--accept-lossy` removes that reason and no other | Docs | 2.6 |
| R-27 | `--verbose` and `--trace` contain no token, link, filled-in address, body or value. `--verbose` shows a route's template. There is no flag that adds more | wals#1; m365#6418 | 1.2, and again with each new secret |
| R-28 | An exported definition that holds a secret-shaped value produces a warning | wals#1 | 1.7 |
| R-29 | A read route holds no method that changes a tenant. A write route is sent only by `safety.rs`, from an approved plan, once, and is never retried | this design; m365 `request.ts:202` | 1.2; W.1 |
| R-30 | `$top` is never sent with `Prefer: odata.maxpagesize`; one row is asked for as a page of one | Docs | 1.2 |
| R-31 | Run actions are in start order in every output mode, with the service's position kept as data | ninihen1 skills | 2.3 |
| R-32 | `flowrun` is read with no `$expand`, and its flow id is compared as the column's own type | Docs | 2.6 |
| R-33 | Solution membership comes from `solutioncomponents`, type 29, in chunks | `flowforger`; adbertram | 3.1 |
| R-34 | A variable's value is masked unless asked for, and never traced | Docs | 3.2 |
| R-35 | Output mode never changes control flow | m365#5583 | 1.2 |
| R-36 | `--results-only` and `--select` cannot hide an outcome that is not plainly complete | this review | 0.1 for `--results-only`; 1.4 for `--select` |
| R-37 | For a named environment the Dataverse host comes from that environment's record alone. An `org:` target reaches Dataverse only and is never joined | this review | 1.4; 1.8 for the join |
| R-38 | A file the user named is written through a private temporary file and put in place by an operation that cannot replace: never over an existing file without `--force`, never through a link. The tool's own files are replaced atomically | m365#6215; `spo` | 0.1 the primitive; 1.7 exports |
| R-39 | Only `auth login` and `auth add-resource` start a sign-in, and never one that needs a person under `--no-input`: the one refuses before any request, the other once the silent way has failed. An application's needs none | `spo`; this review | 1.3 |
| R-40 | Identity-protocol requests go only to the cloud's authority, on fixed paths, and carry no tenant data | this review | 1.3 |

**The rules for an application** are those of section 5.4. Their tests are in `tests/application.rs` and
`src/certificate.rs`.

**The rules for writes** are those of section 7.2. Their tests are in `tests/writes.rs`:

| Test | Rule |
|---|---|
| `w01` | One conditional request, with the version of the plan |
| `w02` | The surface follows from the environment. The flow service is used only for a flow without a row (`w44`), and an unreadable row is not a flow without one |
| `w03`, `w04` | Only a person at a terminal, or `--yes`, approves, and no flag hides that nobody did |
| `w05` | The digest names one plan, and any difference in what is stored makes another |
| `w06` | A flow that changed after the approval is left alone |
| `w07` | The outcome follows from the answer and the read, line by line of the table |
| `w08` | A change that takes a moment is waited for |
| `w09` | Nothing is sent twice, not even after a 401 |
| `w10`, `w11` | A flow that is off, suspended, of another kind, or not fully known is not touched. One whose row states no kind is, and the plan says so |
| `w12`, `w13` | The access level, `--no-write`, and that no default says where |
| `w14` | An interrupt after the request says that it was sent |
| `w15` | What is kept of a change names no flow |
| `w16` | A delete names the version it was planned for, and a copy is kept |
| `w17` | What cannot be undone takes more than `--yes` |
| `w18` | A person types which flow |
| `w19` | Only a flow that is plainly off and not managed is deleted |
| `w20` | A flow that is missing afterwards proves no deletion by itself |
| `w21` | Without a copy nothing is deleted |
| `w22` | A reference means what it means to `flow get`, and is refused where that refuses it (R-18) |
| `w23` | Only the caller's own flow is changed (section 5.2) |
| `w24` | On the flow service, missing evidence is a refusal, an unknown field is part of the fingerprint, and a web page is no answer |
| `w25` | A changed row is told from other refusals |
| `w26` | A token without the write permission is not tried |
| `w27` | A secret in the definition is not printed with the plan or the result |
| `w28` | A suspension that only the flow service reports is a refusal, and so is a state in unknown words |
| `w29` | A success whose answer is too long to read is reconciled, and not called a failure |
| `w30` | A flow that changed after its copy was saved is left alone, and the result names the copy |
| `w31` | Only the service's own 404 proves a deletion, and not that of a failed token renewal |
| `w32` | A flow that one of two services calls on is not deleted |
| `w33` | The plan of a deletion says whether a run is going, asked once, before the approval |
| `w34` | An administrator's change needs its own access level and an environment |
| `w35` | Somebody else's row is changed by its version |
| `w36` | Somebody else's flow without a row is changed by the administrative route, and its creator is not called its owner |
| `w37` | An administrator's deletion says that the definition was not given |
| `w38` | An administrator deletes only what is off and not managed, and no place is guessed |
| `w39` | An administrator's reads that contradict each other about a row change nothing |
| `w40` | An administrative answer with one field twice changes nothing |
| `w41` | A secret that only the administrative answer holds is not printed |
| `w42` | The plan of an administrator's deletion says what the copy tells of the steps, and an unguarded one is accepted apart |
| `w43` | An administrator's change needs Dataverse only where the environment has a database |
| `w44` | A flow without a row is changed on the flow service only when Dataverse, asked for its id, answers in full and has none |
| `w45` | The plan and the result each say once what was done, on one line whatever the flow is called |
| `w46` | A deleted flow is brought back by one request and read back, only when the service lists it once as deleted and without a row |
| `w47` | The file of `--saved-definition` is named in the plan, the digest and the result, and refuses the plan when it is of anything else or old |
| `w48` | A flow is turned on by its version or its route, only when plainly off, and a refused activation leaves it as it was |
| `w49` | One run that is going is cancelled, once, and what became of it is what the read afterwards shows |
| `w50` | A definition is replaced by the version that the plan was made from, after a copy; the plan does not show it; a file of another flow, or one that drops a connection, is refused |
| `w51` | A person is made a co-owner, or no longer, by one request that both services are read before and after; somebody who is not plainly known, an answer in part, and a share of another kind are refused |
| `w52` | A variable is set by its version, or for the first time; the plan names who uses it, and flows of others are for an administrator; a value of the wrong type, a list in part and a missing copy are refusals; no value is shown unasked |
| `w53` | A reference is bound by its version to a connection that the caller has, that works and is of the same connector; the plan names who uses it, and flows of others are for an administrator |
| `w54` | A flow without a row gets a definition with the references that it has, only when it was accepted that nothing guards it; a reference lost, a change before the last read, and other references in the file are told or refused; a co-owner may, if the service names them |

### 9.3 Defects that look present in those projects today

Found by reading source, not by running anything. Step 0.1 read each line again, at the commits that
`contrib/fetch-research.sh` names. All ten are there. Four were worded too broadly and are corrected here: `flow
export`, `flow set`, the stale response in Terraform, and the .NET host test. Reporting them upstream
is a decision for the maintainer (D5).

| Project | Defect |
|---|---|
| m365 | 429 and 503 are retried with no limit on the number of tries, whatever the method, so writes are too (`src/request.ts:202-214`) |
| m365 | `flow remove` asks for the full response and tests `rawRes.statusCode`. The HTTP library calls it `status`, so the check for a missing flow never runs. Its tests pass because they stub `statusCode` (`flow-remove.ts:57`) |
| m365 | `flow export` uses `packageLink.value` from the answer of `exportPackage` without looking at a status or an error in the body. An HTTP error does stop it (`flow-export.ts:150-156`) |
| m365 | `flow set` sends its `PATCH` without reading the flow first and without `If-Match`, so it can overwrite another person's change. It does ask the service to check the new definition for errors and warnings first (`flow-set.ts:85-133`) |
| m365 | `nextLink` is followed with no check of its host in the paging helper (`src/utils/odata.ts:40-42`). The token's audience is then worked out from that address |
| m365 | `pa app remove` turns every 403 into "does not exist" (`app-remove.ts:77`) |
| Terraform | No list call follows a next link: nothing under `internal/` reads `nextLink`, `skiptoken` or a continuation token |
| Terraform | A 404 from a polling address counts as `Succeeded` for every operation, creating and changing included (`internal/api/lifecycle.go:125-130`) |
| Terraform | The answers to `ImportSolutionAsync` and to each poll are thrown away, and the older answer to `StageSolution` is checked in their place. Both calls accept 403 and 404, so neither is reported there: after a refused import the provider polls with an empty job id, and a refused poll repeats until the operation is cancelled (`internal/services/solution/api_solution.go:221-268`) |
| .NET Dataverse client | The test for "is this an online host" looks for a substring anywhere in the host name (`Utils.cs:259-285`). It decides how an address is treated. It is not a check made before a token is sent, so it is a warning about the technique and not a known leak |

---

## 10. Testing, documentation and release

**Testing** follows `spo`.

- `execute_with(Env)` runs whole commands in-process. The flow service, the Power Platform API,
  two Dataverse organisations, a content host, identity and a "foreign" host are **separate mock
  servers**, so a request or a token on the wrong host fails the test. A request that no test
  expected answers 418 **and fails the test even if the code swallows the 418**. Exact addresses
  are mounted, query included. Tests never use the real credential store.
- **Consents and personas.** `tests/consents.rs` runs each command that needs a service with each service that it needs missing in
  turn, and then with no service that it does not name. It refuses with `SignInNeeded` and names the one that is missing, or answers in
  part and exits 4. An administrator's commands are tested in
  `tests/admin.rs`, and an application's in `tests/application.rs`. There is no suite that runs each command as each persona, as was
  planned: what a role may see is decided by the service, so such a suite would test its own fixtures. Recordings and live
  sessions show that instead.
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
- **Recordings.** `tests/recordings.rs` plays back what the services answered on the tenant made for tests, and
  compares the requests, the exit code and the output. An allow-list cleans each capture before it is
  committed ([live-tests.md](live-tests.md)).
- Property tests cover OData literals, id parsing, path encoding, the suffix match and `sanitize`.
- Only synthetic data: `contoso.example` people, `contoso.crm.dynamics.com`, and
  `00000000-0000-4000-8000-…` ids. The public-data lint is copied from `spo` and given this
  project's allow-list: Microsoft's service hosts, the four application ids of section 5.1, and
  GitHub. It refuses any other `*.dynamics.com` organisation and any `Default-<guid>` that is not
  synthetic.

**Documentation:** `README.md`, `AGENTS.md`, `SKILL.md`, `docs/auth.md`, `docs/troubleshooting.md` and `docs/api-notes.md`.
`docs/command-reference.md` is generated from the commands' help, and `docs/routes.md` from the route table with each row's support
and evidence. `tests/documents.rs` compares them with the code. There is no manual page: it would say what the command reference and
`--help` say, and neither the archives nor the Homebrew formula carry one.

**CI and release** are copied from `spo`: Linux, macOS and Windows; `clippy -D warnings`;
`cargo deny`; the lint workflow; signed and notarised macOS builds; the Homebrew tap. Versions were
pre-releases until the read commands had been used on a tenant that was not made for tests. They have been, so 0.2.0 is the first plain version
([releasing.md](releasing.md)).

**New dependencies** beyond `spo`'s: none expected.

---

## 11. Implementation plan

Each pull request carries its tests and documentation and ends with the standard checks. A step
marked **live** is a session on the tenant made for tests (D4). It uses a registration that already
exists. The tool itself is read-only there unless it is the live step of a write, and then it
touches only what section 7.1 allows. The flows it reads are made beforehand by a separate script,
never by `paflow`.

**A question is asked before what depends on its answer is built.** Each question of section 12.2
has a named probe (`doctor --probe`, section 3.5) or a plain command that can ask it. That probe
is built in the step before the session, and the dependent work comes after. A question a session
could not answer stays a gate on that work: it is not built on a guess.

### Phase 0: scaffold

- **0.1 Skeleton.** Built. Manifest, `version`, `Env`, errors, the result envelope, config, redactor,
  credential store, `files.rs`, the public-data lint, CI, `NOTICE`. R-38 for the primitive, R-36 for
  `--results-only`. Each line of section 9.3 read again in source.
- **0.2 The registration request.** Built. `contrib/create-paflow-app.sh`, which prints and does not act
  unless a person passes `--apply`; the request for an administrator; `docs/auth.md`. A
  registration can be asked for from this point. Making one is the maintainer's act.

### Phase 1: identity, environments, flows

- **1.1 Identifiers and origins.** Built. `ids.rs`, `odata.rs`, `cloud.rs`, the suffix match. R-07, R-09,
  R-18 for the types, R-19, R-20.
- **1.2 Transport.** Built. Routes as data, retries, `paging.rs`, the classifier, the exit rule of
  the result envelope, what `--verbose` and a trace may hold. R-04, R-05, R-08, R-11 to R-14,
  R-16, R-17, R-24 for the wording, R-27, R-29, R-30, R-35 for the exit code. The list of routes
  and the flags `--verbose`, `--trace`, `--timeout` and `--ca-bundle` came with the first command
  that sends a request, in 1.3. `--select` comes with the first list, in 1.4.
- **1.3 Sign-in.** Built. The sequence of section 5.2, the credential store, every `auth` command,
  and the file store of D8. R-01 to R-03, R-39, R-40. `add-resource` takes `--dataverse-org` alone
  or `--env`. How the storage questions were settled is in section 5.5.
- **1.4 Environments and `doctor`.** Built. `env list`, `env get`, `env default`, `OrgBinding`, the
  `org:` target, `doctor` with the `Need` of each command, `doctor --for`, `--select`, `--env`. R-25,
  R-36 for `--select`, R-37. `doctor --probe` comes with the first probe, in 1.5.
- **1.5 Plain flow reads and the probes for session A.** Built: `flow list --source service` (both
  requests), `dataverse` and `ppapi`; `flow get`; the resolver, on one surface at a time. R-15 within a surface, R-18, R-23, R-24, R-25. The probes
  `flow-list-variants`, `flow-link-fields`, `workflow-kinds`, `workflow-etag`, `clientdata-shape`,
  `ppapi-flows` and `environment-record`.
- **1.6 Live session A** (section 11.1). Held on 2026-12-29. Its answers are in `api-notes.md`.
- **1.7 Definitions**, in the shape Q14 found. Built: `flow definition`, `flow diff`. R-21, R-22, R-28,
  R-38.
- **1.8 The combined inventory**, whose gate Q12 passed (section 8). Built: `inventory.rs`. Translation between surfaces. R-15 across surfaces,
  R-37.

### Phase W: the clean-up writes

It follows phase 1 directly. What each route waits for is in section 7.3: the Dataverse forms for
Q13, the flow-service forms for Q12 wherever a database exists, both from session A.

- **W.1 and W.2 are one change,** because a write path that nothing uses cannot be tried.
- **W.1 The write path.** `safety.rs`: plans, fingerprints, digests, approval, one transmission,
  reconciliation and the outcomes of section 7.2. `WriteRoute`. The access level `write`, and
  `--with-writes` in the registration request. `--dry-run`, `--yes`, `--expect-digest`,
  `--no-write`. `docs/safety.md`. R-29, and one named
  test for each rule of section 7.2, added to section 9.2 in this step.
- **W.2** `flow disable`, each route. **Live before it is merged**, on a flow the maintainer made
  for it: the plan, a declined plan, a stale digest, a flow changed between plan and send, the
  statuses, which go into section 7.3, and whether the flow service honours `If-Match` after all.
  If it does, the unconditional form is dropped. **It does not** (Observed 2026-12-29): `stop` with a wrong
  `If-Match` was carried out.
- **W.3** `flow delete`, each route, live before it is merged in the same way, on flows made to be
  deleted (done 2026-12-29). `--accept-unconditional` and `--backup-dir`. It needs step 1.7, and so Q14, for the saved copy.

A sign-in at the level `write` needs a registration with the write permission, consented by a
person beforehand. That it works was the first thing W.2's live step showed (Q1, Observed 2026-12-29).

### Phase 2: run forensics

- **2.1** `run list` from the flow service, `trigger list`, `trigger history`. Probes: `run-shape`, `action-shape`,
  `content-link-hosts`. (`flowrun-shape` and `ppapi-runs` came with 2.6, whose routes they need.)
- **2.2 Live session B:** whether runs can be read without `Activity.Read.All` (Q1), paging and
  filters of runs (Q10, Q17), and the five probes (Q11, Q16).
- **2.3** `run get`, `run actions`, repetitions (R-23, R-31). **2.4** The content allow-list, from
  what B found. **2.5** `run content` (R-10). **2.6** The Dataverse and Power Platform API run
  sources (R-26, R-32), done 2026-12-29.
- **2.7 Live:** compare a run with the portal, for a flow with a loop, a child flow and a failure
  (Q16b). Done 2026-12-29.

### Phase 3: what a flow depends on

- **3.1** `solution list`, `solution flows` (R-33). **3.2** `connref list`, `envvar list` (R-34).
- **3.3 Live session C:** the plain reads, connections, and Q19. Done 2026-12-29 as an administrator. How an ordinary maker
  reads connections is not known.
- **3.4** `connection list`, `flow connections`. **3.5** `flow owners`. **3.6 Live:** those three. Done 2026-12-29. The probes
  `connections` and `sharing` were not needed: the answers were seen before the commands were written.

### Phase 4: administration

- **4.1** `admin flow list`, with `--deleted` (R-06). The probe `admin-flow-shape` was not needed.
- **4.2 Live session D**, as a Power Platform administrator: what the v2 list returns and how it
  pages.
- **4.3** `admin flow get`, `admin flow owners`, `--details`. **4.4** `admin flow uses`.
  **4.5** `admin run list`. **4.6 Live.** 4.1 to 4.6 done 2026-12-29, on flows of the administrator's own and of the system.
- **4.7** The access level `admin-write`; `admin flow disable`. **4.8** `admin flow delete`. Done 2026-12-29, live, on a flow
  that a team in Dataverse owned and on one without a row. Not seen: a flow of another licensed person.

### Phase 5: app-only

- **5.1** The design of section 5.4, finished and reviewed. **5.2** Certificate sign-in, `auth`
  commands for an application account, `doctor`. **5.3 Live**, with the Dataverse reads already
  built. **5.4** Whatever 5.3 showed to differ: `doctor` judges each command with `org:<host>`, since judged
  with an environment it called every one missing; and the code for an application user without a role.

Phases 1 to 8 and W came out as 0.1.0-rc.1 to rc.10. No version is tied to a phase now.

### After phase 5

The numbers go on from phase 5. The steps below do not wait for version 1, and version 1 does not wait for them. Which
versions are pre-releases is in section 10.

### Phase 6: finishing what there is

- **6.1** Signing a release restarts a `trustd` that does not see the job's keychain. Built. **6.2** What reviews left open: a renewed token about to
  end, an interrupt while a pipe is read, a certificate without a signature. Built.
- **6.3** `SKILL.md`, and `--wrap-untrusted` (section 7.4). Built. **6.4** The rest of the documentation of section 10, and the persona suites, each built or struck out. Built, apart from what section 10 says is left out.

### Phase 7: deleting, and coming back from it

- **7.1** `admin flow delete --saved-definition` (section 7.3). Built, and run live 2026-12-29. **7.2** Live: restoring a flow that `paflow` deleted, on each service.
  Done 2026-12-29: one with a row cannot be restored. **7.3** `admin flow restore`. Built, and run live. **7.4** Live: deleting a flow while it
  runs, and an approval typed in a terminal. Done 2026-12-29: `y` and the name were declined, the start of the id was taken, and the run read `Cancelled` afterwards.

### Phase 8: the later writes

Those of section 7.3, one at a time, each when its question is answered: **8.1** `run cancel`. Built. **8.2** `flow enable`, and its form for an
administrator, which undoes `admin flow disable`. Built. **8.3** Co-owners, by an administrator. Built, and run live. **8.4** A definition update. Built, and run live, since 2026-12-30 also for a flow without a row. **8.5** Rebinding a reference and setting
a variable, if a query is found that lists what depends on them.

### Phase 9: what is still not known

- **9.1** The open questions of section 12.2 that a tenant made for tests can answer. **9.2** Those that need size, age or other people, on a
  tenant that was not made for tests, with a published build and reads only. **9.3** What such use shows to be wrong: a test with
  invented data, then the fix. **9.4** `admin flow overview`, which such use asked for. Built, and run live 2026-12-30.

### Asked for in use, and not planned

Each needs a decision before it is built:

- **A plan for many flows,** which a person reads and a later command carries out one flow at a time. It must not become a way to approve
  what nobody read.
- **Filters on the administrators' list,** by creator, state or name, applied after the read.

Asked for, and not possible with the routes that `paflow` has (Observed 2026-12-30):

- **How often a flow with a schedule runs,** for an administrator. The administrators' record has only `Recurrence` as the type of the trigger, and no interval. Microsoft documents
  `includeFlowDefinition` for its own connector (Docs). As a query on this route it changed nothing, and neither did four forms of `$expand` and `$select`. An owner or a
  co-owner reads it with `flow definition`, and so does whoever may read the flow's row in Dataverse.
- **Whether the connections of somebody else's flow work.** The record names the connections without a status. `connections` below the administrative
  routes of the flow service is 404, and so are three such paths of the Power Platform API. Another service lists them for administrators (Docs, for its connector), and
  `paflow` would need one more permission for that.

### 11.1 Live session A

Read-only for the tool. It needs the build of 1.5, a registration that has already been made and
consented to, and flows made for the test. `paflow` creates nothing in it and asks for no new consent. If a
resource was refused when the registration was made, that refusal and its code are a finding.

1. Clone, `cargo test`, `cargo build --release`.
2. `paflow auth login --client-id … --tenant-id …`, once with device code and once with
   `--browser` (Q2).
3. `paflow doctor`. **This tells us which resources and which persona we have.**
4. `paflow env list`, then `paflow doctor --env` for the default environment, one with Dataverse,
   and one the account cannot open (Q4, Q6).
5. `flow list` with each single `--source`, and `flow get`, for a flow in a solution and one
   outside, each with `--json --verbose` (Q6, Q8).
6. Each probe of 1.5 (Q7, Q7b, Q9, Q12, Q13, Q14, Q20). `flow-list-variants` needs an environment
   known to hold a personal, a shared, a solution and a non-solution flow; without one, Q7b stays
   open and both requests stay.
7. Record answers in `docs/api-notes.md`: status codes, field names and types, and the output of
   probes, which is built to hold no tenant data (section 3.5). **Never** copy names, addresses, ids or
   counts from any other output, and never commit a trace.

A question the account or the tenant cannot answer **stays an Assumption**, and stays a gate.

| If `doctor` shows | Do next |
|---|---|
| Flow service and Dataverse | 1.7, 1.8 if its gate passed, then phase W for the routes whose gates passed, then phase 2 |
| Flow service only | 1.7 for the flow service; phase W only in an environment without a database; then phase 2. 1.8 and phase 3 wait for a sign-in that has Dataverse |
| Supported resources only | 1.7 for Dataverse; then the probes of 2.1 and a session before 2.6; then phase 3 |
| A Power Platform administrator | Phase 4 after phase 2 |
| No delegated consent, but an application user | Bring phase 5 forward |

---

## 12. Decisions, open questions and risks

### 12.1 Decisions for the maintainer

| | Question | Proposed |
|---|---|---|
| D1 | Name of the binary | **Decided: `paflow`**, as a working name. Check Homebrew and crates.io before a release fixes it |
| D2 | Use the unsupported flow service at all? | Yes, labelled, with supported routes kept beside it. Without it the tool cannot see flows outside solutions or what a run did |
| D3 | When do writes come? | **Decided: early.** The maintainer will use the tool on their own tenant and expects to find things to turn off and delete. So `flow disable` and `flow delete` follow release 0.1 directly (phase W). Both reviewers advised a read-only version 1; section 7 is what answers their objections |
| D4 | Which tenant are the live sessions run on? | **Decided: one made for tests,** with nothing in it that matters. It replaces the maintainer's own. All three resources were consented to there for one user (Observed 2026-12-29) |
| D5 | Report the defects of section 9.3 upstream? | As `spo` decided: no, the focus is this project |
| D6 | A default environment (`env default`)? | Yes, for reads only. A write always names its environment |
| D7 | Device code or browser by default? | **Decided: device code**, with `--browser` beside it as an equal, tested as fully |
| D8 | A file credential store? | **Built in step 1.3,** as an explicit setting, `PAFLOW_TOKEN_STORE=file`, and never a silent fallback (section 5.5) |

### 12.2 Questions only a live tenant can answer

Each has the read that answers it and what the tool does until it is answered. The research lists
more: 29 for the flow service and 20 for Dataverse.

| | Question | Asked by | Session | Until answered |
|---|---|---|---|---|
| Q1 | Does a public client with `Flows.Read.All` get a token the flow service accepts? Can a user consent without an administrator? Is `Activity.Read.All` needed to read runs? | what happened when the registration was made; `auth login`; `run list` | before A; A; B for runs | **Answered** in `api-notes.md`: yes, and `Activity.Read.All` is not needed. Whether an ordinary user can consent alone is **blocked**: nobody signs in to the test tenant but its administrator. Expect an administrator |
| Q2 | Which scope spelling does Entra accept for the flow audience? Does device code need "Allow public client flows"? Is a refresh token for one resource redeemed for another, as section 5.2 assumes? | `auth login` | A | **Answered** in `api-notes.md`. The browser sign-in and its renewal work with "Allow public client flows" off. For device code this is **blocked** on the test tenant: security defaults block those (Docs), and since 2026-12-29 it has refused to renew one (`AADSTS530035`). So it stays on |
| Q4 | Which environment read gives a maker the Dataverse host and the organisation id, under which field names? Which host form does a Dataverse next link use? | `environment-record`; `flow list --source dataverse` | A | **Answered** in `api-notes.md`, for an administrator |
| Q5 | Can a user consent to Dataverse `user_impersonation` on their own registration? | the same record of the registration. Session A grants nothing and so cannot ask | before A | Expect an administrator. **Blocked:** the test tenant has no second person whose account may be used |
| Q6 | Which status and code does each surface give for: unknown flow, someone else's flow, unknown environment, an environment without access, one without Dataverse, a 401? | `flow get`, `env get` | A | **Answered** in `api-notes.md`, except for an environment without access and a 401 |
| Q7 | In an environment with Dataverse, does every cloud flow have a `workflow` row? Do cloud flows have rows of `type` other than 1? | `workflow-kinds`, which says for each `type` and `modernflowtype` whether there are none, one or several rows, with no `type` filter | A | **Answered** in `api-notes.md` for a new environment. Never infer "not in a solution" |
| Q7b | Is the unfiltered flow-service list the union of the personal and shared lists with the inclusion flag? | `flow-list-variants`, three paged lists compared as sets | A | **Answered: no.** It lacked flows that were only shared (`api-notes.md`). Both are sent |
| Q8 | Does the documented flow list include flows outside solutions? Does it page? What does a maker get? The same for runs | `ppapi-flows`; `ppapi-runs` | A; B | **Answered** in `api-notes.md`, for an administrator. For flows, an ordinary user got far fewer there than from the flow service. **Blocked** for a maker's runs, like Q5 |
| Q9 | Does the environment record name a per-environment host for flows? | `environment-record` | A | **Answered** in `api-notes.md`: `api.flow.microsoft.com` is enough |
| Q10 | Does a flow-service `nextLink` name another host? Default and largest page size for flows and for runs? | `flow list`; `run list` | A, B | **Answered** in `api-notes.md`, except for the default size of a page of flows, which needs an environment with more than 50 of one's own |
| Q11 | Which hosts serve `inputsLink` and `outputsLink`, how long do the links live, and what does a secure input look like? | `action-shape`, `content-link-hosts` | B | **Answered** in `api-notes.md` for one environment of each kind |
| Q12 | Does a flow-service list carry `workflowEntityId`, or only a single read? What do it and `workflowUniqueId` hold, against the three Dataverse ids? Is there any link from a row to a flow-service name? | `flow-link-fields`, which reports for each pair of fields whether they are equal, never the values | A | **Answered** in `api-notes.md`: the gate of the combined inventory is passed, and a row's `workflowid` is a reference the flow service takes |
| Q13 | Is `IsOptimisticConcurrencyEnabled` true for `workflow`? | `workflow-etag`, a metadata read | A | **Answered** in `api-notes.md`: true |
| Q14 | Which keys sit in `clientdata`, at which depth, and which shape do stored actions have on each surface? | `clientdata-shape`, key names and types only | A | **Answered** for Dataverse in `api-notes.md` |
| Q16 | `flowruns`: which column holds the flow id, do filter, order and paging work, what is the page size, which status strings occur, and what does a co-owner see? | `flowrun-shape` | B | **Answered** in `api-notes.md`, except for a co-owner, which is **blocked** like Q5, and the largest page, which would take thousands of runs. Paging by `nextLink` does not need it. Always lossy |
| Q16b | Does the flow-service run list match the portal's history for the same flow? | `run list`, by eye | 2.7 | **Answered** in `api-notes.md`: yes, for four flows with few runs |
| Q17 | Which run filters does the flow service accept beyond `status` and `startTime`? | `run list` | B | **Answered** in `api-notes.md`. Those two are offered |
| Q18 | Does the flow service send `Retry-After`? Is any message localised? Record if seen; never provoke | any | any | Back off without it |
| Q19 | What does `RetrieveSharedPrincipalsAndAccess` return for a flow shared in the portal as co-owner and as run-only? | live | C | **Answered** in `api-notes.md` for a share with a team. A share made in the portal is **blocked** like Q5. One made by `modifyPermissions` is in `api-notes.md`. `flow owners` reads both services |
| Q20 | Do Copilot Studio flows appear under `category eq 5`, and with which `modernflowtype`? What is a row without one? | `workflow-kinds` | A | Mark anything not 0. Rows without one exist, for flows that the flow service lists like any other. Microsoft does not say what that means. **One such row was turned off and on, replaced and deleted like any other** (`api-notes.md`), so such rows are changed, and the plan says that no kind is stated. Not tried: a co-owner, and cancelling a run. Whether a flow of Copilot Studio can lack its kind is open: the tenant has none |

Questions that need a write (the statuses of start, stop and cancel; whether a `PATCH` of an
active flow applies; whether the flow service honours `If-Match`) are not asked until section 7.1 is satisfied.

### 12.3 Risks

| Risk | Response |
|---|---|
| Microsoft withdraws or changes the flow service, tenant by tenant | Routes are data with evidence and a date; errors name the route; a supported alternative beside each where one exists; `docs/routes.md` |
| Microsoft moves the flow service to the per-environment host only | Q9. Read the host from the environment record. Never derive it |
| No administrator will consent to an unsupported resource | The supported-only mode of section 5.2, stated honestly as smaller |
| Dataverse consent cannot be narrowed to reading | Below the access level `write` the tool plans no write; the documentation says what real containment needs |
| A clean-up deletes the wrong flow | One flow at a time; a typed name; a saved copy first; a flow that is on is refused; no agent chooses a target |
| An inventory is trusted but incomplete | `covers` on every source; exit 4 for unresolved or failed; never "these are all your flows" |
| A run list is read as the full history | State the window and the source on every list; the Dataverse copy exits 4 unless the caller accepts the loss |
| Exported definitions carry secrets into a repository | `--out` is required; the warning of R-28; nothing in traces |
| An agent is misled by text in a flow's name, a description or a run's output | Section 7.4. A delete needs a typed name or a digest from a plan; give an agent a sign-in below `write` |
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

**Draft 0.2** was reviewed the same day by the same two reviewers. Codex returned 6 blockers and
13 majors; agy 3 blockers and 6 majors. Both said: phase 0 can start, phase 1 cannot. They agreed
that leaving writes out of version 1 had settled the worst of draft 0.1, and that what remained
was contracts stated as intentions. Again they overlapped almost entirely.

**What draft 0.3 changed because of them:**

| Finding | Change |
|---|---|
| Sign-in stopped if the first resource was refused, asked services to prove an identity they do not return, and could open a browser in the middle of a read | Section 5.2: fall through to the next resource; identity from the ID token; only two commands ever prompt. R-39 |
| The sign-in `POST`s were outside "every request is a route", and the registration script changed a tenant under a read-only heading | Section 4.3, R-40; registration is a prerequisite a person performs (5.1, 11.1) |
| The exit table was a set of overlapping conditions. An explicitly requested source that was missing could exit 0, and `--results-only` hid it | Section 3.3: scope, then reasons, then one ordered table |
| The resolver said what a reference means and not what a command does with one | Section 3.4: native surfaces, translation only through a stated link, and the bare-id table |
| An unconfirmed organisation had no syntax, and a "confirmed" one could belong to another environment | `org:<host>` as a target; for an environment, the host comes from its record alone (5.3) |
| `--source all` promised three surfaces and joined two; every ordinary flow outside a solution would have been "unresolved" | Section 8: two surfaces, six cases, and one that is a reason |
| Live sessions asked questions with commands not yet built | `doctor --probe`, section 3.5; each probe is built before its session (11, 12.2) |
| Classifier precedence put the status before the code; every Dataverse 403 named a privilege | Section 4.6 |
| A Dataverse link on the other host form contradicted two rules; offset paging had no end; 401 refresh was unbounded | Section 4.8 |
| The envelope flattened `clientdata`; `flow diff` could compare two surfaces | Section 4.9: `content` keeps its nesting; one surface per comparison |
| The write contract had dropped the backup rule, the reference rule and the separation of state from content, and its outcomes overlapped | Section 7.2 |
| Rules were assigned to steps where the behaviour was not yet reachable | Section 9.2, split by primitive and command |
| Certificate sign-in was a footnote to the delegated one | Section 5.4: a separate design, due at 5.1 |

**A correction.** Draft 0.2 said agy's figure of four concurrent requests per host was not in the
research. It is, as an inference ("a CLI needs perhaps 4"). Reads stay sequential by default, which
is stricter, and agy accepted that and the other three points not taken.

**Not taken from this round:** nothing of substance. Two details were left for the pull requests
that meet them: how duplicate keys are detected in JSON without a new dependency, and access lists
for key files on Windows.

A closure check of draft 0.3 by Codex found two of its six blockers still open and raised two
more, and agy's found the same four and no others. All were small: no reference rule for the Power Platform API's run list; one row of the exit
table that still contradicted `--source all`; probes that printed counts while claiming to print
no tenant data; and a read-only session asked to find out who may consent. agy added that a
probe would have printed the names makers give their actions. This text has those fixes, and holds translation between surfaces back until Q12 is answered.

**Draft 0.4** records the maintainer's decisions (section 12.1): the name `paflow`; device code by
default with the browser as an equal; their own tenant for live sessions; a file credential store
likely later, as an explicit setting; and **writes early**. The last goes against both reviewers'
advice for a read-only version 1. It is met by bringing forward only the two clean-up writes, by
the contract of section 7.2, and by saying plainly that a delete on the flow service carries no
precondition.

Both reviewers then read the two writes, with the decision itself out of scope, and both said
"not yet". They found the same gaps: nothing chose between the two routes, so a managed solution
flow could have reached the unconditional delete; a 404 after a delete was taken as proof; the
general retry rules would have applied to a write; a typed name did not identify a flow. agy
added that a Dataverse id could name something that is not a cloud flow at all, that a delete
cancels running runs, and that a variable could have approved a write. Section 7.3 now answers
each. One point was taken differently from Codex: an accepted delete followed by a 404 counts as
applied.
