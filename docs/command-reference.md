# Command reference

Made from the commands' own help by `tests/documents.rs`. Do not edit it.

## `paflow env list`

List the environments this account can open

| Option | |
|---|---|
| `--limit <N>` | Stop after this many |

## `paflow env get`

Show one environment, and its Dataverse organisation

| Option | |
|---|---|
| `<ENVIRONMENT>` | Its id or exact display name; --env and the default stand in for it |

## `paflow env default`

Show or choose the environment that reads use when none is named

| Option | |
|---|---|
| `<ENVIRONMENT>` | Its id or exact display name; without it, the present choice is shown |

## `paflow flow list`

List the flows of an environment, as one service or two show them

| Option | |
|---|---|
| `<ENVIRONMENT>` | The environment, by id or exact display name, or org:&lt;host> for a Dataverse organisation; --env and the default stand in for it |
| `--source <SOURCE>` | Who is asked; by default the first of the three that the sign-in has. all is the flow service and Dataverse, joined. One of: `service`, `dataverse`, `ppapi`, `all` |
| `--state <STATE>` | Only flows in this state, and those whose state is not known. One of: `on`, `off`, `suspended` |
| `--limit <N>` | Stop after this many |

## `paflow flow get`

Show one flow: its state, its ids, its owner and what starts it

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which can be left out, and the flow: its exact name, an id, service:&lt;id>, workflow:&lt;id>, unique:&lt;id>, resource:&lt;id>, or its address in the portal |
| `--source <SOURCE>` | Who is asked. One of: `service`, `dataverse` |

## `paflow flow definition`

Save the definition of a flow to a file

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which can be left out, and the flow: its exact name, an id, service:&lt;id>, workflow:&lt;id>, unique:&lt;id>, resource:&lt;id>, or its address in the portal |
| `--source <SOURCE>` | Who is asked. One of: `service`, `dataverse` |
| `--out <FILE>` | Where to save it. What a maker typed into an action is in it, secrets too |
| `--force` | Replace the file if it exists |
| `--raw` | Save the service's answer byte for byte. 'flow diff' does not read that |

## `paflow flow connections`

List the connections that a flow uses, and whether each is there and works

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which can be left out, and the flow as in 'flow get' |

## `paflow flow owners`

List who has a flow: its owner, and whomever it is shared with

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which can be left out, and the flow as in 'flow get' |

## `paflow flow diff`

Compare a saved definition with the flow as it is now

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW> <FILE>` | The environment, which can be left out, the flow as in 'flow get', and the file that 'flow definition' saved |
| `--show-values` | Show what each value was and is, and not only where they differ |

## `paflow flow disable`

Turn a flow off, once its plan is approved

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |

## `paflow flow enable`

Turn on one flow of your own, after showing a plan. It can run at once

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |
| `--accept-unconditional` | Beside --yes: accept that a change at the last moment is not noticed, where the service cannot guard against it |

## `paflow flow update`

Replace the definition of one flow of your own with a saved one, after showing a plan

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |
| `--definition <FILE>` | The definition to put there: a file that 'flow definition' saved of this flow, as you changed it. Of a flow with a row in Dataverse, save it with '--source dataverse'. A definition alone, as the designer or an export gives it, is refused |
| `--accept-unconditional` | Beside --yes: accept that a change at the last moment is not noticed, where the service cannot guard against it |
| `--backup-dir <DIR>` | Save the copy in this folder, which must exist. Without it, the copy goes to 'backups' in the configuration folder |

## `paflow flow delete`

Delete one flow that is off, after showing a plan and saving a copy

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |
| `--accept-unconditional` | Beside --yes: accept that a change at the last moment is not noticed, where the service cannot guard against it |
| `--backup-dir <DIR>` | Save the copy in this folder, which must exist. Without it, the copy goes to 'backups' in the configuration folder |

## `paflow run list`

List the runs of a flow, newest first

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which can be left out, and the flow as in 'flow get' |
| `--status <STATUS>` | Only runs that ended, or stand, like this. One of: `succeeded`, `failed`, `running`, `cancelled`, `timed-out`, `waiting`, `suspended`, `aborted`, `skipped` |
| `--since <TIME>` | Only runs that started then or later: 2026-12-29, 2026-12-29T10:00:00Z, 12h or 7d |
| `--until <TIME>` | Only runs that started before then |
| `--limit <N>` | Stop after this many |
| `--source <SOURCE>` | Who is asked. dataverse and ppapi have a copy that can lack runs, so a list from there exits 4. One of: `service`, `dataverse`, `ppapi`. Default: `service` |
| `--accept-lossy` | With a copy: do not exit 4 merely because it can lack runs |

## `paflow run get`

Show one run: how it ended, when, and why

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW> <RUN>` | The environment, which can be left out, the flow as in 'flow get', and the run's id from 'run list' |

