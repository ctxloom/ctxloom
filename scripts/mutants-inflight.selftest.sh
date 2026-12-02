#!/usr/bin/env bash
# Self-test of gates/mutants-inflight.sh (or $MUTANTS_INFLIGHT): given a
# Cherenkov event stream cut short and the list of processes the run left
# behind, it names the test programs in flight and the planned-but-undecided
# mutants of their crates. Checks: a truncated comm (`session_cli-f6c`, as
# `ps` shows a defunct process) and a full path both resolve to their crate;
# decided mutants and other crates' mutants are not listed; the cap on listed
# mutants is honoured and the rest counted; a process matching no program is
# named as unmatched, never dropped; nothing left running says so.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tool=${MUTANTS_INFLIGHT:-$here/../gates/mutants-inflight.sh}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL mutants-inflight.selftest: $*" >&2; exit 1; }

cat > "$tmp/events.jsonl" <<'JSON'
{"event":"program.prepared","program":"/cache/debug/deps/session_cli-f6c0beefbeefbeef","tests":3}
{"event":"program.prepared","program":"/cache/debug/deps/ctxloom_daemon-9d9d9d9d9d9d9d9d","tests":4}
{"event":"program.prepared","program":"/cache/debug/deps/other_crate-1234123412341234","tests":1}
{"event":"mutant.planned","id":"aaa1","file":"crates/adapters/driving/session-cli/src/lib.rs","line":10,"function":"decided_fn","description":"return-default"}
{"event":"mutant.planned","id":"aaa2","file":"crates/adapters/driving/session-cli/src/lib.rs","line":20,"function":"open_fn","description":"replace + with *"}
{"event":"mutant.planned","id":"bbb1","file":"crates/root/daemon/ctxloom-daemon/src/serve.rs","line":30,"function":"run","description":"replace && with ||"}
{"event":"mutant.planned","id":"bbb2","file":"crates/root/daemon/ctxloom-daemon/src/serve.rs","line":40,"function":"started_up","description":"return-default"}
{"event":"mutant.planned","id":"ccc1","file":"crates/core/other-crate/src/lib.rs","line":5,"function":"elsewhere","description":"return-default"}
{"event":"mutant.decided","id":"aaa1","verdict":"killed"}
JSON
cat > "$tmp/left.txt" <<'LEFT'
  1881827 [session_cli-f6c] <defunct>
  1882512 [gdb] <defunct>
  1882665 /cache/debug/deps/ctxloom_daemon-9d9d9d9d9d9d9d9d --test-threads=1
LEFT

out=$("$tool" "$tmp/events.jsonl" "$tmp/left.txt" 15)
grep -q "session_cli-f6c" <<< "$out" || fail "the truncated comm is not named: $out"
grep -q "ctxloom_daemon-9d9d" <<< "$out" || fail "the full-path program is not named: $out"
grep -q "aaa2 .*session-cli/src/lib.rs:20 open_fn: replace + with \*" <<< "$out" || fail "an undecided mutant of session_cli is not listed: $out"
grep -q "bbb1 .*serve.rs:30 run: replace && with ||" <<< "$out" || fail "an undecided daemon mutant is not listed: $out"
grep -q "bbb2" <<< "$out" || fail "the second daemon mutant is not listed: $out"
! grep -q "aaa1" <<< "$out" || fail "a decided mutant is listed: $out"
! grep -q "ccc1\|other_crate" <<< "$out" || fail "a crate that was not in flight is listed: $out"
! grep -q "gdb" <<< "$out" || fail "a debugger is taken for a test program: $out"
grep -q "does not name the mutant" <<< "$out" || fail "the limit (no per-mutant start event) is not said: $out"

# The cap: one listed, the rest counted.
out=$("$tool" "$tmp/events.jsonl" "$tmp/left.txt" 1)
[ "$(grep -c '^    [a-z0-9]* ' <<< "$out")" -eq 2 ] || fail "cap 1 lists one mutant per crate: $out"
grep -q "+1 more" <<< "$out" || fail "the capped remainder is not counted: $out"

# A process that is no known program is named unmatched.
printf '  7 [mystery-proc] <defunct>\n  8 [mystery-proc] <defunct>\n  9 sleep 3\n' > "$tmp/left2.txt"
out=$("$tool" "$tmp/events.jsonl" "$tmp/left2.txt" 15)
grep -q "mystery-proc" <<< "$out" || fail "an unmatched process is dropped: $out"
grep -q "matches no test program" <<< "$out" || fail "unmatched is not said: $out"
[ "$(grep -c mystery-proc <<< "$out")" -eq 1 ] || fail "an unmatched process is named twice: $out"
! grep -q "sleep" <<< "$out" || fail "a helper sleep is named: $out"

# Nothing left running.
: > "$tmp/left3.txt"
out=$("$tool" "$tmp/events.jsonl" "$tmp/left3.txt" 15)
grep -q "left no test program running" <<< "$out" || fail "empty left is not said: $out"
echo "ok   mutants-inflight.selftest"
