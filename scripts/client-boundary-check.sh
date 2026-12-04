#!/usr/bin/env bash
# The client-boundary ledger is shrink-only (owner ruling 2026-12-03). arch-lint
# (`just lint-arch`) already fails an edge the rules refuse and is not listed,
# and a listed exception matching no edge (stale). It cannot say an exception
# was ADDED, so this check does, over the ledger: every normal `[[exception]]`
# of arch-rules.toml whose `from` is a crate under crates/adapters/driving or
# crates/root/lib.
#   - each entry's reason must end `retires: <the RPC or unit that deletes it>`;
#   - each entry must already be in the ledger of the base (the merge-base with
#     main, else HEAD when HEAD is main or no main exists): no entry is added.
# A base whose arch-rules.toml has no ledger marker line (`CLIENT-BOUNDARY
# LEDGER`) predates the ledger: the first ledger is accepted and said.
# CLIENT_BOUNDARY_BASE=<ref> names the base (the self-test's seam).
#
# Usage: client-boundary-check.sh [root]
set -euo pipefail
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"
rules=arch-rules.toml
marker='THE CLIENT-BOUNDARY LEDGER'

# "<from>|<to>|<reason>" per ledger entry of a rules file on stdin.
ledger() {
  python3 -I -c '
import sys, tomllib, os
d = tomllib.loads(sys.stdin.read())
top = sys.argv[1]
def client(name):
    return any(os.path.isdir(os.path.join(top, "crates", r, name)) for r in ("adapters/driving", "root/lib"))
for e in d.get("exception", []):
    if e.get("kind", "normal") == "normal" and client(e["from"]):
        print("%s|%s|%s" % (e["from"], e["to"], e.get("reason", "").replace("\n", " ")))
' "$top"
}

current=$(ledger < "$rules")
fail=0

while IFS='|' read -r from to reason; do
  [ -n "$from" ] || continue
  case "$reason" in
    *"retires: "?*) ;;
    *) echo "FAIL lint-client-boundary: $from -> $to has no 'retires: <RPC or unit>' in its reason" >&2; fail=1 ;;
  esac
done <<< "$current"

base=${CLIENT_BOUNDARY_BASE:-}
if [ -z "$base" ]; then
  for m in main origin/main; do
    if git rev-parse --verify -q "$m" >/dev/null; then base=$(git merge-base HEAD "$m"); break; fi
  done
  base=${base:-HEAD}
fi
if base_rules=$(git show "$base:$rules" 2>/dev/null) && grep -q "$marker" <<< "$base_rules"; then
  old=$(ledger <<< "$base_rules")
  while IFS='|' read -r from to _; do
    [ -n "$from" ] || continue
    if ! grep -q "^$from|$to|" <<< "$old"; then
      echo "FAIL lint-client-boundary: ledger entry $from -> $to is not in the base ($base): the ledger only shrinks; move the code behind a daemon RPC instead" >&2
      fail=1
    fi
  done <<< "$current"
  basis="base ${base:0:9}"
else
  basis="no ledger at base ${base:0:9}, first ledger accepted"
fi

[ "$fail" -eq 0 ] || exit 1
n=$(grep -c . <<< "$current" || true)
echo "ok   lint-client-boundary ($n ledger entries, shrink-only against $basis)"
