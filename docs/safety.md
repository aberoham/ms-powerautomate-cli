# What `paflow` changes, and how it asks

`paflow flow disable <environment> <flow>` turns one flow off. `paflow flow delete <environment> <flow>` deletes one
that is off, and `paflow flow enable <environment> <flow>` turns one on. `paflow run cancel <environment> <flow> <run>` cancels one run.
`paflow flow update <environment> <flow> --definition <file>` replaces the definition of one.
`paflow admin flow disable`, `enable` and `delete` do the same with other people's flows, and
`paflow admin flow restore` brings back a deleted one. `paflow admin flow add-co-owner` and `remove-co-owner` give a person a flow
beside its owner, and take it back. `paflow envvar set` and `paflow admin envvar set` give an environment variable another value,
and `paflow connref bind` and `paflow admin connref bind` point a connection reference at another connection. **No other command changes anything in a tenant.** This page says what
stands between typing such a command and the change.

## The steps

1. **It looks first.** It reads the environment, finds out which service holds the flow, and reads everything
   stored of it.
2. **It shows a plan:** the account, the flow with its owner and state, the exact request, and a digest. With
   `--dry-run` it stops here. With `--yes` the plan is printed too, on standard error or in the JSON.
3. **It asks.** To turn a flow off, answer `y`, or give `--yes` beforehand. A deletion, replacing a definition, turning a flow on, a co-owner, a variable, a connection reference
   and cancelling a run ask for more: see below.
   Without an approval nothing is changed and the exit code is 3. It asks only in a terminal, so a `y` from a pipe
   approves nothing.
4. **It looks again,** and stops if what is stored of the flow has changed since the plan. It does not count the flow's runs, and three
   fields that the service changes by itself: the address of the trigger, the licence data and the throttling data.
5. **It sends one request, once,** whatever comes back.
6. **It reads the flow, or the run, again,** for up to 30 seconds, and reports what that shows. An "accepted" from the service is
   not enough. Without `--json`, standard output then gets one line: the result, the command and the flow.

## What the result means

`--json` gives it as `results.write`.

| Result | Meaning | Exit |
|---|---|---|
| `planned` | `--dry-run`: nothing was changed | 0 |
| `not_needed` | it was as asked already: off, on, cancelled, with that definition, with or without that co-owner or, for a restore, not deleted. Nothing was sent | 0 |
| `applied` | done, and seen in the read afterwards | 0 |
| `not_sent` | nobody approved it | 3 |
| `not_sent` | refused before anything was sent, such as for another digest | 1 |
| `rejected_unchanged` | the service refused, and the flow or the run is as it was | 1 |
| `not_applied` | the service accepted, and it is still as it was | 4 |
| `changed_by_other` | it is not as it was, and this request may not be the reason | 4 |
| `partially_applied` | only a part was done | 4 |
| `unknown` | it cannot be told. **Look before you repeat it** | 4 |

A refusal before there is a plan, such as for a flow that is suspended or not yours, has no `results.write`: it
is an ordinary `error`, with exit code 1. Whatever stops a plan after that is a `not_sent`, with the plan and the
`error` beside it.

If you press Ctrl-C after the request was sent, `paflow` says that the change may have been made.

## A script that changes only what somebody has read

`--dry-run` prints a digest. `--expect-digest <digest>` beside `--yes` sends the change only if the plan is still
that one: the same account, the same flow, the same request, and nothing stored of the flow changed since.

It protects against a plan that drifted. **It does not protect against a program that may write and runs the dry run
itself.**

## What it refuses

- A sign-in below the access level `write`. `paflow auth login --access write` raises it, with an app
  registration that has the permission.
- Every change, with `--no-write` or `PAFLOW_NO_WRITE=1`. A dry run still works, so nobody has to lift that for a plan. No variable can approve a change.
- A change without the environment typed beside it, or in the address of the flow copied from the portal. A stored default and `PAFLOW_ENV` count for reads alone.
- **A flow that somebody else owns,** whatever your role allows. `paflow admin flow disable`, `enable` and `delete`
  are for those (see below). Nobody else's run is cancelled: there is no route for it. **The flow service names an owner beside the creator in some records only.** Where it does not, `paflow`
  takes the creator for the owner, and the plan of `paflow admin` says `creator`.
