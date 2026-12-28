# Bug and regression lessons from the flow, pa and pp commands of pnp/cli-microsoft365

Source: the 36 bug-labelled issues in `research/issues/m365-bugs-flow.jsonl`, 23 further issues found by searching the upstream tracker, the clone `research/cli-microsoft365` at commit e824287b9 (2026-12-23, `v12.1.0-17`, v12.2.0 in progress), and issue comment threads.

The companion report on the same project's SharePoint, sign-in and transport defects is `docs/research/cli-microsoft365-bugs.md` in the `ms-sharepoint-cli` repository. Its findings on the shared layers (option parser, HTTP client, token cache, output) apply here too and are not repeated.

## 0. Method and limits

- All 36 issue bodies in the file were read in condensed form: template sections (versions, OS, shell, doctor output) were dropped, lines were cut at 300 characters and long bodies were cut in the middle.
- The file was built by a keyword search over bug-labelled issues. To find what that missed, the upstream tracker was searched without the label for 20 flow, pa and pp terms (`gh issue list --state all --search`, 100 results each, 346 distinct issues). Titles were read for all of them. 23 that report a defect or a limit a user ran into were added, so this report covers **59 issues**. Most of the 23 carry labels such as `question`, `enhancement`, `by design` or `not supported`, which is why the first search missed them. New-command requests and refactoring issues were not added.
- Comment threads were read (comments cut at about 380 characters) for 18 of the 36 and for all 23 added issues.
- 58 of the 59 are closed. 7695 is open.
- Fix commits were found by searching commit messages for `#N`. 27 of the 59 have no commit that mentions them. For two of those (3393, 4489) the fixing commit was found by date and file instead.
- Diffs were read without test files and cut to the first 40 changed lines per commit.
- Sections 4 and 5 come from reading current source: every file under `src/m365/flow/commands`, the three base classes, `src/utils/powerPlatform.ts`, `src/utils/odata.ts`, `src/request.ts`, the resource and cloud tables in `src/Auth.ts`, and the export, remove and list commands under `src/m365/pa` and `src/m365/pp`. The other pa and pp commands were only searched for patterns.
- Nothing was run against a live tenant and no repository code was executed. Statements about what the service returns are taken from issue reports or from comments in the source, and say so.
- Evidence codes in the tables:
  - **V**: root cause seen in the fix diff or in current source.
  - **C**: a commit references the issue, but this report relies on the issue text and commit title, not on a root cause checked in the diff.
  - **R**: inferred from the report or its comments only.

## 1. Counts per class

Each issue has exactly one primary class, chosen by the cause of the defect and not by the command it appeared in. Where two classes fit, the one that gives the more useful rule for a new CLI was chosen, so the counts are a judgement and not a measurement. HOST and SERVICE overlap most: HOST is used where the CLI sent a request to the wrong place or with the wrong token, SERVICE where Microsoft withdrew an endpoint that had been correct.

| Class | Meaning | Issues | High relevance |
|---|---|---|---|
| HOST | Wrong host or token audience for the operation | 9 | 9 |
| LISTING | Incomplete listing: paging, merged lists, timeouts | 7 | 5 |
| SERVICE | Endpoint withdrawn or changed by Microsoft | 5 | 5 |
| CLOUD | National clouds | 5 | 3 |
| OUTPUT | Output shape depends on mode, or nothing is printed | 5 | 1 |
| DOCS | Docs and sample scripts | 5 | 0 |
| ADMIN | What `--asAdmin` and ownership allow | 4 | 4 |
| APPONLY | App-only tokens are not accepted | 3 | 3 |
| SOLUTION | Solution-aware flows use other ids and another API | 3 | 3 |
| EXPORT | What an export package contains | 3 | 2 |
| SHAPE | Response shape assumptions | 2 | 2 |
| EXIT | Missing or misleading errors | 2 | 2 |
| ESC | Encoding and file names | 2 | 0 |
| TYPE | Absent values and id validation | 2 | 1 |
| AUTH | Sign-in | 1 | 0 |
| OOS | Not about Power Platform; out of scope | 1 | 0 |
| **Total** | | **59** | **40** |

Relevance: high 40, med 9, low 9, none 1. Evidence: V 28, C 12, R 19.

No issue in the set was about throttling, about a lost update, or about a long-running operation that was polled wrongly. The findings on those in section 5 come from reading the source.

## 2. Instructive issues per class

