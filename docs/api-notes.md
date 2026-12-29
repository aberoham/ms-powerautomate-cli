# What the services answered

Answers seen on a live tenant, with the date, for the questions of [section 12.2](SPEC.md) of the
specification. No name, address, id or count of the tenant is here.

**Whose view it is.** The tenant was made for tests. The only account is an administrator with a Microsoft
365 Business Basic licence. **Nothing here says what an ordinary maker gets.**

## Signing in (2026-12-29)

- **Q1, in part.** A public client that holds `Flows.Read.All` and `Activity.Read.All` gets a token that the
  flow service accepts. Consent was given when the registration was made, by an administrator for one user,
  so whether a user can consent alone is still open.
- **Q2, spelling.** Entra accepts `https://service.flow.microsoft.com/Flows.Read.All`, with one slash, and
  gives the scope back in that form. The form with two slashes was not tried.
- **Q2, other services.** The refresh token of a sign-in for the flow service was redeemed for the Power
  Platform API and for a Dataverse organisation, without another prompt. Consent to all three existed.
- Both ways of signing in work: device code, and the browser with PKCE on a loopback address. The
  registration has "Allow public client flows" switched on. Device code was not tried without it.
- An access token lasted between 60 and 90 minutes.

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