- An id or a name that `paflow flow get` would refuse, such as an id that means one flow on the flow service and
  another in Dataverse. When it is not clear, give `workflow:<id>` or `service:<id>`.
- A flow that a service suspended, as far as that service was asked. With `workflow:<id>` only the row in Dataverse
  is read, so what the flow service alone knows is not seen.
- A flow that is not an ordinary cloud flow, and one of which something is not known: its owner, whether it is
  managed, its definition, its version or, on the flow service, when it was last changed. The `admin` commands go on without a
  definition where the service gives none. **A row in Dataverse can state no kind at all.** Such a flow is not refused, and the
  plan says that it could be one of Copilot Studio: read its name before you approve.

**An access level and `--no-write` are safety catches inside `paflow`.** Another program that reads the saved sign-in is not
held by them. [auth.md](auth.md) says what is.

## Where the flow is changed

- **A flow with a row in Dataverse,** in Dataverse. The request names the version that the plan was made
  from, so Dataverse refuses it if the flow has changed. A co-owner alone is added and removed on the flow service, which tells Dataverse.
- **A flow without one,** on the flow service. Its environment has no database, or the flow is older than the database.
  `paflow` then needs the flow service to state no row and a search in Dataverse to find none that you can read. That request cannot name a version. **A change that
  somebody makes in the moment after the last read is not noticed,** and the plan says so.

`paflow` never tries the other service when one refuses.

## Other people's flows

`paflow admin flow disable`, `enable` and `delete` do the same with a flow of anybody, by the same plan and the same
approval. They need `paflow auth login --access admin-write` and an app registration made with `--with-writes` and `--with-admin`.
Your role decides what the services let you change.

**For a flow without a row in Dataverse, the copy saved before a deletion can lack the definition,** because the service gives an
administrator a summary of the steps at most. The plan says what the copy will hold.
**If you may want to know later what the flow did, save its definition before you delete it,** and give the file to the deletion with
`--saved-definition <file>`. `paflow` checks that the file is of this flow, and that its steps are of the same kinds as those that the service lists now, if it lists any.
It names the file in the plan and the result. It does not check what the steps do. An owner or a co-owner of the flow can, with
the command that the plan prints. If the owner has left, an administrator can first make somebody a co-owner, for example with
`Set-AdminFlowOwnerRole` in PowerShell (Docs). **A co-owner can also change the flow and use the connections in it** (Docs), so choose
who, and take it back if the flow stays. For a flow without a row `paflow` does not do that for you. That a new co-owner can save the definition follows
from their right to edit the flow (Derived).

## Turning a flow off

It starts no more runs. Runs that have started go on (Observed 2026-12-29). Nothing in the flow is changed or removed.
`paflow flow enable` turns it on again. The service can refuse that to an account that it let turn the flow off: an administrator without an
entitlement got `NoActiveEntitlements` (Observed 2026-12-30). An owner or a co-owner who has a
licence may be able to do it then: a co-owner with an ordinary account turned such flows on in Power Automate (Observed 2026-12-30). It can take some
seconds until the flow reads as on.

## Turning a flow on

`paflow flow enable <environment> <flow>` can start work, so it is approved like a deletion: type the start of the flow's id, or give `--yes`
with `--expect-digest`. For a flow without a row in Dataverse, `--yes` also needs `--accept-unconditional`, because somebody could have
changed what the flow does since the last read.

- **It can run at once.** A flow with a monthly schedule ran as soon as it was turned on, weeks before its next time (Observed 2026-12-29).
  What a flow does with events that came while it was off was not tried.
- **`applied` means that it is on, and not that it works.** The service turned on a flow with an expression that cannot be evaluated
  (Observed 2026-12-29). Look at `paflow run list` afterwards.
- A flow with a connection reference that has no connection, or with a definition that the service finds invalid, is refused and stays
  as it was (Observed 2026-12-29). The result is `rejected_unchanged`, with the service's reason.
- A flow that the service suspended is refused, because the reason for that has to be dealt with first.

## Replacing a definition

Save the definition, change the file, look at the difference, and put it there:

```bash
paflow flow definition <environment> <flow> --out flow.json
paflow flow update <environment> <flow> --definition flow.json --dry-run
```

