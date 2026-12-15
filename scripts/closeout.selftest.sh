#!/usr/bin/env bash
# Self-test of closeout.sh: a fixture repository whose justfile has stub gates.
# Every gate runs even after one fails; the summary names the failures; the
# exit code follows; mutants-batch, when a gate list names it, gets the base
# and head arguments; the default gate list does not include it (owner
# ruling 2026-12-09: mutation runs weekly on CI, never in close-out).
set -euo pipefail
# Under a git hook, git exports variables naming the real repository; the
# fixtures' own git commands must not inherit them.
while IFS= read -r v; do unset "$v"; done < <(git rev-parse --local-env-vars)
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL closeout.selftest: $*" >&2; exit 1; }
git init -q "$tmp/r"
cat > "$tmp/r/justfile" <<'J'
one:
    @echo "ok   one (stub) 0.1s"
two:
    @echo "FAIL two: broken (full log: x)" >&2; exit 3
three:
    @echo "ok   three (stub) 0.1s"
build:
    @echo "ok   build (stub) 0.1s"
lint:
    @echo "ok   lint (stub) 0.1s"
lint-deps:
    @echo "ok   lint-deps (stub) 0.1s"
test:
    @echo "ok   test (stub) 0.1s"
lint-os:
    @echo "ok   lint-os (stub) 0.1s"
lint-proto:
    @echo "ok   lint-proto (stub) 0.1s"
proto-breaking base:
    @echo "ok   proto-breaking (stub) 0.1s"
mutants-batch base="" head="HEAD" commits="":
    @echo "ok   mutants-batch (base=[{{base}}] head=[{{head}}] commits=[{{commits}}]) 0.1s"
J
run() { (cd "$tmp/r" && "$@" "$here/closeout.sh" $ARGS 2>&1); }

ARGS="" rc=0
out=$(CLOSEOUT_GATES="one two three mutants-batch" run env) || rc=$?
[ "$rc" -eq 1 ] || fail "exit was $rc"
grep -q '^ok   three' <<< "$out" || fail "a gate after the failing one did not run: $out"
grep -q '^FAIL closeout: 1 of 4 gates failed: two ' <<< "$out" || fail "summary wrong: $out"
grep -q 'base=\[\] head=\[HEAD\] commits=\[\]' <<< "$out" || fail "empty base and commits not passed: $out"

ARGS="abc123" rc=0
out=$(CLOSEOUT_GATES="one three mutants-batch" run env) || rc=$?
[ "$rc" -eq 0 ] || fail "green run exited $rc: $out"
grep -q 'base=\[abc123\]' <<< "$out" || fail "base not passed to mutants-batch: $out"
grep -q '^ok   closeout (3 gates) ' <<< "$out" || fail "summary wrong: $out"
# There is no commit-list argument: a second argument is a usage error.
rc=0
out=$(cd "$tmp/r" && CLOSEOUT_GATES="mutants-batch" "$here/closeout.sh" abc123 'c1 c2' 2>&1) || rc=$?
[ "$rc" -eq 2 ] || fail "a commit list exited $rc: $out"
grep -q '^FAIL closeout: usage: closeout \[base\]' <<< "$out" || fail "commit list usage: $out"
# The default gates run no mutation.
git -C "$tmp/r" checkout -q -b main
git -C "$tmp/r" add justfile
git -C "$tmp/r" -c user.name=t -c user.email=t@t commit -qm fixture
rc=0
out=$(cd "$tmp/r" && env -u CLOSEOUT_GATES "$here/closeout.sh" 2>&1) || rc=$?
[ "$rc" -eq 0 ] || fail "default gates exited $rc: $out"
! grep -q 'mutants-batch' <<< "$out" || fail "default gates ran mutants-batch: $out"
grep -q '^ok   closeout (6 gates) ' <<< "$out" || fail "default gate count wrong: $out"
# lint-os is part of `lint` (os-cfg-check.sh), which this gate runs: its one run.
! grep -q '^ok   lint-os ' <<< "$out" || fail "default gates ran lint-os, which lint already runs: $out"
echo "ok   closeout.selftest"