## `paflow run actions`

List what each action of a run did, in the order they started

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW> <RUN>` | The environment, which can be left out, the flow as in 'flow get', and the run's id from 'run list' |
| `--repetitions <ACTION>` | Show each time that this action ran in its loop or, for a loop, each round |

## `paflow run content`

Save what went into one action of a run, or what came out of it

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW> <RUN> <ACTION>` | The environment, which can be left out, the flow as in 'flow get', the run's id, and the action's name from 'run actions' |
| `--repetition <NAME>` | For an action in a loop: which time, as 'run actions --repetitions' names it |
| `--input` | What went into the action |
| `--output` | What came out of it |
| `--out <FILE>` | Where to save it. It can hold other people's data, so nothing of it is printed |
| `--force` | Replace the file if it exists |

## `paflow run cancel`

Cancel one run of a flow of your own that is going, after showing a plan

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW> <RUN>` | The environment, which no default stands in for, the flow as in 'flow get', and the run's id from 'run list' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |

## `paflow trigger list`

List what starts a flow. A flow that is off shows nothing

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which can be left out, and the flow as in 'flow get' |

## `paflow trigger history`

List each time that a trigger looked, and whether it started a run

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW> <TRIGGER>` | The environment, which can be left out, the flow as in 'flow get', and the trigger's name from 'trigger list' |
| `--limit <N>` | Stop after this many |

## `paflow admin flow list`

List every flow of an environment, whoever owns it

| Option | |
|---|---|
| `<ENVIRONMENT>` | The environment, by id or exact display name; --env and the default stand in for it |
| `--deleted` | Only deleted flows that can still be restored, as far as the service shows them, and those whose state is not known |
| `--details` | Read each flow by itself too, for what starts it and which connectors it uses |
| `--limit <N>` | Stop after this many |

## `paflow admin flow overview`

Show chosen flows with what starts each, its newest runs, and whether Dataverse has its creator as disabled

| Option | |
|---|---|
| `<ENVIRONMENT>` | The environment, by id or exact display name; --env and the default stand in for it |
| `--flow <FLOW>` | One flow, by service:&lt;id>, workflow:&lt;id> or its address in the portal, and not by name. Can be given many times |
| `--limit <N>` | The first N flows, in the order of 'admin flow list' |

## `paflow admin flow get`

Show one flow, whoever owns it

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which can be left out, and the flow as in 'flow get' |

## `paflow admin flow owners`

List who has a flow, whoever owns it

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which can be left out, and the flow as in 'flow get' |

## `paflow admin flow uses`

List the flows that call a connector

| Option | |
|---|---|
| `<ENVIRONMENT>` | The environment, by id or exact display name; --env and the default stand in for it |
| `--connector <NAME>` | The connector, such as shared_office365, as 'connection list' names it |

## `paflow admin flow disable`

Turn off a flow, whoever owns it, once its plan is approved

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |

## `paflow admin flow enable`

Turn on a flow, whoever owns it, after showing a plan. It can run at once

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |
| `--accept-unconditional` | Beside --yes: accept that a change at the last moment is not noticed, where the service cannot guard against it |

## `paflow admin flow delete`

Delete one flow that is off, whoever owns it, after showing a plan and saving a copy

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |
| `--accept-unconditional` | Beside --yes: accept that a change at the last moment is not noticed, where the service cannot guard against it |
| `--backup-dir <DIR>` | Save the copy in this folder, which must exist. Without it, the copy goes to 'backups' in the configuration folder |
| `--saved-definition <FILE>` | Name in the plan a file that 'flow definition' saved of this flow, where the copy would have no definition. The file is checked, and only read |

## `paflow admin flow restore`

Bring back one deleted flow, turned off, once its plan is approved. Only a flow without a row in Dataverse

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |

## `paflow admin flow add-co-owner`

Make a person a co-owner of a flow, whoever owns it, after showing a plan. Only a flow with a row in Dataverse

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |
| `--accept-unconditional` | Beside --yes: accept that a change at the last moment is not noticed, where the service cannot guard against it |
| `--user <ID>` | The person, by the object id that Entra gives them. 'flow owners' shows it |

