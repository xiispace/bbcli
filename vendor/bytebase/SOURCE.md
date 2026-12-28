# Vendored Bytebase resources

Copied verbatim from the Bytebase monorepo; embedded into the binary at build
time (`include_str!`) so `bbcli search` works offline.

| File | Source path in bytebase/bytebase |
|---|---|
| `openapi.yaml` | `backend/api/mcp/gen/openapi.yaml` (generated from proto by buf) |

Synced from commit `928cfc0e52970613f9cec497b15157f9ccc726ab` (2026-12-17).

`bbcli --version` and `bbcli search` report this commit, so an agent can tell
which API surface the catalog describes.

## Re-syncing

```bash
scripts/sync_vendor.sh /path/to/bytebase
```

The script copies the catalog, rewrites the commit above, and leaves the
result for review — the catalog is only as current as this sync.
