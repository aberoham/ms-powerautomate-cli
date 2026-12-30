# paflow (`ms-powerautomate-cli`)

**Power Automate cloud flows from the terminal — inspect flows, definitions, run histories, triggers, connections, and solutions across all three APIs, with planned, approved writes and built-in guardrails for AI coding agents.**

[![CI](https://img.shields.io/github/actions/workflow/status/aberoham/ms-powerautomate-cli/ci.yml?branch=main&label=CI)](https://github.com/aberoham/ms-powerautomate-cli/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/aberoham/ms-powerautomate-cli?include_prereleases&label=release)](https://github.com/aberoham/ms-powerautomate-cli/releases)
[![MIT licence](https://img.shields.io/github/license/aberoham/ms-powerautomate-cli)](LICENSE)

> **Pre-release (`0.1.0-rc.x`).** `paflow` has been exercised on a small test tenant with an administrator's
> account (reads and 13 of the 15 write commands; `admin envvar set`, `admin connref bind`, and co-owner
> `flow update` remain unverified live) and verified for reads and limited admin writes on a tenant not made
> for tests ([docs/api-notes.md](docs/api-notes.md)). The [changelog](CHANGELOG.md) records which release
> introduced each feature; `0.1.0-rc.2` and earlier were read-only. Every service claim in
> [the specification](docs/SPEC.md) carries an evidence label (`Observed`, `Docs`, `Community`, `Derived`,
> or `Assumption`).

`paflow` is a single Rust binary for administrators, makers, and solution developers who look after Power
Automate cloud flows — and for the coding agents that work for them. It is a sibling of
[`spo`](https://github.com/aberoham/ms-spo-cli) (SharePoint),
[`entra`](https://github.com/aberoham/ms-entra-cli) (Entra ID), and
[`purview`](https://github.com/aberoham/ms-purview-cli) (Purview). Delegated commands sign in as you
through your own organisation's Microsoft Entra ID app registration (so they can reach no more than your
account and roles allow); unattended read-only scripts can sign in as an application with a certificate,
bounded by that application user's Dataverse security role.

## Why `paflow`?

Power Automate splits cloud flows across three distinct Microsoft APIs, and existing tools tend to expose
only one slice or cut corners on paging, hosts, and safety ([the prior-art survey](docs/research/prior-art.md)):

- **All three API surfaces unified:** `paflow` combines the **Flow service** (universal reads including
  non-solution flows, run actions, loop repetitions, trigger history, sharing, and admin routes — labelled
  unsupported by Microsoft), the **Dataverse Web API** (solutions, ETag-guarded writes, connection
  references, environment variables, and Dataverse run copies), and the **Power Platform API**
  (`--source service|dataverse|ppapi`, with `--source all` joining the Flow service and Dataverse).
- **Honest completeness, never silent truncation:** of the nine open clients surveyed in
  [docs/research/prior-art.md](docs/research/prior-art.md), eight return page one as if it were the whole
  list. `paflow` follows paging links on the verified origin and never passes off a partial list or lossy
  run copy as complete — an incomplete or uncertain outcome is recorded in `outcome` and exits with code
  `4` (unless bounded by `--limit` without other gaps, or `--accept-lossy` on a lossy run copy).
- **Capability discovery first (`paflow doctor`):** shows what your sign-in can and cannot reach in an
  environment (`--env`, `--for "<command>"`, `--probe`), keeping "missing" apart from "could not tell".
- **Plan-approve-verify writes (15 commands):** every write reads current state first, prints a plan with a
  SHA-256 digest, and requires approval (`flow disable`, `admin flow disable`, and `admin flow restore`
  accept `y` or plain `--yes`; the other 12 commands require typing an identifier prefix or passing
  `--yes --expect-digest <HEX>`, plus `--accept-unconditional` on enable, update, delete, and co-owner
  writes where the service cannot guard against concurrent changes). Each write re-checks for drift, sends
  once (never retried), and reads back for up to 30 seconds ([docs/safety.md](docs/safety.md)). Local
  backups are saved automatically before deletions, definition updates, and replacing an existing
  environment variable value.
- **Built for security and CI:** tokens live in the operating system's credential store (macOS Keychain,
  Windows Credential Manager, Linux kernel keyring — which clears on reboot; opt-in
  `PAFLOW_TOKEN_STORE=file` is unencrypted), tokens are isolated by host and audience, registered secrets
  are redacted across stdout, stderr, and JSON, definition exports warn on secret-shaped values (unless
  `--show-values` is requested on diffs or variables), and `paflow` never borrows another product's
  Microsoft client ID.
- **Backed by regression rules:** built against 40 specification rules (`R-01`–`R-40`) and 51 write rules
  (`w01`–`w54` test identifiers) informed by prior-art issues and the write contract
  ([docs/SPEC.md](docs/SPEC.md#92-rules-each-with-a-named-test)), plus 26 recorded live-HTTP scenarios and
  1 synthetic fixture.

## Install

### macOS and Linux (Homebrew)

```bash
brew install aberoham/tap/paflow
```

### Pre-built archives (macOS, Linux, Windows)

Archives for macOS (Apple silicon and Intel, Developer ID signed and notarized, `.tar.gz`), Linux
(`x86_64` and `aarch64`, statically linked with musl, `.tar.gz`), and Windows (`x86_64`, `.zip`; not
code-signed) are published on the
[releases page](https://github.com/aberoham/ms-powerautomate-cli/releases), with GitHub build provenance
attestations ([docs/releasing.md](docs/releasing.md)):

```bash
gh attestation verify paflow-<tag>-<target>.tar.gz --repo aberoham/ms-powerautomate-cli
codesign --verify --strict --check-notarization bin/paflow   # macOS archive extracts bin/paflow
```

### From source

Requires the Rust toolchain pinned in `rust-toolchain.toml` (1.100.0):

```bash
cargo +1.100.0 install --locked --git https://github.com/aberoham/ms-powerautomate-cli
```

Or from a local checkout (where `rustup` installs the pinned toolchain automatically) to run the offline
test suite and build the release binary:

```bash
git clone https://github.com/aberoham/ms-powerautomate-cli && cd ms-powerautomate-cli
cargo test --all-targets
cargo build --release && target/release/paflow version
```

## Setup and first steps

`paflow` uses an app registration in your organisation's Microsoft Entra ID tenant. If an administrator needs
to create it for you, send [docs/admin-request.md](docs/admin-request.md); [docs/auth.md](docs/auth.md)
explains every permission, the Entra admin center steps, and `contrib/create-paflow-app.sh` (which reads
the tenant to print a plan and changes nothing without `--apply`).

### Sign in and inspect capabilities

```bash
paflow auth login --client-id <client-id> --tenant-id <tenant-id>
# Use --browser if Security Defaults or Conditional Access blocks device code:
paflow auth login --browser --client-id <client-id> --tenant-id <tenant-id>

paflow env list
paflow auth add-resource dataverse --env <environment>    # when the environment has a Dataverse database
paflow doctor --env <environment>                         # what this sign-in can do there, and why
paflow doctor --for "paflow flow list <environment>"      # check one command without running it
```

Unattended read-only scripts can sign in
[as an application with a certificate](docs/auth.md#6-as-an-application-with-a-certificate) to read what
Dataverse holds in an environment, targeting `org:<host>`:

```bash
paflow auth login --certificate app.pem --client-id <client-id> --tenant-id <tenant-id> --dataverse-org https://contoso.crm.dynamics.com
paflow flow list org:contoso.crm.dynamics.com             # pass --account <client-id> or PAFLOW_ACCOUNT if multiple accounts exist
```

### Flows, definitions, runs, and solutions

```bash
# Flows, definitions, diffs, connections, and owners
paflow flow list <environment> --source all
paflow flow get <environment> <flow>
paflow flow definition <environment> <flow> --out flow.json
paflow flow diff <environment> <flow> flow.json
paflow flow connections <environment> <flow>              # bound connections, source (embedded/invoker), health
paflow flow owners <environment> <flow>

# Runs, actions, loop repetitions, payloads, and triggers
paflow run list <environment> <flow> --status failed --since 7d
paflow run actions <environment> <flow> <run>             # sorted by start time (tied timestamps cannot be ordered)
paflow run actions <environment> <flow> <run> --repetitions <action>
paflow run content <environment> <flow> <run> <action> --output --out result.json
paflow trigger list <environment> <flow>
paflow trigger history <environment> <flow> <trigger>     # did it poll, and why did it not start a run

# Solutions, connection references, and environment variables
paflow solution list <environment>
paflow solution flows <environment> <solution>
paflow connref list <environment>                         # shows unbound connection references
paflow envvar list <environment>                          # values hidden unless --show-values is passed
```

### Administration

After signing in with `paflow auth login --access admin-read` (using an app registration created with
`--with-admin`; `paflow admin flow uses` uses the Power Platform API and needs only the access level):

```bash
paflow admin flow list <environment> --details            # all flows in the environment, across owners
paflow admin flow overview <environment> --limit 20       # trigger type, last run, recent failures, disabled creator
paflow admin flow uses <environment> --connector shared_office365
paflow admin flow owners <environment> <flow>
paflow admin run list <environment> <flow>
```

### Planned writes (15 commands)

All writes (including `--dry-run`) require signing in with `paflow auth login --access write` (or
`--access admin-write`, using `--with-writes` and/or `--with-admin` on the registration), require naming
the environment explicitly (no default environment or `PAFLOW_ENV`), and follow the plan-approve-verify
contract in [docs/safety.md](docs/safety.md):

- **Maker writes (7):** `paflow flow disable`, `paflow flow enable`, `paflow flow update`,
  `paflow flow delete`, `paflow run cancel`, `paflow envvar set`, `paflow connref bind`
- **Administrator writes (8):** `paflow admin flow disable`, `paflow admin flow enable`,
  `paflow admin flow delete`, `paflow admin flow restore`, `paflow admin flow add-co-owner`,
  `paflow admin flow remove-co-owner`, `paflow admin envvar set`, `paflow admin connref bind`

Non-interactive approval binds execution to the reviewed plan digest:

```bash
paflow flow disable <environment> <flow> --dry-run --json
# Inspect results.plan, then apply only if the plan still matches that SHA-256 digest:
paflow flow disable <environment> <flow> --yes --expect-digest <hex>
```

Note that what your account can see depends on its permissions: **an empty list does not prove that a tenant
has no flows.**

## Using `paflow` with AI coding agents

The repository includes [SKILL.md](SKILL.md) — agent instructions for **Claude Code**, **OpenAI Codex**,
**Antigravity (`agy`)**, **GitHub Copilot CLI**, and other shell-capable coding agents (note: release
archives contain only the binary, `LICENSE`, and `NOTICE`). An agent invokes `paflow` directly with
built-in guardrails:

- **`PAFLOW_NO_WRITE=1`** (or `--no-write`): blocks all 15 write commands in `paflow` while still letting
  the agent generate `--dry-run` plans for a human to inspect. (For true read-only containment, give the
  agent a registration without write permissions and a read-only Dataverse role.)
- **`PAFLOW_NO_INPUT=1`** (or `--no-input`): fails rather than hanging where user input would be needed
  (after silent renewal or dry-run plan building).
- **`PAFLOW_WRAP_UNTRUSTED=1`** (or `--wrap-untrusted`): wraps tenant-authored strings inside
  `[UNTRUSTED:<id>]...[/UNTRUSTED:<id>]` markers in JSON output to help mitigate prompt injection (tables,
  saved files, and most of stderr are unmarked).
- **`--json` and `--expect-digest`**: `--json` emits structured `{"results": ..., "count": ..., "outcome": ...}`
  envelopes, and `--expect-digest` binds a write to the exact SHA-256 digest of a reviewed plan.

## Output formats and exit codes

Global flags include `--json`, `--results-only` (with `--json`, prints `results` alone and moves an
incomplete `outcome` to stderr; write results with an error keep their envelope), `--plain` (tab-separated,
undecorated text), `--select <COLUMNS>`, `--verbose`, and `--trace <DIR>`. All 50 commands and global
options are documented in [docs/command-reference.md](docs/command-reference.md).

| Exit code | Meaning |
|---|---|
| `0` | Success (within what `outcome` reports; `--limit` exits `0` with `outcome.limited: true` unless another gap occurred, and `--accept-lossy` exits `0` with `outcome.lossy: true`) |
| `1` | Failure or refusal (`error.code` explains why) |
| `3` | A write plan was not approved, so nothing was changed |
| `4` | Finished, but the answer is incomplete, lossy, or a write could not be verified — check `outcome.reasons` or `results.write` |
| `130` | Interrupted (`Ctrl-C`) |

## Documentation

| Document | Purpose |
|---|---|
| [docs/command-reference.md](docs/command-reference.md) | Every command and option (generated from the CLI definition) |
| [docs/auth.md](docs/auth.md) | Entra app registration, permissions, sign-in flows, and app-only certificates |
| [docs/admin-request.md](docs/admin-request.md) | Ready-to-send request for your Entra ID administrator |
| [docs/safety.md](docs/safety.md) | Write contract, plan digests, backups, and refusal rules |
| [docs/routes.md](docs/routes.md) | Every API route `paflow` sends (apart from Entra sign-in), its support, and evidence status |
| [docs/troubleshooting.md](docs/troubleshooting.md) | Error codes, exit codes, proxies, and common surprises |
| [docs/api-notes.md](docs/api-notes.md) | Live service observations and dates |
| [docs/live-tests.md](docs/live-tests.md) | How to record and clean live HTTP scenarios |
| [docs/releasing.md](docs/releasing.md) | Release builds, macOS signing/notarization, and attestation checks |
| [docs/SPEC.md](docs/SPEC.md) | Full design specification, evidence labels, and regression rules |
| [SKILL.md](SKILL.md) | Agent skill guide for AI coding assistants |
| [AGENTS.md](AGENTS.md) | Repository rules and architecture map for contributors and agents |

### Background research

| Document | What it holds |
|---|---|
| [Platform](docs/research/power-automate-platform.md) | The API surfaces, sign-in and permissions, limits, what Microsoft has withdrawn, and open questions |
| [Prior art](docs/research/prior-art.md) | Survey of existing CLIs and MCP servers: endpoints, auth, paging, retries, writes, and gaps |
| [Dataverse for flows](docs/research/dataverse-for-flows.md) | Underlying tables, Web API behaviour, and lessons from Microsoft's own clients |
| [CLI for Microsoft 365: flow commands](docs/research/cli-microsoft365-flow-bugs.md) | 59 issues sorted by cause, and source review |
| [Terraform provider for Power Platform](docs/research/terraform-provider-power-platform-bugs.md) | 170 issues sorted by cause across environments, auth, LROs, and solutions |

[docs/research/README.md](docs/research/README.md) explains the research methodology and evidence labels.
`contrib/fetch-research.sh` fetches the surveyed repositories at the pinned commits.

## Contributing, security, and licence

Contributions are welcome! Because `tests/recordings/` replays 26 recorded HTTP scenarios and 1 synthetic
fixture against local mock servers, you can run `cargo test --all-targets` and contribute fixes, tests,
and documentation without access to a live Microsoft 365 tenant. See [CONTRIBUTING.md](CONTRIBUTING.md) and
[AGENTS.md](AGENTS.md) before opening a pull request, and report security issues privately via
[SECURITY.md](SECURITY.md).

Siblings: [`ms-spo-cli`](https://github.com/aberoham/ms-spo-cli),
[`ms-entra-cli`](https://github.com/aberoham/ms-entra-cli), and
[`ms-purview-cli`](https://github.com/aberoham/ms-purview-cli).

MIT Licence — see [LICENSE](LICENSE) and [NOTICE](NOTICE). `paflow` is an independent project and is not
affiliated with or endorsed by Microsoft.
