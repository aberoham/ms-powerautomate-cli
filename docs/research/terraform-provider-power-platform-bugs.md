# Bug and regression lessons from microsoft/terraform-provider-power-platform

Source: the 156 bug-labelled issues in `research/issues/terraform-pp-all.jsonl` (373 issues in all), 14 further issues from the same file that report a defect without the label, the clone `research/terraform-provider-power-platform` at commit 2f60a6e16 (2026-12-28), and the pull requests that GitHub records as closing each issue.

The provider is Microsoft's own Go client for the Power Platform admin APIs. It has no flow resource and never calls `api.flow.microsoft.com`. What it does share with a Power Automate client is everything around a flow: environments, sign-in and token audiences, the per-cloud host table, long-running operations, solutions, connections and connection references. The companion report on the flow commands of `pnp/cli-microsoft365` is `docs/research/cli-microsoft365-flow-bugs.md`.

## 0. Method and limits

- All 156 bug-labelled issue bodies were read in condensed form: template sections were dropped, long lines and long bodies were cut. Terraform plan output and debug logs were mostly cut away.
- The titles of the other 217 issues were read. 14 that describe a defect or a limit of the API were added (969, 1240, 1242, 1246, 1247, 1248, 1249, 1281, 1326, 1327, 1328, 1353, 1357, 1358), so this report covers **170 issues**. Bodies and comment threads were read for those 14.
- 160 of the 170 are closed (4 of them as not planned). 10 are open: 859, 1121, 1242, 1249, 1328, 1352, 1353, 1357, 1358, 1366.
- 24 of the 156 are titled `[Copilot]`, and a run from 687 to 711 has the same style. These are batches of code-review findings, not reports from users. They are counted, but few give a rule about the service.
- **The clone is shallow (depth 1), so there is no local history.** Fix pull requests were found through the GitHub API (`closedByPullRequestsReferences`). 132 of the 170 have a merged closing pull request; its number is in the appendix. **No pull request diff was read.** Where a root cause is marked V, it was seen in the current source, which shows how the provider ended up and not what the defect looked like.
- Current source read in full: `internal/api/{client,request,lifecycle,caller_roles,unauthorized,request_sent_error}.go`, `internal/constants/constants.go`, `internal/helpers/uri.go`, and the API clients of the connection and solution services. Read in part: the environment and managed solution clients and `internal/api/auth.go` (outline and the functions quoted below). Every other service was only searched for patterns.
- Nothing was run against a live tenant, and no code from the clone was built or executed. Statements about what the service returns come from issue reports or from comments in the source, and say so.
- Issue bodies contain real tenant and environment ids. None is copied here.
- Evidence codes:
  - **V**: the cause, or the handling of it, was seen in current source.
  - **C**: a merged pull request closes the issue, but this report relies on the issue text and the pull request title.
  - **R**: inferred from the report or its comments only.

## 1. Counts per class

Each issue has exactly one primary class, chosen by cause. Where two fit, the one that gives the more useful rule for a command-line client was chosen, so the counts are a judgement and not a measurement.

| Class | Meaning | Issues | High relevance |
|---|---|---|---|
| OOS | Out of scope: Terraform state, plan and import mechanics, schema and documentation, tests, build, dev container | 51 | 0 |
| WRITE | A write did more, or less, than asked: side effects, whole-object updates, defaults in the body | 20 | 7 |
| ERROR | An answer was decoded or classified wrongly | 17 | 5 |
| AUTH | Sign-in, token audience, and what each kind of caller may do | 15 | 8 |
| PANIC | A crash on a value the code did not check (mostly code-review findings) | 15 | 0 |
| LRO | Long-running operations: polling, time limits, 409 | 11 | 6 |
| SOLCONN | Solutions, connections, connectors, DLP policies, bots | 10 | 3 |
| CONSIST | The service had not caught up with its own write | 8 | 6 |
| GONE | 404 for a thing that was deleted elsewhere | 7 | 5 |
| GEO | Cloud, region and catalogue tables | 6 | 1 |
| RETRY | Retry, throttling and concurrent operations | 6 | 3 |
| ENVSHAPE | Two ids for an environment; environments without Dataverse | 4 | 1 |
| **Total** | | **170** | **45** |

Relevance to a Power Automate client: high 45, medium 43, low 31, none 51. Evidence: V 25, C 112, R 33.

The 51 out-of-scope issues are listed in the appendix without a lesson. Most are of four kinds: "provider produced inconsistent result after apply" where the cause was Terraform's state model and not the API (287, 380, 1138, 1289), import by id (332, 1066, 1121, 1122), tests and build (92, 98, 191, 274, 462, 482, 596, 598, 639, 692), and documentation (216, 314, 584, 647). Issues with the same Terraform symptom whose cause was the API's behaviour are kept in scope: 295, 548, 1031, 1139, 1193 and 1199 all say "inconsistent result after apply" and all teach something about the service.

## 2. Instructive issues per class

### AUTH: who is calling, and with a token for what

| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 77 | Runs longer than an hour failed with 401 | One token was fetched at start and kept | #83: fetch per request | V | Ask the credential for a token for the route's scope on every request, and let the credential cache it (`internal/api/client.go:143-235`). Test: a mock that expires the token after the first call. |
| 711 | Sign-in ran again on every request | A new credential object was built each time, so its cache was empty | #1017: one credential per method, behind a lock | V | One credential object for the life of the process (`internal/api/auth.go:96-123`). |
| 388, 651, 665 | A service principal got 403 on environment calls; one report read as "Location validation failed" | The application was not registered as a Power Platform admin management application. Granting API permissions in Entra ID is not enough | #670: a 403 whose body says the caller has no permission to the path gets a message that names the registration | V (665) | `doctor` must check this registration for app-only sign-in. A 403 from BAP for an app-only caller must list it as the first cause. The provider detects it by message text (`client.go:311-316`); a new client should record which code the body carries and match that. |
| 659 | The "Power Platform API" permission could not be found in the tenant | Its service principal does not exist until someone creates it | Docs | R | `doctor` should tell "the API is not present in this tenant" from "the permission is not granted". |
| 591, 969 | Two APIs answered 403 to a service principal | They accept delegated tokens only (Copilot Studio settings; tenant capacity, a preview API) | #984 for 969; 591 closed without a pull request | C | Each route declares whether it takes delegated tokens, app-only tokens or both. Refuse before sending. |
| 1328, 1353 | `powerplatform_connection` and then every managed solution import failed with 403 `InsufficientDelegatedPermissions` when signed in through the Azure CLI | The connectivity API (`…environment.api.powerplatform.com/connectivity/…`) needs delegated `Connectivity.*` scopes. The Azure CLI's own application has none. 1353: the import listed connections even when the package had no connection references | Both open. #1341 and #1362 are not merged | V (1353) | The client needs its own app registration with the connectivity scopes; a borrowed first-party client id will not do. Never make a call the operation does not need: the listing is still unconditional at `internal/services/managed_solution/resource_managed_solution.go:505`. |
| 1358 | Dataverse-only work needed tenant-wide admin rights | The Dataverse address is found by a GET on the BAP admin route for the environment, before every call | Open | R | Let the user give the Dataverse address, or find it through a route an ordinary maker may call. Cache it. See `internal/services/solution/api_solution.go:400-438`. |
| 95 | Dataverse calls crashed with user and password sign-in | The method was built for BAP only | #91 | C | A sign-in method works for every host the client calls, or is refused at start. |
| 252, 444, 1357 | Wrong scope in the documentation; a variable set to "false" read as true; settings required that the chosen method did not use | Small | Mixed | C/R | Scope is `<resource>/.default`. Parse boolean variables. Validate settings for the method in use only. |

