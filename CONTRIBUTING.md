# Contributing

Bug reports are welcome. Once `paflow` can sign in, the most useful will be reports of how Power
Automate behaves for an account unlike the maintainer's: a maker, an environment administrator, a
tenant with strict Conditional Access.

- **Remove tenant data first.** No names, addresses, ids, flow definitions or traces. Replace them with
  `contoso.example`, `contoso.crm.dynamics.com` and `<environment-id>`. The id of a default
  environment holds the id of its tenant.
- For anything larger than a fix, open an issue before you write code.
- [AGENTS.md](AGENTS.md) holds the rules of the code and the checks to run, for people and agents
  alike.
- Keep a pull request to one change, with its tests, its documentation and a line in
  [CHANGELOG.md](CHANGELOG.md).

Contributions are made under the [MIT licence](LICENSE).
