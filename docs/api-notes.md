# What the services answered

Answers seen on a live tenant, with the date, for the questions of [section 12.2](SPEC.md) of the
specification. No name, address, id or count of the tenant is here.

**Whose view it is.** The tenant was made for tests. The only account is an administrator with a Microsoft
365 Business Basic licence. **Nothing here says what an ordinary maker gets,** but for the section "On a tenant that was not made for tests".

## Signing in (2026-12-29)

- **Q1, in part.** A public client that holds `Flows.Read.All` and `Activity.Read.All` gets a token that the
  flow service accepts. Consent was given when the registration was made, by an administrator for one user,
  so whether a user can consent alone is still open.
- **Q1, without `Activity.Read.All`** (2026-12-30, an administrator on flows of their own, with a registration made for it). A token with `Flows.Read.All`
  alone read the flows, one flow, its runs, one run, its actions and the history of its trigger. With `Flows.Manage.All` it cancelled a run, and with
  `User` it read the administrators' lists of flows and runs. The repetitions of a loop came with `Flows.Read.All` alone too. So `paflow` no longer asks for it.
- **What is asked for and not consented to costs the renewal:** a refresh for both, of an account with consent to `Flows.Read.All` alone, was 400 `invalid_grant`,
  `AADSTS65001`. An interactive sign-in that asked for both ended with consent to both, though the registration names one.
- **Q2, "Allow public client flows" off** (2026-12-30): the browser sign-in and its renewal work.
- **Q2, spelling.** Entra accepts `https://service.flow.microsoft.com/Flows.Read.All`, with one slash, and
  gives the scope back in that form. The form with two slashes was not tried.
- **Q2, other services.** The refresh token of a sign-in for the flow service was redeemed for the Power
  Platform API and for a Dataverse organisation, without another prompt. Consent to all three existed.
- **Renewing began to fail within a day of the sign-in** with 400 `AADSTS530035`, "Access has been blocked by security defaults", for
  `paflow` and for Azure CLI (Observed 2026-12-29). Microsoft says that security defaults block device codes. That this is the cause, and that it
  reaches a sign-in made earlier, is an Assumption.
- Both ways of signing in work: device code, and the browser with PKCE on a loopback address. The
  registration had "Allow public client flows" switched on. Device code was not tried without it.
- An access token lasted between 60 and 90 minutes.
- **An application with a certificate** gets a token for a Dataverse organisation with the scope `https://<host>/.default`. Its
  registration had no API permission at all. The token lasted 60 minutes, and the answer names no scope.
  - A certificate that is not on the registration: HTTP 401, `AADSTS700027`.
  - No application user in the environment: `WhoAmI` answers 403, `0x80072560`, "The user is not a member of the organization."
  - An application user without a role: `WhoAmI` answers 200, and every table answers 403, `0x80042f09`, which names the privilege
    that a role must have, such as `prvReadWorkflow`.
  - With the role `Service Reader` it read flows, a definition, shares, solutions and their flows, connection references,
    environment variables and the copy of the runs, whoever owned them.

## Environments (2026-12-29)

- **Q4, in part.** On the flow service, `properties.linkedEnvironmentMetadata` holds `instanceUrl`,
  `instanceApiUrl` (a second host, with `.api.` in it) and `resourceId`. On the Power Platform API the record
  holds `url` and `dataverseId`. Both ids are the `OrganizationId` that `WhoAmI` returns.
- An environment without a database has none of those fields. **`databaseType` says `CommonDataService` for
  it all the same,** so that field proves nothing.
- The Power Platform API leaves out `displayName` for the default environment, and gives it the `state`
  `Disabled`. The flow service gives a name, and calls its runtime `Enabled`. This environment has no
  database, which `state` may be about (Derived).
- **Q6, in part.** For an environment id that does not exist, the flow service answers 403 with
  `EnvironmentAccessDenied`, and the Power Platform API answers 404 without a body.
- **Q9.** `properties.runtimeEndpoints["microsoft.Flow"]` names a regional host. `api.flow.microsoft.com`
  answers for the environment too, and is what the tool uses.

## Flows (2026-12-29)

Seen with flows made for this, in an environment with a database and one without, and with the flows that
Microsoft puts into a new environment.

- **Q12. A record of the flow service states the row of its flow, where there is one,** in a list and
  in a single read, for a flow in a solution and for one outside: `workflowEntityId` equals `workflowid`.
  `workflowUniqueId` equals `workflowidunique` where it is given. It is missing after the flow service itself
  saved the flow. In an environment without a database there is neither.