### HOST: which host, which audience
| Issue | Symptom | Root cause | Fix | Ev. | Rule or test for the new CLI |
|---|---|---|---|---|---|
| 1051 | Zip export fails with AADSTS65001 | The download address is a storage address with its own signature. The CLI asked Entra for a token for the storage host | 5afca28d0 (no token for that request) | V | A download address from an answer gets no token. Check that its host is one the cloud profile allows |
| 1114 | Admin flow list fails with AADSTS500011 on the second page | `nextLink` named a regional host with a port (`emea.api.flow.microsoft.com:11777`). The token is chosen from the request host, so a token was requested for a host that is no resource | ddff03210 (rewrite the host of `nextLink`) | V | A paging link must stay on the host and collection of the first request. The route decides the token, never the link |
| 2091, 2398 | Zip export 403 "client certificate is not allowed"; three months later json export fails with "host name `api.bap.microsoft.com` is not allowed for provider `Microsoft.ProcessSimple`" | The package calls had to move from ARM to the BAP host. The fix moved every call in the command, including the Flow ones, which the BAP host refuses | 3e6300b29, then 5711f5006 | V | One table: resource provider to host to audience. `Microsoft.BusinessAppPlatform` and `Microsoft.ProcessSimple` are different rows. Test each route's host |
| 2923, 3393 | Zip export 403, later 504, on `exportPackage` | 5711f5006 changed both arms of one expression, so `exportPackage` went back to ARM. That worked until about the end of 2021 | 7075cc060 | V | No address built by a conditional inside a template. One route, one constant. A route test per format |
| 2573 | "Token obtained from wrong audience" on zip export, json export works | Two hosts with two audiences in one command. The reporter was unblocked by registering the app with Power Platform, per the maintainers | none | R | `doctor` checks each audience the commands need and names the one that fails |
| 4489 | `pa app list` fails with wrong audience | Power Apps hosts stopped accepting an ARM token and wanted `https://service.powerapps.com/` | 140530d19 (v6.4.0) | V for the change; the reporter did not confirm | Audience is data in the route table, with the date and source of the last check |
| 5374 | `pa app export` fails with AADSTS500011 for `europe.api.bap.microsoft.com` | The `Location` of the export job is on a regional host. The audience lookup knew only the global host | bfd472389 (suffix match) | V | Poll addresses come from answers. Accept them only if they match a known host pattern, and take the audience from the pattern |

### SERVICE: endpoints withdrawn by Microsoft
| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 3207 | "The operation 'read' on resource type 'environments' is disallowed" on most pa commands | Power Apps calls through ARM were refused. Broken for three months before it was fixed | cbe187fae (move to `api.powerapps.com`) | V | Live canary per host. Keep request ids in errors |
| 5715, 6297 | "Calling Power Automate through ARM is no longer supported", error code `ArmEndpointDeprecatedForNewClients` | Withdrawn tenant by tenant; maintainers could not reproduce it. The first fix missed the two ARM addresses written out in `flow export`, found nine months later | 9860c955c (v7.3.0), acdf6e318 (v9.1.0) | V | No host literal outside the route table; a test greps for them |
| 6096, 6108 | "The List Flows as Admin API is no longer supported" | Admin list v1 withdrawn region by region in mid 2024. v2 returns another shape, so the fix was a breaking release (v8) | 0e51c6aaf | V | Model the v2 shape only. Keep the raw answer available in `--json` so a shape change is visible |

Every withdrawal reached some tenants months before others. A defect report that the maintainer cannot reproduce is normal for this service.

### LISTING: incomplete results
| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 776, 2458, 3802, 3803 | 2 flows of many; 50 runs of 122; first page of solutions and tables | First page only. Fixed command by command from 2019 to 2022 | 86d73a257, 2a3511e2b, c14344a03, 6ec105730 | V | One paging function used by every list route. A list that stops early exits 4 and says so |
| 5697 | Admin list of an environment with thousands of flows: gateway timeout | No page size sent. The reporter found that 250 per page with `nextLink` works | none | R | Send an explicit page size. On a gateway timeout say that the page size can be lowered |
| 5981 | Admin list returns 5 flows, the admin centre shows many more | Not established. Closed as stale | none | R | Print the number of pages and items in `--verbose`, so a short list can be reported with facts |
| 6171 | `--sharingStatus all` returns only shared flows | The second list overwrote the first. Introduced by the host move 9860c955c | 8dde736de | V | A merged list is built by one function that takes every part. Test: both parts non-empty, result is the union without duplicates |

