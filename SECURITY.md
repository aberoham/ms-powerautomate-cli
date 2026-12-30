# Security policy

Please do not report a vulnerability in a public issue. Use **Security > Report a vulnerability** on
this repository, or <https://github.com/aberoham/ms-powerautomate-cli/security/advisories/new>. Say
what is affected, how to reproduce it and what it allows. Fixes go into the latest version only.

Never include tokens, device codes, tenant or environment ids, real addresses, flow definitions or
trace files. Use placeholders such as `<tenant-id>` and people at `contoso.example`.

These would be vulnerabilities, among others:

- a request that changes something in a tenant without an approved plan, or outside the write path in `src/safety.rs`;
- a token sent to a host it is not for;
- a secret the tool holds (such as a token or credential) in its output or in an unexpected file (definitions, backups, and the opt-in `PAFLOW_TOKEN_STORE=file` store can hold sensitive values by design);
- an existing user file replaced without `--force`, written through a link, or (on macOS and Linux) created readable by other users;
- text that controls the terminal.

[Sections 5 and 7 of the specification](docs/SPEC.md) say what the tool must protect.
