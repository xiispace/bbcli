---
name: bytebase
description: Interact with a Bytebase server via the bbcli CLI — query databases, inspect schemas, call APIs, propose database changes, grant permissions. Use when the user mentions Bytebase, asks to run SQL against a Bytebase-managed database, review or create database changes, or manage database access.
---

# Bytebase via bbcli

`bbcli` calls the Bytebase v1 API; tokens and refresh are handled
automatically.

## Prerequisites

Check the setup before doing real work:

```bash
bbcli config check
```

It verifies connectivity and credentials and exits non-zero when unusable. If
it fails with "not logged in" (or credentials are missing), ask the user to
run once: `bbcli login --context <bytebase-url>` (add `--insecure` for
self-signed TLS). Do not attempt to handle OAuth yourself.

`login` is interactive and needs a person at a browser, so leave it to the
user. If this host has no browser, tell them `bbcli login` prints an
authorization URL they can open anywhere: the redirect fails to load and they
paste that failed address back into the prompt. No port forwarding.

The user may instead have logged this environment in as a Bytebase service
account (`bbcli login --service-account <email>`; `bbcli status` shows it),
so that you work under narrower roles than theirs. Never ask for, read, or
pass a service key yourself — that login is the user's to run, like the
browser one.

`bbcli config view` shows the effective server and all logged-in ones; switch
the default with `bbcli config use <url>`.

## Commands

| To | Use |
|---|---|
| See what is in a database | `bbcli schema <database>` |
| Read data | `bbcli query <database> '<sql>'` |
| Submit a schema or data change for approval | `bbcli change propose <database> --sql '<sql>' --title '<title>'` |
| Find an API method and its fields (offline) | `bbcli search` |
| Do anything else: instances, users, issues, rollouts | `bbcli api <Service/Method> --args '<json>'` |

**Before you use a command for the first time, run `bbcli <command> --help`**
(`bbcli change propose --help` for changes). It has examples, the output
fields, what each `nextAction` and error code asks of you, and the pitfalls.
`-h` lists only the flags.

`<database>` is the name the user says, a substring of it, or a full resource
name; the commands resolve it. Narrow an ambiguous one with `--instance` or
`--project`.

A typical change: `schema` to see the table, `query` to check the data,
`change propose`, then act on `nextAction`. When the issue is open, give the
user `links.issue`: a person approves the change and runs it.

## Rules

- **Writes go through `change propose`**, never `query`, so they get reviewed.
  It opens an issue, which cannot be deleted, so confirm the database and the
  SQL with the user first unless they gave you both.
- **Never approve an issue or start a rollout on the user's behalf.** Hand
  the link to the user — do not call `ApproveIssue`, `CreateRollout` or
  `BatchRunTasks`.
- **Masked values are not data.** `query` names them in `maskedColumns`. Never
  filter on them, write them back, or try to work around the masking.
- **Never guess a resource name or a field.** List the collection with `api`,
  and look fields up with `bbcli search --operation-id <Service/Method>`.
- **Follow the hint in an error** instead of retrying. A lowercase code
  (`permission_denied`) is Bytebase refusing, an UPPER_SNAKE one
  (`AMBIGUOUS_TARGET`) is bbcli.
- **A failed or timed-out write may still have taken effect.** Whatever an
  error lists after `created so far:` exists. Check before you retry.

## Access

When the account lacks a role, tell the user which one the error names. Change
an IAM policy only when they ask for that exact change:

1. Read it: `bbcli api ProjectService/GetIamPolicy --args '{"resource": "<project>"}'`
   (`WorkspaceService/GetIamPolicy` with `workspaces/<id>` for the workspace).
   `RoleService/ListRoles` lists the role names.
2. Send the **whole** policy back with `SetIamPolicy`, your binding added.
   Bindings you leave out are removed.
3. Include the `etag` you read. Without it the write overwrites whatever
   changed in between; with it a conflict fails as `aborted` — start over at 1.

```bash
bbcli api ProjectService/SetIamPolicy --args '{
  "resource": "<project>",
  "policy": {"etag": "<etag>", "bindings": [
    <every existing binding>,
    {"role": "roles/sqlEditorUser", "members": ["user:a@example.com"],
     "condition": {"expression": "request.time < timestamp(\"2027-01-31T00:00:00Z\")"}}
  ]}
}'
```

Members are `user:`, `group:` or `serviceAccount:` plus the email. `condition`
works in project policies only; it can also limit the grant to a database
(`resource.database == "instances/prod/databases/shop"`). See
`bbcli search --schema Binding`.

## Server selection

`--context <name-or-url>` (or env `BBCLI_SERVER`) for one command — names come
from `bbcli login --as <name>`; otherwise the nearest `.bbcli` file or
the global default applies. `bbcli config view` shows the effective server
and all contexts; `bbcli config use <name>` switches the default.

## Troubleshooting

- `unauthenticated`, or `invalid_grant` on refresh: ask the user to run
  `bbcli login` again (for a service account, with `--service-account` and a
  current key). `bbcli status` tells an expired access token, which renews
  itself, from an expired refresh token, which needs the login.
- Every call prints `Method -> server (source: ...)` on stderr. Check it when a
  task must stay on one environment. stdout is only ever the JSON result.
- There is no deadline by default. `--timeout <seconds>` bounds a run, but does
  not cancel what the server is already doing.
- `--insecure` only helps with TLS failures, not auth ones.