### ADMIN: what the admin scope and ownership allow
| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 2449, 2582 | A global admin can export 13 of 45 flows; the rest fail with `ConnectionAuthorizationFailed` | Export needs ownership of the flow and access to its connections. There is no admin form of the export call | 55a5e6d64 (docs and sample only) | R | Each route states whether it has an admin form. On `ConnectionAuthorizationFailed` say "you are not an owner of this flow", not a permission riddle |
| 3709 | An admin cannot list the runs of another user's flow | The call had no admin form in the CLI. Maintainers found that run list has one and run get, cancel and resubmit do not | 4da3f6a25 | V | Same table. Do not offer `--as-admin` where the service has no admin route |
| 5373 | The owner of a flow cannot be changed | The permissions call accepts `CanView` and `CanEdit` only. For a solution flow the owner is a Dataverse user id, not an Entra id | none (by design) | R | Call the command what it does (co-owners). Show the `Owner` row as read-only |

### APPONLY
| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 1048, 3894 | "The x-ms-client-scope header must not be null or empty" | An app-only token was sent to the Flow API, which this CLI's commands reach with delegated tokens only | b7d6047b6 (refuse before the call) | C; V in current source | Each command declares the token kind it needs. Check the token that will be sent, before sending |
| 6075 | After that fix: "This command does not support application-only permissions" on `pp managementapp list` | Same limit, now stated. Reported as a regression because the call had seemed to work | none (by design) | R | Say which sign-in to use instead, and link to the service principal route if one exists |

### CLOUD
| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 6093 | GCC: "Request for GCC tenant is not applicable in the current unitedstates cloud" on flow list; `--cloud USGov` cannot sign in | GCC signs in at the public endpoints but uses its own service hosts. The cloud table treated GCC as GCC High | 721133982 | V | Sign-in authority and service hosts are separate columns of the cloud profile |
| 2795, 5410 | GCC: "You are not permitted to make flows in this environment" | A public host was called for a GCC tenant. The service answered with a permissions message | none | R | When the tenant's cloud and the profile disagree, say so. Never pass that message on alone |
| 4746, 5722 | Power Platform commands refuse every cloud but public | Hosts and API versions for the other clouds were never confirmed, for lack of a tenant to test on. Closed as stale in 2026 | none | V in source | Mark each cloud row Observed or Docs. An unverified cloud works behind an explicit flag and says it is unverified |

### SOLUTION, SHAPE: two kinds of flow
| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 2585, 5058 | Flows that live in a solution are missing from the list | The list call leaves them out unless `include=includeSolutionCloudFlows` is sent | ccc3e9626 | V | Say in the output whether solution flows were included. Decide the default once and document it |
| 7695 (open) | `flow run list` rejects or does not find a solution flow by the id the portal shows | A solution flow has several ids: the flow name, the Dataverse `workflowid` and `workflowidunique`. Which one each call wants is not documented | none | R | A `FlowRef` type that records which id it holds. `flow get` prints all of them |
| 5372 | `flow owner list` omits a service principal that owns the flow | The permissions call did not return it, per the reporter's debug output. For solution flows ownership is in Dataverse | none | R | Say which store the owners came from |
| 2984 | `flow get --asAdmin` crashes on `triggers` | The admin answer has `definitionSummary` but no `definition` | ca4e85232 | V | Admin and maker answers are different types. Fixture for each |

### EXPORT
| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 1845 | Exported zip cannot be imported: "Unsupported creation type" | The package request must carry `suggestedCreationType` for each resource; the listing call does not supply it | b01f1ca9d | V | Golden test of the export request body. Import the exported package in the live checks |
| 6418 | The json export contains a value that looks like a token | `--format json` is another call (`exportToARMTemplate`) and returns an ARM template, not the package content. Maintainers concluded the value is a placeholder | 837dcc99a (docs) | C | Name the formats by what they are. Scan exported files for JWT-shaped values and warn |
| 6575 | `pa app export` omits the flows embedded in the app | The request lists only the app as an included resource | none | R | Print what the package contains and what it leaves out |

### OUTPUT, EXIT, TYPE, ESC
| Issue | Symptom | Root cause | Fix | Ev. | Rule or test |
|---|---|---|---|---|---|
| 5583 | `flow environment list` prints nothing in JSON mode | The print call sat inside a branch for text mode | 439b98899 | V | One renderer. Output mode never changes control flow |
| 5646, 5741 | Empty lists print nothing | "No items" was a verbose message | ef86f1410 | C | `[]` for an empty list |
| 4444, 6089 | `displayName`, `startTime` and `status` appear twice | Nested values were copied to the top level so that text columns work | 1fe1a57fe, 0e51c6aaf | C, V | Columns are a view; JSON is the data. Current source still copies in text mode (section 5) |
| 5728 | `pa app get` by name finds nothing and exits 0 silently | Not found was a verbose message | fb36db8d6 | C | Not found is an error with its own exit code |
| 4165 | "You are not permitted to make flows in this environment" | A wrong environment name. The same message appears for the wrong cloud (2795) | none | R | Resolve the environment first, and report "environment not found" from that step |
| 6215 | `pa app export` fails with "Cannot read properties of undefined (reading 'replace')" after the export succeeded | An optional option was used as if required when naming the file | 5eec616c9 | V | `Option` types. Decide the output path before the first request |
| 7678 | Valid Microsoft ids rejected as "UUID invalid" | The validation library began to enforce RFC variant bits, which Microsoft ids do not always have | current source uses a permissive check | V in source | Parse ids as 8-4-4-4-12 hex, nothing stricter. An environment name is not a GUID at all (`Default-<guid>`) |
| 3404 | Json export crashes on Windows for a flow named `Button -> ...` | The display name was used as the file name | 9b4a5fa3d | V | File names come from the id unless the user gives a path. Sanitise on every platform, the same way |
| 4011 | Names with `'` fail in filters | Percent encoding without quote doubling in many commands | fa07e1a3b | C | `ODataLiteral` type. The same commit caused wrong file names in SharePoint for four years, because it also touched path segments |