- **A flow that is older than the database of its environment has no row** (Observed 2026-12-29). Three flows were made in an
  environment without a database, which then got one. Their records still had neither field, and Dataverse listed no row for them.
  Turning one on afterwards made no row either. `stop` and `DELETE` of the flow service, the maker's and the administrator's,
  changed them as they do without a database.
- **The name of a flow on the flow service can change.** A list gives a flow that was never on under its
  `workflowid`, and one that was ever on under its `resourceid`, which is empty until then. Turning it off
  again changes nothing more.
- **The flow service answers to the `workflowid`, the `workflowidunique` and the `resourceid` alike,** for
  the flow and for its runs, and it was turned off and on by two of them. The answer repeats the id that was
  asked with as `name`, so `name` proves nothing there.
- **Q7, for this environment.** Every flow has a row, those outside a solution too. Every row with `category`
  5 has `type` 1 and `modernflowtype` 0, whether the flow is on or off.
- **The plain list leaves flows out.** Microsoft's own flows, which the account may read, are rows in
  Dataverse and in the Power Platform API's list, and the flow service gives each by its id. It does not list
  them.
- **Q7b: the unfiltered list is not all.** Here it and the personal one were the same, with and without the inclusion
  flag, a solution flow included, and nobody shares a flow with this account. See below for one with shared flows.
- **Q8, in part.** The Power Platform API lists flows outside solutions too, each with its whole definition as
  text. It pages with `nextLink`. When nothing matches it answers 204. Its `stateCode` is `Published` for a
  flow that is on and `Draft` for one that is off.
- **Q10, for flows.** The flow service's `nextLink` stays on `api.flow.microsoft.com`. It refuses a `$top`
  above 50 with `InvalidTopInQueryString`.
- **Q4, the rest.** A Dataverse next link has the host that was asked.
- **Q13.** `IsOptimisticConcurrencyEnabled` is `true` for `workflow`, and rows carry `@odata.etag`.
- **Q6, for flows.** An unknown flow is 404 with `FlowNotFound` on the flow service where there is a database,
  and **403 with `ConnectionAuthorizationFailed` where there is none**, so that code does not prove that the
  flow exists. Dataverse answers 404 with `0x80040217`. For an environment without a database the Power
  Platform API answers 404 with `DataverseInstanceNotFound`, and for an unknown one 400 with
  `EndpointInvalid`.
- A flow that was created as stopped cannot be started at once: 409 with
  `CannotStartUnpublishedSolutionFlow`. Saving it once, or setting the state of its row, turns it on.
- **The Power Platform API's `workflowId` is the `workflowid` of Dataverse.** The two lists held the same set
  of ids (probe `ppapi-flows`).
- **Q14, for Dataverse.** `clientdata` is JSON in a string, with `schemaVersion` and `properties`.
  `properties` holds `connectionReferences` and `definition`, and `definition` holds `$schema`,
  `contentVersion`, `parameters`, `triggers`, `actions` and `outputs` (probe `clientdata-shape`). The flow
  service gives `definition` and `connectionReferences` in the `properties` of the flow itself.

## On a tenant that was not made for tests (2026-12-30)

An ordinary user's reads, and an administrator turning one flow off and on, with the published `0.1.0-rc.5`.

- **The unfiltered list lacked what was only shared.** The personal list was empty and so was the unfiltered one, with and without the
  inclusion flag, while the shared list had flows (Q7b).
- **Dataverse and the Power Platform API gave the same flows, and far fewer than the flow service.** All of theirs were there too, by the same id.
- **Rows can lack `modernflowtype`.** Each cloud flow that this account could read in Dataverse did, with `category` 5, `type` 1 and `statecode` 1. The
  flow service had them as on, with a button. Microsoft's reference gives the column no meaning when it is empty (Docs, 2026-12-30), so what
  it means is not known (Q20).
  **On the test tenant a row whose kind was taken out behaved like any other** (Observed 2026-12-30): it was turned off and on, given another definition,
  run and deleted, an old version was refused for its state and its deletion, and it stayed without a kind. The flow service's record of the flow was the same without a kind, with kind 0 and
  with kind 1, so it cannot tell which one a row has. A kind can be set where there is none, and 1 cannot be made 0 (400 `0x80048d0b`).
