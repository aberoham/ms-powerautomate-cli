# Live tests

`cargo test --test recordings` plays back the files in `tests/recordings`. Each holds a scenario: some `paflow`
commands, what the services answered to every request, and what `paflow` printed. You need no tenant for that.

You need one to make a recording, or to see whether the services' answers have changed since. Use only the tenant made
for tests. The scenarios marked `writes=True` in `tests/live/scenarios.py` change something there, and the others only read.

A file whose name starts with `synthetic` was written by hand. It tests the player, and says nothing about a service.

## What you need

- `paflow`, signed in there to all three services: `paflow auth status` shows each. After a build, the
  system's credential store may ask for a password again.
- An environment with a Dataverse database, whose display name no other environment has.
- `mitmdump`, which comes with mitmproxy, and Python 3.12 or later.
- These variables. Set them in your shell from a file outside the repository.

| Variable | Value | Form |
|---|---|---|
| `PAFLOW_LIVE_TENANT_ID` | the tenant | id with dashes |
| `PAFLOW_LIVE_CLIENT_ID` | the app registration | id with dashes |
| `PAFLOW_LIVE_USER_ID` | the object id of the person signed in | id with dashes |
| `PAFLOW_LIVE_ACCOUNT` | the address of that person | `alex@contoso.example` |
| `PAFLOW_LIVE_ENV_ID` | the environment | id with dashes, so not the default environment |
| `PAFLOW_LIVE_ENV_NAME` | its exact display name | 6 characters or more, and no ordinary word |
| `PAFLOW_LIVE_FLOW_ID` | a flow there that somebody made for tests: its `workflowid` | id with dashes |
| `PAFLOW_LIVE_FLOW_SERVICE_ID` | what the flow service calls it: `admin flow get --json` shows it as `ids.service` | id with dashes |
| `PAFLOW_LIVE_FLOW_NAME` | its exact display name, which no other flow has | starts with `paflow-` |
| `PAFLOW_LIVE_SOLUTION_NAME` | the title of a solution there that somebody made for tests, with a flow in it whose name starts with `paflow-` | starts with `paflow-` |
| `PAFLOW_LIVE_BARE_FLOW_ID` | a flow that somebody made for tests in the default environment, which has no database | id with dashes |
| `PAFLOW_LIVE_RUN_FLOW_ID` | a flow in the environment of `PAFLOW_LIVE_ENV_ID` with the definition in `tests/live/run-flow.json`: its `workflowid` | id with dashes |
| `PAFLOW_LIVE_RUN_ID` | a run of it that ended. It fails, on purpose, and is no older than 30 days | as `run list` shows it |
| `PAFLOW_LIVE_BOUND_FLOW_ID` | a flow that somebody made for tests in the environment of `PAFLOW_LIVE_ENV_ID`. It names one connection by a reference, and is shared with a team in Dataverse that can read and write it: its `workflowid` | id with dashes |
| `PAFLOW_LIVE_APPLICATION_ID` | the client id of an app registration that signs in as itself, and has an application user in that environment with a role that reads, such as `Service Reader` | id with dashes |
| `PAFLOW_LIVE_ORG_ID` | its Dataverse organisation | id with dashes |
| `PAFLOW_LIVE_ORG_HOST` | the host of that organisation | `contoso.crm4.dynamics.com`, in small letters |
| `PAFLOW_LIVE_VARIABLE_NAME` | an environment variable of the type text that somebody made for tests, which only flows of the person signed in use: its schema name | starts with `paflow_` |
| `PAFLOW_LIVE_VARIABLE_ID` | its `environmentvariabledefinitionid` | id with dashes |
| `PAFLOW_LIVE_VARIABLE_VALUE_ID` | the row with its value in that environment: its `environmentvariablevalueid` | id with dashes |
| `PAFLOW_LIVE_REFERENCE_NAME` | a connection reference that somebody made for tests, which only flows of the person signed in use: its logical name | starts with `paflow_` |
| `PAFLOW_LIVE_REFERENCE_ID` | its `connectionreferenceid` | id with dashes |
| `PAFLOW_LIVE_FIRST_CONNECTION`, `PAFLOW_LIVE_SECOND_CONNECTION` | two connections of that person for its connector, which they made for tests. It is bound to the first | 32 digits of a hexadecimal number, in small letters |
| `PAFLOW_LIVE_PRIVATE` | words that must never be left: the names of the organisation and of each person, first and last apart | separated by `;`, each 3 characters or more |

`PAFLOW_CONFIG_DIR` and `PAFLOW_TOKEN_STORE` are passed on if you set them. Every other `PAFLOW_` variable
is not.

## Record

```bash
cargo build --release
python3 tests/live/run.py              # every scenario that only reads, or name some: env_list doctor
python3 tests/live/clean.py            # writes tests/recordings
cargo test --test recordings --test fixture_lint
```