### LRO: operations that finish later

| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 114 | Deletes returned at once; the next step met a thing half deleted | The 202 was taken as done | #159: every such call follows `Location` or `Operation-Location` | V | A 202 starts a job. Poll the address in the header until a final state (`internal/api/lifecycle.go:78-150`). The address comes from the service, so check its host before sending a token (`client.go:371-398` refuses hosts outside the cloud's table and anything that is not https). |
| 745 | Enterprise policy create failed with 409 | Another lifecycle operation was running on the environment | #746: 409 while polling means "keep polling" | V | Know 409 `OperationNotStartable` as "busy, try later", bounded by a count (`internal/services/environment/api_environment.go:998-1010`). Any other 409 is a failure and its body is shown. |
| 1240 | Disabling a managed environment and linking an enterprise policy reported success and did nothing | The 409 was in the list of accepted statuses, so there was no job to wait for | #1254 | C | Never put 409 in the "worked" set of a write. Test: 409 on the first send must not end in "done". |
| 620 | Environment delete failed now and then | The operation ended `Failed` for a passing reason | #621: send again, up to a limit | V | A `Failed` job may be retried only for a write that is safe to repeat, such as delete (`api_environment.go:327-394`). Create is not: see 505 and section 4. |
| 295, 376, 397 | Billing policy create failed or timed out | The policy answers `Provisioning` first, and three minutes was too short | #392: longer, settable limit | C | Poll to a final state. The time limit is an option, with a default that fits the slowest known case. |
| 967 | Linking an encryption policy ran past 20 minutes; running again started the whole encryption again | Fixed limit, and no way to pick up a job in progress | Closed without a pull request | R | When the limit runs out, say that the job is still running and print how to check it. A second run must find the running job and wait for it, not start another. |
| 800, 818, 1247 | Waits that could not be interrupted; loops with no limit; a documented limit never applied | Plain `sleep`; no deadline | #1287 for 1247 | C | Every wait watches for interrupt. Every loop has a deadline. Test that the documented limit is applied. |

### CONSIST: the service has not caught up

| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 452 | Environment create returned, then the first Dataverse call answered 401 or 403 | A new organization gives the caller its roles some minutes later | #453, #458: wait and replay | V | After creating an environment, the first Dataverse call may be refused for up to ten minutes. The provider replays only for an organization it created in this run, every 15 s for at most 10 min (`internal/api/caller_roles.go:31-69`, `internal/constants/constants.go:189-197`). A CLI in a later process cannot know that, so offer `--wait` and say in the 403 that a new environment is a possible cause. |
| 1199 | The environment came back with no Dataverse block just after create | The link metadata arrives later than the "Succeeded" state | #1231: wait for the metadata | V | "Succeeded" on the job is not "ready". Read back and wait for the fields the next step needs (`api_environment.go:814-880`). |
| 1193 | Two settings showed the old value after a successful update | Read-back raced the write | #1230 | C | Read back until the answer matches what was sent or a limit runs out. Then report which it was. |
| 615, 617, 859 | Adding a user crashed with "index out of range", or retried for ever | A user new in Entra ID is not yet in Dataverse. An unlicensed user never will be | #622: retry. 859 is open | C | An empty list is a normal answer. Tell "not yet" (retry, bounded) from "never" (fail now with the reason). |
| 1249 | Deleting an application user failed once, then worked | The service had just made a settings row for the user (code 0x80048610) | Open | R | Record the code. Do not add a blind retry for a delete until the cause is seen. |

### GONE: 404 after someone else deleted it

| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 310, 1006, 1327 | Refresh failed when a thing had been deleted in the portal | 404 on read treated as a fault | #316, #1011, #1330 | C | A read of a known id that answers 404 reports "missing or hidden" with its own exit code. |
| 708, 1102 | Delete failed because the environment was already gone | 404 on delete treated as a fault | #751, #1124 | V | Delete of a missing thing is success, and the report says "was already absent" (`api_environment.go:342-351`). |
| 1129, 1165 | Reading a user or a child record failed when the environment itself was gone | The parent's 404 came back as a different error from each service | #1131, #1173 | C | When the parent is gone, say the parent is gone. Do not probe the parent first; classify the answer the child call gives. |

The provider went one step further and treats a 404 from the polling address as `Succeeded` (`lifecycle.go:125-130`). That is right for a delete and wrong for anything else. See section 5.

### RETRY: throttling and concurrency

| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 1246 | A 401 was retried for ever | The shared client had no retry limit | #1291: at most 10 retries, at most 5 for 401 | V | Count retries. The limits are in `constants.go:240-265` and applied in `client.go:262-288`. |
| 702 | A wait of zero, or a parse error, after 429 | `Retry-After` was read as seconds only | #721 | V | Accept delta-seconds and HTTP-date (`internal/api/request.go:134-163`). With no header the provider waits a random 10 to 19 s (`client.go:319-321`). |
| 413 | Deleting several solutions at once failed | Dataverse runs one solution operation at a time. It answers 503 with code 0x80071151, "Cannot start another [Uninstall]…" | Closed without a pull request; 503 is in the general retry list | R | Solution import, upgrade and uninstall are serial for each environment. Classify 0x80071151 as "busy" and wait, or refuse to start a second one. Do not treat it as a service outage. |
| 1248 | A redirect's body was parsed as the answer | The error from the redirect policy was lost in a shadowed variable | #1288 | V | Do not follow redirects on API hosts. If one comes, fail with the status (`request.go:59-77`). |
| 808, 812 | Retry by recursion with no count | Code review findings | - | R | Retry in a loop with a visible count. |

### ERROR: reading what came back

| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 348 | "Cannot unmarshal" on solution import | `StageSolution` answers 200 with a failed status and a list of missing dependencies, in a shape the code did not model | #349 | V | A 200 can carry a failure. Read `StageSolutionStatus`, the missing dependencies and the validation messages (`api_solution.go:274-289`). |
| 474 | "invalid character '<' looking for beginning of value" | An HTML body was given to the JSON decoder | #484 | C | Check the content type and the status before decoding. Show the first bytes of a body that is not JSON. |
| 614, 623 | Creating an application user failed with 412 | Code 0x80040237: a record with the same key exists | #616: on 412 send PATCH instead | V | Classify by code. The provider's answer, a silent second write (`internal/services/data_record/api_data_record.go:501-512`), is not right for a CLI: report "exists" and let the user choose. |
| 1000 | Every rule-set write failed with 400 `InvalidRequestContent`, "Could not find member 'makerOnboardingUrl'" | Microsoft removed a field from the contract | #1007 | C | Preview contracts change under you. Send only the fields the user set, keep the api-version beside each route, and show the service's message for a 400 in full. |
| 895 | 400 `UsedByInvalidInRequest` on creating a developer environment | A field that only some environment types accept | Closed without a pull request | R | Validate type-specific fields before sending, from a table that names its source. |
| 129, 701 | Only "unexpected HTTP status code" was shown | The body's code and message were dropped | #714 for 701 | C | Always show code, message and request id. |
| 685 | The token header was added twice | Header names compared with exact case | #686 | C | Use the HTTP library's case-insensitive header map. |
| 1281 | Import failed with "MaximumShareLimit value not found in response" | A rule had no value for a parameter the code required | #1282 | C | A missing optional value is normal. Fail only on what the command needs. |
| 814 | Work went on after an error was recorded | A missing `return` | - | R | In Rust this is `?`. Still, test that a failed step stops the sequence. |

### WRITE: the request did more than the user asked

| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 588, 1340 | Renaming an environment made it a Managed Environment, which has licence cost | BAP api-version 2022-05-01 turns on managed governance on any PATCH. 1340: the same result came back when the body carried a parent group whose id was the all-zero GUID | #595: go back to api-version 2021-04-01. #1342 | V | The api-version is part of the route and changes what a write does. Pin it for each route and record why (`api_environment.go:1036-1039`). After a write, read back and compare fields the user did not touch, `protectionLevel` above all. |
| 1130 | Updating an environment cleared its security group | The update body left the field out | #1132 | C | For an API that reads a missing field as "clear", build the body from a fresh read plus the change. |
| 1285 | Updating a rule set removed rules made in the portal | PUT of the whole set with only the rules the tool knew | #1286: keep unknown parameters | C | Whole-object PUT needs read, merge, write. Carry through what you do not understand. |
| 1113 | Settings update failed with a 0x190 IP-firewall error on a standard environment | Empty objects for premium features were sent | #1269: leave them out | C | Do not send a block the user did not set. Empty is not the same as absent. |
| 206, 505, 1031 | Create failed with 409 `DomainNameAlreadyInUse`, and an environment with a random domain was left behind; or the domain came back in lower case | The domain is checked after the environment exists. The service lower-cases it | #226: call the validate route first. #1043 | V | Run the service's own validation call before a create that cannot be undone (`api_environment.go:1154-1196`). After a failed create, look for what was made and report it. |
| 603 | Empty text was refused where "none" was meant | BAP uses the all-zero GUID for "no billing policy" and "no group" | #604 | V | Translate the zero GUID to "none" on the way in and back on the way out, in one place (`api_environment.go:316-317`). |
| 600, 601, 1242 | Setting the billing policy or the environment group through the environment body had side effects | Both have their own link and unlink APIs | 600 and 601 not planned; 1242 open | R | Use the dedicated call for a relation. Do not write it through the parent object. |
| 931 | Managed settings refused for an environment in a group | The group's rule set owns those settings | #961: check first | C | Read the governing object and refuse with the reason. |
| 468 | Changing Sandbox to Production made a new environment | Done as delete and create | #469: use the `modifySku` call | C | Prefer the service's in-place operation. Never delete to change. |

### SOLCONN: solutions, connections, connectors

| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 354 | A variable left empty in the settings file was imported as an empty value, hiding the default | The parameter was sent with `""` | #355: leave it out | V | Omit empty environment variable values from the import parameters (`api_solution.go:315-323`). |
| 363 | Importing a newer version failed or left the old one | Upgrade is not the same operation as import | #364; a later resource picks the operation by version | C | Know whether the package is new, an update or an upgrade before sending. |
| 1139 | Connection parameters differed after create | The API does not return secrets and rewrites some values | #1141 | C | Never show or compare secrets from a read. Say that parameters cannot be read back. |
| 1326 | Importing a connection crashed | The id needs three parts: environment, connector, connection. With no environment id the host builder cut an empty string | #1329 | V | A connection is named by three ids. Validate each before building a host from it (`internal/helpers/uri.go:16-25`). |
| 455 | A bot was reported deleted and was still there | The delete was refused because of child records, and the refusal was not read | Not planned | R | Read back after delete. |
| 288, 518, 943 | DLP groups inverted; errors after a policy was in fact made; custom connector patterns reordered | The API's names and ordering differ from the portal's | #524, #947 | C | Fixture tests from recorded answers. Compare as sets where the service does not keep order. |
| 50 | A connector needed both its name and its full id | The API wants the path form `/providers/Microsoft.PowerApps/apis/<name>` | #51 | C | Take the short name and build the path. |

### GEO, ENVSHAPE, PANIC

| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 1058 | `cloud = "dod"` got 401 "invalid audience" | The public hosts and scopes were used | Closed without a linked pull request; the table now has a DoD block | V | One table gives, for each cloud, the sign-in host, each API host and each scope (`constants.go:25-135`). No host is written anywhere else. Test every row. |
| 668 | Analytics export failed for Switzerland | The analytics hosts use their own region codes | #636 | C | Region codes are per API. |
| 53, 107, 1227, 548 | Lists of locations, currencies and templates in the code went stale; a listed location was refused with `InvalidMacroRegion`; the service chose another Azure region | Catalogues change and differ by tenant | #152, #550, #1265 | V/C | Read catalogues from the service at run time (`api_environment.go:65-151`). Report the value the service chose. |
| 371, 1211, 93 | Warnings or failures for environments without Dataverse | No instance address, so no Dataverse host and no scope | #374, #1229 | C | "Has Dataverse" is a property to check, with its own error (`api_solution.go:405-408`). Solution-aware flows need it; the default environment of some tenants has none. |
| 89 | An option called `environment_name` wanted the id | In BAP the id is the field `name` | #91 | C | Call it the environment id everywhere. |
| 687–707, 815, 839–842, 1112 | Possible crashes on nil or on a failed type assertion | Unchecked values | Many small pull requests | C/R | Rust's types remove most of these. The part that remains: never index a list from the service without checking its length (615, 617). |

## 3. Appendix: all 170 issues

"Fix" is the merged pull request that GitHub records as closing the issue. "-" there means none is recorded. A lesson of "-" means the issue gives no rule for a command-line client.