- **Nearly every connection was not connected,** with "Parameter value missing.", and nearly all of those were of `shared_logicflows`. These stand for
  flows. That it is no fault is an assumption.
- **An action in a loop had the same start and end,** also one that calls a connector, while the loop took seconds. With `0.1.0-rc.6` such actions still
  showed `0ms` and not `-`, so the two times probably differ by less than a millisecond (Assumption).
- **Who has a flow without a row** (`0.1.0-rc.7`): the flow service said who and in which role, and Dataverse gave their names. It had the owner, who had
  left, as disabled, and a co-owner as not.
- **The actions in a loop all had one start, the end of the loop,** and a switch that held them came after them in that order.
- **The administrators' routes answered there too** (`0.1.0-rc.6`): the whole list came to its end over many pages and met no 429. It listed a flow that `paflow` had deleted among the deleted ones.
- **The permissions of a flow without a row name nobody,** and an owner whose account is gone looks like any other. `systemusers` can be asked for several people by
  `azureactivedirectoryobjectid` at once (Observed 2026-12-30 on the tenant made for tests). That an account that was deleted in Entra is disabled there is an Assumption.
- **Turning off can be allowed where turning on is not.** An administrator turned a flow off by the administrative route. Turning it on again was 403
  `NoActiveEntitlements`: the user has no active entitlements. The flow stayed off. That a licence is what was missing is an assumption. Whether a
  read tells it beforehand, and whether a restore meets the same, was not tried. A co-owner with an ordinary account turned such flows on in Power
  Automate, and one of them read as off for some seconds after that (2026-12-30).
- **The administrators' list of runs comes newest first,** with `$top` and without (2026-12-30, on the tenant made for tests, flows with up to five runs). That it does
  so for more, and so that one small page has the last run, is an Assumption, and `admin flow overview` checks the order of what it gets.
  Runs that start nearly together come in no strict order: one came after another that had started less than a millisecond before it (2026-12-30, on a tenant that was not
  made for tests).
- On a tenant that was not made for tests `admin flow overview` agreed with `run list`, and took between three and four seconds a flow (2026-12-30).
- **Whose connection a run uses** (on the tenant made for tests): `runtimeSource` in Dataverse is `embedded` or `invoker`, and `source` on the flow service `Embedded` or `Invoker`,
  by the administrative route too.

## Turning a flow off

Observed 2026-12-29 by an administrator, on flows made for this. The recording is `tests/recordings/flow_disable.json`.

- **Q1, for a change.** A token with `Flows.Manage.All`, consented for one person, may stop a flow.
- **Q13. Dataverse honours `If-Match`.** With an old version it answers 412 with `0x80060882` and changes nothing. With the
  current one it answers 204 with no body.
- **`statecode` alone is enough,** for on and for off. `statuscode` follows it.
- **The row and the flow service agree at once.** After a change of the row, the first read of the flow service showed
  the new state and a later `lastModifiedTime`. The `resourceid` stayed.
- **`stop` on the flow service answers 200 with no body,** and the same for a flow that is off already, which still gets
  a later `lastModifiedTime`. So its answer does not tell whether anything changed.
- **The flow service does not honour `If-Match`.** `stop` with a wrong one answered 200 and stopped the flow. It sends no
  `ETag` either.
- **It also takes `stop` for a flow that has a row.** `paflow` does not use that, because the row can be changed under a
  precondition.
- A description that somebody changed while the plan waited for its answer was noticed, and nothing was sent.

## Turning a flow on

Observed 2026-12-29 on flows made for this.

- **With a row:** `PATCH` of `statecode` 1 and `statuscode` 2 with `If-Match` is 204, and both services say that it is on. **Without one:**
  `POST …/flows/<id>/start` is 200 without a body, also for a flow that is on already, and `…/scopes/admin/…/start` the same.
- **A flow with a recurrence ran at once,** though its next time was weeks away. One that starts by hand did not.
- **What cannot be turned on:** a connection reference without a connection, and a definition with a `runAfter` that names nothing, are 400 with
  `0x80060467` in Dataverse. The row keeps its version and its time. `start` on the flow service is 409 with
  `CannotStartUnpublishedSolutionFlow` for the same rows.
- A definition with a function that does not exist was turned on, 204.

Not tried: what a trigger does with events that came while the flow was off, and turning on a flow whose connection stopped working.

## Replacing a definition (2026-12-29)

