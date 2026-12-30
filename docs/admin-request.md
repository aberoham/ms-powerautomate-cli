# Request to an administrator

Copy the text below, fill in the gaps, which stand in brackets, and send it to whoever manages Microsoft Entra ID in your
organisation. A Cloud Application Administrator, Application Administrator or Global Administrator can
do it.

---

**Subject: App registration for a Power Automate command-line tool (read-level default)**

Hello,

I would like to use `paflow`, an open-source command-line tool for Power Automate cloud flows
(<https://github.com/aberoham/ms-powerautomate-cli>). It has no app registration of its own, so each
organisation creates one. Could you create this registration and assign me to it?

With the permissions below and `paflow`'s default read access level, `paflow` only reads — which is a
promise of the tool, not a limit of Dataverse's permission (see point 2 below). It has been tried with
these permissions on a tenant made for tests.

My sign-in name is **[your sign-in name]**. I need it for **[one sentence on what you will do]**.

**What it asks for.** Delegated permissions only. The tool acts as me and can reach only what I can
already reach.

| API | Delegated permission | What it is for |
|---|---|---|
| Power Automate, `7df0a125-d3be-4c96-aa54-591f83ff541c` | `Flows.Read.All` | list my flows and see how their runs went |
| Power Platform API, `8578e004-a5c6-46e7-913e-12f58912df43` | `EnvironmentManagement.Environments.Read` | list the environments I can use |
| | `PowerAutomate.Flows.Read` | list flows that are in a solution |
| | `Connectivity.Connections.Read`, `Connectivity.Connectors.Read` | see which connections a flow uses |
| Dataverse, `00000007-0000-0000-c000-000000000000` | `user_impersonation` | read solutions, flow definitions and run history |
| Microsoft Graph, `00000003-0000-0000-c000-000000000000` | `openid`, `profile`, `offline_access` | know which account signed in, and stay signed in |

**Three things to know before you decide.**

1. **Microsoft does not support other programs calling the Power Automate service** (the first row).
   It says so in its documentation and may change the service without notice. We found no Microsoft
   page that lists the names of these permissions: they come from other open-source projects. The
   script below checks them against your tenant and stops if they differ.
2. **Dataverse has no read-only permission.** `user_impersonation` lets the tool do whatever my security
   roles allow, changes included. With its default read access level `paflow` only reads, which is a promise
   of the tool, not a limit of the permission; my Dataverse roles are the server-side limit (Microsoft's
   documentation).
3. **Each of the first three APIs is optional.** If you would rather not allow one, leave it out. The tool
   works with the others and says what it cannot see.

**What it does not ask for.** No application permissions, no client secret or certificate, and no
permission to change flows through the Power Automate service.

**Safeguards you can set.** Single tenant; assignment required, with only me assigned; and your
Conditional Access policies apply to it as to any other app. The tool signs in with a device code by
default, so a policy that blocks device codes will stop that; it can also sign in through a browser
(`--browser`).

**How.** From a clone of the repository with the Azure CLI installed, run the script, which prints its plan
and changes nothing until it is given `--apply`:

```bash
git clone https://github.com/aberoham/ms-powerautomate-cli && cd ms-powerautomate-cli
az login --tenant <tenant-id>
TENANT_ID=<tenant-id> ASSIGN_USERS="<my sign-in name>" ./contrib/create-paflow-app.sh
```

or follow "In the Entra admin center" in `docs/auth.md`. The script gives consent for me alone. The
button in the admin center gives it for everyone, and then only the assignment keeps others out. Please send me the **application (client) id**
and the **directory (tenant) id** afterwards. Neither is a secret.

Thank you.

---

## If you want to change flows or cancel runs

Ask for `Flows.Manage.All` on the Power Automate API as well (used to turn flows off or on, update
definitions on the flow service, delete flows, and cancel runs), and change the request to say so: its
subject, and the paragraph on what it does not ask for. The script adds the permission with `--with-writes`.
Its name also comes from other projects, not from Microsoft. The permission is delegated, so it should not
let you change a flow that you cannot already change (and Dataverse writes such as environment variables,
connection references, and solution flows rely on `user_impersonation` above).

## If you administer Power Platform and want `paflow admin`

Ask for `User` on the Power Automate API ("Access Microsoft Flow as signed in user"), which the script adds with
`--with-admin`. The administrative flow and run routes refuse the narrower permissions (except
`paflow admin flow uses`, which uses the Power Platform API). Say plainly what it is: it allows
everything that you can do in Power Automate, changes too. Your role stays what it is. If you also want
administrative writes (`admin flow disable`, `enable`, `delete`, `restore`, `add-co-owner`,
`remove-co-owner`, `admin envvar set`, `admin connref bind`), pass both `--with-writes` and `--with-admin`.
