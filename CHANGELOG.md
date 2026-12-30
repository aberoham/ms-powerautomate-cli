# Changelog

## Unreleased

## 0.2.0

The first version without `-rc`. It has all that the release candidates of 0.1.0 brought, and:

- `paflow admin flow overview` no longer gives up on a flow whose runs started almost together. It takes the one that started last, and says
  `mixed` when the status of another one differs or is not known.
- `paflow flow update` by a co-owner was used on two real flows, and applied.

## 0.1.0-rc.10

- `paflow flow update` no longer refuses a co-owner because the flow has another permission that names nobody.
- `paflow flow owners` and `paflow admin flow owners` show such a permission as `AuthorizationDelegate` with its role, and no longer call the list
  incomplete for it. A co-owner can be added to or removed from such a flow too.
- Refreshed `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `AGENTS.md`, and `docs/admin-request.md` to
  match the current `0.1.0-rc.9` feature set, AI-agent guardrails (`SKILL.md`), and contributor workflow;
  added `"power-platform"` keyword in `Cargo.toml` and repo-scoped Shields badge allowlisting in
  `tests/fixture_lint.rs`.

## 0.1.0-rc.9

- `paflow flow update` also replaces the definition of a flow without a row in Dataverse, of your own or one that you are a co-owner of. The service does not
  guard that against somebody else's change, so `--yes` also needs `--accept-unconditional`. A copy that can be put back is saved first.
- `paflow flow connections` says whose connection a run uses: the one that is kept in the flow, or that of whoever starts it. In JSON that is
  `source`: `embedded`, `invoker`, or `null` where the service does not say.
- `paflow run actions` says how to find the reason when the service gives none for a step that failed.
- `paflow admin flow overview` says when one of the flows is as a rule started by a person.
- `paflow run actions` leaves the time of a skipped action empty, where it said `0ms`, and says when actions have the same
  start, so that their order does not tell which ran first.
- The note of `flow owners` names the service that says whether an account is enabled.

## 0.1.0-rc.8

- `paflow admin flow overview` shows chosen flows with what starts each, its last run, how many of its newest ten runs failed, and whether Dataverse has
  its creator as disabled.

## 0.1.0-rc.7

- `paflow flow owners` and `paflow admin flow owners` name the people who have a flow without a row in Dataverse, and say whether each account is
  disabled, if the environment has a database.
- `paflow admin flow list --limit` stops reading when it has enough. It read the whole list.
- `paflow doctor --env` says whether administrative reads work, for a sign-in at an administrative level.
- `paflow run actions` shows `-` and not `0ms` for a step in a loop also when its two times differ by less than a millisecond.
- A note that a source does not apply no longer says that something may be missing.
- `paflow` no longer asks for the permission `Activity.Read.All`, which reading runs does not need. A registration that has it keeps working, and
  `contrib/create-paflow-app.sh` no longer names it.
- The plans of `flow enable`, `flow update` and `add-co-owner` say whether a connection is kept in the flow or is that of whoever starts it, where the service does.
- `paflow connref bind <env> <reference> --connection <id>` points a connection reference at another connection of yours, and `paflow admin connref
  bind` does so whoever's flows use it. The plan names the flows, the connection and who made it.
- `paflow envvar set <env> <variable> --value-file <file>` gives an environment variable another value, and `paflow admin envvar set` does so
  whoever's flows use it. The plan names the flows, and the value is checked against the type of the variable, which Dataverse does not do.

## 0.1.0-rc.6

- A flow whose row in Dataverse states no kind can be changed, and the plan says that none is stated. It was refused, which could be
  every flow of a tenant.
- `paflow admin flow add-co-owner --user <id>` makes a person a co-owner of a flow that has a row in Dataverse, whoever owns it, and
  `paflow admin flow remove-co-owner` takes it back. Each shows a plan that names the person, and is approved like a deletion.
- `paflow flow update --definition <file>` replaces the definition of a flow of your own that has a row in Dataverse with one that
  `flow definition` saved and you changed. It saves a copy first, and never removes a connection reference.
- `paflow flow list --limit` stops reading once it has that many flows. It used to read every page first.
- Without `--json` or `--plain`, what a list leaves out is told in words, where it was a line of JSON.
- Tables for a person show times in whole seconds, cut a long name or error to 60 characters, and leave out `KIND` when no flow states
  one. `--select` shows a column whole. `--plain` and `--json` are as they were.
- `paflow connection list` shows first what is not connected, and last what stands for a flow (`shared_logicflows`).
- `paflow run actions` shows `-` and not `0ms` where the service gives an action the same start and end, as it does in a loop. A
  skipped action keeps its `0ms`.
- The plan of a `disable` says that the service can refuse to turn the flow on again, and the refusal `NoActiveEntitlements` says who may be able to.
- When security defaults refuse a sign-in (`AADSTS530035`), `paflow` says that `--browser` can help: they block device codes.

## 0.1.0-rc.5

- `paflow flow enable` and `paflow admin flow enable` turn a flow on. It can run at once, so the approval is that of a deletion.
- `paflow run cancel` cancels one run of a flow of your own.
- The refusal of a flow whose row does not state its kind says what to do instead.
- `paflow admin flow delete --saved-definition <file>` names a definition that was saved before in the plan and the result, after checking that it
  is of this flow and has steps of the same kinds.
- `paflow admin flow restore` brings back a deleted flow that has no row in Dataverse, turned off, by a plan that is approved. The plan of a
  deletion says whether that can be done afterwards.
- `paflow admin flow list --deleted` no longer says that it lacks flows that their owner deleted. It has them.
- [SKILL.md](SKILL.md) tells a coding agent how to use `paflow`.
- `--wrap-untrusted`, or `PAFLOW_WRAP_UNTRUSTED=1`, puts text in JSON that somebody else may have written between markers.
- `--dry-run` works under `--no-write` and `PAFLOW_NO_WRITE=1`, which it did not. It sends no change.
- New pages: a [command reference](docs/command-reference.md), [troubleshooting](docs/troubleshooting.md) and every
  [request that the tool can send](docs/routes.md).
- `auth refresh` fails when the new token is about to end, where it said that all was well.
- When two commands renew the same token at once, the one that lasts longer is kept.
- Ctrl-C ends `flow diff` while it waits for a pipe.
- A certificate with an empty signature is refused.

## 0.1.0-rc.4

- When `paflow admin flow delete` can save no definition, the plan says how to keep it, with the command that an owner or
  a co-owner runs first.
- Without `--json`, the result of a change is one line on standard output, with the command and the flow. It used to repeat the
  plan's description of the change.

## 0.1.0-rc.3

The first version that changes anything: four commands turn a flow off or delete one, each by a plan that is approved. It has run
against one small tenant made for tests, with an administrator's account.

- `paflow flow disable` turns one flow off. It shows a plan, asks, sends one request and reads the flow
  again. `--dry-run`, `--yes` and `--expect-digest` go with it, and `--no-write` or `PAFLOW_NO_WRITE=1` forbids it.
  It needs `auth login --access write`. `docs/safety.md` says what it checks and what each result means.

- `paflow flow delete` deletes one flow that is off. It first saves a copy of what is stored of the flow. To approve it you
  type the start of the flow's id; `--yes` counts only beside `--expect-digest`.

- `paflow run list`, `run get` and `run actions` show the runs of a flow, why one failed and what each action did, in the
  order they started. `--repetitions` shows each time that an action in a loop ran. `run list` takes `--status`, `--since`
  and `--until`. The flow service keeps runs for 30 days, and the output says so.
- `paflow run content` saves what went into one action, or what came out of it. It prints nothing of it.
- `paflow run list --source dataverse` and `--source ppapi` read the copy of the runs that Dataverse keeps, for a sign-in
  without the flow service. That copy can lack runs, so such a list exits with code 4. `--accept-lossy` turns that off, and
  still not for a gap that the copy itself records.
- `paflow trigger list` and `trigger history` show what starts a flow, and each time that it looked.
- `paflow solution list` and `solution flows` show the solutions of an environment and the flows in one. `paflow connref list`
  shows the connection references, and which are not bound to a connection. `paflow envvar list` shows the environment
  variables and where each value comes from. It prints the values only with `--show-values`.
- `paflow connection list` shows your connections and whether each works. `paflow flow connections` shows which ones a flow
  uses, by which reference, and whether each is bound and works. `paflow flow owners` shows who has a flow. It asks the flow
  service and Dataverse, since a share that was made in Dataverse is not seen on the flow service.
- `paflow admin flow disable` and `paflow admin flow delete` turn off and delete a flow of anybody, by the same plan and approval as
  `flow disable` and `flow delete`. They need `auth login --access admin-write`.
- All four can change a flow that has no row in Dataverse although its environment has a database, such as one that is older than
  the database.
- `paflow admin flow list`, `get`, `owners` and `uses`, and `paflow admin run list`, show other people's flows to an
  administrator. They need `auth login --access admin-read` and an app registration made with `--with-admin`, a new option of the
  script. **That permission allows everything that you can do on the flow service, changes too.**
- `paflow auth login --certificate` signs in as an application, without a person, to read what Dataverse holds of one
  organisation. `docs/auth.md` says what an administrator prepares. It changes nothing in a tenant.
- `run list` and `run actions` show less than a second in milliseconds.
- The plan of `flow delete` says whether a run is still going.
- `doctor --probe` has `run-shape`, `action-shape` and `content-link-hosts`, with `--run`, and `flowrun-shape` and `ppapi-runs`.
- `auth add-resource --no-input` does what needs no person, and refuses only when one has to sign in.
- An empty `flow list` says that it proves nothing. `doctor --env` says when a service answered with no flow. `auth status` says how
  to add Dataverse. The column `KIND` says `not stated` where the flow service was the only source.
- The registration script ends with the command that signs in.

## 0.1.0-rc.2

The first release. It only reads. `0.1.0-rc.1` was never published.

- `paflow version` and `--help`, with `--json`, `--results-only` and `--plain`.
- `paflow auth login` signs in with a device code, or with `--browser`, to the Power Automate service, the
  Power Platform API and Dataverse. Each is optional, and what was refused is named with its code.
  `auth add-resource`, `refresh`, `status`, `list`, `default` and `logout` go with it.
- `paflow env list`, `env get` and `env default` show environments and choose the one that reads use.
- `paflow doctor` says what a sign-in can do and how that is known. `--env` looks at one environment, and
  `--for` at one command without running it.
- `paflow flow list` and `flow get` show cloud flows, from the flow service, Dataverse or the Power Platform
  API. A flow is named by its exact name, a typed id, a bare id or its address in the portal. `flow list
  --source all` joins the flow service and Dataverse, and says of each flow how the two records relate.
- `paflow flow definition` saves the definition of a flow to a file, and points out what looks like a secret in
  it. `flow diff` compares a saved one with the flow as it is now.
- `paflow doctor --probe` prints the shape of what the services answer, with nothing of the tenant in it, so
  that the output can be shown to others.
- Signed and notarized programs for macOS, and programs for Linux and Windows, with a record of where each was
  built. `brew install aberoham/tap/paflow` installs them.
- `--env` names an environment, and `--select` picks the columns of a table.
- Credentials are kept in the system's credential store. `PAFLOW_TOKEN_STORE=file` keeps them in files that
  are not encrypted instead, and `auth status` says so.
- `--account`, `--no-input`, `--timeout`, `--ca-bundle`, `--verbose` and `--trace DIR`, each with a variable.
- `contrib/create-paflow-app.sh` plans the app registration that signing in will need, and creates it only
  with `--apply`. `docs/admin-request.md` is the request to send to an administrator, and `docs/auth.md`
  explains it. Tested against a stand-in for `az`, and run once on a tenant made for tests, where it made
  the registration and granted consent for one user.