## `paflow admin flow remove-co-owner`

Take a flow back from a co-owner, whoever owns it, after showing a plan

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which no default stands in for, and the flow as in 'flow get' |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |
| `--accept-unconditional` | Beside --yes: accept that a change at the last moment is not noticed, where the service cannot guard against it |
| `--user <ID>` | The person, by the object id that Entra gives them. 'flow owners' shows it |

## `paflow admin run list`

List the runs of a flow, whoever owns it. What a run did, only an owner can read

| Option | |
|---|---|
| `<ENVIRONMENT> <FLOW>` | The environment, which can be left out, and the flow as in 'flow get' |
| `--status <STATUS>` | Only runs that ended, or stand, like this. One of: `succeeded`, `failed`, `running`, `cancelled`, `timed-out`, `waiting`, `suspended`, `aborted`, `skipped` |
| `--since <TIME>` | Only runs that started then or later: 2026-12-29, 2026-12-29T10:00:00Z, 12h or 7d |
| `--until <TIME>` | Only runs that started before then |
| `--limit <N>` | Stop after this many |

## `paflow admin envvar set`

Give an environment variable another value, whoever's flows use it, once a plan that names them is approved

| Option | |
|---|---|
| `<ENVIRONMENT> <VARIABLE>` | The environment, which no default stands in for, and the variable by its name in 'envvar list' |
| `--value-file <FILE>` | A file that holds the new value as UTF-8 text. One line end at its very end is not a part of the value |
| `--backup-dir <DIR>` | Save the value that is replaced in this folder, which must exist. Without it, the copy goes to 'backups' in the configuration folder |
| `--show-values` | Show the value that is there and the new one in the plan. One can be a password that somebody put there |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |

## `paflow admin connref bind`

Bind a connection reference to another connection of yours, whoever's flows use it, once a plan that names them is approved

| Option | |
|---|---|
| `<ENVIRONMENT> <REFERENCE>` | The environment, which no default stands in for, and the connection reference by its name in 'connref list' |
| `--connection <ID>` | The connection, by its id in 'connection list'. It has to be one that you have |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |

## `paflow connection list`

List the connections that are yours or shared with you, and whether each works

| Option | |
|---|---|
| `<ENVIRONMENT>` | The environment, by id or exact display name; --env and the default stand in for it |

## `paflow solution list`

List the solutions of an environment

| Option | |
|---|---|
| `<ENVIRONMENT>` | The environment, by id or exact display name, or org:&lt;host> for a Dataverse organisation; --env and the default stand in for it |

## `paflow solution flows`

List the flows that a solution has as its parts

| Option | |
|---|---|
| `<ENVIRONMENT> <SOLUTION>` | The environment, which can be left out, and the solution: its unique name, its exact title or its id |

## `paflow connref list`

List the connection references, and whether each is bound to a connection

| Option | |
|---|---|
| `<ENVIRONMENT>` | The environment, by id or exact display name, or org:&lt;host> for a Dataverse organisation; --env and the default stand in for it |

## `paflow connref bind`

Bind a connection reference to another connection of yours, once a plan that names the flows that use it is approved. Only your own flows may use it

| Option | |
|---|---|
| `<ENVIRONMENT> <REFERENCE>` | The environment, which no default stands in for, and the connection reference by its name in 'connref list' |
| `--connection <ID>` | The connection, by its id in 'connection list'. It has to be one that you have |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |

## `paflow envvar list`

List the environment variables, without their values

| Option | |
|---|---|
| `<ENVIRONMENT>` | The environment, by id or exact display name, or org:&lt;host> for a Dataverse organisation; --env and the default stand in for it |
| `--show-values` | Print the values too. One can be a password that somebody put there |

## `paflow envvar set`

Give an environment variable another value, once a plan that names the flows that use it is approved. Only your own flows may use it

| Option | |
|---|---|
| `<ENVIRONMENT> <VARIABLE>` | The environment, which no default stands in for, and the variable by its name in 'envvar list' |
| `--value-file <FILE>` | A file that holds the new value as UTF-8 text. One line end at its very end is not a part of the value |
| `--backup-dir <DIR>` | Save the value that is replaced in this folder, which must exist. Without it, the copy goes to 'backups' in the configuration folder |
| `--show-values` | Show the value that is there and the new one in the plan. One can be a password that somebody put there |
| `--dry-run` | Show the plan and its digest, and change nothing |
| `--yes` | Approve the plan without being asked |
| `--expect-digest <HEX>` | Change something only if the plan is the one with this digest |

