# bbcli

A CLI for a Bytebase server, built to be driven by coding agents (Claude Code
and friends) through plain Bash. `bbcli api` speaks the [Connect JSON
protocol](https://connectrpc.com/docs/protocol) straight to Bytebase's v1 API,
or relays the call through the server's `/mcp` endpoint for a browser login;
`bbcli search` serves a vendored API catalog offline. The agent learns the surface from `skills/bytebase/SKILL.md`, which
`bbcli install-skill` writes into the agent's skills directory.

Layout: `src/main.rs` (clap dispatch) → `src/client.rs` (Connect calls, token
refresh, choice of transport) ← `src/mcp.rs` (`call_api` messages) +
`src/oauth.rs` (registration, PKCE, token exchange) +
`src/store.rs` (locked credential/config files). `src/search.rs` reads the
embedded OpenAPI catalog; `src/agent_skill.rs` installs the embedded skill.
The friendly subcommands live one per file, each mirroring the upstream MCP
tool it stands in for: `src/resolve.rs` (database short name → resource name
+ data source; shared), `src/query.rs` (`query_database`), `src/schema.rs`
(`get_schema`), `src/change.rs` (`propose_database_change`). They compose
`client::ApiClient` calls and never speak HTTP themselves.

## Design constraints (do not revisit without discussion)

These are settled trade-offs, not gaps waiting to be filled.

- **The credential picks the transport.** A service account posts
  `/bytebase.v1.{Service}/{Method}` directly (Bytebase serves every v1 service
  as a Connect handler, `backend/server/grpc_routes.go`): one round trip, no
  envelope. A browser login goes through `call_api` at `/mcp`, because since
  3.22 `checkTokenAudience` (`backend/api/auth/auth.go`) refuses OAuth tokens
  on the v1 API. Older servers take them at `/mcp` too, so there is no version
  check and no fallback. `call_api` is the only MCP tool used: it relays the
  v1 status and Connect body, so results, codes and hints stay the same on
  both paths; the server's own `query_database` and kin would fork them.
  Don't route service accounts through `/mcp` — that only adds the workspace's
  MCP policy and three round trips. bbcli is also deliberately
  **not registered as an MCP server** with any agent host — a host that
  registers one loads every tool schema into the model's context on every
  turn. A skill loads lazily instead, and the agent shells out.

- **The catalog is vendored, not fetched.** `vendor/bytebase/` holds a
  verbatim copy of the OpenAPI catalog in `backend/api/mcp/` (what the MCP
  `search_api` tool serves), embedded with `include_str!` at build time. The build therefore needs nothing but this
  repository, and API discovery costs no round trip. **Never hand-edit
  anything under `vendor/`** — it must stay diffable against upstream. Re-sync
  with `scripts/sync_vendor.sh /path/to/bytebase` from a release tag, which
  also stamps the
  source commit into `vendor/bytebase/COMMIT` (compiled into
  `bbcli --version`) and `SOURCE.md`.

- **Guidance sits where the agent meets it, in three layers.** Output and
  errors say what to do now (`nextAction`, hints). `<command> --help`
  (`src/help.rs`, via `after_long_help`) covers one command in full, at no
  context cost until it is read. `SKILL.md` keeps what spans commands: which
  to use, whole flows, and the safety rules, which must stay there because an
  agent may skip `--help`. Apart from those rules, don't repeat one layer in
  another.

- **Task guidance is ours.** bbcli used to vendor
  upstream's task guides behind a `bbcli skill` command. Upstream deleted them
  in October 2026 (bytebase#21552) because they had gone stale and taught wrong
  steps; it now relies on MCP server instructions and tool descriptions, which
  name tools bbcli does not have. Don't vendor those. A test checks that every
  method named in `SKILL.md` and `help.rs` is in the catalog; check request
  fields against `bbcli search` yourself.

- **Credentials live in a locked file, not an OS keychain.** The problem worth
  solving here is not local secrecy — it is that Bytebase's refresh tokens are
  **single-use and rotated on every refresh**, so concurrent clients sharing
  one credential race the rotation into forced browser re-logins. A keychain
  does not solve that; an exclusive file lock does. See the invariant below.

- **Service accounts, but no unattended machine-identity flow.**
  `login --service-account <email>` exists so an agent can act under a
  narrower Bytebase role than the person driving it — not to make bbcli a CI
  tool. A person still supplies the key once, on stdin (never argv, never an
  env var an agent could print); it is stored as a `Grant::ServiceAccount`
  in `tokens.json` and renews the 1-hour token by re-running
  `AuthService/Login`. There is no workload-identity (OIDC) exchange and no
  client-credentials grant; bbcli targets interactive agents, not CI.

- **Unary RPCs only.** Connect JSON streaming endpoints are out of scope;
  one-shot CLI commands rarely want them.

- **`install-skill` has no host table.** One default path
  (`~/.claude/skills/bytebase/SKILL.md`) plus `--dest` for everything else —
  project-level installs and other agent hosts included. Add a host enum only
  when a second host actually needs different skill *content*, not merely a
  different path.

- **Friendly subcommands must earn their place.** `bbcli api` reaches every
  method, so a dedicated subcommand has to prove it is not the same call with
  renamed flags. Add one only when at least one of these holds:
  (a) it chains two or more API calls and threads state between them
  (`change propose`: sheet → plan → plan checks → issue);
  (b) it reshapes a response the model cannot read economically (`query`
  flattens `RowValue` oneofs; `schema` summarises and truncates metadata);
  (c) it resolves a resource name the model would otherwise look up on every
  task (database short name → `instances/{i}/databases/{d}` + `dataSourceId`).
  A single-call wrapper fails all three — `list-databases`, `get-issue` and
  their kin are `bbcli api`. Two hard rules for the ones that qualify: their
  parameter names mirror the upstream MCP tool they stand in for
  (`query_database`, `get_schema`, `propose_database_change`), so upstream's
  docs carry over; and every underlying call prints the same
  `Method -> server (source: ...)` line `api` does, so the escape hatch stays
  learnable and an agent can always fall back to it. Where upstream's MCP
  server found `call_api` sufficient, so does bbcli — granting a
  role stays a section of `SKILL.md`. The burden of proof is on the new subcommand. There is also no
  second argument syntax (`--arg k=v`): request bodies nest
  (`plan.specs[].changeDatabaseConfig.targets`), and `--args` /
  `--args-file -` already take JSON.

## Non-obvious invariants

- **The refresh race.** `store::edit_tokens` holds the token file's exclusive
  lock across the whole read-refresh-write sequence, `.await`s included, and
  `client::refresh_locked` re-reads the file *inside* that critical section
  before deciding to refresh. That ordering is the whole mechanism: the loser
  of a race blocks, adopts the winner's rotated token, and skips its own
  network refresh instead of burning a dead single-use token. Lock order is
  always memory `Mutex` → file lock, matching `login`'s writer. Do not hoist
  the refresh out of the lock, and do not replace the in-place locked rewrite
  with an atomic rename — renaming moves the file out from under other
  processes' locks.

- **`Grant` is untagged and flattened into `Credentials`.** That keeps an
  OAuth entry's on-disk shape identical to files written before service
  accounts existed — `OAuth` is tried first, so old files keep parsing. A
  service account is renewed under the same `edit_tokens` lock as an OAuth
  refresh even though it has no rotation to race: a successful re-login is
  then shared by the processes queued behind it. A failed one is not (the
  file is unchanged), so each process retries the same dead key. Its failure
  hint names `login --service-account`, never a plain `login` — a browser
  login stores the person's credentials under the same server URL and
  silently replaces the restricted identity. Its `expires_at` comes from the
  JWT's `exp`.

- **An MCP session is opened per process and closed by the command.** The
  server refuses `tools/call` before `initialize`, and keeps an abandoned
  session for an hour, so every command that calls the server ends with
  `ApiClient::close`, on failure too. No client capabilities are declared:
  with them the server may stop mid-call to ask for a confirmation nobody is
  there to answer.

- **`GetWorkspace` proves nothing about a credential.** It answers without
  one. `config check` uses `UserService/GetCurrentUser`, which needs a valid
  token but no role.

- **Refresh-token expiry is a local estimate.** The server issues 30-day
  refresh tokens (`backend/api/oauth2/oauth2.go: refreshTokenExpiry`) but does
  not return the lifetime in the token response, so `refresh_expires_at` is
  issue time + 30 days. `bbcli status` must keep distinguishing an expired
  *access* token (self-healing on next use) from an expired *refresh* token
  (needs a new browser login) — they are not the same event and must never
  share a message.

- **stdout is pure JSON.** Every diagnostic goes to stderr, including the
  `Method -> server (source: ...)` line every `api` call prints. That line is
  how a multi-step agent run confirms it hit the environment it meant to;
  keep it, and keep it on stderr.

- **SIGPIPE is reset to `SIG_DFL` in `main`.** Rust ignores it by default,
  which turns `bbcli ... | head` into a panic.

- **`--timeout` is unset by default, deliberately.** Queries and rollouts can
  legitimately run for minutes. A client-side deadline also does *not* cancel
  server-side work, so the timeout error must keep saying so — otherwise an
  agent retries a change that already took effect.

- **Connect errors keep `code` and `details`, not just `message`.** The code
  decides the next action (re-login / fix fields / request access / retry), so
  `client::recovery_hint` maps each code to the one action that resolves it.
  An agent should never have to infer intent from prose.

- **Two families of error codes, told apart by case.** Connect codes from the
  server stay lowercase (`[permission_denied]`) and pass through
  `client::call` unchanged. Codes the friendly subcommands raise themselves
  are UPPER_SNAKE and named after upstream's (`[AMBIGUOUS_TARGET]`,
  `[DATABASE_NOT_FOUND]`, `[TABLE_NOT_FOUND]`, `[AMBIGUOUS_TABLE]`,
  `[QUERY_ERROR]`, `[SHEET_CREATE_FAILED]`, `[PLAN_CREATE_FAILED]`,
  `[ISSUE_CREATE_FAILED]`), plus `[MASKED_VALUE_IN_SQL]`.
  The case tells the agent who refused: bbcli's own
  resolution, or the server. Both go to stderr with exit 1; stdout stays
  JSON-on-success only.

- **The resolver never picks for the agent.** A full
  `instances/{i}/databases/{d}` name, with or without a leading
  `projects/{p}/` (a project's own instance), skips the listing (one `GetDatabase`);
  a short name goes to `SearchDatabases` with `name.contains` and is matched in
  tiers — exact, then case-insensitive, then substring. `ListDatabases` under
  the workspace needs `bb.databases.list` there, which project roles lack, so
  it is only the fallback when the server has no `SearchDatabases`
  (`client::UnknownMethod`, never any other error). The fallback's parent is
  the concrete `workspaces/{id}`, fetched with one `GetWorkspace` on
  `workspaces/-`:
  `GetWorkspace` is the only method whose request documents that wildcard,
  and a real server answers `permission_denied: workspace mismatch` when
  `ListDatabases` is handed it — which reads to an agent like a missing role
  rather than a malformed parent. A miss prints the listing command that works
  on that server. More than one survivor is
  `AMBIGUOUS_TARGET` with every candidate's full name, engine and project;
  bbcli does not choose, because a wrong guess runs SQL against a database
  nobody named. Data source preference is READ_ONLY over ADMIN, and the
  chosen id is part of the output so the agent can hand it to `api`.

- **`query` asks for `limit + 1` rows and trims to `limit`.** That is what
  makes `truncated` exact instead of "maybe", and it bounds the payload. Only
  the first result set is flattened — one statement per call is the
  contract; extra result sets are announced on stderr rather than silently
  dropped or allowed to change the output shape. `int64`/`uint64` arrive as
  protojson strings and become JSON numbers only when they fit (`serde_json`
  holds i64/u64 exactly); timestamps collapse to the UTC RFC 3339 string in
  `googleTimestamp`, dropping zone and offset because the instant is the
  unambiguous value. A `QueryResult.error` inside a 200 response is a
  failure (`QUERY_ERROR`), not a result.

- **`schema` picks detail client-side and truncates server-side.**
  `--include` defaults to `summary`, or `details` when `--table` is given. In
  `columns`/`details` bulk modes it asks the server for 201 tables per schema
  and trims to 200, so `truncated` is exact (the `query` trick again);
  `summary` is uncapped because the per-table payload is tiny and a silent
  cap would hide tables. The multi-schema engine list is client-side and
  copied from upstream: on MySQL-family engines `--schema` is dropped with a
  stderr note, because the server applies `schema == "x"` as an exact match
  and would return zero tables. Primary-key columns come from the index with
  `primary: true`; `ColumnMetadata` has no such flag.

- **`change propose` stops at the issue and leaves what it created.** The
  sequence is CreateSheet → CreatePlan (`--reason` becomes the `description` of
  both the plan and the issue) → RunPlanChecks (its failure is ignored:
  CreatePlan already starts checks server-side) → poll `GetPlanCheckRun` for at
  most 10 s (announced once, not per tick: ten identical attribution lines
  would bury the trace) → CreateIssue. An agent proposes and a person approves
  and runs, so the issue is always opened; it was once left out as noise, which
  left changes with nobody asked to approve them. It is opened only after the
  checks pass: upstream opens it regardless, and an approver should not be sent
  SQL known to be broken. Upstream can go on to CreateRollout; bbcli
  deliberately does not. So there is no `--rollout`, no approval wait, and no
  `approvalStatus` in the output. A failure at any step names every resource
  created so far (`created so far: sheet=...`) and cleans up nothing — the
  agent or a human decides. `nextAction` comes from the checks alone:
  `HAND_OFF_ISSUE` (clean or warnings only; true whether or not the project
  requires an approval), `WAIT_PLAN_CHECK` (still running — read the check run,
  then send `createIssueArgs`; do not re-propose), `FIX_SQL_AND_RETRY` (an
  error, or a run that failed outright and so verified nothing); none names an
  approve or rollout call. There is no change-type flag: the server detects
  MIGRATE vs SDL from the sheet content, and upstream's `changeType` parameter
  is echoed but unused. Some deployments create the rollout inside `CreatePlan`
  (observed with identical `createTime`s), so a `NOT_STARTED` task can exist
  even though bbcli never asked for one; SKILL.md tells the agent to check the
  rollout when it matters.

- **SQL containing `******` is refused before anything is created**, as
  upstream does. It is what a masked column reads back as, and an approver
  cannot tell it from an intended value. Partial masks and hashes cannot be
  recognised, so the help still warns about those.

- **Field descriptions print with their continuation lines.** proto3 has no
  `required`, so the resource-name formats and constraints an agent must not
  guess (`Format: instances/{instance}/databases/{databaseName}`) live in
  those indented lines. Truncating them is how agents start guessing.

- **`skills/bytebase/SKILL.md` is embedded into the binary** via
  `include_str!` in `src/agent_skill.rs`, so the repo file stays the
  reviewable source of truth and an installed copy can never describe a
  different bbcli than the one that wrote it. Its frontmatter `name:` must
  stay `bytebase` — that is also the install directory name — and
  `description:` is what the model matches on when deciding to load the
  skill. A test asserts both; if you change the skill, keep them intact.

- **`query` does not write for a browser login, and that is fine.** Upstream's
  `call_api` refuses a statement that may write; only its `query_database` tool
  confirms and runs one. Don't switch to that tool to get around it: writes go
  through `change propose`, where they are reviewed.

- **No dev-dependencies.** Tests build scratch paths from
  `std::env::temp_dir()` + `process::id()` + `line!()` and clean up with a
  `Drop` guard. Justify any new `[dependencies]` entry; prefer std.

- **`store` tests mutate process-global env** (`BBCLI_TOKEN_FILE`,
  `BBCLI_CONFIG`), so they serialize on a module-level `FILE_LOCK` and take
  that lock *before* touching the env var. Follow the pattern or they race.

## Working on this

- **Simplicity first.** Minimum code that solves the problem; no abstraction
  for a single caller, no config key without a concrete need. The design
  constraints above exist because things were left out on purpose.
- **Surgical changes.** Touch what the task requires. Don't reformat, rename,
  or "improve" adjacent code in the same change.
- **Tests encode intent.** A test should fail when the *reason* for the
  behavior is broken, not merely when a string changes. The tests in
  `src/agent_skill.rs` are the shape to copy: each name states a decision
  ("reinstalling an identical copy is a no-op"), so the test cannot survive
  that decision being reversed.
- **Comment the why.** The code says what it does; comments carry the reason
  it is that way — especially anything the next reader would otherwise
  "simplify" back into a bug.
- **Never log or print tokens**, and keep them out of error messages.
- **Agent-facing output is an interface.** Error text, the Connect code hints,
  and `SKILL.md` are read by models. Changing their wording is a behavior
  change; update the skill in the same commit as the command it describes.

## Before committing

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings    # must pass clean
cargo test
cargo build && python3 scripts/e2e_test.py   # full lifecycle against a mock server
```

The E2E script needs `os.mkfifo`, so it is Unix-only; CI runs it on Linux and
macOS and the unit tests everywhere.

## Versioning and releases

**Calendar versioning: `YYYY.M.D`.** bbcli wraps a moving upstream and exposes
no library API, so the question a version can usefully answer is "how stale is
this binary", not "is this source-compatible". `2026.9.6` answers it at a
glance; `0.4.2` does not. Cargo requires semver syntax, which **rejects leading
zeros** — `version = "2026.09.06"` fails the build with `invalid leading zero
in minor version number`, so write `2026.9.6`.

**Two axes of identity.** `bbcli --version` prints its own calver *and* the
Bytebase commit the vendored catalog came from:

```
bbcli 2026.9.6 (API catalog: bytebase c19b6bf4b46ab9f333bc2790bd8ed7992f9805ea)
```

Re-syncing `vendor/bytebase/` is therefore a release-worthy change even when no
bbcli code moved — the binary now describes a different API surface, and the
only way a user can tell is for the version to change.

**Cutting a release.** The git tag mirrors the Cargo version, prefixed with
`v`:

1. Make sure CI is green on `main`. `release.yml` builds and publishes; it does
   not re-run the test suite.
2. Bump `Cargo.toml` to today's `YYYY.M.D`, run a build so `Cargo.lock` picks
   it up, and commit both — `release: v2026.9.6`.
3. `git tag v2026.9.6 && git push origin v2026.9.6`.

The workflow's first job refuses to build unless the tag equals
`v$(cargo version)`. That gate exists because the failure it prevents is
silent: binaries reporting a version that exists nowhere on GitHub, which is
precisely what a version is for.

**Homebrew follows the release.** After publishing, `release.yml` regenerates
`Formula/bbcli.rb` in `xiispace/homebrew-tap` from the archives it just
uploaded, pushing with `TAP_DEPLOY_KEY` (a write deploy key on the tap, stored
in this repo's `homebrew-tap` environment). The formula is generated, not
edited in the tap — change it in `release.yml`. Without the secret the step
is skipped with a notice rather than failing the release.

**Release archives carry the vendored notice.** The binary embeds
`vendor/bytebase/` (MIT Expat) via `include_str!`, so every archive ships
`vendor/bytebase/LICENSE` and `SOURCE.md` alongside the binary. Keep that step
in `release.yml` — dropping it makes the distribution non-compliant, not merely
untidy.

**Windows is not in the release matrix.** Four Unix triples are built
(`x86_64`/`aarch64` × linux-gnu/darwin). Nothing has yet proven the crate
builds for `x86_64-pc-windows-msvc`, and a target that fails to build blocks
the release job for every other platform. Add it once the CI test job has been
green on `windows-latest`.

## Conventions

- **Commit messages**: `<scope>: <imperative summary>` — e.g.
  `login: accept the redirect by paste when the browser is elsewhere`. Not
  conventional-commit type prefixes. The body explains *why* the change is
  right, not what the diff shows; it is the durable record of a trade-off.
  No `Co-Authored-By` trailer and no "Generated with Claude Code" footer, in
  commits or PR descriptions.
- **Docs that must move together**: a new or changed command touches
  `src/main.rs`, its text in `src/help.rs`, the README `Commands` table, and `skills/bytebase/SKILL.md`.
  A stale skill is worse than a missing one — the agent follows it either way.
