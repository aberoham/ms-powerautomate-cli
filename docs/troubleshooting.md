# Troubleshooting

Start with `paflow doctor --env <environment>`. It says what this sign-in can do there, and how that is known. `--verbose` shows which
service was asked what, with no address, name or content. With `--json`, an error is
`{"error": {"code": …, "status": …, "message": …}}`, and one that Power Automate or Dataverse gave has `route` and, when there are any, `request_ids` too.

## Signing in

The number is usually in the message.

| In the message | Meaning | What to do |
|---|---|---|
| `AADSTS65001`, `AADSTS90094` | Nobody has agreed to the permissions of the app registration | Send [the request](admin-request.md) to an administrator |
| `AADSTS650057` | The registration does not ask for that service | An administrator adds the permission ([auth.md](auth.md)) |
| `AADSTS500011`, `AADSTS650052` | The tenant has no such service | For Dataverse, check the environment. For the others, see [auth.md](auth.md) |
| `AADSTS700016` | No such application in this tenant | Check `--client-id` and `--tenant-id` |
| `AADSTS7000218` | The registration does not allow public client flows | Turn on *Allow public client flows*, or try `--browser` |
| `AADSTS530035` | Security defaults stopped it. They block a sign-in with a device code (Docs). It was also the answer when a saved sign-in was renewed (Observed 2026-12-29) | Sign in again with `paflow auth login`, the options you used the first time, and `--browser`. If that is refused too, ask an administrator |
| `AADSTS50076`, `AADSTS50079`, `AADSTS50158`, `AADSTS53000`, `AADSTS53003` | Conditional Access wants more | Sign in again. `--browser` on a managed computer can meet rules that a device code cannot |

**A sign-in works, and one service is missing.** Each service has its own consent. `paflow auth status` names those that are there, and
`paflow auth add-resource <service>` asks again for one.

**On Linux the sign-in is gone after a restart.** The kernel's keyring does not outlast one.

## Codes of errors

| `code` | Meaning | What to do |
|---|---|---|
| `NotSignedIn` | No account is signed in | `paflow auth login` |
| `SignInNeeded` | This sign-in has no token for the service that the command needs | The message names the command, usually `paflow auth add-resource` |
| `SignInFailed` | The sign-in service refused | See the table above |
| `ConsentRequired` | Nobody has agreed to the permission | Send [the request](admin-request.md) |
| `ResourceNotOnRegistration`, `ResourceNotInTenant` | The registration does not ask for the service, or the tenant does not have it | See the table above |
| `ClaimsChallenge` | Conditional Access wants a new sign-in | `paflow auth login` |
| `Unauthorized` | The service refused the token. A read is usually tried again with a new one, a change never | Sign in again. For Dataverse, ask whether you are a user of the environment |
| `CallerNotAccepted` | That request needs a signed-in person, or an application | Use the other kind of sign-in |
| `NotFoundOrHidden` | It does not exist, it is hidden from you, or it is on the other service | Check the id and the environment. `paflow flow list <environment> --source all` asks both services |
| `EnvironmentNotFound` | No such environment, or it is hidden from you | `paflow env list` |
| `NoDataverse` | The environment has no Dataverse, so it has no solutions either | `paflow env get <environment>` shows it |
| `OtherOrganisation` | The address answered as another Dataverse organisation | Check the environment. Please report it if it stays |
| `NoFlowAccess` | There is no such flow, or you are not an owner of it or cannot use its connections | Ask its owner. An administrator has `paflow admin flow get` |
| `AccessDenied` | Refused. The message has what the service said, if it said anything | `paflow doctor --env <environment>` |
| `PrivilegeDenied` | Your security roles in Dataverse lack a privilege. The message names it when the service did | Ask an administrator of the environment |
| `Throttled` | Too many requests | Wait, and run fewer commands at once |
| `SolutionBusy` | Another solution operation is running in the environment | Wait and try again |
| `EndpointWithdrawn` | Microsoft may have withdrawn the route. The flow service is not supported for others | Look for a newer version of `paflow`, and please report it |
| `Unreachable` | No connection | Check the network. See the note on proxies below |
| `NotJson` | Something other than data came back, usually a page of a proxy | See the note on proxies below |
| `ForeignOrigin` | An answer pointed to another host. It was not followed | Please report it, without the address |
| `TooLarge` | The contents of a run, or a file that `paflow` writes, passed the limit that the message gives | Look at it in the portal |
| `TargetExists` | The file exists | Choose another name, or add `--force` |
| `CredentialLockBusy`, `CredentialLockFailed` | Another `paflow` holds the lock on the sign-in, or the lock could not be made | Try again. Check that you may write to the folder that the message names |
| `Interrupted` | Ctrl-C | If a change had been sent, look whether it was made |
| `Unknown` | The service failed, or answered in a way that `paflow` does not know. `service_code` has its code, if it gave one that is a plain word | Try again later. If it stays, please report the code and the status |
| `CommandFailed` | Anything else, such as a wrong argument | Read the message |

Of a change ([safety.md](safety.md)):

| `code` | Meaning | What to do |
|---|---|---|
| `NotSent` | Refused before anything was sent. The message says why | It names the access level, the owner or what is not known |
| `ConfirmationRequired`, `Declined` | Nobody approved the plan. Nothing was changed | Read the plan, then answer it in a terminal or add `--yes` |
| `DigestRequired` | It can start work or cannot be undone, so `--yes` alone is not enough. Nothing was changed | Read the plan from `--dry-run`, then add `--expect-digest` with its digest |
| `UnconditionalNotAccepted` | The service cannot notice a change made at the last moment. Nothing was changed | Add `--accept-unconditional` if that is acceptable |
| `DigestMismatch`, `PlanChanged` | The plan is another one than was approved. Nothing was changed | Make a new plan and compare |
| `VersionChanged` | The flow changed after it was read, and the service refused. Dataverse says the same of `flow update` for a flow that was made there and never turned on | Make a new plan. If that fails too, the flow may be such a one. Once it was on, it can be changed. **Turning it on can start work,** such as a run at once by a schedule |

## Exit codes

**4** means that the command finished and something is missing or not certain. For a command that reads, `outcome.reasons` says what is
missing. After a change, look at `write`, `answer` and `read` in the result: how it ended, what the service said, and what reading it back
showed. Without a result, for example when it could not be printed, look at the flow. Do not repeat the command before that.

**3** means that nobody approved a change, so nothing was changed.

## When the answer surprises you

**A flow is missing from `paflow flow list`.** The flow service lists your own flows and those shared with you. `--source all` adds what
Dataverse shows. An administrator has `paflow admin flow list`.

**An administrator cannot read the steps of a run.** Only owners of a flow can. `paflow` does not make you one on the way to
something else.

**A step failed and `run actions` gives no reason.** The service can give none for a step in a loop. `paflow run actions <environment> <flow> <run> --repetitions <action>`
shows which rounds of an action failed, and `paflow run content <environment> <flow> <run> <action> --repetition <name> --output --out <file>` saves the output of one, which can
have the reason. It can also have other people's data.

**There are no runs.** The flow service keeps them for 30 days. Dataverse keeps a copy for some flows, for as long as the environment is set
to: `paflow run list <environment> <flow> --source dataverse`.

**Behind a proxy that inspects traffic,** give its certificate with `--ca-bundle <file>` or `PAFLOW_CA_BUNDLE`.

## Reporting a problem

Give the output of `paflow version`, the command with names replaced, the `code` and the HTTP status. The request ids help Microsoft's
support. Do not attach a trace, a definition or the contents of a run.
