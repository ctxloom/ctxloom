#!/usr/bin/env bash
# Rule 6's buffered-entry token (owner ruling 2026-12-05): `Recorded::pending`,
# the token of a recorded turn the pending-messages buffer still holds unfed,
# is called in the daemon's feed module and nowhere else. Every other token is
# minted from an answer that recorded the gate's fact (`daemon_application::answered`,
# `Recorded::applied`), tests included: a test mints with
# `Recorded::applied(gate, true).expect(..)`.
#
# The rule is ast-grep's (scripts/feed-pending-rules/): a path ending
# `Recorded::pending`, in a call or taken as a value, in any Rust file under
# crates/ (a `*.test.rs` too). The one file allowed is the feed module's.
#
# Usage: feed-pending-check.sh [root]   (root defaults to the repository)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"
allowed=crates/core/application/daemon-application/src/feed.rs
config="$here/feed-pending-rules/sgconfig.yml"

command -v ast-grep >/dev/null 2>&1 || {
  echo "FAIL lint-feed-pending: ast-grep is not on PATH (cargo install ast-grep)" >&2
  exit 1
}
command -v jq >/dev/null 2>&1 || { echo "FAIL lint-feed-pending: jq is not on PATH" >&2; exit 1; }
[ -d crates ] || { echo "ok   lint-feed-pending (nothing to scan)"; exit 0; }

found=0
while IFS=$'\t' read -r file line text; do
  [ -n "$file" ] || continue
  [ "$file" = "$allowed" ] && continue
  echo "$file:$line: $text"
  found=$((found + 1))
done < <(ast-grep scan --config "$config" --json=stream crates 2>/dev/null \
  | jq -r '[.file, (.range.start.line + 1), (.text | gsub("\\s+"; " "))] | @tsv' \
  | sort -t$'\t' -k1,1 -k2,2n)

if [ "$found" -gt 0 ]; then
  echo "FAIL lint-feed-pending: $found use(s) of Recorded::pending outside $allowed; mint the token from the answer that recorded the gate's fact (daemon_application::answered, Recorded::applied)" >&2
  exit 1
fi
echo "ok   lint-feed-pending (only $allowed takes it)"
