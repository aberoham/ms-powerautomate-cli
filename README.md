# ms-powerautomate-cli

**Power Automate cloud flows from the terminal. Not useful yet: this repository holds the research, a
draft specification and the skeleton of the program.**

> **Phase 0.** The `paflow` binary builds and prints its version, and that is all. It cannot sign in or
> reach a tenant. [The specification](docs/SPEC.md) is a fourth draft, revised after two rounds of
> independent review. Nothing in this repository has been checked against a live tenant, and every
> claim about the service is labelled with where it came from.

The aim is one Rust binary for people who look after Power Automate cloud flows, and for the coding
agents that work for them: a sibling of [`spo`](https://github.com/aberoham/ms-spo-cli) (SharePoint),
[`entra`](https://github.com/aberoham/ms-entra-cli) and
[`purview`](https://github.com/aberoham/ms-purview-cli). Like them it will sign in as you, with
your own organisation's app registration. Reads come first; the writes that clean up (turn a flow off, delete one) follow directly.

## Why look at this at all?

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

[AGENTS.md](AGENTS.md) has the rules of the code and the checks for scripts and workflows.

## Ask for access now

`paflow` will need an app registration in your organisation. Getting one can take longer than writing the
code, so the request is ready: [docs/admin-request.md](docs/admin-request.md) is a page to send to an
administrator, and [docs/auth.md](docs/auth.md) explains each permission and the script that plans the
registration.

## What comes next

1. Read-only commands, each taken to a live tenant before what depends on it is built.
2. Straight after the first read-only release, the two writes a clean-up needs: turn a flow off,
   delete one. Every write is planned, approved, sent once and read back, under
   [the contract in section 7](docs/SPEC.md#7-writes).

## Licence

MIT. See [LICENSE](LICENSE). Not affiliated with Microsoft.