## 3. Appendix: all 59 issues

Relevance is for a Power Automate CLI. `+` marks the 23 issues that are not in `research/issues/m365-bugs-flow.jsonl`.

| Issue | Title | Class | Relevance | Ev. | Lesson |
|---|---|---|---|---|---|
| 776 | List all Flows in environment does not return all Flows | LISTING | high | V | First page only; one paging function for every list. |
| 1048 + | flow list throws "x-ms-client-scope header must not be null or empty" | APPONLY | high | R | App-only token sent to a delegated-only API; refuse before the call. |
| 1051 | flow export throws "administrator has not consented" | HOST | high | V | Token requested for a storage download host; signed download addresses get no token. |
| 1114 | Retrieving Flows as admin in debug mode fails with AAD error | HOST | high | V | `nextLink` pointed at a regional host and port; pin paging to the first request's host. |
| 1845 | export flow without suggestedCreationType in manifest.json | EXPORT | high | V | Package request lacked a required field, so the zip could not be imported; golden request body. |
| 2091 | 403 forbidden on Flow Export | HOST | high | V | Package calls had to move from ARM to the BAP host; host per resource provider. |
| 2398 | "host name api.bap.microsoft.com is not allowed for provider Microsoft.ProcessSimple" | HOST | high | V | The previous fix moved the Flow calls too; regression. |
| 2449 | Unable to export flow with a GA account | ADMIN | high | R | Export needs ownership and connection access; there is no admin export. |
| 2458 | flow run list returns not all runs | LISTING | high | V | 50 runs of 122; same paging defect two years after 776. |
| 2491 + | Docs: add CLI equivalent for Remove-PowerApp | DOCS | low | C | Docs table entry missing. |
| 2573 | Token obtained from wrong audience, flow export | HOST | high | R | Two audiences in one command; `doctor` tests each audience. |
| 2582 + | flow export permissions error and unhandled rejections | ADMIN | high | R | Same as 2449; closed unfixed after four and a half years. |
| 2585 + | Include flows from solutions in flow list | SOLUTION | high | R | Solution flows missing from the list; later fixed by 5058. |
| 2795 + | M365 cmdlets do not work for GCC? | CLOUD | med | R | Public host used for a GCC tenant gives a permissions message. |
| 2805 | Sample script to export all flows is not working | DOCS | low | C | Sample passed a JSON array as an environment name; test shipped samples. |
| 2923 | 403 Forbidden on Flow Export as ZIP | HOST | high | V | `exportPackage` was still sent to ARM; fixed by the commit for 3393. |
| 2984 | flow get returns "Cannot read properties" | SHAPE | high | V | Admin answer lacks `definition`; separate types per scope. |
| 3207 | "The operation 'read' on resource type 'XXX' is disallowed" | SERVICE | high | V | Power Apps through ARM refused; broken three months. |
| 3393 | Gateway timeout on flow export | HOST | high | V | `exportPackage` through ARM timed out every time; moved to the BAP host. |
| 3404 | Exporting a flow with reserved character '>' throws | ESC | med | V | Display name used as file name; sanitise or use the id. |
| 3709 | Admin cannot get the run history of another user's flow | ADMIN | high | V | Run list has an admin route; run get, cancel and resubmit do not. |
| 3802 | Fix retrieving all pages for pp solution list | LISTING | med | V | Dataverse list without paging. |
| 3803 | Fix pagination for pp dataverse table list | LISTING | med | V | Same. |
| 3815 | Wrong formatting for options in docs for pp commands | DOCS | low | C | Docs formatting. |
| 3890 | Incomplete description for pp card get | DOCS | low | C | Docs text. |
| 3894 + | flow list throws "x-ms-client-scope header must not be null or empty" | APPONLY | high | C | Same as 1048, three years later; led to the token-kind check. |
| 4011 + | Make use of formatting.encodeQueryParameter | ESC | low | C | Quote doubling missing in filters, including two in the Power Platform helper. |
| 4165 + | flow list: "You are not permitted to make flows in this environment" | EXIT | high | R | Wrong environment name gave a permissions message; resolve the environment first. |
| 4438 | Sample script for flow runs has outdated option names | DOCS | low | C | Options renamed in v6, samples not; parse samples in tests. |
| 4444 + | Update response of flow run list | OUTPUT | med | C | Values copied to the top level for text columns; do not change JSON for the sake of columns. |
| 4489 | pa app list fails with wrong audience | HOST | high | V | Power Apps hosts began to require `https://service.powerapps.com/`. |
| 4746 + | Add support for non-public clouds for Power Platform commands | CLOUD | high | R | Never done; hosts and API versions per cloud unconfirmed. |
| 5058 + | flow list does not return flows which are part of a solution | SOLUTION | high | V | Needs `include=includeSolutionCloudFlows`. |
| 5372 + | flow owner list does not return service principals | SHAPE | high | R | Permissions call omits some owners; solution flows keep the owner in Dataverse. |
| 5373 | Change real owner of flow not possible | ADMIN | high | R | Only `CanView` and `CanEdit` can be set; name the command accordingly. |
| 5374 | Unable to export the specified Power App | HOST | high | V | Job `Location` on a regional host; match known host patterns for audience. |
| 5410 + | Unable to run against Power Automate in GCC as Global Admin | CLOUD | med | R | Same as 2795. |
| 5583 | flow environment list does not output anything | OUTPUT | high | V | Print call inside a text-mode branch. |
| 5646 + | Ensure that environment list commands always give an output | OUTPUT | med | C | Empty list must print `[]`. |
| 5697 | flow list times out on big environments | LISTING | high | R | No page size on the admin list; gateway timeout with thousands of flows. |
| 5715 | "Calling Power Automate through ARM is no longer supported" | SERVICE | high | V | ARM route withdrawn tenant by tenant; moved to `api.flow.microsoft.com`. |
| 5722 + | Check or fix cloud support for the Power Automate commands | CLOUD | high | R | The new host was never checked for other clouds; closed as stale. |
| 5728 + | pa app get: throw an error when the app is not found | EXIT | high | C | Not found exited 0 without output. |
| 5741 + | Ensure pa app list always outputs a result | OUTPUT | low | C | Same as 5646. |
| 5981 | flow list --asAdmin does not return all flows | LISTING | high | R | 5 flows of many, cause never found; make page and item counts visible. |
| 6075 + | "This command does not support application-only permissions" | APPONLY | high | R | The limit, once stated, was reported as a regression; say what to use instead. |
| 6089 + | Remove duplicate property for flow list | OUTPUT | low | V | Duplicate `displayName`. |
| 6093 | login --cloud USGov is forcing UsGovHigh logins | CLOUD | high | V | GCC uses public sign-in and its own service hosts. |
| 6096 | "The List Flows as Admin API is no longer supported" | SERVICE | high | V | Admin list v1 withdrawn; v2 has another shape. |
| 6108 + | Update endpoint flow list to V2 | SERVICE | high | V | Same change, raised from the announcement. |
| 6171 | flow list --sharingStatus all not working correctly | LISTING | high | V | Second list overwrote the first; regression from the host move. |
| 6215 | pa app export fails: reading 'replace' of undefined | TYPE | med | V | Optional option used as required after the work was done. |
| 6297 | "Calling Power Automate through ARM is no longer supported" on flow export | SERVICE | high | V | Two ARM literals missed by the fix for 5715. |
| 6418 + | flow export -f json includes a connector token (JWT) | EXPORT | high | C | Json export is an ARM template with token-shaped placeholders; docs only. |
| 6575 | pa app export does not export embedded flows | EXPORT | med | R | Only the app is listed as an included resource; closed as stale. |
| 6582 | Federated username and password login fails | AUTH | low | R | Password sign-in for a federated user; do not offer that sign-in. |
| 6805 | Cannot update a library's version setting through REST | OOS | none | R | SharePoint REST question; Power Automate was only the caller. |
| 7678 + | Replace z.uuid() with z.guid() | TYPE | high | V | Strict RFC validation rejects Microsoft ids. |
| 7695 + (open) | flow run list help enhancement | SOLUTION | high | R | Solution flows need another id than the portal shows. |

