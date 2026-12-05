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
#
# TRANSITIVE REACH (owner ruling D20): a frontend may reach only client-class
# crates, by ANY path. The ledger above covers a frontend's own edges; this
# check walks the normal-dependency graph from every frontend through client-
# class crates (`[classes]` client, client_infra, presentation, support, reached, and
# core/wire) and reads each edge that leaves them: a client-class crate
# depending on a crate that is not, which every frontend above it then
# compiles. Each such first hop is a `[[entry]]` of
# client-boundary-transitive.toml (from, to, reason ending `retires: <unit>`); what
# lies past that hop is implied by it. Same discipline as the ledger: an unlisted hop and
# a listed hop that is not an edge fail, and once the base carries the
# `THE TRANSITIVE CLIENT LEDGER` marker no entry is added.
#
# Usage: client-boundary-check.sh [root]
set -euo pipefail
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"
rules=arch-rules.toml
marker='THE CLIENT-BOUNDARY LEDGER'
tmarker='THE TRANSITIVE CLIENT LEDGER'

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

# "<from>|<to>" per real first hop out of the client class, "<from>|<to>|<reason>"
# per listed `[[entry]]`; selected by the first argument.
transitive() {
  python3 -I -c '
import sys, os, json, tomllib, fnmatch, subprocess
mode, top = sys.argv[1], sys.argv[2]
rules = tomllib.loads(open("arch-rules.toml").read())
listed = tomllib.loads(sys.stdin.read()).get("entry", [])
if mode == "listed":
    for e in listed:
        print("%s|%s|%s" % (e["from"], e["to"], e.get("reason", "").replace("\n", " ")))
    sys.exit(0)
cl = rules.get("classes", {})
meta = json.loads(subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline"],
                                 cwd=top, check=True, capture_output=True, text=True).stdout)
pk = {p["name"]: p for p in meta["packages"]}
def role(p):
    parts = os.path.dirname(p["manifest_path"]).split("/crates/")[-1].split("/")
    return "/".join(parts[:2])
roles = {n: role(p) for n, p in pk.items()}
def deps(n):
    return sorted({d["name"] for d in pk[n]["dependencies"] if d["name"] in pk and d.get("kind") in (None, "normal")})
def clientish(n):
    pres = cl.get("presentation", [])
    return (n in cl.get("client", []) or n in cl.get("client_infra", []) or n in cl.get("support", []) or n in cl.get("reached", [])
            or any(fnmatch.fnmatch(n, x) for x in pres) or roles[n] == "core/wire")
fronts = {n for n in pk if roles[n] in ("adapters/driving", "root/lib")}
seen, hops, stack = set(), set(), sorted(fronts)
while stack:
    a = stack.pop()
    if a in seen:
        continue
    seen.add(a)
    for b in deps(a):
        if b in fronts or clientish(b):
            stack.append(b)
        elif a not in fronts:
            hops.add((a, b))
for a, b in sorted(hops):
    print("%s|%s" % (a, b))
' "$1" "$top"
}

tfile=client-boundary-transitive.toml
tfile_text=$(cat "$tfile" 2>/dev/null || true)
real_hops=$(transitive hops <<< "$tfile_text")
listed=$(transitive listed <<< "$tfile_text")
while IFS='|' read -r from to reason; do
  [ -n "$from" ] || continue
  case "$reason" in
    *"retires: "?*) ;;
    *) echo "FAIL lint-client-boundary: transitive $from -> $to has no 'retires: <unit>' in its reason" >&2; fail=1 ;;
  esac
  grep -qx "$from|$to" <<< "$real_hops" || { echo "FAIL lint-client-boundary: transitive entry $from -> $to matches no edge (stale): delete it" >&2; fail=1; }
done <<< "$listed"
while IFS='|' read -r from to; do
  [ -n "$from" ] || continue
  grep -q "^$from|$to|" <<< "$listed" || { echo "FAIL lint-client-boundary: client-class $from depends on $to, which is not client-class, so every frontend above it compiles $to: add an [[entry]] to client-boundary-transitive.toml with 'retires:', or cut the edge" >&2; fail=1; }
done <<< "$real_hops"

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
  if base_t=$(git show "$base:$tfile" 2>/dev/null) && grep -q "$tmarker" <<< "$base_t"; then
    oldt=$(transitive listed <<< "$base_t")
    while IFS='|' read -r from to _; do
      [ -n "$from" ] || continue
      grep -q "^$from|$to|" <<< "$oldt" || { echo "FAIL lint-client-boundary: transitive entry $from -> $to is not in the base ($base): the list only shrinks" >&2; fail=1; }
    done <<< "$listed"
  fi
else
  basis="no ledger at base ${base:0:9}, first ledger accepted"
fi

[ "$fail" -eq 0 ] || exit 1
n=$(grep -c . <<< "$current" || true)
nt=$(grep -c . <<< "$listed" || true)
echo "ok   lint-client-boundary ($n ledger entries, $nt transitive, shrink-only against $basis)"
