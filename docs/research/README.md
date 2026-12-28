# Research

Compiled 2026-12-28. **No tenant was touched, and no code from another project was built or run.**
Everything here comes from Microsoft's documentation, from the source of other projects, and from
their issue trackers.

## How to read it

Each claim about the service carries a label.

| Label | Meaning |
|---|---|
| **Docs** | A Microsoft page that was opened and read, with its address and the page's own date |
| **Community** or **Source** | Another project's source, issue tracker or documentation, or a forum or blog |
| **Inferred** | Reasoning from the above, untested |
| **Search** | Seen only in a search result. The page was not opened |

The documents built from issue trackers also say how well each root cause is known.

| Code | Meaning |
|---|---|
| **V** | The cause was seen in the fix or in current source |
| **C** | A commit or pull request refers to the issue. The cause rests on the issue text and the title of the fix |
| **R** | Inferred from the report alone |

Nothing here is **Observed**. A specification that relies on any of it should call it an Assumption
until a live call has confirmed it.

## How far to trust it

- The documents were written by AI research agents, each reading many files, and were not checked
  line by line afterwards. Each has a section that says what was read in full, what was read in
  part and what was not verified. Read that section first.
- File and line references point into the projects at the commits each document names. They were
  sampled, not all re-checked.
- Reports of what the service returns, taken from other projects' notes and issues, are those
  authors' accounts of their own tenants.

## What was read

The projects were cloned into `research/`, which this repository ignores, and their issues were
downloaded beside them. Neither is committed: the clones belong to their authors, and some issue
bodies contain real tenant ids. `contrib/fetch-research.sh` fetches each project at the commit the
documents name, and with `--issues` downloads the issues again.

| Project | Why |
|---|---|
| [pnp/cli-microsoft365](https://github.com/pnp/cli-microsoft365) | The `flow`, `pa` and `pp` commands: the nearest prior art |
| [microsoft/power-platform-skills](https://github.com/microsoft/power-platform-skills) | Microsoft's agent plug-in for Power Automate, and its issues |
| [microsoft/terraform-provider-power-platform](https://github.com/microsoft/terraform-provider-power-platform) | Hosts, clouds, sign-in, long-running operations, solutions |
| [microsoft/powerplatform-cli-wrapper](https://github.com/microsoft/powerplatform-cli-wrapper) | Which `pac` verbs Microsoft's build tools use |
| [microsoft/PowerPlatform-DataverseClient-Python](https://github.com/microsoft/PowerPlatform-DataverseClient-Python), [microsoft/PowerPlatform-DataverseServiceClient](https://github.com/microsoft/PowerPlatform-DataverseServiceClient), [microsoft/Dataverse-skills](https://github.com/microsoft/Dataverse-skills) | Microsoft's own Dataverse clients |
| [tomdam/flowforger](https://github.com/tomdam/flowforger) | Flows written in TypeScript; the most complete open Dataverse client for flows |
| [Wals-pro/claude-power-automate](https://github.com/Wals-pro/claude-power-automate), [adbertram/Microsoft-Power-Automate-CLI](https://github.com/adbertram/Microsoft-Power-Automate-CLI) | The two small command-line clients |
| [civala-ai/power-automate-mcp-server](https://github.com/civala-ai/power-automate-mcp-server), [kaael1/mcp-power-automate](https://github.com/kaael1/mcp-power-automate), [karenrebecag/PowerAutomate_MCP](https://github.com/karenrebecag/PowerAutomate_MCP), [andrewcharlwood/power-automate-mcp](https://github.com/andrewcharlwood/power-automate-mcp), [user-vik/power-automate-mcp-server](https://github.com/user-vik/power-automate-mcp-server), [Mr-M-tastic/Power-Automate-MCP](https://github.com/Mr-M-tastic/Power-Automate-MCP), [diogotoporcov/power-automate-mcp](https://github.com/diogotoporcov/power-automate-mcp) | Servers for AI agents. The last drives Power Automate for desktop and is GPL-3.0: it is described, and nothing is copied from it |
| [ninihen1/power-automate-mcp-skills](https://github.com/ninihen1/power-automate-mcp-skills), [rcb0727/powerplatform-mcp-docs](https://github.com/rcb0727/powerplatform-mcp-docs) | Skills and documentation for two servers whose source is closed |

## The documents

- [power-automate-platform.md](power-automate-platform.md)
- [prior-art.md](prior-art.md)
- [dataverse-for-flows.md](dataverse-for-flows.md)
- [cli-microsoft365-flow-bugs.md](cli-microsoft365-flow-bugs.md)
- [terraform-provider-power-platform-bugs.md](terraform-provider-power-platform-bugs.md)
