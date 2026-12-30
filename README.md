# ms-powerautomate-cli

**Power Automate cloud flows from the terminal. See which flows there are, whose they are and what they do.**

> **Early days.** `paflow` has run against one small tenant made for tests, with an
> administrator's account. Fifteen commands change something: `flow disable` and `flow enable` turn a flow of your own
> off and on, `flow delete` deletes one that is off, and `admin flow disable`, `enable` and `delete` do so with anybody's.
> `flow update` replaces the definition of a flow of your own, and `run cancel` cancels one run.
> `admin flow restore` brings back a deleted flow that had no row in Dataverse, and `admin flow add-co-owner` and
> `remove-co-owner` give somebody a flow beside its owner and take it back. `envvar set` and `admin envvar set` give an
> environment variable another value, and `connref bind` and `admin connref bind` point a connection reference at another connection.
> Each [shows a plan and asks](docs/safety.md).
> These pages describe `main`. The [changelog](CHANGELOG.md) says which version has what; `0.1.0-rc.2` and earlier only read.
> [What the services really answered](docs/api-notes.md) is written down, and where the tool relies on
> something nobody has confirmed, [the specification](docs/SPEC.md) labels it an Assumption.

`paflow` is one Rust binary for people who look after Power Automate cloud flows, and for the coding
agents that work for them: a sibling of [`spo`](https://github.com/aberoham/ms-spo-cli) (SharePoint),
[`entra`](https://github.com/aberoham/ms-entra-cli) and
[`purview`](https://github.com/aberoham/ms-purview-cli). It signs in as you, with your own organisation's
app registration, and can then do no more than you can.

## Install

With Homebrew, on macOS or Linux:

```bash
brew install aberoham/tap/paflow
```

Programs for macOS, Linux and Windows are on the
[releases page](https://github.com/aberoham/ms-powerautomate-cli/releases). Those for macOS are signed and
notarized. [docs/releasing.md](docs/releasing.md) says how to check a download.

## First steps

You need an app registration. [docs/admin-request.md](docs/admin-request.md) is a page to send to an
administrator, and [docs/auth.md](docs/auth.md) explains each permission.

```bash
paflow auth login --client-id <client id> --tenant-id <tenant id>
paflow env list
paflow auth add-resource dataverse --env <environment>    # in an environment that has a database
paflow doctor --env <environment>          # what this sign-in can do there, and how that is known
paflow flow list <environment>
paflow flow get <environment> <flow>
paflow flow definition <environment> <flow> --out flow.json
paflow flow diff <environment> <flow> flow.json    # what has changed since
paflow run list <environment> <flow> --status failed --since 7d
paflow run actions <environment> <flow> <run>      # what each step did, in the order they started
paflow run content <environment> <flow> <run> <action> --output --out result.json   # save what came out of one step
paflow trigger history <environment> <flow> <trigger>    # did it look at all, and why did it not start a run
paflow solution flows <environment> <solution>
paflow flow connections <environment> <flow>        # which connections it uses, and whether they work
paflow flow owners <environment> <flow>
paflow admin flow list <environment> --details         # everybody's flows, for an administrator
paflow admin flow overview <environment> --limit 20
paflow admin flow uses <environment> --connector shared_office365
paflow connref list <environment>                  # which references no connection is bound to
```

A job without a person can sign in [as an application](docs/auth.md#6-as-an-application-with-a-certificate), with a
certificate, and read what Dataverse holds.

`--json` prints a result for a program. A list that could not be read to its end says so, and that exits
with code 4 unless you asked for fewer with `--limit`. What you see is what your account may see: **an empty list does not prove that a tenant has no
flows.**

## Why another client?

We went looking for an existing command-line client and did not find one that fills the place.

- **Microsoft's supported API for flows is three read-only requests.** Owners, trigger history,
  what an action received and returned, resubmitting a run, and every flow that is not in a
  solution are reachable only through an API that Microsoft documents as unsupported, and that
  Microsoft's own agent plug-in also uses.
- **Microsoft's `pac` command line reads flows through those same three requests,** in preview.
  Its administration PowerShell module needs Windows PowerShell 5.
- **The open-source activity is in servers for AI agents,** and they write first. Of the nine open
  clients that call the flow API, eight return the first page of a list as if it were all of it.
  Several borrow a Microsoft application id to sign in, or keep tokens in plain text.
- **The nearest prior art is the `flow` commands of
  [CLI for Microsoft 365](https://github.com/pnp/cli-microsoft365).** Fourteen of the 59 defect
  reports we read against them come from a command choosing its own host, token audience or API
  version.

[The survey](docs/research/prior-art.md) lists what a careful client could add: complete lists or
an honest "incomplete", one inventory across flows in solutions and flows outside them, run history
as data for a shell, a faithful export of a flow's definition, and a sign-in that an administrator
can approve.

## The research

| Document | What it holds |
|---|---|
| [Platform](docs/research/power-automate-platform.md) | The API surfaces, sign-in and permissions, limits, what Microsoft has withdrawn, and the questions only a live tenant can answer |
| [Prior art](docs/research/prior-art.md) | Each existing tool: what it calls, how it signs in, how it pages and retries, what it risks on a write. A comparison table and a list of gaps |
| [Dataverse for flows](docs/research/dataverse-for-flows.md) | The database under Power Platform, as far as flows need it: the tables, the Web API's behaviour, and lessons from Microsoft's own clients |
| [CLI for Microsoft 365: flow commands](docs/research/cli-microsoft365-flow-bugs.md) | 59 defect reports sorted by cause, and a reading of the current source for defects still there |
| [Terraform provider for Power Platform](docs/research/terraform-provider-power-platform-bugs.md) | 170 defect reports sorted by cause. It has no flow resource, but it knows environments, sign-in, long-running operations and solutions |

[docs/research/README.md](docs/research/README.md) says how the research was done and how far to
trust it. `contrib/fetch-research.sh` fetches the projects it was written from, each at the commit
the documents name.

## Build and check

It needs the Rust release named in `rust-toolchain.toml`, which `rustup` installs by itself.

```bash
cargo build --release && target/release/paflow version
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

Every command and option is in the [command reference](docs/command-reference.md), what an error means is in
[troubleshooting](docs/troubleshooting.md), and what is sent to Microsoft is in [routes](docs/routes.md).
For a coding agent that uses `paflow` there is [SKILL.md](SKILL.md).
[AGENTS.md](AGENTS.md) has the rules of the code and the checks for scripts and workflows.

## What comes next

Use on more tenants than one, and by people who are no administrators. Then more changes than turning off and deleting, one at a
time: every write is planned, approved, sent once and read back, under [the contract in section 7](docs/SPEC.md#7-writes).

## Licence

MIT. See [LICENSE](LICENSE). Not affiliated with Microsoft.
