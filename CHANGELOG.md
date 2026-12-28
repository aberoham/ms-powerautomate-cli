# Changelog

## Unreleased

- `paflow version` and `--help`, with `--json`, `--results-only` and `--plain`. Nothing reaches a tenant
  yet: there is no sign-in and no network code.
- `contrib/create-paflow-app.sh` plans the app registration that signing in will need, and creates it only
  with `--apply`. `docs/admin-request.md` is the request to send to an administrator, and `docs/auth.md`
  explains it. Tested against a stand-in for `az`, not on a live tenant.