## `paflow doctor`

Show what this sign-in can do, and how that is known; --env looks at one environment

| Option | |
|---|---|
| `--for <COMMAND>` | Check one command, given in quotes as you would type it, without running it |
| `--probe <PROBE>` | Read one fixed set of things in an environment and print the shape of the answers, with no name, id or count of yours in it. One of: `flow-list-variants`, `flow-link-fields`, `workflow-kinds`, `workflow-etag`, `clientdata-shape`, `ppapi-flows`, `environment-record`, `run-shape`, `action-shape`, `content-link-hosts`, `flowrun-shape`, `ppapi-runs` |
| `--flow <FLOW>` | The flow that a probe looks at, named as in 'flow get' |
| `--run <RUN>` | The run that a probe looks at, by its id from 'run list' |

## `paflow auth login`

Sign in, through an app registration of your organisation

| Option | |
|---|---|
| `--client-id <ID>` | The application (client) id |
| `--tenant-id <ID>` | The directory (tenant) id |
| `--resources <LIST>` | The services to sign in to; all of them by default. One of: `flow-service`, `power-platform-api`, `dataverse` |
| `--access <ACCESS>` | What the tool may do. One of: `read`, `admin-read`, `write`, `admin-write`. Default: `read` |
| `--certificate <FILE>` | Sign in as the application itself, to read one Dataverse organisation. The PEM file holds its certificate and its private key |
| `--cloud <CLOUD>` | The cloud. Default: `public` |
| `--browser` | Sign in with the browser of this computer, not with a device code |
| `--dataverse-org <URL>` | The Dataverse organisation to sign in to, such as https://contoso.crm.dynamics.com |

## `paflow auth add-resource`

Add a service to a sign-in; this may ask you to sign in again

| Option | |
|---|---|
| `<NAME>` | The service. One of: `flow-service`, `power-platform-api`, `dataverse` |
| `--browser` | Sign in with the browser of this computer, not with a device code |
| `--dataverse-org <URL>` | The Dataverse organisation to sign in to, such as https://contoso.crm.dynamics.com |

## `paflow auth refresh`

Get new tokens for every service of the sign-in, without asking you

## `paflow auth status`

Show the sign-in: account, services, and when tokens expire

## `paflow auth list`

List the accounts that are signed in

## `paflow auth default`

Choose the account that commands use without --account

| Option | |
|---|---|
| `<ACCOUNT>` | The account's sign-in name |

## `paflow auth logout`

Remove the saved sign-in of an account from this computer

## `paflow version`

Print the version, commit and build target

## Options for every command

| Option | |
|---|---|
| `--json` | Print JSON, as {"results": ..., "count": ..., "outcome": ...} [env: PAFLOW_JSON=true] |
| `--results-only` | With --json, print the results alone; an outcome that is not plainly complete goes to standard error [env: PAFLOW_RESULTS_ONLY=true] |
| `--plain` | Print plain text without decoration, also when PAFLOW_JSON is set [env: PAFLOW_PLAIN=true] |
| `--account <NAME>` | Act as this signed-in account [env: PAFLOW_ACCOUNT] |
| `--env <ENVIRONMENT>` | The environment, by id or exact display name [env: PAFLOW_ENV] |
| `--select <COLUMNS>` | The columns of a table to show, separated by commas; JSON is always whole [env: PAFLOW_SELECT] |
| `--no-input` | Never ask anything: a command that would ask fails [env: PAFLOW_NO_INPUT=true] |
| `--no-write` | Refuse every change in the tenant; a --dry-run still works [env: PAFLOW_NO_WRITE=true] |
| `--timeout <SECONDS>` | How long one request may take, 1 to 600; 60 by default [env: PAFLOW_TIMEOUT] |
| `--ca-bundle <FILE>` | Trust the certificates of this PEM file too [env: PAFLOW_CA_BUNDLE] |
| `--verbose` | Say on standard error what was asked of which service, with no address, name or content [env: PAFLOW_VERBOSE=true] |
| `--trace <DIR>` | Write the same to a new file in this folder, as JSON [env: PAFLOW_TRACE] |
| `--wrap-untrusted` | In JSON, put text that somebody else may have written between [UNTRUSTED:&lt;id>] markers [env: PAFLOW_WRAP_UNTRUSTED=true] |
