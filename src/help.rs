//! The long half of each command's `--help`: examples, output fields, and
//! what to do next. `-h` stays a flag list.
//!
//! This is where an agent reads about one command, so `SKILL.md` carries only
//! what spans commands or must be known before any of them runs.

pub const QUERY: &str = r#"Examples:
  bbcli query employee 'SELECT count(*) FROM orders'
  bbcli query employee 'SELECT * FROM orders' --instance prod-pg --limit 500
  bbcli query employee --file report.sql

Output (JSON on stdout):
  database, dataSourceId   What the name resolved to. A read-only data source
                           is preferred over the admin one.
  columns, columnTypes     One entry per column.
  rows, rowCount           Rows are arrays in column order.
  maskedColumns            Columns whose values were masked: column, index into
                           each row, and why. Empty when none. Not reported for
                           MongoDB, CosmosDB and Elasticsearch.
  truncated                True when there were more rows than --limit. Raise it
                           or narrow the WHERE; the rows shown are not all.
  latencyMs

Notes:
  - Check the table first with `bbcli schema <database> --table <table>`.
  - Reads only. Send DML and DDL through `bbcli change propose`, where they are
    reviewed. For a browser login the server refuses them here.
  - A masked value (`******`, `**rn**`, or a hash) is a placeholder, not data.
    Never filter on it, write it back, or try to undo it. Show it in backticks:
    `**rn**` renders as bold otherwise.
  - Send one statement per call. Only the first result set is returned; others
    are announced on stderr.

Errors:
  [AMBIGUOUS_TARGET]    Several databases match. Use --instance or --project, or
                        a full name from the list printed. Never pick at random.
  [DATABASE_NOT_FOUND]  Nothing this account can read matched. The error prints
                        the command that lists what it can.
  [QUERY_ERROR]         The statement failed or was refused. If lines about
                        missing permissions follow, tell the user which ones;
                        otherwise fix the SQL. Do not retry it unchanged."#;

pub const SCHEMA: &str = r#"Examples:
  bbcli schema employee                      Every table, compact
  bbcli schema employee --table orders       One table in full
  bbcli schema employee --include columns    Every table with its columns

Output (JSON on stdout):
  Without --table: `schemas`, each with its tables and view names.
  With --table: `table`, that one table.
  truncated: true means a schema has more than 200 tables and the rest were
  left out (--include columns or details only). Use --table for the one you need.

Notes:
  - Start with the summary, then drill into the tables you need: details for a
    whole database can be very large.

Errors:
  [TABLE_NOT_FOUND]     Run again without --table; the error lists near misses.
  [AMBIGUOUS_TABLE]     The name exists in several schemas. Add --schema.
  [AMBIGUOUS_TARGET], [DATABASE_NOT_FOUND]  As for `bbcli query`."#;

pub const CHANGE_PROPOSE: &str = r#"Example:
  bbcli change propose employee \
    --sql 'ALTER TABLE orders ADD COLUMN note text' \
    --title 'Add orders.note' --reason 'TICKET-1234'

Output (JSON on stdout):
  database, project, sheet, plan, issue
                           Full resource names, usable with `bbcli api`.
  planChecks               status, summary and results of the checks.
  links.issue, links.plan  Pages to open in a browser.
  nextAction               What to do now:
    HAND_OFF_ISSUE     The issue is open. Give the user links.issue, to pass to
                       whoever approves and runs the change, along with any
                       warnings. You are done: do not approve it or run it.
    WAIT_PLAN_CHECK    Still checking, so there is no issue yet. Read
                       planChecks.planCheckRun in a moment with
                       `bbcli api PlanService/GetPlanCheckRun`. Once it is DONE
                       without errors, open the issue by passing createIssueArgs
                       to `bbcli api IssueService/CreateIssue --args`. Do not run
                       propose again: it creates a second plan.
    FIX_SQL_AND_RETRY  A check failed, so no issue was opened. Read
                       planChecks.results, fix the SQL and propose again.

Before you run it, tell the user the database, the SQL and, for an UPDATE or
DELETE, how many rows it matches (`bbcli query` with the same WHERE). Put what
the approver needs in --reason: why, the expected row count, how to undo it.

Several databases, one change: skip this command. Create one sheet and one plan,
with a spec per database, then the issue.
  bbcli api SheetService/CreateSheet --args '{
    "parent": "<project>", "sheet": {"content": "<SQL in base64>"}
  }'
  bbcli api PlanService/CreatePlan --args '{
    "parent": "<project>",
    "plan": {"title": "Add orders.note", "specs": [
      {"id": "dev",  "changeDatabaseConfig": {"targets": ["instances/dev/databases/shop"],  "sheet": "<sheet>"}},
      {"id": "prod", "changeDatabaseConfig": {"targets": ["instances/prod/databases/shop"], "sheet": "<sheet>"}}
    ]}
  }'
  bbcli api IssueService/CreateIssue --args '{
    "parent": "<project>",
    "issue": {"title": "Add orders.note", "type": "DATABASE_CHANGE", "plan": "<plan>"}
  }'
  `targets` also takes a group: ["projects/{project}/databaseGroups/{group}"].

Notes:
  - Never put a masked value in the SQL: it would overwrite the real one. Only
    `******` is recognised and refused; `**rn**` or a hash is not.
  - Some servers create the rollout together with the plan. Nothing runs until
    someone starts its task. If the user wants no trace, check it with
    `bbcli api RolloutService/GetRollout --args '{"name": "<plan>/rollout"}'`
    and report it. `RolloutService/BatchSkipTasks` skips a task for good.
  - Sheets, plans and issues cannot be deleted. An issue can be CANCELED unless
    it is DONE.

Errors:
  [MASKED_VALUE_IN_SQL]  Nothing was created. Ask the user for the real value.
  [SHEET_CREATE_FAILED], [PLAN_CREATE_FAILED], [ISSUE_CREATE_FAILED]
      The Connect code quoted in the message is the cause. Whatever is listed
      after `created so far:` exists and stays: reuse it, or tell the user."#;

pub const API: &str = r#"Look the fields up first, never guess them:
  bbcli search --operation-id InstanceService/GetInstance
  bbcli api InstanceService/GetInstance --args '{"name": "instances/e1"}'

Large bodies, such as base64 sheet content, go on stdin:
  bbcli api SheetService/CreateSheet --args-file - < body.json

The response is JSON on stdout. On failure stdout is empty, the exit code is 1,
and stderr has the server's code in brackets. The code decides what to do:
  unauthenticated     Ask the user to log in again. Do not retry.
  permission_denied   If the message names MCP, the workspace does not allow
                      the method for browser logins and a role will not help.
                      Otherwise the account lacks a role. Tell the user.
  invalid_argument    Check the fields with `bbcli search --operation-id`.
  not_found           The name is wrong. List the parent collection.
  aborted             It changed since you read it. Read it again and redo.
  unimplemented       The server is older or newer than the embedded catalog.
  unavailable, deadline_exceeded
                      Temporary. Before repeating a write, check whether it
                      took effect.

Unary methods only; streaming ones are not supported."#;

pub const SEARCH: &str = r#"Examples:
  bbcli search                                   All services
  bbcli search --service SQLService              Methods of one service
  bbcli search --operation-id SQLService/Query   Request fields of one method
  bbcli search --schema QueryRequest             One message type

Reading the output:
  - Field names are camelCase, exactly as `bbcli api --args` takes them.
  - The indented lines under a field hold its resource-name format and limits.
  - (optional) means the field can be left unset, not a different type.

The catalog is a snapshot; `bbcli --version` names the Bytebase commit."#;
