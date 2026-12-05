#!/usr/bin/env bash
# Self-test of lint-proto.sh in a fixture repository (a buf module of one
# proto with the real buf): a clean module passes; an enum value without its
# enum's prefix fails, naming the value; a vendored third_party proto that
# breaks the ruleset is left out; a missing module fails.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "selftest FAIL: $*" >&2; exit 1; }

r=$tmp/r
git init -q "$r"
mkdir -p "$r/proto/a/v1" "$r/proto/third_party/g/v1"
cat > "$r/proto/a/v1/a.proto" <<'P'
syntax = "proto3";
package a.v1;
enum Color {
  COLOR_UNSPECIFIED = 0;
  COLOR_RED = 1;
}
P
printf 'syntax = "proto3";\npackage g.v1;\nenum Shade {\n  UNSET = 0;\n}\n' > "$r/proto/third_party/g/v1/g.proto"
printf 'version: v2\nmodules:\n  - path: .\n    excludes:\n      - third_party\n  - path: third_party\nlint:\n  use:\n    - STANDARD\n  ignore:\n    - third_party\n' > "$r/proto/buf.yaml"
run() { (cd "$r" && "$here/lint-proto.sh" "$@" 2>&1); }

# A clean module passes, though a vendored proto beside it would not.
rc=0; out=$(run) || rc=$?
[ "$rc" -eq 0 ] || fail "a clean module exited $rc: $out"
grep -q '^ok   lint-proto ' <<< "$out" || fail "no ok line: $out"

# An enum value without its enum's prefix is refused, and named.
sed -i 's/COLOR_RED = 1;/RED = 1;/' "$r/proto/a/v1/a.proto"
rc=0; out=$(run) || rc=$?
[ "$rc" -eq 1 ] || fail "an unprefixed enum value exited $rc: $out"
grep -q 'Enum value name "RED" should be prefixed with "COLOR_"' <<< "$out" || fail "the value is not named: $out"
grep -q '^FAIL lint-proto: ' <<< "$out" || fail "no FAIL line: $out"

# No module, no lint.
rm "$r/proto/buf.yaml"
rc=0; out=$(run) || rc=$?
[ "$rc" -eq 1 ] || fail "a missing module exited $rc: $out"
grep -q '^FAIL lint-proto: proto/buf.yaml is not there' <<< "$out" || fail "no missing-module line: $out"

echo "ok   lint-proto self-test"
