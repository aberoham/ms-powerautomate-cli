# Contributing

Bug reports, test improvements, documentation fixes, and pull requests are welcome. The most valuable
reports show how Power Automate behaves for accounts unlike the maintainer's: a maker, an environment
administrator, or a tenant with strict Conditional Access policies.

## Before you start

- **No tenant required for tests.** `cargo test --all-targets` runs unit tests, regression tests, and
  offline HTTP playback tests (`tests/recordings/`: 26 recorded scenarios plus 1 synthetic fixture) against
  local mock servers.
- **New commands and live scenarios.** [AGENTS.md](AGENTS.md) asks for a live scenario in `tests/live/` for
  every new command; if you do not have a test tenant, say so in your pull request so the maintainer can
  record it. (The live-tenant rules in `AGENTS.md` apply to the maintainer's test tenant.)
- **Keep tenant data out of public text.** Never include real tenant names, GUIDs, email addresses, flow
  definitions, environment URLs, or trace files in issues or pull requests. Replace them with
  `contoso.example`, `contoso.crm.dynamics.com`, `00000000-0000-4000-8000-0000000000NN`, and
  `<environment-id>`. Remember that the id of a default environment (`Default-<guid>`) contains the tenant id.
- **Open an issue first** for anything larger than a bug fix so the design fits [docs/SPEC.md](docs/SPEC.md).

## Development workflow

1. Install the Rust toolchain pinned in `rust-toolchain.toml` (`rustup` installs it automatically).
2. Read [AGENTS.md](AGENTS.md) for the codebase map, architectural rules, and required checks.
3. Keep each pull request to one change, with its tests, updated docs, and a line under `## Unreleased` in
   [CHANGELOG.md](CHANGELOG.md).
4. If you change CLI flags, help text, or routes, regenerate the generated reference pages:
   ```bash
   PAFLOW_UPDATE_DOCS=1 cargo test --test documents
   ```
5. Run the Rust verification checks before pushing:
   ```bash
   cargo fmt --all -- --check
   cargo check --all-targets --locked
   cargo clippy --all-targets --locked -- -D warnings
   cargo test --all-targets --locked
   cargo build --release --locked
   ```
   CI also runs `shellcheck` and `tests/scripts/create-paflow-app-test.sh` (for registration scripts),
   `python3 .github/scripts/test_macos_signing.py` (for release signing),
   `python3 -m unittest discover -s tests/live` (for live-test scripts), and
   `actionlint && zizmor --offline .github/workflows` (for workflows).
   You can also check external issue or PR text against the public-data lint with:
   ```bash
   PAFLOW_LINT_FILES=<file> cargo test --test fixture_lint -- --ignored
   ```

Contributions are made under the [MIT licence](LICENSE).