- **With a row in Dataverse:** `PATCH` of `clientdata` with `If-Match` answers 204, on or off. Both services show the new definition at once, and the
  next run used it. An old version gets 412 with `0x80060882`. An invalid definition gets 400 with `0x80060467`, and the row and its version stay.
- **Without a row:** `PATCH` of the flow on the flow service answers 200 and applies at once. The record has no version, and **an `If-Match` that
  names none of the flow's is ignored:** 200, and replaced. An invalid definition gets 400 with `TemplateValidationError`, and nothing changes.

- **Dataverse gives the definition back as the same JSON,** with its keys in the order that was sent, and other text (Observed 2026-12-30, with a few
  steps and a connection reference). `flow update` was run live there, and back.
- **A flow that was made in Dataverse and never turned on refuses a change of its content or its description** with 412 and `0x80060882`, whichever
  read its version came from, and nothing had changed it (Observed 2026-12-30, on four). The change of its state with the same kind of version is
  taken, and after it was turned on once and off again the others are too.

**More on a flow without a row** (Observed 2026-12-30, by the owner, in an environment without a database, on and off):

- **It works while a connection that the flow uses is not signed in,** also when the trigger uses it. The connection had never been signed in to. One whose sign-in
  expired was not tried.
- The definition comes back as the same JSON, also one of 490 kB. Nothing is added. State, name, owner and creator stay, and so do the references with their
  connection and `source`, `Embedded` or `Invoker`.
- The next run used the new definition. Saving started no run of a flow with a schedule, also when the schedule changed.
- Putting back what was read before gives the same definition and references. Only `lastModifiedTime` differs.
- **`connectionReferences` in the body:** left out, the flow keeps those that it has. **Sent empty, while a step uses one, the answer is 400 and the flow has lost them.**
  One that no step uses any more is taken away, also when it is sent. A later definition that uses it again needs it in the body.
- A refused request with the references in it moves `lastModifiedTime`. The codes were `TemplateValidationError` and `InvalidOpenApiFlow`.
- `PATCH` below `scopes/admin` is 404: there is no such route.

- References that were lost are put back by sending them again with the definition.

**By a co-owner,** on a tenant that was not made for tests, two flows, beside a database (2026-12-30): with `CanEdit` in `permissions` the updates were applied. One has many
kinds of steps, conditions and loops, and each `definition` came back the same. The references and their `source` stayed, and so did the owner and the state, and no run started.
The designer had called two connections of one of them invalid some time before. The service made `definitionSummary` and `referencedResources` anew, with other ids and in another
order, so only `definition` can be compared.

Not tried: how such a flow runs after it, putting its copy back as a co-owner, and in Dataverse a large definition.

## Deleting a flow

Observed 2026-12-29 by an administrator, on flows made for this, some on and some off. The recording is
`tests/recordings/flow_delete.json`.

- **Dataverse answers 204 with no body,** and honours `If-Match`: with an old version it answers 412 and deletes nothing.
- **The flow service answers 200 with no body,** for a flow in an environment without a database.
- **Both delete a flow that is on.** That it must be off first is `paflow`'s rule.
- **What a deleted flow answers.** In Dataverse 404 with `0x80040217`. On the flow service, 404 with `FlowSoftDeleted` in
  an environment without a database, and `FlowNotFound` or `XrmApiRequestFailed` in one with a database. The first read
  after the deletion showed it already. Only `FlowSoftDeleted` says that the flow was deleted, and not by whom.
- **A second deletion** is 404 with `0x80048d02` in Dataverse, and **204** on the flow service. So on the flow service 204
  does not mean that this request deleted anything, and `paflow` does not count it as accepted.
- A deleted flow is gone from the list of the flow service at once.

Not tried: deleting one that somebody else owns by the maker's route. For restoring one, and one that is running, see the routes for administrators.

## Runs, actions and triggers

Observed 2026-12-29 by an administrator, on flows made for this, in an environment with a database and in one without. The
recordings are `tests/recordings/run_list.json` and `run_actions.json`. A token with `Activity.Read.All` was used, which
turned out not to be needed (Q1).

- **Q10, for runs.** `nextLink` stays on `api.flow.microsoft.com`. `$top` can be 250 for runs, actions, repetitions and
  histories, and 251 is refused with 400. A page of runs holds 100 at most all the same, and 50 without `$top` (Observed 2026-12-30).