## 4. Regressions and API moves

### Where each call has been sent
The route for one operation changed up to four times in seven years. Dates are commit dates.

| Operation | 2019 | 2021-01 | 2021-04 | 2022-06/07 | 2023-02 | 2023-12 | 2024-07/09 |
|---|---|---|---|---|---|---|---|
| Flow list, get, runs (`Microsoft.ProcessSimple`) | ARM | BAP host for export's calls (wrong, 2398) | ARM | | | `api.flow.microsoft.com` with an ARM token | admin list uses `/v2/`; last ARM literals removed |
| Package list and export (`Microsoft.BusinessAppPlatform`) | ARM | BAP host | `exportPackage` back to ARM (2923, 3393) | BAP host | token audience `service.powerapps.com` | | |
| Power Apps (`Microsoft.PowerApps`) | ARM | | | `api.powerapps.com` | token audience `service.powerapps.com` | | |

Two things in this table should be recorded as Assumptions until seen on a live tenant: that `api.flow.microsoft.com` accepts a token whose audience is `https://management.azure.com/` (`src/Auth.ts:893-895`, the fix for 5715, confirmed by reporters in December 2023), and that the BAP and Power Apps hosts want `https://service.powerapps.com/`.

### Regressions
| Introduced by | Effect | Corrected |
|---|---|---|
| 3e6300b29 (v3.5.0), fix for 2091 | 2398: Flow calls sent to the BAP host | 5711f5006 (v3.9.0) |
| 5711f5006 (v3.9.0), fix for 2398 | 2923, 3393: `exportPackage` back on ARM | 7075cc060 (v5.4.0) |
| 9860c955c (v7.3.0), fix for 5715 | 6171: `--sharingStatus all` lost half its result | 8dde736de |
| 9860c955c (v7.3.0), incomplete | 6297: json export still on ARM | acdf6e318 (v9.1.0) |
| Move from `request` to axios, about v3.2 | `flow remove` no longer detects a missing flow (section 5, item 7) | not corrected |
| 59532f0b2 (v7.5.0), removal of the old list base class | The `nextLink` host rewrite from 1114 was dropped (section 5, item 1) | not corrected; no report found |
| b7d6047b6 (v7.9.0), token-kind check | 6075: reported as a regression, by design | none |
| Validation library update | 7678: Microsoft ids rejected | permissive check |