The player signs in at the lowest level that a command needs, so record with the same: `admin` with a sign-in at `admin-read`, and every
other scenario that only reads at `read`. Name `admin` when you record it, and leave it out of the others.

`run.py` stops before the first request unless `paflow auth status` agrees with the variables. It writes to
`target/live/recorded`, which git ignores. **Those files hold the tenant's data. Do not share them.** Tokens and cookies
are not written, and an answer that repeats one is refused. The proxy does not open connections to the identity platform, and in a scenario that only reads it
drops every request that is not a `GET`.

`application` runs only when it is named, with an application that signed in with `--certificate`.

`flow_enable` and `admin_enable` turn both flows on and off again. For `run_cancel`, set `PAFLOW_LIVE_BARE_FLOW_ID` to a flow with a long wait in it and
`PAFLOW_LIVE_RUN_ID` to a run of **that** flow that is going. It is cancelled.

`flow_update` saves the definition of `PAFLOW_LIVE_FLOW_ID`, puts another text into its one `Compose` action, and puts the saved
definition back. The proxy lets through only the content of the file that the step names, for the version of the row that the
plan was made from. When a step in the middle fails, `run.py` puts the saved definition back through the same plan, unless somebody else
changed the flow since. If that fails too, it says where the saved definition is, and does not start again before you have moved it away.

`flow_update_without_row` does the same with `PAFLOW_LIVE_BARE_FLOW_ID`, which must be off and have one `Compose` action too. Nothing there has a version, so the
proxy lets through the definition and the connections of that file, and nothing else.

`envvar_set` gives the variable of `PAFLOW_LIVE_VARIABLE_NAME` another text and then the first one again. It must hold the first of `VALUE_TEXTS` in
`tests/live/tables.py`. The proxy lets through only those two texts, for that one row.

`connref_bind` binds the reference of `PAFLOW_LIVE_REFERENCE_NAME` to the second connection and then to the first again. The proxy lets through only those two,
for that one reference.

`admin_co_owner` makes the person who is signed in a co-owner of `PAFLOW_LIVE_FLOW_ID`, and takes that back. For it, that flow must belong to somebody
else, such as an application made for tests. The proxy lets no other person through.

`flow_delete` **deletes the two flows of the variables,** which must be off. Make two for it, and set the variables to
them for that run. `admin_delete` **deletes both** in the same way.

In a scenario that writes it lets one change through for each step with `--yes`, and only after a `--dry-run` of the same
flow has shown a name that starts with `paflow-`. The change must be one of `CHANGES` for that command, with that body, that kind of
`If-Match`, and that flow. A step that should be refused gets no permission, and neither does a second change by the same plan. The first step that does not end as expected ends the scenario.

`clean.py` knows what a recording may hold, from `tests/live/tables.py`. Anything else stops it, and it says where. Then
look at the field with `--show`, in your own terminal, because a name can be private too. Add the field to its table
with the kind that replaces its value. If you are not sure that a word is the same in every tenant, do not add it as a word.

**Read the whole file before you commit it.** A recording still shows on which day it was made, which kinds of rows
there are, and which fields each has. It does not show how many rows there are: the proxy leaves one of each kind in a
list, and what was made for tests, before `paflow` sees the list. That is, the environment in the variables, and
whatever has a name that starts with `paflow-`.

## Look for changes

```bash
python3 tests/live/run.py --as now
python3 tests/live/drift.py
```

This prints `as recorded`, or what is different: how a command ended, the requests, the statuses, the error codes, and
the names and types of fields. It prints no values. Some differences come from what is in the tenant.

When only the output of `paflow` has changed, as `doctor` does with each new command, no tenant is needed:
`PAFLOW_UPDATE_RECORDINGS=output cargo test --test recordings`. An exit code that changed is changed by hand. Read the difference before you commit it.

## Add a scenario

Write a function in `tests/live/scenarios.py`:

```python
@scenario(writes=False)
def env_get(paflow):
    paflow("env", "get", "{env}")
    paflow("env", "get", "{unknown}", expect=1)
```

A new command also needs its output in `OUTPUT`, and a new route its row in `ROUTES`, both in `tests/live/tables.py`.
The player finds the new file by itself. A scenario that writes says `writes=True`, and runs only when it is named. What it may send is in `CHANGES`, in
`tests/live/tables.py`. It needs a sign-in at the level `write`, or `admin-write` for the `admin` commands, and its flows as its own text says.
The names of the actions of `run-flow.json` are public and are kept; an action with another name stops `clean.py`. The times
in a recording keep their order, because `run actions` sorts by them, and lose how far apart they were.
A new placeholder is filled in `run.py` and in `tests/recordings.rs`.