- **Q17.** `$filter` takes `status eq`, `status ne`, `startTime ge`, `startTime lt` and `clientTrackingId eq`, joined with `and`. It refuses `or`, a
  field it does not know and a status it does not know, with 400.
- **The code of a refusal is `AzureResourceManagerRequestFailed`** whatever is wrong. The real one, such as
  `WorkflowRunNotFound`, stands in JSON inside the message.
- **Actions come in no useful order,** by name in one run and otherwise in another. `run actions` sorts them.
- **An action in a loop is listed once.** It said `Failed` where the second of three rounds had failed and the third had not. It has no links to content. `repetitions` has each time that it ran.
  In a loop in a loop its names are `000001-000000`: the outer round, then the inner one.
- **A loop has `scopeRepetitions`,** one for each round. For anything else that is 400 with `WorkflowRunActionTypeUnsupported`.
- **`repetitions` of an action outside every loop is 404,** the same answer as for an action that is not there.
- A run that is going has no `endTime` and no `code`, and the actions that it did not reach are missing. **After a run was cancelled, the action that was
  waiting still said `Running`.**
- **A flow that is off lists no triggers.**
- **Q11. The content is on another host.** In both environments that was
  `<id>.<two characters>.environment.api.powerplatformusercontent.com`, where the two parts are the environment's id without
  its dashes, with `default` in front for the default one. The address is signed, needs no token, and is valid for hours. With another signature it answers 401. When
  the maker hid an input or an output, there is a link without an address, with `secureData`.
- `contentSize` was the size of a short content, and three bytes more than a long one (229 kB), whose
  `contentVersion` is a quoted ETag (`"0x…"`) and not a hash. An action in a loop has no link of its own. Each of its repetitions has.
- **Q16. The copy in Dataverse.** `flowruns` has the row of the flow in `_workflow_value` and, as a string, in `workflowid`. A
  filter on either finds the same runs. Filters on `status` and `starttime`, `$orderby`, `$top` and `Prefer: odata.maxpagesize`
  with its next link all work. `status eq 'failed'`, in small letters, finds nothing. `$expand=workflow` is 400.
  `errormessage` is JSON in a string. The times have whole seconds.
  A run was there some 10 to 25 minutes after its end. A cancelled one was there too.
- `organizations.flowruntimetoliveinseconds` was 2419200, 28 days. `flowevents` was empty.
- **Q8, runs.** The Power Platform API's `flowRuns` gave the same runs as the table, without the error. `$top` works and gives a
  next link. **`$filter`, `$orderby`, `status` and `startTime` are ignored, and nothing says so. With the flow's id in capital
  letters the answer is 204, as for a flow without runs,** while `cloudFlows?workflowId=` takes both forms.

- **A child flow.** The parent has an action of type `Workflow`. The child's run has the id of the parent's run as its
  `clientTrackingId`, and in the Dataverse copy also as `parentrunid`. A child that fails before its `Response` leaves the parent
  waiting: that action ended after five minutes with `TimedOut` and the code `ActionTimedOut`, and the child's own run says why.
- An action that has not started yet is 404 `WorkflowRunActionNotFound`, inside an `AzureResourceManagerRequestFailed`.
- **Q16b.** For four flows, among them one with a loop, a child flow and failures, the portal's run history had the same runs as
  `run list`, with the same status and, rounded, the same duration. The portal calls it "28-day run history".

### Cancelling a run

Observed 2026-12-29, the same for a flow with a row and one without. `POST …/flows/<id>/runs/<run>/cancel` with `2016-11-01`:

| The run | Answer |
|---|---|
| is going | 200 without a body. It reads `Cancelled` at once, with an end |
| is cancelled already | 200, and nothing changes |
| has ended | 400 `AzureResourceManagerRequestFailed`, with `WorkflowRunCanNotBeCancelled` in the message |
| does not exist | 404 `AzureResourceManagerRequestFailed`, with `WorkflowRunNotFound` in the message |

The same path under `scopes/admin` is a 404 that says that no such resource exists.

## Solutions, connection references and environment variables (2026-12-29)

- `solutions?$filter=isvisible eq true` gives what the portal shows, the solution `Default` among it. As a solution's parts,
  `Default` has every flow of the environment, also the flows that nobody put in a solution, and Microsoft's own.
- `solutioncomponents?$filter=componenttype eq 29 and _solutionid_value eq <id>` gives the flows of one. `objectid` is the
  `workflowid`. A flow made with the header `MSCRM.SolutionUniqueName` was there at once.