Pattern: three of the seven host fixes (3e6300b29, 5711f5006, 9860c955c) broke or missed something else in the same command, because the address of each request was written out in the command and the fix was a text replacement. The route table that `ms-sharepoint-cli` already has is the right answer; it must hold the audience too.

### Breaking changes
| Version | Change relevant to flows |
|---|---|
| v6 | `environment` became `environmentName`, `flow` became `flowName`; samples broke (4438) |
| v7 | Duplicate top-level properties removed from JSON (4444); short option for `asAdmin` removed |
| v8 | Released early for one fix: admin flow list v2, with a new output shape (6096) |
| v9 | Lists print `[]` when empty (6288) |

## 5. Latent hazards in current source

Read in the clone at e824287b9. No live test was done. "No issue found" means none turned up in the searches of section 0.

### Paging
1. `src/utils/odata.ts:40-42`: the next page is requested from whatever address `nextLink` holds. `src/request.ts:172-174` then takes the token audience from that address. The rewrite added for 1114 is gone. If the service again names a regional host, every admin list fails on page two; if an answer ever named a host that is a valid resource, a token would be sent there. No issue found. Whether `api.flow.microsoft.com` returns such links today was not tested.
2. `src/utils/odata.ts:27-46`: recursion with no page limit, no item limit and no check that a link repeats. Everything is held in memory before the first line is printed. An interrupted list prints nothing.
3. `src/m365/flow/commands/flow-list.ts:111-116`: the admin list uses `/scopes/admin/environments/{env}/v2/flows`, the maker list `/environments/{env}/flows`. No `$top` is sent on either (5697). `asAdmin` with `withSolutions` adds `include=includeSolutionCloudFlows` to the v2 address; whether v2 honours it is not known.
4. `src/m365/flow/commands/flow-list.ts:78-84,92-94`: `all` is two complete listings joined and then de-duplicated by `id`, a quadratic pass. The two listings are not a snapshot.
5. Not paged at all: `src/m365/pp/commands/environment/environment-list.ts:58`, `src/m365/pa/commands/environment/environment-list.ts:41`, `src/m365/pp/commands/gateway/gateway-list.ts:41`. Name lookups read one page and filter: `src/utils/powerPlatform.ts:119,145,174`.
6. `src/m365/flow/commands/recyclebinitem/recyclebinitem-list.ts:43-44`: lists every flow in the environment with `include=softDeletedFlows` and filters for `state === 'Deleted'` on the client.

