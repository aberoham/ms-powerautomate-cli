# What `paflow` changes, and how it asks

`paflow flow disable <environment> <flow>` turns one flow off. **No other command changes anything in a
tenant.** This page says what stands between typing that command and the change.

## The steps

1. **It looks first.** It reads the environment, finds out which service holds the flow, and reads everything
   stored of it.
2. **It shows a plan:** the account, the flow with its owner and state, the exact request, and a digest. With
   `--dry-run` it stops here. With `--yes` the plan is printed too, on standard error or in the JSON.
3. **It asks.** Answer `y`, or give `--yes` beforehand. Without either, nothing is changed and the exit code is 3.
   It asks only in a terminal, so a `y` from a pipe approves nothing.
4. **It looks again,** and stops if anything it read has changed since the plan.
5. **It sends one request, once,** whatever comes back.
6. **It reads the flow again,** for up to 30 seconds, and reports what that shows. An "accepted" from the service is
   not enough.

## What the result means

`--json` gives it as `results.write`.

| Result | Meaning | Exit |
|---|---|---|
| `planned` | `--dry-run`: nothing was changed | 0 |
| `not_needed` | the flow was off already. Nothing was sent | 0 |
| `applied` | done, and seen in the read afterwards | 0 |
| `not_sent` | nobody approved it | 3 |
| `not_sent` | refused before anything was sent, such as for another digest | 1 |
| `rejected_unchanged` | the service refused, and the flow is as it was | 1 |
| `not_applied` | the service accepted, and the flow is still as it was | 4 |
| `changed_by_other` | the flow is not as it was, and this request may not be the reason | 4 |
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
- Everything, with `--no-write` or `PAFLOW_NO_WRITE=1`. No variable can approve a change.
- A change without the environment typed beside it. A stored default and `PAFLOW_ENV` count for reads alone.
- **A flow that somebody else owns,** whatever your role allows. An administrator's own commands come later.
- An id or a name that `paflow flow get` would refuse, such as an id that means one flow on the flow service and
  another in Dataverse. When it is not clear, give `workflow:<id>` or `service:<id>`.
- A flow that a service suspended, as far as that service was asked. With `workflow:<id>` only the row in Dataverse
  is read, so what the flow service alone knows is not seen.
- A flow that is not an ordinary cloud flow, and one of which something is not known: its owner, whether it is
  managed, its definition, its version or, on the flow service, when it was last changed.

**An access level and `--no-write` are safety catches inside `paflow`.** Another program that reads the saved sign-in is not
held by them. [auth.md](auth.md) says what is.

## Where the flow is changed

- **In an environment with a Dataverse database,** in Dataverse. The request names the version that the plan was made
  from, so Dataverse refuses it if the flow has changed.
- **In an environment without one,** on the flow service. That request cannot name a version. **A change that
  somebody makes in the moment after the last read is not noticed,** and the plan says so.

`paflow` never tries the other service when one refuses.

## Turning a flow off

It starts no more runs. Runs that have started go on (Docs). Nothing in the flow is changed or removed.