- `connectionreferences`: `connectionid` is `null` for one that nobody bound. `connectorid` is
  `/providers/Microsoft.PowerApps/apis/<connector>`.
- `environmentvariabledefinitions`: `type` was 100000000 for a string, 100000001 for a number and 100000002 for a boolean, all
  three with a default. `environmentvariablevalues` has a row only for a definition that somebody set here.

## Connections and owners (2026-12-29)

- The Power Platform API's `connections` gives the connections of one environment, with `Connectivity.Connections.Read`. Without
  that permission it is 403 `InsufficientDelegatedPermissions`. **`$top` and `$filter` are ignored, and nothing says so.** The flow
  service has no such list.
- In the default environment, which has no database, each ordinary flow is in that list too, as a connection of
  `shared_logicflows` with the flow's own id.
- A connection has `statuses`, a list, each with a `status`. `Connected` was seen. `connectionParameters` can hold what the
  connection was given, so the tool does not show it.
- **What a flow uses.** The flow service gives `connectionName`, looked up already, and `connectionReferenceLogicalName`. For a
  reference that nobody bound there is no `connectionName`. In `clientdata` there is only the name of the reference, or, for a
  flow made with a connection, also its `name`. The flow service added a reference to such a flow by itself.
- `flows/<id>/connections` gives the same connections, and nothing for a flow that is off.
- A flow with an unbound reference cannot be turned on: 400 `0x80060467`.
- **Q19.** `RetrieveSharedPrincipalsAndAccess` gives `AccessMask`, such as `ReadAccess, WriteAccess`, and a `Principal` with a type
  and `ownerid`. The owner is not among them. **A flow that was shared with a team in Dataverse showed nothing of it in the flow
  service's `permissions`.** A share made in the portal, as co-owner or run-only, was not seen: the tenant has no second person
  with a licence.
- **`modifyPermissions` takes the flow service's own id of a flow, and not that of its row:** 404 with `WorkflowNotFound` inside, though the reads take
  both (Observed 2026-12-30). The two differ for a flow that was ever on.
  `paflow` made both of its requests with a token that has the permission `User` beside those for flows, and got 200.
- `modifyPermissions` with a service principal as `CanEdit` answered 200 and changed nothing.
- **A person as co-owner,** by the administrators' `modifyPermissions` on a flow with a row, which answers 200: `CanEdit` gives them a share in Dataverse with
  `ReadAccess`, `WriteAccess`, `AppendAccess`, `AppendToAccess`, `CreateAccess`, `DeleteAccess`, `ShareAccess` and `AssignAccess`, and `CanView` one with
  `ReadAccess` alone. Taking it back removes it from both. The person is named by their Entra id. One that does not exist gets 400 with
  `XrmApplyUserFailed`, and the type `Team` 400 with `InvalidRequestContent`. `GrantAccess` in Dataverse with read and write alone shows as `CanEdit` too.
- **What depends on a reference or a variable:** `RetrieveDependentComponents` in Dataverse listed exactly the flows of the test that use one, those
  that are off too. A variable has component type 380. That of a connection reference was looked up by its name in `solutioncomponentdefinitions`.
- **What depends on one, further** (2026-12-30): the list follows a flow at once when it stops using a reference or starts again. **It is not
  trimmed:** an application that could read no flow, and was refused the reference itself, still got every dependent, by type and id. The value
  of a variable is among its dependents, as type 381. Whether canvas apps are listed was not tried.
- **Setting a variable** (2026-12-30): `POST /environmentvariablevalues` gives a first value (204, or 201 where the row is asked for), and a second row for the same variable is
  400 `0x80072013`. A `PATCH` with `If-Match` is 204, and 412 `0x80060882` for an old version.
- **Dataverse does not check a value against the variable's type.** It took `abc` for a number, `maybe` for a boolean and `{` for JSON. Only the
  length counts: 2000 characters are taken and 2001 are 400 `0x80044331`. An empty text is stored as none. Booleans have `yes` and `no` as defaults.
  What a flow does with a value of the wrong type was not tried.
- **A flow that is on takes the new value by itself, but later:** a run 8 seconds after the change still had the old value, and one within
  about a minute had the new one. The version of the flow's row does not move.