### Reporting the truth
7. `src/m365/flow/commands/flow-remove.ts:57`: the check for "no such flow" reads `rawRes.statusCode`. The HTTP client's answer has `status`, so the branch cannot run, and the tests pass only because they stub an object with `statusCode`. By the comment above it, the service answers 204 when the flow does not exist. If that is still so, removing a flow that is not there reports success. No issue found.
8. `src/m365/pa/commands/app/app-remove.ts:77`: every 403 is reported as "App does not exist".
9. `src/m365/flow/commands/flow-export.ts:150-156`: the answer of `exportPackage` is read as `res.packageLink.value` with no look at a status or an error list. A failed or still running export ends in a JavaScript type error. Compare `src/m365/pa/commands/app/app-export.ts:170-184`, which polls the `Location`, but stops only on a status other than `Running`, has no deadline, and on `Failed` goes on to request an undefined address.
10. `src/m365/flow/commands/flow-export.ts:106-108`: only the first entry of `errors` is reported, as a bare string.
11. `src/Command.ts:412-456`: one function turns every error shape into a message string. Status, error code and request id are lost before the command sees them, so no command can branch on a code. `src/utils/powerPlatform.ts:59-60,77-78` turn any failure, including 401, 403 and 429, into "could not be retrieved" or "does not exist".
12. `src/m365/flow/commands/flow-enable.ts:49`, `flow-disable.ts:49`, `owner-ensure.ts:111`, `owner-remove.ts:98`, `recyclebinitem-restore.ts:47`, `run-cancel.ts:52`, `run-resubmit.ts:59`: a 2xx ends the command. Nothing is read back and nothing is printed, so a script cannot tell what state the flow is in.

### The export sequence
13. Zip export is three requests on two hosts (`flow-export.ts:91,117,171`): list package resources, export package, download. The second answer is assumed to be final (item 9). The download address carries a signature and is written to the debug log by `src/request.ts:32-37`; the reporter of 6215 recovered files by copying it from there.
14. `flow-export.ts:187-189`: the default path is `./<name from the service>`, and an existing file is overwritten without a question. For json the name is the flow's display name, so two flows with one name overwrite each other in a loop. The whole file is held in memory.
15. `flow-export.ts:116,170`: json export is a GET of the flow, used only for its display name, and then a POST to `exportToARMTemplate`. The two formats share an option and nothing else (6418).
16. `flow-export.ts:127-134`: every resource other than the flow is marked `Existing` and the flow `Update`, fixed in code.
17. `src/request.ts:221-231`: host replacement for the cloud and the removal of the first `//` are applied to every address, including signed download addresses and `nextLink`.

### Writes
18. `src/m365/flow/commands/flow-set.ts:85-100` (added 2026-12-12, not yet released): the user's JSON replaces `properties` with a PATCH. The flow is not read first, no `If-Match` is sent and nothing is compared afterwards, so an edit made in the portal between export and `flow set` is overwritten silently. `connectionReferences` from the file replace the stored ones (`flow-set.ts:170-191`). There is no admin form and no dry run. The two check calls (`flow-set.ts:130-133`) are POSTs and are retried like everything else (item 20).
19. `src/m365/flow/commands/owner/owner-ensure.ts:91-106`: `modifyPermissions` takes a list of changes, so this is not a read-modify-write, and concurrent changes to other principals are safe. But the role of an existing principal is replaced without showing the old one, a group is resolved by display name (`owner-ensure.ts:79`) and a user by UPN through Microsoft Graph (`owner-ensure.ts:73`), which needs a second audience that the command does not declare. `owner-remove.ts:89-95` sends the principal id as the id of the permission to delete; that these are equal is an assumption in the code.
20. `src/request.ts:202-214`: 429 and 503 are retried without limit for every method. `run resubmit` and `flow enable` are POSTs; a 503 after the service accepted a resubmit would start the run twice.
21. `src/m365/flow/commands/run/run-resubmit.ts:87-88`: the trigger is `value[0]` of the trigger list. A flow without triggers crashes.

### Admin scope
22. Admin form present: list, get, enable, disable, remove, owner list, ensure and remove, run list. Absent: export, set, run get, cancel and resubmit. Always admin: recycle bin list and restore. An admin who lists runs with `--asAdmin` cannot then get one of them. The flag changes the path only; nothing checks the caller's role first, so a non-admin gets whatever the service says.
23. `src/m365/base/PowerAutomateCommand.ts:23` with `src/utils/accessToken.ts:145`: the delegated-token check looks at the token of the default resource (Microsoft Graph), not at the token for the Flow host.

