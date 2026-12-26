#!/usr/bin/env bash
# Rule 6's cited token (design D12 (i), owner ruling 2026-12-08):
# `Recorded::cited`, the token a runner holds for the page the daemon cited
# when it told it to feed or clear, is called in the runner's engine feed and
# in the constructor's own tests, and nowhere else. Every other token is
# minted from an answer that recorded the gate's fact (`daemon_application::answered`,
# `Recorded::applied`).
#
# The rule is ast-grep's (scripts/feed-cited-rules/): a path ending
# `Recorded::cited`, in a call or taken as a value, in any Rust file under
# crates/ (a `*.test.rs` too). The files allowed are the two named below.
#
# Usage: feed-cited-check.sh [root]   (root defaults to the repository)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"
allowed=crates/root/compose/ctxloom-compose/src/runner/engine.rs
own_tests=crates/core/feed/agent-feed-port/src/lib.test.rs
config="$here/feed-cited-rules/sgconfig.yml"

command -v ast-grep >/dev/null 2>&1 || {
  echo "FAIL lint-feed-cited: ast-grep is not on PATH (cargo install ast-grep)" >&2
  exit 1
}
command -v jq >/dev/null 2>&1 || { echo "FAIL lint-feed-cited: jq is not on PATH" >&2; exit 1; }
[ -d crates ] || { echo "ok   lint-feed-cited (nothing to scan)"; exit 0; }

found=0
while IFS=$'\t' read -r file line text; do
  [ -n "$file" ] || continue
  [ "$file" = "$allowed" ] && continue
  [ "$file" = "$own_tests" ] && continue
  echo "$file:$line: $text"
  found=$((found + 1))
done < <(ast-grep scan --config "$config" --json=stream crates 2>/dev/null \
  | jq -r '[.file, (.range.start.line + 1), (.text | gsub("\\s+"; " "))] | @tsv' \
  | sort -t$'\t' -k1,1 -k2,2n)

if [ "$found" -gt 0 ]; then
  echo "FAIL lint-feed-cited: $found use(s) of Recorded::cited outside $allowed and $own_tests; mint the token from the answer that recorded the gate's fact (daemon_application::answered, Recorded::applied)" >&2
  exit 1
fi
echo "ok   lint-feed-cited (only $allowed takes it)"