- **Rebinding a reference** (2026-12-30): `PATCH` of `connectionid` with a connection that does not exist is 400 `0x80040265`, and nothing
  changes. `null` or an empty text is 204 and is ignored, though the version moves. A connection of another connector is the same 400. One that exists is 204, and 412 `0x80060882` for an old
  version. The flow service named the new connection at once, for a flow that was on too, and the row of the flow did not move. A run does not say which
  connection it used, so that was not seen. The type of a reference in `RetrieveDependentComponents` is in `solutioncomponentdefinitions`.
- **How many connections one person can have depends on the connector:** a second one of `shared_msnweather` is 403 `ApiConnectionLimitExceeded`, and
  `shared_conversionservice` took two.
- `permissions` gives an id, a type and a role, and no name.
- **An entry of `permissions` can name nobody.** Its `permissionType` is `AuthorizationDelegate` instead of `Principal`, it has a `roleName` such as `CanView`, an
  `authorizationDelegate`, and no `principal` (Observed 2026-12-30, on a tenant that was not made for tests). The delegate has an `accessDefinition`
  with `sharePointBasePermissions` (`high`, `low`), a `delegatedAuthResource` (`resourceCollection`, `resourceId`) and a `delegationSource` (`contractVersion`,
  `delegationService`). So it seems to give the flow to whoever has certain rights on something in SharePoint (Derived). Microsoft does not describe it. The list is whole with it.

## The routes for administrators (2026-12-29)

- **They need another permission.** With `Flows.Read.All`, `Activity.Read.All` and `Flows.Manage.All` each is 401
  `UserImpersonationScopeMissing`. With `User` besides them, "Access Microsoft Flow as signed in user", each answers. Only an
  administrator can consent to `User`.
- `scopes/admin/environments/<env>/flows` is 403 `CannotListFlowsAsAdminWithDefinition`, which names `v2/flows` instead.
- `v2/flows` pages by `$top`, 250 at most. A last page can be empty. **It ignores `$filter` and any option that it does not know.**
  Its rows were the same as the cloud flows in Dataverse, those of the system too. `definitionSummary` is absent or empty for a flow that
  has a trigger.
- **Deleted flows.** With `include=softDeletedFlows` the list also has flows in the state `Deleted`. A flow without a row in Dataverse was there
  within seconds, deleted by the administrative route or by its maker. (An earlier look missed one that its maker had deleted.) None with a row was. A deleted flow by
  itself is 404: `FlowSoftDeleted` for its maker, `FlowNotFound` by the administrative route.
- **`POST flows/<id>/restore`** by the administrative route answers 200 with the flow, for one without a row. It is `Stopped`, also when it was `Started` before it was
  deleted, and has its id, definition, times and runs. A second time: 409 `FlowNotInDeletedState`. One that never was: 404 `FlowNotFound`. **One that had a row in
  Dataverse: 500 `AzureResourceManagerServerError`,** by its `workflowid`, whether Dataverse or the flow service had deleted it; 404 by its other ids.
- **How long a deleted flow is kept is not known.** Some were no longer in the list on the day that they were deleted, and a restore of them said `FlowNotFound`. Another
  was still there. A second `DELETE` answers 204 and does not remove it from the list.
- **A run in progress outlives `stop`,** and stays `Running`. Deleting the flow cancels it: after a restore it reads `Cancelled`.
- `flows/<id>` takes the `workflowid`, the `workflowidunique` and the `resourceid`, and names the flow by the `resourceid`. Only for a flow
  that is off and has a row in Dataverse was the definition in it. For any other it has a summary, and the connections with what the service knows of each connector.
- `definitionSummary` of one flow by itself has the `type` of each trigger and action, those inside others too, without names, and follows a
  change at once.
- `flows/<id>/permissions` and `flows/<id>/runs` answer as for the owner. The signed addresses in a run name port 443. **One run, its actions and
  the triggers have no administrative form:** 404, "No HTTP resource was found".
- `POST flows/<id>/stop` answers 200, also for a flow that is off. `DELETE flows/<id>` answers 200, and 204 the second time. The next read
  shows it. An administrator of an organisation changes the row of a flow that a team owns, with `If-Match`, as its owner would.
- Another environment than there is: 403 `EnvironmentAccessDenied`.
- `flowActions` of the Power Platform API needs no such permission. `connector` takes the name without `shared_`, in any case, and nothing found is 204.
  **It sends each parameter with the value that a maker typed.** Without a database: 404 `DataverseInstanceNotFound`.
- Not seen: any of it on a flow of another person who has a licence, since the tenant has none.