| Issue | Title | Class | Relevance | Ev. | Fix | Lesson |
|---|---|---|---|---|---|---|
| 50 | DLP Policy should use only connector id | SOLCONN | med | C | #51 | A connector has a short name and a full id path. Accept one form and derive the other. |
| 53 | Remove hard-coding of locations, languages, and currencies | GEO | med | V | - | Read locations, languages and currencies from the service. Do not ship a list. |
| 57 | Permissions error in dev container | OOS | none | C | #58 | - |
| 75 | Terraform plugin version upgrade doesn't compile | OOS | none | C | #79 | - |
| 77 | BAPI Authentication Token Needs to be Refreshed At Least Hourly | AUTH | high | V | #83 | A token lasts about an hour. Ask the credential for a token on every request. |
| 84 | Dependency on archived project gomock | OOS | none | C | #106 | - |
| 89 | Change "environment_name" to be "environment_id" the required value i... | ENVSHAPE | med | C | #91 | The environment id is the `name` field, not the display name. Name options after what they take. |
| 92 | Unit tests don't provide coverage for API client and DTO code | OOS | none | R | - | - |
| 93 | Currency code missing on environment read operations | ENVSHAPE | low | C | #94 | Some fields only exist when the environment has Dataverse. Model them as optional. |
| 95 | Username/Password not implemented for Dataverse operations | AUTH | med | C | #91 | Each sign-in method must work for every host, or be refused before the first call. |
| 98 | Unit test - RUN TestUnitConnectorsDataSource_Validate_Read datasource... | OOS | none | C | #100 | - |
| 105 | Git connectivity from within the Dev container | OOS | none | C | #108 | - |
| 107 | DynamicsEntitlementMissing & LinkedAppMetadataUnauthorized exceptions... | GEO | med | C | #152 | Hard-coded templates failed in tenants without the licence. Send none unless asked. |
| 114 | All delete operations should wait for lifecycle operation to finish | LRO | high | V | #159 | A 202 is not done. Follow `Location` or `Operation-Location` to the end. |
| 115 | domain on powerplatform_environment should be optional | WRITE | low | C | #150 | Do not require a field the service can choose itself. |
| 129 | Handle errors returned by http responses so that they pass the error ... | ERROR | high | C | - | Show the service's error code and message, not only the HTTP status. |
| 136 | DLP Policies, simplify environment attributes | SOLCONN | low | C | #137 | - |
| 164 | Invalid aria attribute as aria-required="true" is defined for the par... | OOS | none | R | [not planned] | - |
| 191 | gorelease: darwin build failing | OOS | none | C | #192 | - |
| 206 | Stop powerplatform_environment from creation if domain is already taken | WRITE | high | V | #226 | Check the domain name first. The service otherwise creates the environment with a random one. |
| 214 | Fix the naming of Application Packages between Environment and Tenant | OOS | none | C | #223 | - |
| 216 | Documentation is not complete and missing links to official API docum... | OOS | none | C | #222 | - |
| 217 | Use MIT License for the provider repo | OOS | none | C | #218 | - |
| 247 | Dependabot configuration error | OOS | none | C | #296 | - |
| 252 | Change documentation of az login to use .default scope | AUTH | low | C | #253 | Ask for `<resource>/.default`. Document the exact scope for each host. |
| 274 | tfproviderlint is not updated with latest golang version causing Code... | OOS | none | C | #284 | - |
| 287 | powerplatform_environment_settings id changes on reapply | OOS | none | C | #292 | - |
| 288 | powerplatform_data_loss_prevention_policy (Resource) - Inversion betw... | SOLCONN | med | R | - | DLP group names map to API names in a way that is easy to invert. Test with a recorded policy. |
| 295 | powerplatform_billing_policy (Resource) - Provider produced inconsist... | LRO | med | R | - | A billing policy answers 'Provisioning' after create. Wait for a final state. |
| 304 | Convert all powerplatform references to power-platform wherever possible | OOS | none | C | #312 | - |
| 310 | Resource deletions outside terraform state should not end with an err... | GONE | high | C | #316 | A 404 on read of a known thing means it is gone. Report that, do not fail. |
| 314 | Fix broken links | OOS | none | C | #315 | - |
| 324 | Many to many relationship failure | WRITE | low | C | #323 | A Dataverse many-to-many link is its own call (`$ref`), not a column. |
| 332 | Error trying to import an existing DLP policy to a state file | OOS | none | C | #333 | - |
| 339 | Incorrect log output in provider.go for oidcRequestUrl and oidcReques... | OOS | none | C | #340 | - |
| 348 | powerplatform_solution unmarshall error when importing solution with ... | ERROR | high | V | #349 | StageSolution answers 200 with a failed status and a list of missing dependencies. Read the body. |
| 354 | powerplatform_solution environment variable empty value will be impor... | SOLCONN | high | V | #355 | An empty environment variable value is imported as a value. Leave the parameter out. |
| 363 | powerplatform_solution issues when upgrading solution | SOLCONN | med | C | #364 | An upgrade of a solution is a different operation from a first import. |
| 371 | Environments data source should not raise warnings for environments w... | ENVSHAPE | high | C | #374 | An environment may have no Dataverse. Then there is no instance address and no Dataverse scope. |
| 372 | Resource powerplatform_rest backend infrastructure changes are not tr... | OOS | none | R | - | - |
| 376 | Billing Policy Timeout needs to increase | LRO | med | C | #392 | Fixed short timeouts fail. Let the caller set the time limit. |
| 380 | resource_environment domain attribute produces "unexpected new value"... | OOS | none | R | - | - |
| 388 | Error: Location validation failed for powerplatform__environment | AUTH | high | R | - | A service principal that is not registered as an admin application gets 403 with a misleading message. |
| 397 | Can't create powerplatform_billing_policy (timeout) | LRO | med | R | - | Same as 376: three minutes was too short for a billing policy. |
| 413 | Provider is not handling multiple solution deletes as well as it should | RETRY | high | R | - | Dataverse runs one solution operation at a time and answers 503 with code 0x80071151 to the next. |
| 444 | Environment variable handling in provider config | AUTH | low | C | #446 | An environment variable that is set to "false" is not true. Parse the value. |
| 452 | powerplatform_environment creation returns before users have been gra... | CONSIST | high | V | #453, #458 | A new environment answers 401 or 403 for minutes while it gives the caller its roles. |
| 455 | Copilot Studio isn't deleted from environment but tfstate confirms it... | SOLCONN | med | R | [not planned] | A delete that the service refuses because of child records must not be reported as done. |
| 462 | TestAccEnvironmentsDataSource_Basic Acceptance Test Failed | OOS | none | C | #463 | - |
| 468 | Changing Environment type from "Sandbox" to "Production" creates a ne... | WRITE | low | C | #469 | Changing the environment type is its own call (`modifySku`), not delete and create. |
| 474 | powerplatform_data_record invalid character '<' looking for beginning... | ERROR | high | C | #484 | A body may be HTML or empty. Check the content type before decoding JSON. |
| 476 | powerplatform_rest has unexpected state when it doesn't have a create... | OOS | none | C | #477 | - |
| 482 | Acceptance tests that use azapi failing | OOS | none | C | #483 | - |
| 502 | powerplatform_environment - update domain issue | WRITE | med | C | #503 | A domain change is validated by a separate call first. |
| 505 | Error 409 Conflict - DomainNameAlreadyInUse- when using custom domain... | WRITE | high | R | - | 409 `DomainNameAlreadyInUse` arrived after the environment existed. Validate before create. |
| 518 | powerplatform_data_loss_prevention_policy produces errors, while succ... | SOLCONN | med | C | #524 | The DLP call can succeed and the read-back still differ. Compare what matters. |
| 548 | Error creating SBX and Prod environments: azure_region: was cty.Strin... | GEO | med | C | #550 | The service may place the environment in another Azure region than asked. Report what it chose. |
| 564 | powerplatform_environment_group_rule_set issue with sending ruleset | WRITE | med | C | #565 | A rule set is sent whole. Build the body from what the service returned. |
| 584 | Documentation uses "host header" term when it means "user-agent" | OOS | none | C | #585 | - |
| 588 | Renaming Power Platform Environment via Terraform Converts Unmanaged ... | WRITE | high | V | #595 | A PATCH of the display name with api-version 2022-05-01 made the environment Managed. |
| 591 | Resource powerplatform_copilot_studio_application_insights fails with... | AUTH | high | R | - | Some APIs refuse app-only tokens. Know this for each route. |
| 596 | Bug: Unit and Acceptance test verification for Managed Environments | OOS | none | C | #597 | - |
| 598 | Bug: Environment & Copilot acceptance test verification | OOS | none | C | #599 | - |
| 600 | Bug: powerplatfom_environment: billing_policy_id should be read-only;... | WRITE | med | R | [not planned] | Linking to a billing policy is its own API, not a field of the environment. |
| 601 | Bug: powerplatform_environment: environment_group_id should be read-o... | WRITE | med | R | [not planned] | Joining an environment group is its own API, not a field of the environment. |
| 603 | Bug: powerplatform_environment: billing_policy_id and environment_gro... | WRITE | med | V | #604 | The service uses the all-zero GUID for 'none'. Translate it at the edge. |
| 611 | Removing attribute should reset that attribute to default value | WRITE | low | C | #636 | Leaving a field out does not reset it. Say whether 'unset' means 'keep' or 'default'. |
| 614 | powerplatform_data_record HTTP 412 when creating app user | ERROR | high | V | #616 | 412 with code 0x80040237 means the record exists. Classify by code. |
| 615 | powerplatform_user: index out of range [0] with length 0 error | CONSIST | high | C | #622 | A user just added in Entra ID is not yet in Dataverse. An empty list is not an error to index. |
| 617 | Adding user to environment returns: "panic: runtime error: index out ... | CONSIST | high | R | - | Same as 615: the code took item 0 of an empty list and crashed. |
| 620 | panic.go:629: Error running post-test destroy, there may be dangling ... | LRO | high | V | #621 | A lifecycle operation can end 'Failed' for a passing reason. Retry is bounded. |
| 623 | Adding user to environment returns: "A record with matching key value... | ERROR | med | R | - | Same as 614, seen through the user resource. |
| 639 | Remove TestAccEnvironmentsResource_Create_Environment_No_Dataverse_Ad... | OOS | none | C | #640 | - |
| 647 | Only MarkdownDescription should be use to define attributes' document... | OOS | none | C | #650 | - |
| 651 | Error: Location validation failed for _environment | AUTH | med | C | #695 | Same as 388, from Azure DevOps federation. |
| 653 | Linter errors on main | OOS | none | C | #654 | - |
| 655 | Changie formatting error | OOS | none | C | #656 | - |
| 659 | In Azure AD , Power Platform API permission missing | AUTH | med | R | - | The 'Power Platform API' permission is absent from a tenant until its service principal is created. |
| 665 | Error: GitHub Actions using OIDC Client error when creating environme... | AUTH | high | V | #670 | Same as 388, from GitHub OIDC. The fix names the cause in the error. |
| 668 | powerplatform_analytics_data_export: wrong geo location when calling ... | GEO | med | C | #636 | Analytics hosts use their own region codes. Keep a table for each API. |
| 685 | case sensitivity issue when working with request/response headers | ERROR | med | C | #686 | Header names are case-insensitive. Never compare them as plain text. |
| 687 | Nil Slice Length Check in Validator | PANIC | low | C | #748 | - |
| 688 | Nil Pointer Dereference in Regex Validation | PANIC | low | C | #749 | - |
| 689 | Potential Nil Dereference in getAssertion Method | PANIC | low | R | - | - |
| 691 | Logic error in paths validation condition can cause panic in OtherFie... | PANIC | low | C | #720 | - |
| 692 | Fix TestAccEnvironmentsResource_Create_Environment_No_Dataverse_Add_D... | OOS | none | C | #693 | - |
| 698 | CalculateSHA256 should check if a file is a real file | OOS | none | C | #699 | - |
| 701 | Error: Client error when reading _security_roles | ERROR | med | C | #714 | 403 and 404 from the Dataverse Web API need their own messages. |
| 702 | retryAfter function does not correctly handle the Retry-After header'... | RETRY | high | V | #721 | `Retry-After` can be seconds or an HTTP date. Parse both. |
| 703 | StringSliceToSet Panics on Diagnostics Error | PANIC | low | C | #722 | - |
| 704 | Remove panic and improve Error Handling in ExecuteApiRequest Function | PANIC | low | C | #752 | - |
| 705 | Bug Report: Replace panic with Graceful Error Handling in models.go | PANIC | low | C | #723 | - |
| 706 | Improper Use of panic in dto.go | PANIC | low | C | #724 | - |
| 707 | apiResponse Could Be nil Without Proper Check | PANIC | low | C | #727 | - |
| 708 | Improve DeleteEnvironment Function Behavior: Handle 404 Responses and... | GONE | high | V | #751 | 404 on delete means already deleted. |
| 709 | resource_user.go Incorrect Error Message and Typo in Debug Log | OOS | none | C | #743 | - |
| 710 | Improper Error Handling by Not Wrapping Errors (err.Error() Usage) | ERROR | low | C | #744 | Keep the cause when wrapping an error. |
| 711 | Lack of Credential Reuse in GetTokenForScopes | AUTH | med | V | #1017 | Build the credential once and reuse it, or the token cache is never used. |
| 718 | Example Resource "powerplatform_enterprise_policy" dosen't work | OOS | none | R | - | - |
| 736 | Release binaries are stripped of debug symbols | OOS | none | C | #747 | - |
| 745 | error when creating enterprise policy | LRO | high | V | #746 | 409 while polling means another operation is running. Keep polling. |
| 800 | [Copilot] Direct Polling with Context-Insensitive Sleep Logic (Resour... | LRO | med | C | - | A wait must stop when the user interrupts. |
| 802 | [Copilot] Test Functions Lack Descriptive Failure Messages or Context | OOS | none | C | #803 | - |
| 804 | [Copilot] Merged Pointer Handling Issues | OOS | none | C | #805 | - |
| 806 | [Copilot] Error Handling Issues | ERROR | low | C | #807 | - |
| 808 | [Copilot] Error Handling Issues: Recursive Retry Loops and Diagnostic... | RETRY | med | C | #809 | Retry by a loop with a count, not by recursion without one. |
| 810 | [Copilot] Error Handling Issues: API Error Wrapping and Data Conversi... | ERROR | low | C | #811 | - |
| 812 | [Copilot] Error Handling Issues: Critical State Management and Retry ... | RETRY | med | C | #813 | Same as 808. |
| 814 | [Copilot] Missing Return After Error Handling Issues | ERROR | med | C | #827 | After reporting an error, stop. The code went on with an empty answer. |
| 815 | [Copilot] Nil Pointer Validation Issues | PANIC | low | C | #830 | - |
| 816 | [Copilot] Improper diagnostic usage | OOS | none | C | #832 | - |
| 817 | [Copilot] JSON Marshal/Unmarshal Issues | ERROR | low | C | #831 | - |
| 818 | [Copilot] Timeout and Polling Issues | LRO | high | C | #833 | Every poll loop needs a time limit. |
| 819 | [Copilot] Context and Defer Issues | OOS | none | R | - | - |
| 820 | [Copilot] Data Structure Improvments | OOS | none | C | #835 | - |
| 821 | [Copilot] Validation and Modifiers Issues | OOS | none | C | #836 | - |
| 822 | [Copilot] API Response Handling Issues | ERROR | low | R | - | - |
| 823 | [Copilot] Generic Error Messages and Formatting Issues | ERROR | low | C | #837 | - |
| 824 | [Copilot] Configuration and Constants Issues | OOS | none | C | #838 | - |
| 825 | [Copilot] Type Safety and Formatting Issues | OOS | none | C | #844 | - |
| 826 | [Copilot] Test and Mock Issues | OOS | none | C | #829 | - |
| 839 | [Copilot] API Response Type Assertion Safety Issues | PANIC | low | C | #845 | - |
| 840 | [Copilot] DTO and Data Conversion Type Safety Issues | PANIC | low | C | #846 | - |
| 841 | [Copilot] Provider Data Type Assertion Safety Issues | PANIC | low | C | #847 | - |
| 842 | [Copilot] Reflection and General Type Safety Issues | PANIC | low | C | #851 | - |
| 859 | powerplatform_user resource infinitely retries user add when user is ... | CONSIST | high | R | [open] | 'Not there yet' and 'never will be' need different handling. An unlicensed user was retried forever. |
| 870 | Catalog Settings enum validation incorrect | WRITE | low | C | #878 | An enumeration value copied from the portal was not the value the API takes. |
| 895 | 400 Bad Request (UsedByInvalidInRequest) on terraform apply for the c... | ERROR | med | R | - | A 400 with `UsedByInvalidInRequest` came from a field that only some environment types accept. |
| 931 | Enabling environment group causes error on powerplatform_managed_envi... | WRITE | med | C | #961 | An environment in a group refuses changes to managed settings. Check before sending. |
| 943 | powerplatform_data_loss_prevention_policy returns error with custom c... | SOLCONN | med | C | #947 | Custom connector URL patterns come back in another order and form than sent. |
| 967 | Encryption enterprise policy consistently times out before encryption... | LRO | high | R | - | An enterprise policy link ran past 20 minutes. Running again started the whole process again. |
| 969 | Tenant Capacity still in preview and only supports user auth | AUTH | high | C | #984 | The tenant capacity API is preview and takes delegated tokens only. |
| 1000 | The request content was invalid and could not be deserialized: │ 'Cou... | ERROR | high | C | #1007 | Microsoft removed a field. The old body then failed with 400 `InvalidRequestContent`. |
| 1006 | powerplatform_environment: 404 on Read should be treated as deleted r... | GONE | high | C | #1011 | Same as 310, for environments. |
| 1031 | Environment domain - Provider produced inconsistent result after apply | WRITE | med | C | #1043 | The service lower-cases the domain. Compare without case, or refuse upper case. |
| 1058 | cloud = "dod" does not use Azure Government endpoints for authenticat... | GEO | high | V | - | Each cloud has its own sign-in host, API hosts and scopes. `dod` used the public ones and got 401. |
| 1066 | Import of Managed Environment fails | OOS | none | C | #1073 | - |
| 1102 | powerplatform_environment delete fails after environment is already g... | GONE | high | V | #1124 | Same as 708. The 404 from BAP was shown as a failure. |
| 1112 | Crash when importing powerplatform_environment_group_rule_set | PANIC | low | C | #1125 | - |
| 1113 | Bug: powerplatform_environment_settings throws 0x190 IPFirewall error... | WRITE | high | C | #1269 | Empty objects for premium features were sent and refused (0x190) on a standard environment. |
| 1121 | Importing an existing powerplatform_user resource fails even when usi... | OOS | none | R | [open] | - |
| 1122 | Managed environment import fails | OOS | none | C | #1126 | - |
| 1129 | powerplatform_user refresh fails when the parent environment has been... | GONE | med | C | #1131 | When the parent environment is gone, the child is gone too. |
| 1130 | Updating powerplatform_environment does not persist dataverse.securit... | WRITE | high | C | #1132 | An update that leaves a field out of the body cleared the security group. |
| 1138 | Bug: powerplatform_solution.settings_file_checksum causes inconsisten... | OOS | none | C | #1140 | - |
| 1139 | Bug: powerplatform_connection.connection_parameters state is persiste... | SOLCONN | high | C | #1141 | The connection API does not return secrets and changes parameters. Do not expect to read back what was sent. |
| 1165 | Child resources don't consistently handle deleted parent resources du... | GONE | med | C | #1173 | Same as 1129, for every child type. |
| 1193 | powerplatform_environment: allow_bing_search and allow_moving_data_ac... | CONSIST | high | C | #1230 | Two settings read back as the old value just after a write. Read again before reporting. |
| 1194 | Strange environment creation behavior from Azure Pipelines | CONSIST | med | R | - | Intermittent failures just after create from a pipeline. Not explained. |
| 1199 | powerplatform_environment returns dataverse null after create, causin... | CONSIST | high | V | #1231 | The environment came back without its Dataverse block just after create. Wait for it. |
| 1211 | Importing Exisiting Dataverse Record into terraform state fails with ... | ENVSHAPE | med | C | #1229 | The instance address was missing and the tool could not reach Dataverse. Say which step failed. |
| 1227 | powerplatform_environment creation fails with InvalidMacroRegion for ... | GEO | med | V | #1265 | A location from the locations list was refused with `InvalidMacroRegion`. Regions and macro regions differ. |
| 1240 | 409 treated as success in managed environment disable and enterprise ... | LRO | high | C | #1254 | A 409 was taken as success, so nothing was waited for and the change never happened. |
| 1242 | Rework environment_group_id in v5: use null, join and leave through t... | WRITE | med | R | [open] | Use the group join and leave APIs. The field on the environment has side effects. |
| 1246 | The shared api client has no retry limit | RETRY | high | V | #1291 | There was no retry limit. A 401 was retried for ever. |
| 1247 | Data source timeouts are documented but never enforced | LRO | med | C | #1287 | A documented time limit that the code never applied. |
| 1248 | doRequest silently drops a redirect error when the response body read... | RETRY | med | V | #1288 | A redirect error was dropped by a shadowed variable, and the redirect body was used as the answer. |
| 1249 | Deleting an application user can fail on the user's own usersettings row | CONSIST | med | R | [open] | Deleting an application user failed once on a row the service had just made (0x80048610). |
| 1281 | environment_group_rule_set: import fails with "MaximumShareLimit valu... | ERROR | med | C | #1282 | A rule set had no value where the code expected one. Missing parameters are normal. |
| 1285 | environment_group_rule_set: update removes rule set parameters not ma... | WRITE | high | C | #1286 | A PUT of the whole rule set removed parameters the tool did not know. |
| 1289 | powerplatform_environment: untouched attributes shown as (known after... | OOS | none | C | #1290 | - |
| 1326 | Importing powerplatform_connection panics and importing powerplatform... | SOLCONN | high | V | #1329 | A connection needs environment id, connector name and connection id. An empty id crashed the host builder. |
| 1327 | powerplatform_data_record: refresh fails instead of removing the reso... | GONE | high | C | #1330 | Same as 310, for Dataverse rows. |
| 1328 | docs: powerplatform_connection needs an authentication mode with dele... | AUTH | high | R | #1341 (open) [open] | The connectivity API needs delegated `Connectivity.*` scopes. The Azure CLI app has none and gets 403. |
| 1340 | In-place update of powerplatform_environment converts unmanaged envir... | WRITE | high | V | #1342 | Same as 588, five API changes later. Any in-place update made the environment Managed again. |
| 1352 | powerplatform_data_record resource is marked as "updated in-place" wh... | OOS | none | R | #1356 (open) [open] | - |
| 1353 | powerplatform_managed_solution lists connections even without connect... | AUTH | high | V | #1362 (open) [open] | Connections were listed even when the package had no connection references, so the 403 of 1328 hit everyone. |
| 1357 | use_oidc requires oidc_request_token and oidc_request_url even with o... | AUTH | low | R | #1368 (open) [open] | Validate sign-in settings for the method chosen, not for all methods. |
| 1358 | Allow Dataverse resources without the admin environments API (admin m... | AUTH | high | R | [open] | Finding the Dataverse address through the admin API makes every Dataverse command need tenant admin rights. |
| 1366 | powerplatform_data_record: map(string) columns fail validation and to... | OOS | none | R | #1367 (open) [open] | - |

## 4. What the provider settled on

These are facts read from current source. They are **Docs or Community grade evidence for a new client, not Observed**: each should be checked against a tenant before code depends on it.

### Hosts and scopes

- The token scope is derived from the request's host, from one table, and a host outside the table gets no token (`internal/api/client.go:371-398`). BAP (`api.bap.microsoft.com`) and Power Apps (`api.powerapps.com`) hosts both use the scope `https://service.powerapps.com/.default`. The Power Platform API (`api.powerplatform.com`) has its own. A Dataverse host uses `https://<that host>/.default`.
- The table has seven clouds: public, GCC, GCC High, DoD, China, and two more (`internal/constants/constants.go:25-135`). GCC signs in at the public authority `login.microsoftonline.com` but uses `.us` API hosts. That pairing is the kind of thing a guess gets wrong (1058).
- The table has **no Flow host**. A Power Automate client must add `api.flow.microsoft.com` and its sovereign forms from another source, and label them by evidence.
- The connectivity API lives on a host built from the environment id: the id without hyphens, with its last two characters split off as a label, then `.environment.` and the Power Platform API domain (`internal/helpers/uri.go:16-39`). There is a tenant form too. This report did not check that form against Microsoft's public reference.
- API versions are constants, and several differ for one host: BAP 2023-06-01 for most calls, 2021-04-01 for environment update and a few others, with 2022-05-01 avoided on purpose (`constants.go:314-324`, `api_environment.go:1036-1039`). Connectivity uses `api-version=1`. Dataverse is `v9.2`, except `RetrieveSolutionImportResult`, which is called on `v9.0` (`api_solution.go:335`).

### Retry and polling

- Retried statuses: 401, 408, 425, 429, 499 and the 5xx family, for every method (`client.go:53-63`). At most 10 retries; at most 5 for 401; a 401 from an organization created in this run may be retried for 10 minutes instead (`constants.go:229-265`).
- A request that was sent and then failed is marked as such (`internal/api/request_sent_error.go`), so a caller can tell "never left" from "may have arrived".
- Polling: the address in `Location` or `Operation-Location`; wait as `Retry-After` says; 409 means keep going; 5 failed polls in a row is the limit; each poll has 5 minutes (`lifecycle.go:78-150`, `constants.go:263-264`). When the wait ends early, the error carries the last state seen, and environment create uses it to report the id of an environment that may still appear (`api_environment.go:576-590`).
- Default time limits: 20 minutes for most resources, 60 for environment create (`constants.go:162-172`).

### Solution import

The sequence in `internal/services/managed_solution/api_managed_solution.go:124-226`:

1. `POST StageSolution` with the package in base64. Safe to repeat. The answer carries an upload id, the solution's unique name, missing dependencies and validation results.
2. `POST ImportSolutionAsync` (or the upgrade action) with the upload id, `PublishWorkflows: true`, and component parameters: one `connectionreference` entry (logical name, connection id, connector id) for each connection reference and one `environmentvariablevalue` entry for each variable. **Sent once, without retry** (line 181).
3. `GET asyncoperations(<id>)` until `completedon` is set.
4. `GET RetrieveSolutionImportResult(ImportJobId=…)` and require status `Passed`.
5. Read the solution by unique name.

Before step 2 the newer resource opens the package, lists its connection references, and refuses if one has no connection, if the connection does not exist, or if the connection belongs to another connector (`api_managed_solution.go:608-646`). That check is what turns "flows imported but switched off" into an error before anything is sent.

### Connections

- Create is `PUT …/connectivity/connectors/<connector>/connections/<id>` with an id the client makes up: a random GUID without hyphens (`internal/services/connection/api_connection.go:34-65`). For a new environment the call answers 404 `ServiceToServiceEnvironmentNotFound` for a while, and the provider repeats it for up to 10 minutes.
- Update is GET, change three fields, PUT the whole object back, with no version check (`api_connection.go:77-108`).
- Sharing is `POST …/modifyPermissions` with `put` and `delete` lists (`api_connection.go:182-220`, `316-345`). The Flow API uses the same pattern for flow owners.
- Every single-connection call adds `$filter=environment eq '<id>'` to the query. The source does not say why.

## 5. Latent hazards in current source

Each was seen in the clone. None was tested.

### Paging

1. **No list call follows a next link.** A search of `internal/` for `nextLink`, `skiptoken` and `continuationToken` finds nothing outside tests. Environments (`api_environment.go:1114-1132`), connections (`api_connection.go:136-158`) and solutions (`api_solution.go:116-155`) are each one GET. Whether those routes page is not known from this source; if they do, the lists are cut short without a word. No issue reports it, which may only mean that no tenant in the tracker was large enough.

### Reporting the truth

2. **A stale answer is checked in the older solution client.** `api_solution.go:221` sends `ImportSolutionAsync` and throws its response away, then lines 225-230 check `resp`, which still holds the answer to `StageSolution`. The poll loop does the same at 244-253. 403 and 404 are in the accepted list for both calls, so a refusal of the import passes unseen and the code goes on to poll `asyncoperations()` with an empty id. The newer client assigns the response correctly (`api_managed_solution.go:181`, `204`).
3. **A 404 from the polling address is `Succeeded` for every operation** (`lifecycle.go:125-130`), not only for deletes. A create whose job record expired, or a polling address the caller may not read, would be reported as done.
4. **The older client retries the import POST.** `api_solution.go:221` uses the retrying `Execute`; a 5xx after the service accepted the import starts a second one, which then meets the one-operation limit of 413.
5. **A response is used before its error is checked** at `internal/services/data_record/api_data_record.go:505-510`.

### Classifying by text

6. Decisions are made on English message text or on substrings of a raw body: "does not have permission to access the path" (`client.go:311-316`), "has not been assigned any roles" (`caller_roles.go:19-21`), `OperationNotStartable` in a 409 body (`api_environment.go:1004`), `ConnectionNotFound` in an error string (`api_connection.go:128`), `ServiceToServiceEnvironmentNotFound` (`api_connection.go:74`), and `"code":"0x80040237"` as literal text (`internal/services/publisher/resource_publisher.go:856`). Those that are error codes should be read from the parsed `error.code`. Those that are messages will fail in a tenant that answers in another language, if these services localise them; that is not known.
7. Continuous-access challenges are found by looking for `claims=` and `insufficient_claims` in the `WWW-Authenticate` header (`client.go:84`, `constants.go:335-336`). Parse the header instead.

### Writes

8. **Environment create is retried after a 500** when the body looks like a Graph error and an environment with the wanted domain cannot be found (`api_environment.go:631-654`). The code comment says the request is not idempotent. Without an explicit domain there is nothing to search for, and the code then refuses to retry, which is the right default.
9. **Connection create repeats a PUT for ten minutes** on one error code (`api_connection.go:50-64`). The id is made once, so the repeats target the same connection, which is what makes this safe. Keep that property.
10. **Connection update has no version check** (item above). Two writers lose each other's change.
11. **Sharing always says the principal is a `ServicePrincipal` and always asks the service to notify** (`api_connection.go:205-208`). A share for a user or group would need another value; the notify option sends mail.
12. **Environment delete sends an undocumented body**, code "7" with a free-text message (`api_environment.go:338-341`).

### Addresses and encoding

13. **OData filters are built from raw text in the older solution client**: `uniquename eq '%s'` at `api_solution.go:48`. The newer clients escape quotes (`api_managed_solution.go:802`, `internal/services/publisher/api_publisher.go:168`). A name with an apostrophe breaks the filter.
14. **The Dataverse host comes from an answer** (`InstanceURL`, `api_solution.go:405-414`) and then receives a token for itself. The scope function limits this to known Dataverse domains for the cloud, which is the needed guard. A new client must keep such a guard and test it.
15. **Every Dataverse call is preceded by a BAP admin GET** to find that host (issue 1358). It doubles the requests and widens the permission needed.

### Limits

16. The solution poll loops have no deadline of their own (`api_solution.go:242-268`, `api_managed_solution.go:202-225`). They end only when the surrounding Terraform operation is cancelled. A CLI has no such outer limit unless it makes one.
17. 401 is in the general retry list. With a token fetched on every request this only helps in the new-organization case; elsewhere it turns "you are not allowed" into a wait of up to five retries.

## 6. Highest-value rules

1. **Tell the three kinds of caller apart, for every route.** Delegated, app-only, and app-only registered as an admin management application are allowed different things, and the service's 403 does not say which is missing (388, 591, 651, 665, 969, 1328, 1353, 1358). Each route declares what it accepts; `doctor` checks the registration and the connectivity scopes; a 403 lists causes in order of likelihood. Use the client's own app registration, and make no call an operation does not need.
2. **An accepted write is a job, and a finished job is not yet a usable thing.** Follow the operation address to a final state with a deadline and an interrupt; treat 409 `OperationNotStartable` as busy and every other 409 as failure; never count 409 or a 404 on a non-delete as success; then read back and wait for the fields the next step needs (114, 745, 1240, 620, 967, 452, 1199, 1193). When time runs out, say the job is still running and how to look at it.
3. **Know what a write changes besides what was asked.** The api-version decided whether a rename made an environment Managed (588, 1340). A missing field cleared a security group (1130). A whole-set PUT removed rules made elsewhere (1285). An empty block was refused (1113). Pin the version for each route, send only what the user set, merge into a fresh read for whole-object writes, and compare untouched fields after.
4. **Retry is bounded, honours `Retry-After` in both forms, and never repeats a write that may have arrived.** No limit meant 401 for ever (1246). Solution operations are serial for each environment and say so with 503 and code 0x80071151 (413). The import POST is sent once; staging may be repeated.
5. **One table for clouds, hosts, scopes and API versions, and no token for a host outside it.** `dod` with public hosts got 401 (1058); Swiss analytics needed another region code (668); GCC signs in at the public authority. Addresses that come from an answer (operation address, Dataverse instance address) pass the same check before a token is attached.
6. **404 has two honest meanings and both are normal.** On read: missing or hidden, with its own exit code. On delete: already absent, which is success. When the parent is gone, say so (310, 708, 1006, 1102, 1129, 1165, 1327).
7. **Read the body before believing the status.** `StageSolution` fails with 200 (348). HTML arrives where JSON was expected (474). 412 with 0x80040237 means "exists" (614). Classify by code, show code, message and request id, and treat every list as possibly empty (615, 617).
8. **Bind connection references before import, and check them first.** Each reference needs a connection that exists and belongs to the same connector; empty environment variable values are left out (354, 1326, 1353). This is the step that decides whether imported flows can be turned on.
