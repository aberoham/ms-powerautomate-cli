# Signing in

> Signing in was tried on a live tenant with a device code and with the browser. Labels such as (Docs) say
> where a claim came from; [the specification](SPEC.md) explains them.

`paflow` signs in as a person, or [as an application](#6-as-an-application-with-a-certificate) that reads Dataverse,
through an app registration that belongs to your organisation. It ships
no client id. Do not reuse the registration of another tool: it would widen what that tool may do.

## 1. Get an app registration

In most organisations only an administrator can do this. If you are not one, send
[this request](admin-request.md).

### With the script

The script is in the repository and not in the installed package. You need the Azure CLI, and Cloud Application Administrator, Application Administrator or a higher
role.

```bash
git clone https://github.com/aberoham/ms-powerautomate-cli && cd ms-powerautomate-cli
az login --tenant <tenant-id>
export TENANT_ID=<tenant-id> ASSIGN_USERS="alex@contoso.example"
./contrib/create-paflow-app.sh            # reads the tenant and prints the plan; changes nothing
./contrib/create-paflow-app.sh --apply    # changes the tenant: a person's decision
```

| Variable or option | Meaning |
|---|---|
| `ASSIGN_USERS` | The people to add to those who may sign in, separated by spaces. **Whoever was assigned before stays assigned.** A Global Administrator can sign in without it |
| `RESOURCES` | Which of `flow-service`, `power-platform-api` and `dataverse` to ask for. All three by default |
| `--with-writes` | Also ask for `Flows.Manage.All`, for the commands that change flows |
| `--with-admin` | Also ask for `User` on the flow service, for the commands of `paflow admin`. **It allows everything that you can do there, changes too.** Only an administrator can consent to it |
| `CLIENT_ID` | Update this registration instead of creating one. The list of permissions is replaced, so repeat the `RESOURCES`, `--with-writes` and `--with-admin` you want to keep. **Leaving one out does not take back consent already given:** the plan warns about it, and a person removes it |
| `CONSENT=tenant` | One consent for everyone, in place of one for each assigned person. Assignment still decides who may sign in, and everybody assigned before gets the new permissions too |

The comments at the top of the script describe the rest. It has been tested against a stand-in for `az`
and run once on a tenant made for tests, so read its plan before you add `--apply`.

**If a service is missing from your tenant,** the script says which. For the Power Platform API, Microsoft's
page gives `az ad sp create --id 8578e004-a5c6-46e7-913e-12f58912df43` (Docs). That changes the tenant. You can
also leave the service out with `RESOURCES`.

**If a permission does not exist under its name,** the script stops and prints the names the service offers.
The two for the flow service have never been confirmed by a Microsoft page (`SPEC.md`, question Q1). Please
[open an issue](https://github.com/aberoham/ms-powerautomate-cli/issues) with the names it prints, and
nothing else from your tenant.

### In the Entra admin center

1. **App registrations > New registration.** Choose a name and *this organizational directory only*.
2. **Authentication > Add a platform > Mobile and desktop applications.** Add the custom redirect
   `http://localhost/callback`. Under *Advanced settings*, set **Allow public client flows** to **Yes**.
   Microsoft's pages disagree on whether the device code sign-in needs it (`SPEC.md`, section 5.1).
3. **API permissions > Add a permission.** Add these delegated permissions. Find an API by its id under
   *APIs my organization uses*.

   | API | Id | Permissions |
   |---|---|---|
   | Microsoft Graph | `00000003-0000-0000-c000-000000000000` | `openid`, `profile`, `offline_access` |
   | Power Automate | `7df0a125-d3be-4c96-aa54-591f83ff541c` | `Flows.Read.All`, `Activity.Read.All` |
   | Power Platform API | `8578e004-a5c6-46e7-913e-12f58912df43` | `EnvironmentManagement.Environments.Read`, `PowerAutomate.Flows.Read`, `Connectivity.Connections.Read`, `Connectivity.Connectors.Read` |
   | Dataverse | `00000007-0000-0000-c000-000000000000` | `user_impersonation` |

4. **Enterprise applications >** the app **> Properties:** set *Assignment required* to **Yes**, and add the
   people under *Users and groups*. Do this before the next step.
5. Back under **API permissions**, check that the list holds only the permissions above. A new
   registration may start with `User.Read`, which `paflow` does not need. Then **Grant admin consent.**
   This gives consent for everyone in the organisation, and step 4 is what keeps others out. The script
   gives consent for each assigned person instead; use it if you want that.
6. Note the application (client) id and the directory (tenant) id.

## 2. What each resource gives

`paflow` reads environments, flows, their definitions, runs and trigger history, what is in a solution, connections and
owners, and for an administrator other people's flows and their runs.

| Resource | What it gives, now or later | Without it |
|---|---|---|
| Power Automate (`flow-service`) | Flows you own or share, in a solution or not; runs, their actions, trigger history | No flows outside solutions, and only incomplete run history |
| Power Platform API (`power-platform-api`) | Environments; flows in solutions; connections | Environments come from the flow service, if that is allowed |
| Dataverse (`dataverse`) | Solutions and what is in them; flow definitions; the stored copy of run history | No solutions |
| Microsoft Graph | Nothing about flows. It carries the three sign-in permissions | Entra may ask each person to agree at sign-in |

The flow service is the only one that shows everything about a run, and **Microsoft does not support
other programs calling it** (Docs). It can change without notice.

## 3. Three things to know before you sign in

1. **Each resource is optional.** Your organisation may allow the two supported ones and refuse the flow
   service, or the other way round. `paflow` works with what it gets, and says what it could not see.
2. **Dataverse has no read-only permission.** `user_impersonation` gives the tool everything your security
   roles allow in that environment (Docs).
3. **An access level limits the tool, not whoever holds the credential.** `--access` of `auth login` sets
   it: `read`, which is the default, `admin-read`, `write` or `admin-write`. `paflow` changes nothing at `read` and `admin-read`. On the flow service the level also decides which permissions the token
   holds. On Dataverse it limits nothing. **It is not containment:** any program running as you can read the
   same credential.

**To give an agent read-only access,** give it a new registration that never had `Flows.Manage.All` or `User`, and an
account whose Dataverse role only reads. Running the script again without `--with-writes` and `--with-admin` is not enough,
because earlier consent stays.

## 4. Sign in

```bash
paflow auth login --client-id <client id> --tenant-id <tenant id>
```

It prints an address and a code to type there. With `--browser` it opens the browser of this computer
instead, which is what to use where your organisation blocks device codes. **Security defaults block them** where they are on, as in
a new tenant (Docs). You may be asked more than once
if a service still needs consent. `paflow auth status` then shows which services you have.

- `--resources flow-service,power-platform-api` leaves a service out.
- **Dataverse is left out until you say which organisation.** The easy way is after the sign-in, with the name
  that `paflow env list` shows: `paflow auth add-resource dataverse --env <environment>`. Or name the
  organisation, at sign-in or later: `--dataverse-org https://contoso.crm.dynamics.com`.
- `--access write` lets `paflow` change flows, once you approve each change: see [safety.md](safety.md). For the
  flow service it needs a registration made with `--with-writes`. **Dataverse has no such permission:** there a sign-in at `write` can
  change flows without it, as far as your role allows. The default is `read`.
- `--access admin-read` lets `paflow admin` read other people's flows, and needs a registration made with
  `--with-admin`. Your own role decides what you then see. The token could change flows too: the level limits
  this tool alone. `--access admin-write` is `write` and `admin-read` together. A sign-in at
  `admin-read` by a version before this one never gets the permission by itself: sign in again.
  `paflow admin flow uses` asks the Power Platform API alone, and needs the level and not that permission.
- Only `auth login` and `auth add-resource` ever ask you to sign in. Under `--no-input`, `auth login` refuses unless it has a `--certificate`, and
  `auth add-resource` does what it can without a person and refuses when one is needed.

## 5. Where the sign-in is kept

In the credential store of your system: the keychain on macOS, the Credential Manager on Windows, the
kernel's key store on Linux. **That one is empty after a restart,** and you sign in again. `config.json` holds account names and ids, and no secret. On Windows that file
relies on the access list of your user profile.

On a computer without such a store, `PAFLOW_TOKEN_STORE=file` keeps the credential in a file under the
configuration folder. **It is not encrypted.** Only your user can read it on macOS and Linux. Set the
variable for every command: `paflow` remembers which store holds a sign-in, and refuses to work, or to sign
out, with the other one. `paflow auth status` says which one is in use.

`paflow auth logout` removes the sign-in from this computer. It does not end it at Microsoft: an
administrator can revoke the sessions of a user in Entra.

## 6. As an application, with a certificate

For a job that runs without a person. The application reads **one kind of thing: what Dataverse holds** of flows,
solutions and runs. It sees no flow that lacks a row there, no action of a run and no trigger history, and it changes nothing. The flow service offers
applications no permission at all.

An administrator prepares two things. `paflow` makes neither.

1. **An app registration with a certificate.** It needs no permission and no client secret. Make the key and the certificate, and
   keep both in one file that only you can read:

   ```bash
   umask 077
   openssl req -x509 -newkey rsa:2048 -nodes -keyout key.pem -out cert.pem -subj "/CN=paflow" -days 365
   cat key.pem cert.pem > app.pem && rm key.pem
   ```

   Upload `cert.pem`, which holds no secret, to the registration in the Entra admin center, under **Certificates & secrets >
   Certificates**.
2. **An application user** for it in each environment, in the Power Platform admin center under the environment's
   **Settings > Users + permissions > Application users**, with a security role. The role decides what it sees. `Service Reader`
   was enough for every read here (Observed 2026-12-29), and it reads everything in the environment, not flows alone. A role of
   your own can be narrower.

```bash
paflow auth login --certificate app.pem --client-id <client id> --tenant-id <tenant id> \
  --dataverse-org https://contoso.crm.dynamics.com
export PAFLOW_ACCOUNT=<client id>
paflow doctor --env org:contoso.crm.dynamics.com
paflow flow list org:contoso.crm.dynamics.com
```

- **Name the target as `org:<host>`.** An environment's name or id needs a signed-in person.
- The account is named by its client id. Without `PAFLOW_ACCOUNT` or `--account <client id>`, the default account is used, which is the first sign-in
  unless `paflow auth default` chose another. One client id can be signed in for one tenant at a time.
- A version of `paflow` before this one refuses the configuration while an application is signed in.
- `auth login` fails, and saves nothing, when the certificate is not on the registration or the environment has no application user for it.
  A user without a role passes, and every read then fails: `doctor --env org:<host>` shows that.
- **`paflow` stores the path of the file and not the key,** and reads it again for each new token. Keep the file where it is. A
  renewed certificate can be put in the same file. `paflow auth status` shows when the certificate ends.
- The file must be PEM, with an RSA key in PKCS#8 form and no password. For a PFX: `openssl pkcs12 -in app.pfx -nodes -out app.pem`.
- On macOS and Linux a file that other users can open is refused. **On Windows nobody checks that,** so choose its folder with care.
- To let it read another organisation: `paflow auth add-resource dataverse --dataverse-org <url>`.

**Do not register it as a management application** of Power Platform (`New-PowerAppManagementApp`). That would let it
call the administration of the whole tenant, and `paflow` does not use it.
