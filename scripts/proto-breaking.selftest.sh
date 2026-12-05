#!/usr/bin/env bash
# Self-test of proto-breaking.sh in a fixture repository (a buf module of one
# proto, a base commit and slices on it, with the real buf): a slice that adds
# a field passes; one that renumbers a field fails, naming the field; a base
# with no buf module is skipped, and says so; a head that lost its module
# fails; a named <head> is judged, not the checkout.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "selftest FAIL: $*" >&2; exit 1; }

r=$tmp/r
git init -q "$r"
commit() { git -C "$r" add -A && git -C "$r" -c user.name=t -c user.email=t@t commit -qm "$1"; }
mkdir -p "$r/proto/a/v1"
cat > "$r/proto/a/v1/a.proto" <<'P'
syntax = "proto3";
package a.v1;
message Thing {
  string name = 1;
  int64 size = 2;
}
P
commit "no buf module"
nomodule=$(git -C "$r" rev-parse HEAD)
printf 'version: v2\nmodules:\n  - path: .\nbreaking:\n  use:\n    - WIRE_JSON\n' > "$r/proto/buf.yaml"
commit "the module"
base=$(git -C "$r" rev-parse HEAD)
run() { (cd "$r" && "$here/proto-breaking.sh" "$@" 2>&1); }

# An unchanged tree, and a compatible addition, pass.
rc=0; out=$(run "$base") || rc=$?
[ "$rc" -eq 0 ] || fail "an unchanged tree exited $rc: $out"
grep -q '^ok   proto-breaking (no breaking change against ' <<< "$out" || fail "no ok line: $out"
sed -i 's/int64 size = 2;/int64 size = 2;\n  string note = 3;/' "$r/proto/a/v1/a.proto"
rc=0; out=$(run "$base") || rc=$?
[ "$rc" -eq 0 ] || fail "an added field exited $rc: $out"
commit "adds a field"
added=$(git -C "$r" rev-parse HEAD)

# A renumbered field is wire-breaking: red.
sed -i 's/int64 size = 2;/int64 size = 5;/' "$r/proto/a/v1/a.proto"
rc=0; out=$(run "$base") || rc=$?
[ "$rc" -eq 1 ] || fail "a renumbered field exited $rc: $out"
grep -q 'field "2" with name "size" on message "Thing" was deleted' <<< "$out" || fail "the renumbered field is not named: $out"
grep -q '^FAIL proto-breaking: ' <<< "$out" || fail "no FAIL line: $out"
commit "renumbers a field"
broken=$(git -C "$r" rev-parse HEAD)

# A named head is judged, not the checkout: the clean commit passes while the
# checkout is at the break, and the broken commit fails by name.
rc=0; out=$(run "$base" "$added") || rc=$?
[ "$rc" -eq 0 ] || fail "a clean named head exited $rc: $out"
rc=0; out=$(run "$base" "$broken") || rc=$?
[ "$rc" -eq 1 ] || fail "a broken named head exited $rc: $out"

# A base with no buf module has nothing to compare: skipped, said, exit 0.
rc=0; out=$(run "$nomodule") || rc=$?
[ "$rc" -eq 0 ] || fail "a base with no module exited $rc: $out"
grep -q '^ok   proto-breaking (skip: base .* has no buf module' <<< "$out" || fail "the skip is not said: $out"

# A head that lost its module, against a base that has one, fails.
git -C "$r" rm -q proto/buf.yaml
commit "drops the module"
rc=0; out=$(run "$base") || rc=$?
[ "$rc" -eq 1 ] || fail "a head with no module exited $rc: $out"
grep -q 'proto/buf.yaml is gone' <<< "$out" || fail "the lost module is not said: $out"
rc=0; out=$(run "$base" HEAD) || rc=$?
[ "$rc" -eq 1 ] || fail "a named head with no module exited $rc: $out"

# Usage and a base that is no commit.
rc=0; out=$(run) || rc=$?
[ "$rc" -eq 2 ] || fail "no base exited $rc: $out"
rc=0; out=$(run no-such-ref) || rc=$?
[ "$rc" -eq 2 ] || fail "a bad base exited $rc: $out"

echo "ok   proto-breaking selftest"
