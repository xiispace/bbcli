# bbcli

A CLI for a Bytebase server with OAuth2 auto-refresh — built for CLI agents
(Claude Code, ...): pair it with the bundled agent skill and the agent drives
Bytebase through plain Bash commands, no MCP registration.

```
agent ──Bash──▶ bbcli api SQLService/Query ──Connect JSON + Bearer──▶ bytebase.v1 API
                       │
        login / auto-refresh / retry (browser logins go through /mcp)
        bbcli search / bbcli skill — offline, embedded catalog & guides
```

## How it works

`bbcli api` speaks the [Connect JSON protocol](https://connectrpc.com/docs/protocol)
directly to Bytebase's v1 API (`POST {server}/bytebase.v1.{Service}/{Method}`).
Bytebase serves all v1 services as Connect handlers on its main HTTP port
(`backend/server/grpc_routes.go`).

Which path a call takes depends on how you logged in; the commands and their
output are the same:

| Login | Path | Limits |
|---|---|---|
| Service account | v1 API directly, one round trip | The account's roles |
| Browser | The server's `/mcp` endpoint (`call_api` tool), with a session opened and closed per command | Your roles, plus the workspace's MCP policy |

Bytebase 3.22 and later refuse browser-login tokens on the v1 API, so `/mcp`
is the only way to act as yourself. It requires the server's External URL to be
set, an admin can turn it off or make it read-only (Integration > MCP > Access
policy), and Bytebase keeps some methods closed to it. bbcli is still not
registered as an MCP server with any agent.

`bbcli search` and `bbcli skill` are fully offline: the OpenAPI catalog and
the task guides are vendored under `vendor/bytebase/` (copied from
`backend/api/mcp/` in the Bytebase repo — the same sources the MCP
`search_api` / `get_skill` tools serve) and embedded into the binary at build
time. So the build needs nothing but this repository. `bbcli --version` and
`bbcli search` print the Bytebase commit the catalog came from; re-sync it
with `scripts/sync_vendor.sh /path/to/bytebase`.

## Why the credential handling exists

Bytebase OAuth2 access tokens live **1 hour** and refresh tokens are
**single-use** (rotated on every refresh). Concurrent clients sharing one
credential race the rotation and end up forced through browser re-logins.
bbcli sidesteps this:

- tokens live in one file guarded by an exclusive lock (`~/.config/bbcli/tokens.json`, `0600`);
- before refreshing, the process re-reads the file — if another process
  already rotated the token, it adopts the new one instead of burning a dead
  refresh token;
- expired access tokens are refreshed proactively (2-minute margin) and
  reactively (retry once after a 401).

Service-account logins (below) have no refresh token to race: their 1-hour
token is renewed by logging in again with the stored key, under the same lock
so processes racing an expiry share one successful re-login.

## Install

On macOS or Linux with [Homebrew](https://brew.sh):

```bash
brew install xiispace/tap/bbcli
```

The formula installs the prebuilt release archive described below and is
updated by every tagged release. To build from source instead — this
requires a Rust toolchain (1.75+); no other dependencies, and no network
access to a Bytebase repo — the catalog is vendored.

```bash
git clone https://github.com/xiispace/bbcli && cd bbcli
cargo build --release
install -m 755 target/release/bbcli /usr/local/bin/   # or anywhere on PATH
```

Tagged releases (`vYYYY.M.D`) publish prebuilt archives for linux and macOS on
`x86_64` and `aarch64`, plus a `SHA256SUMS` covering all of them, so a machine
without a Rust toolchain can install by download instead:

```bash
# with SHA256SUMS and the archive for your platform downloaded side by side:
shasum -a 256 -c SHA256SUMS --ignore-missing      # exits non-zero on a mismatch
tar -xzf bbcli-aarch64-apple-darwin.tar.gz        # ...and on nothing verified
install -m 755 bbcli-aarch64-apple-darwin/bbcli /usr/local/bin/
```

`bbcli` is calendar-versioned, and `bbcli --version` reports two things — its
own version and the Bytebase commit its embedded API catalog was vendored from:

```
bbcli 2026.9.6 (API catalog: bytebase c19b6bf4b46ab9f333bc2790bd8ed7992f9805ea)
```

The second half is what an `unimplemented` error is about: the server serves a
method the catalog does not describe, or vice versa.

## Setup (for Claude Code and other agents)

Five steps from an empty machine to a first query:

1. **Verify the binary** — offline, so this works before any login:

   ```bash
   bbcli --version          # version + the Bytebase commit the catalog describes
   bbcli search             # lists every service
   ```

2. **Log in** once, naming the server as a context:

   ```bash
   bbcli login --context https://bytebase.example.com --as prod
   ```

   Opens a browser for OAuth2 consent. Add `--insecure` for self-signed TLS.

3. **Verify the connection** — exits non-zero if anything is unusable, so it
   works as an agent or CI gate:

   ```bash
   bbcli config check
   ```

4. **Install the agent skill** so the agent knows these commands exist:

   ```bash
   bbcli install-skill                          # ~/.claude/skills/bytebase/SKILL.md
   bbcli install-skill --dest .claude/skills/bytebase/SKILL.md   # or project-level
   ```

   The skill text ships inside the binary, so re-running this after an upgrade
   is what keeps the installed copy from describing an older bbcli. Re-running
   with nothing to change is a no-op; `--force` overwrites a copy you edited.

5. **Run the first query** — name the database, not its resource path:

   ```bash
   bbcli schema employee                        # what is in there
   bbcli query employee 'SELECT count(*) FROM orders'
   ```

   `query` and `schema` resolve `employee` to
   `instances/<instance>/databases/<database>` themselves. Anything they do
   not cover goes through `bbcli api`:

   ```bash
   bbcli skill query                            # the full flow, offline
   bbcli api WorkspaceService/GetWorkspace --args '{"name": "workspaces/-"}'
   bbcli api DatabaseService/ListDatabases --args '{"parent": "workspaces/<id>"}'
   ```

   `workspaces/-` resolves to your own workspace on `GetWorkspace` only.
   `ListDatabases` wants the concrete id and answers `workspace mismatch`
   for the wildcard — which is why `query` and `schema` look it up first.

## Usage

```bash
bbcli search                                   # all services (offline)
bbcli search --service SQLService              # methods of one service
bbcli search --operation-id SQLService/Query   # request fields of a method
bbcli search --schema QueryRequest             # one message type

bbcli query employee 'SELECT * FROM orders LIMIT 5'   # resolves the database by name
bbcli query employee 'SELECT 1' --instance prod-pg --limit 20
bbcli schema employee                          # compact overview
bbcli schema employee --table orders           # one table in full detail
bbcli change propose employee \
  --sql 'ALTER TABLE orders ADD COLUMN note text' --title 'Add note'

bbcli api SQLService/Query --args '{
  "name": "instances/e1/databases/db",
  "statement": "SELECT 1"
}'
bbcli api SheetService/CreateSheet --args-file - <<'JSON'   # large payloads via stdin
{"parent": "projects/p1", "sheet": {"title": "t", "content": "..."}}
JSON

bbcli skill query                              # bundled task guide
```

## Commands

| Command | Description |
|---|---|
| `query <database> <statement> [--file F] [--instance I] [--project P] [--limit N]` | Run one read-only statement: resolves the database by name, picks the READ_ONLY data source, and flattens the rows into plain JSON with an exact `truncated` flag |
| `schema <database> [--instance I] [--project P] [--schema S] [--table T] [--include summary\|columns\|details]` | Schema of a database: a compact per-table overview, or one table with its columns, indexes and foreign keys (`--table` implies `--include details`) |
| `change propose <database> (--sql TEXT \| --file F) --title T [--reason R]` | Sheet → plan → plan checks in one command, stopping at the plan (no issue, no rollout; open those with `api`). Reports the check verdict and `nextAction` |
| `api <Service/Method> [--args JSON \| --args-file F]` | Direct Connect call, prints the JSON response; non-2xx exits 1 with the server's message |
| `search [--service S \| --operation-id O \| --schema T]` | Offline API catalog (embedded OpenAPI spec) |
| `skill [name]` | Offline task guides (query, database-change, grant-permission) |
| `install-skill [--dest F] [--force]` | Write the bundled agent skill (`SKILL.md`) to the agent's skills directory; default `~/.claude/skills/bytebase/SKILL.md` |
| `config view` | Show the effective server (and its source) plus all logged-in servers |
| `config use <name-or-url>` | Switch the active context (must already be logged in) |
| `config check` | Verify connectivity and credentials; exits non-zero if unusable — usable as an agent/CI gate |
| `config path` | Print the credential file path |
| `login [--as <name>]` | OAuth2 login: RFC 7591 dynamic client registration → browser consent (PKCE S256) → token exchange, via the loopback callback or a pasted redirect URL; `--as` names the server as a context |
| `login --service-account <email> [--as <name>]` | Log in as a Bytebase service account: the key (`bbs_...`) is read from stdin, exchanged through `AuthService/Login`, and stored so the 1-hour token renews itself. See [Acting as a service account](#acting-as-a-service-account) |
| `status` | List stored credentials with token expiry (and, for a service account, its email) |
| `logout` | Remove local credentials (drops contexts pointing at them); for an OAuth login, also revoke the refresh token server-side. A service key stays valid until rotated in Bytebase |

## Acting as a service account

To have an agent work under narrower permissions than your own, create a
service account in Bytebase (project-level ones are scoped to that project),
grant it only the roles the agent needs, and log the agent's environment in
with its key:

```bash
op read op://vault/bytebase-agent/key \
  | bbcli login --context https://bytebase.example.com --as agent \
      --service-account agent@hr.service.bytebase.com
```

The key is read from stdin — with echo off when stdin is a terminal — so it
never sits in argv, shell history or an environment variable an agent might
print. It is stored in `tokens.json` (`0600`) because, unlike a refresh token,
it does not expire: bbcli uses it to log in again whenever the 1-hour token
runs out or is rejected. `logout` removes it locally; to revoke it, rotate or
delete it in Bytebase.

Credentials are keyed by server URL, so logging a server in as a service
account replaces any browser login for that server.

## Logging in when the browser is elsewhere

A remote box, a container, a machine reached over SSH: the browser cannot
reach that host's `127.0.0.1`. No port forwarding needed — `bbcli login`
accepts the redirect by paste, and takes whichever arrives first:

```
$ bbcli login --context https://bytebase.example.com --as prod
Open this URL to authorize:
  https://bytebase.example.com/api/oauth2/authorize?...

If the browser is on another machine, open that URL there. The redirect to
  http://127.0.0.1:38123/callback
will fail to load — that is expected. Copy the full address from the browser's
address bar and paste it here.

Waiting up to 10 minutes for the callback or a pasted URL...
```

Open the URL in any browser, approve, and the browser lands on a page that
fails to load. That failure is the point: the authorization code is in the
address bar. Copy the whole address, paste it into the waiting prompt, done.

This is not a weaker flow. The PKCE `code_verifier` never leaves the host
running bbcli, so the pasted code cannot be redeemed by anyone who intercepts
it, and `state` is checked exactly as it is on the loopback path. A bare code
is rejected — paste the whole URL, which is what the address bar holds.

## Multiple servers (contexts)

Name each server at login, then address it by name anywhere a server is
accepted (`--context`, `BBCLI_SERVER`, `config use`, `.bbcli`):

```bash
bbcli login --context https://bytebase.example.com --as prod
bbcli login --context https://staging.example.com --as staging

bbcli config use prod                 # switch the global default
bbcli api SQLService/Query --context staging --args '{...}'
```

For per-project defaults, drop a `.bbcli` file (one line: a context
name or URL) at the project root — bbcli walks up from the working directory,
gcx-style:

```bash
echo staging > /path/to/project/.bbcli
cd /path/to/project && bbcli api SQLService/Query --args '{...}'   # hits staging
```

Selection precedence: `--context` flag → `BBCLI_SERVER` env → nearest
`.bbcli` file → the global default (active context, else the most
recent login). `bbcli config view` shows which one is in effect and lists all
contexts.

One credential per server URL: contexts are references, so two contexts on
the same URL share credentials (the later login overwrites the earlier).
Distinct identities on one server are not supported — point them at distinct
URLs/ports instead.

## Flags

| Flag | Applies to | Description |
|---|---|---|
| `--context <name-or-url>` | every command that reaches the server | Context name or server base URL; env `BBCLI_SERVER` (a URL, for CI); otherwise the `.bbcli` file or the active context |
| `--insecure` | all network | Accept invalid TLS certificates (self-signed deployments) |
| `--timeout <seconds>` | every command that reaches the server | Fail the call after N seconds; env `BBCLI_TIMEOUT`. Unset by default — a client timeout does **not** cancel server-side work, so check the resource's status before retrying |
| `--no-browser` | login | Print the authorization URL instead of opening a browser. Pasting the redirect works either way — see [Logging in when the browser is elsewhere](#logging-in-when-the-browser-is-elsewhere) |

## Storage

Two files side by side (gcx-style split of secrets from configuration):

- **`config.yaml`** — named contexts and the active one. No secrets; safe to
  copy, diff, and edit by hand. Override with `BBCLI_CONFIG`:

  ```yaml
  version: 1
  current-context: prod
  contexts:
    prod:
      server: https://bytebase.example.com
    staging:
      server: https://staging.example.com
  ```
- **`tokens.json`** — credentials only (OAuth2 tokens, or a service
  account's key and current token), keyed by server URL,
  permissions `0600`, guarded by an advisory file lock shared across bbcli
  processes. Override with `BBCLI_TOKEN_FILE`.

Locations (gcx-style, shown by `bbcli config path`): `~/.config/bbcli/` on
macOS and Linux (or `$XDG_CONFIG_HOME/bbcli/` when set); the OS config dir on
Windows. Refresh-token expiry is tracked locally as issue-time + 30 days (the
server does not return it in the token response).

## Errors

A failed `api` call exits non-zero and prints the Connect code, the server's
message, any `details`, and the action that resolves that code:

```
HTTP 403 Forbidden from /bytebase.v1.SQLService/Query [permission_denied]: ...
  the account lacks the required role: see `bbcli skill grant-permission`
```

The code is what decides the next step — `unauthenticated` means re-login,
`invalid_argument` means re-check the fields with `bbcli search`,
`permission_denied` means request access — so an agent never has to infer
intent from prose. stdout stays pure JSON; diagnostics and the resolved target
server go to stderr.

`query`, `schema` and `change propose` can also refuse before reaching the
server, and those codes are UPPER_SNAKE so you can tell the two apart at a
glance — lowercase came from Bytebase, uppercase from bbcli:

```
[AMBIGUOUS_TARGET] 2 databases match "emp"; narrow with --instance/--project or pass the full resource name:
  instances/my1/databases/employee_archive  (MYSQL, projects/hr)
  instances/pg1/databases/employee  (POSTGRES, projects/hr)
```

`AMBIGUOUS_TARGET`, `DATABASE_NOT_FOUND`, `TABLE_NOT_FOUND`,
`AMBIGUOUS_TABLE` and `QUERY_ERROR` each name what to change. The
`*_CREATE_FAILED` codes from `change propose` also list what already exists
(`created so far: sheet=...`) — nothing is rolled back, so those
resources are yours to reuse or clean up.

## Limitations

- **Login needs a person.** A browser login needs a browser somewhere (not
  necessarily on the same host); a service-account login needs someone to
  supply the key once. Service accounts exist so an agent can act under a
  narrower role — bbcli still targets interactive agents, not CI, and has no
  workload-identity (OIDC) exchange.
- Unary RPCs only — Connect JSON streaming endpoints are not covered (rarely
  relevant for one-shot CLI commands).
- The embedded catalog is a vendored snapshot (`vendor/bytebase/`), not the
  live server's surface. `bbcli --version` names the commit; an
  `unimplemented` error means the server and the snapshot disagree. Re-sync
  with `scripts/sync_vendor.sh` and rebuild.
- Task guides are written in MCP tool syntax; `bbcli skill <name>` prints the
  MCP→bbcli translation above every guide rather than rewriting them, so they
  stay diffable against the upstream sources.

## Testing

```bash
cargo test                          # unit tests (method paths, catalog, token store, PKCE)
cargo build && python3 scripts/e2e_test.py   # end-to-end against a mock Connect server
```

The E2E script spins up an in-process mock of the OAuth2 endpoints and a
Connect endpoint and `/mcp`, and verifies the full lifecycle: login (registration + PKCE
+ code exchange), `api` calls (args/args-file/error propagation), the friendly
commands (`query` resolution and truncation, `schema` summary vs drill-down,
the `change propose` chain stopping at the plan), 401-triggered refresh and
replay, cross-process refresh-token adoption, logout/revocation, and the
service-account login and its renewal.

CI (`.github/workflows/ci.yml`) runs clippy and the unit tests on Linux, macOS
and Windows, `cargo fmt --check` once, and the E2E script on the two Unix
runners — it drives the pasted-redirect path through `os.mkfifo`, which
Windows has no equivalent for.

Design constraints and the invariants behind the credential handling are
written up in [CLAUDE.md](./CLAUDE.md) — worth a skim before changing the
token store or the login flow.

## License

bbcli is Apache-2.0 (`LICENSE`).

`vendor/bytebase/` is copied verbatim from
[bytebase/bytebase](https://github.com/bytebase/bytebase) and redistributed
under its MIT Expat license — see `vendor/bytebase/LICENSE` and
`vendor/bytebase/SOURCE.md` for the source paths and the synced commit.