For a flow with a row in Dataverse, save it with `--source dataverse`.

- **Type the start of the flow's id,** or give `--yes` with `--expect-digest`, as for a deletion.
- **A flow with a row in Dataverse** is changed there, and Dataverse refuses an old version. **For another flow nothing guards the request:** the flow
  service replaced a definition also when the request named a version that did not exist (Observed 2026-12-29). `paflow` reads the flow again as the last
  thing before it sends, and `--yes` also needs `--accept-unconditional`, because a change in the moment that remains is not noticed.
- **A flow without a row can also be one that you are a co-owner of,** if the service names you yourself and not a group. The plan says that somebody else owns
  it. It was done twice, on a tenant that was not made for tests (Observed 2026-12-30). There is no form for an administrator: the service has no route for it.
- **A flow without a row was changed also while a connection that it uses was not signed in** (Observed 2026-12-30). That does not repair the connection.
- **It counts at once, also while the flow is on:** the next run used the new definition (Observed 2026-12-29). There is no draft in between.
- **The plan names the places that change, and not what stands there,** because a definition can hold a secret that `paflow` does not recognise.
  It shows the size and the SHA-256 of the body. When the service refuses a definition, its reason is printed, and that can quote a name or a
  value from it.
- **What was changed in the flow after the file was read is replaced too.** The plan says when the file says that it was read. Look for places
  that you did not change.
- A file that removes a connection reference, or points one at another, is refused. It can add one.
  For a flow without a row each reference must still be used by a step, because the service takes away one that is not. If
  that was not so before either, the plan warns that the service may take it away.
- The name and the state are not changed, whatever the file says of them. A managed or a suspended flow is refused.
- A copy is saved first, as before a deletion. What stands under `definition` in it, in a file of its own, is what this command takes.
- A definition that the service finds invalid is refused, and the definition stays as it was (Observed 2026-12-29). `paflow` reads the flow after a refusal too, and says so if something else changed.

## Cancelling a run

`paflow run cancel <environment> <flow> <run>` cancels one run that is going, of a flow of your own. Type the end of the run's id, or give `--yes`
with `--expect-digest`. What the run has done stays done, and the rest is not done. `paflow run actions` shows how far it got.

- A run that has ended is refused. When it ends between the last read and the request, the service refuses, and the result
  is `changed_by_other`.
- An administrator cannot cancel a run of somebody else's flow: the service has no route for it (Observed 2026-12-29). Deleting a flow
  cancels its runs, and turning it off does not.

## Deleting a flow

**Count on it that a flow with a row in Dataverse is gone, with its run history.** The service did not restore one when it was asked to
(Observed 2026-12-29). Whether Dataverse's own recycle bin would help was not tried. **For a flow without a row** an administrator may have `paflow admin flow restore`. **Do not count on it:** Microsoft
says that such a flow is kept for 21 days (Docs), and some were gone within hours (Observed 2026-12-29).
The plan of a deletion says which of the two it is.

- **The flow must be off.** Turn it off first, wait, and see whether anything misses it. The services would also delete a
  flow that is on; refusing it is `paflow`'s own rule.
- **To approve it, type the first eight characters of the flow's id,** which the prompt shows. `--yes` counts only beside
  `--expect-digest`. For a flow without a row in Dataverse it also needs `--accept-unconditional`, because the service
  cannot guard that request (see "Where the flow is changed").
- **A copy is saved first,** in `backups` in the configuration folder, or in the folder that `--backup-dir` names. If that
  fails, nothing is deleted. The copy holds the service's whole answer and, except as said under
  "Other people's flows", the definition, **with any secret in them**,
  and is never overwritten or removed. It is a record: no command turns it back into a flow. It stays when the
  deletion is not carried out after all, and the result names it. **Choose a folder for `--backup-dir` that only you can
  open:** on Windows the copy takes the access rules of its folder, and anyone who may change a folder can remove what is
  in it.
- **Runs that are still going are cancelled** (Observed 2026-12-29). The plan says whether one was seen going or waiting, or that this could
  not be read. It is what was true when the plan was first made, and decides nothing.
- A managed flow is refused. It goes when its solution is uninstalled.

