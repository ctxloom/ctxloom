#!/usr/bin/env bash
# scripts/nats-notices.sh check over fixture trees: the notices the pin's
# binary generated pass; a pin moved to another version, or to another
# binary, with the notices left stale FAILS, and so does a LICENSE that is
# not the one the notices record.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL nats-notices.selftest: $*" >&2; exit 1; }

d=crates/root/compose/ctxloom-compose
tree() { # $1: dir; the checked-in pin, notices and licence, copied.
    mkdir -p "$1/$d"
    cp "$here/../$d/nats-server.pin" "$here/../$d/nats-server.NOTICES" "$here/../$d/nats-server.LICENSE" "$1/$d/"
}
good=$tmp/good
tree "$good"
"$here/nats-notices.sh" check "$good" > "$tmp/out" 2>&1 || fail "the checked-in notices fail: $(cat "$tmp/out")"

# The pin moves to another version: the notices are stale.
moved=$tmp/moved
tree "$moved"
sed -i 's/^version=.*/version=v9.9.9/' "$moved/$d/nats-server.pin"
if "$here/nats-notices.sh" check "$moved" > "$tmp/out" 2>&1; then fail "a moved pin with stale notices passed"; fi
grep -q "generated for" "$tmp/out" || fail "a moved pin failed for another reason: $(cat "$tmp/out")"

# The pin keeps its version but names another binary.
rebuilt=$tmp/rebuilt
tree "$rebuilt"
sed -i 's/^binary-sha256-linux-amd64=.*/binary-sha256-linux-amd64=0000000000000000000000000000000000000000000000000000000000000000/' "$rebuilt/$d/nats-server.pin"
if "$here/nats-notices.sh" check "$rebuilt" > "$tmp/out" 2>&1; then fail "a pin on another binary with stale notices passed"; fi
grep -q "another binary" "$tmp/out" || fail "another binary failed for another reason: $(cat "$tmp/out")"

# A LICENSE that is not the recorded one.
licence=$tmp/licence
tree "$licence"
echo "changed" >> "$licence/$d/nats-server.LICENSE"
if "$here/nats-notices.sh" check "$licence" > "$tmp/out" 2>&1; then fail "a changed LICENSE passed"; fi
grep -q "LICENSE is not the one" "$tmp/out" || fail "a changed LICENSE failed for another reason: $(cat "$tmp/out")"

# No notices at all.
none=$tmp/none
tree "$none"
rm "$none/$d/nats-server.NOTICES"
if "$here/nats-notices.sh" check "$none" > "$tmp/out" 2>&1; then fail "no notices passed"; fi

echo "ok   nats-notices.selftest"
