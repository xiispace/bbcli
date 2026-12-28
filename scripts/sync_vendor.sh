#!/usr/bin/env bash
# Re-sync the vendored Bytebase API catalog.
#
#   scripts/sync_vendor.sh /path/to/bytebase
#
# Check out the latest Bytebase release tag first, not main: the catalog should
# describe servers people run.
#
# Copies the embedded catalog and stamps the source commit into
# vendor/bytebase/SOURCE.md and vendor/bytebase/COMMIT (the latter is
# compiled into `bbcli --version`). Review the diff before committing:
# the catalog is what keeps agents from guessing field names.
set -euo pipefail

repo=${1:?usage: sync_vendor.sh /path/to/bytebase}
src=$repo/backend/api/mcp
dst=$(cd "$(dirname "$0")/.." && pwd)/vendor/bytebase

[ -f "$src/gen/openapi.yaml" ] || { echo "not a bytebase checkout: $repo" >&2; exit 1; }

cp "$src/gen/openapi.yaml" "$dst/openapi.yaml"

commit=$(git -C "$repo" rev-parse HEAD)
date=$(git -C "$repo" log -1 --format=%cd --date=short)
printf '%s' "$commit" > "$dst/COMMIT"
sed -i.bak -E "s/^Synced from commit \`[0-9a-f]+\` \([0-9-]+\)\./Synced from commit \`$commit\` ($date)./" "$dst/SOURCE.md"
rm -f "$dst/SOURCE.md.bak"

echo "synced from $commit ($date)"
git -C "$(dirname "$dst")/.." status --short vendor 2>/dev/null || true