`applied` means that the service accepted the deletion **and** no longer finds the flow. If the answer was lost and the
flow is not found, the result is `unknown`, because a flow that is hidden from you looks the same. If the flow service says that it was
deleted, but not in answer to this request, the result is `changed_by_other`.

## Giving a flow to a co-owner, and taking it back

`paflow admin flow add-co-owner <environment> <flow> --user <id>` makes one person a co-owner, whoever owns the flow, and
`paflow admin flow remove-co-owner` takes that back. They need the access level `admin-write`. `<id>` is the person's object id in Entra, and the
plan shows the name that Dataverse has for it. **Read that name before you approve.**

- The flow service writes the share into Dataverse too (Observed 2026-12-29). There a co-owner can read, change, share, assign and delete
  the flow. What they change runs with the connections that the flow uses (Derived).
- **It gives access, and nothing guards the request,** so type the start of the flow's id, or give `--yes` with `--expect-digest` and
  `--accept-unconditional`. The plan stands for the flow and for everybody who has it: if either changes, nothing is sent.
- Only a flow with a row in Dataverse, and only a person whom Dataverse knows in that environment. Nobody has tried others. An application is
  refused, because the service says yes to one and changes nothing (Observed 2026-12-29).
- A person who has the flow in another way, such as to read it, with fewer rights, or on one of the two services alone, is refused, and `paflow admin flow owners` shows how they have it.
- Taking it back leaves what a team, a security role or an app gives them, what they changed, and whom they gave the flow to.

`applied` means that both services show the co-owner, or neither does any more, and that everybody else has the flow as before.
No copy is saved: the result has the id of the person, and the other command undoes it, except that an account
that is disabled is not added again.

## Setting an environment variable

`paflow envvar set <environment> <variable> --value-file <file>` gives a variable another value in that environment. **Every flow that uses it gets the
value,** so the plan names them.

- `envvar set` works only if all that uses the variable are flows of your own. For anything else there is `paflow admin envvar set`, which needs the access
  level `admin-write`, names the flows, and says how many things it could not read.
- The value is read from a file, so that it is not in your shell's history. One line end at the end of the file is dropped. The plan does not show the old
  value or the new one, unless you add `--show-values`, and not how long they are. The digest is made of them too, so somebody who has a guess
  could check it. If Dataverse refuses the value, its words are left out, since they could repeat it.
- `paflow` checks that the value is a number, `yes` or `no`, or JSON where the variable says so. **Dataverse does not check that** (Observed 2026-12-30). It does
  not set a secret or a data source.
- You type the first eight characters of the variable's id, or give `--yes` with `--expect-digest`.
- The value that is replaced is saved first, in `backups` or in `--backup-dir`. **The copy holds the value in plain text.**
- `applied` means that Dataverse has the new value. A flow that is on went on with the old one for up to a minute when this was tried.

## Binding a connection reference

`paflow connref bind <environment> <reference> --connection <id>` points a connection reference at another connection. **Every flow that uses the reference then
works as the account of that connection,** so the plan names the flows, the connection and who made it.

- `connref bind` works only if all that uses the reference are flows of your own. For anything else there is `paflow admin connref bind`, with the access level
  `admin-write`.
- The connection has to be one of yours, or shared with you, in that environment. `paflow connection list` shows them. One that does not work, or is of
  another connector, is refused.
- You type the first eight characters of the reference's id, or give `--yes` with `--expect-digest`.
- To go back, bind it to the connection that the plan names under `bound to`. That works only if you have that one too, and not if that says `none`:
  Dataverse ignores a request to bind a reference to nothing (Observed 2026-12-30).
- Nothing says beforehand whether the account of the new connection may do what the flows do.

## Bringing back a deleted flow

`paflow admin flow restore <environment> <flow>` asks the service to restore a flow without a row in Dataverse. It needs the access level
`admin-write`. `paflow admin flow list <environment> --deleted` shows which flows it can be. The plan is approved with `y`, or `--yes`.

- The flow comes back **turned off, also when it was on,** with its id, its definition and its runs (Observed 2026-12-29). `paflow admin flow enable`
  turns it on again.
- A flow that is not deleted is left alone. The result is `not_needed`.
- A flow that had a row in Dataverse is refused.