### Host, audience, cloud
24. `src/Auth.ts:880-895`: the audience is derived from the request host by string comparison. `api.flow.microsoft.com` maps to the ARM audience; a regional Flow host is not in the table (item 1). The command files hold the host as a class constant (`PowerAutomateCommand.ts:8`), and `flow export` extends the Power Platform base class while calling the Flow host (`flow-export.ts:32,116`).
25. `src/m365/base/PowerAutomateCommand.ts:19-21`, `PowerAppsCommand.ts:19-21`, `PowerPlatformCommand.ts:20-22`: every command refuses any cloud but public. `src/Auth.ts:160-178` has no rows for the Flow, Power Apps or BAP hosts.
26. `src/m365/flow/commands/run/run-get.ts:148-158` and `run-list.ts:121-135`: trigger and action inputs and outputs are fetched from addresses in the answer, without a token and without a host check. `run-list.ts:122-135` starts one request per run at once, with no limit; a list of thousands of runs with `--withTrigger` opens thousands of connections.

### Encoding and ids
27. `src/m365/flow/commands/run/run-list.ts:84`: the `$filter` is appended unencoded, spaces and quotes included. The values are validated, so this is fragile and not exploitable. `src/utils/powerPlatform.ts:119,145,174` and `src/m365/pp/commands/solution/solution-publisher-get.ts:78` put a user's text into a Dataverse filter with no quote doubling and no encoding: a name with `'` fails or changes the filter.
28. `formatting.encodeQueryParameter` (`src/utils/formatting.ts:102-108`) doubles quotes and is used for path segments everywhere in these commands. Harmless for GUIDs; wrong for any name.
29. `name` is a free string in `flow-get.ts:12`, `flow-enable.ts:11` and `flow-disable.ts:11`, and a GUID in the others. An empty environment name gives a shorter, valid address.

### Undocumented API versions
30. `api-version=2016-11-01` appears 30 times and is the only version used on the Flow host, including for `/v2/flows`. Others: `2017-08-01` (Power Apps list and remove), `2020-10-01`, `2020-06-01`, `2021-02-01` and `2016-06-01` (BAP), `2022-03-01-preview` (Power Pages on `api.powerplatform.com`), Dataverse `v9.0`, `v9.1` and `v9.2` mixed, some with an extra `api-version=9.1`. `flow-get.ts:66` sends an `$expand` of eight names copied from the portal. None of this is tied to a document; issue 4746 says GCC High may need `2021-02-01` where public uses `2020-10-01`.

### Secrets
31. `src/Auth.ts:208,218` print whole access tokens in debug mode and `src/request.ts:32-37` logs requests without redaction. Run inputs and outputs fetched by `run get --withActions` can hold credentials passed through a flow; they are printed as data.

## 6. Highest-value rules

1. **The route owns host, audience, API version and admin form.** A table row per operation: resource provider, host per cloud, token audience, API version, whether an admin path exists, which token kind is accepted. No host or version literal anywhere else. Fourteen of the 59 issues (HOST and SERVICE) and four of the eight regressions are a wrong row or a missing one.
2. **Never follow an address from an answer on trust.** `nextLink` must stay on the first request's host and collection. A job `Location` must match a known host pattern, which supplies the audience. A signed download address gets no token, is redacted in traces and must be on an allowed storage host.
3. **Expect endpoints to be withdrawn tenant by tenant.** Three withdrawals in three years, each unreproducible by maintainers for weeks. Classify by error code (`ArmEndpointDeprecatedForNewClients` and the like), print the request id, run a live canary per route, and label every route Observed, Docs or Assumption with a date.
4. **A list is complete or it says it is not.** One paging function, explicit page size, page and item counts in `--verbose`, exit 4 when stopped early, `[]` when empty. State whether solution flows and soft-deleted flows are in the result.
5. **Admin, owner and app-only are capabilities, checked before the call.** Each command declares what it needs; `doctor` tests each audience. Translate `ConnectionAuthorizationFailed`, the "not permitted to make flows" message and the missing `x-ms-client-scope` header into what they mean: not an owner, wrong environment or cloud, app-only token.
6. **A flow has more than one id and more than one shape.** `FlowRef` records which id it holds (flow name, `workflowid`, `workflowidunique`). Admin and maker answers are separate types. Ids are parsed permissively; environment names are opaque strings.
7. **Writes: plan, send once, read back.** `flow set` must read the flow, show a diff, send a conditional update if the service supports one, and compare afterwards. Enable, disable, restore, cancel and resubmit report the state they left. A delete that answers "nothing deleted" is not success. POST is never retried on 503.
8. **Export is a job with named steps.** Check the status of each step, give the poll a deadline, decide the output path before the first request, never overwrite by default, stream to a temporary file, say what the package contains, and scan it for token-shaped values.
