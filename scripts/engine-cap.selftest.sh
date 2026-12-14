#!/usr/bin/env bash
# Self-test of scripts/engine-cap.sh (or $ENGINE_CAP), the wrapper that runs an
# engine binary in a memory-capped systemd user scope. Checks: the real binary
# is the next one of that name on PATH, skipping a link to the wrapper, or
# $ENGINE_CAP_REAL, and gets its arguments and exit code; a missing one is 127;
# with no user bus, or ENGINE_MEMORY_MAX=none, it runs the engine uncapped and
# says so once, on stderr, never on stdout. Where a systemd user bus is
# reachable, also: the engine runs in a ctxloom-engine-* scope whose memory.max
# and memory.swap.max are the defaults (8G, 1G) or the environment's, without
# gaining XDG_RUNTIME_DIR, and an engine that outgrows its cap is OOM-killed
# alone while the run, and the next engine, go on. Without a bus that part
# says it skips.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cap=${ENGINE_CAP:-$here/engine-cap.sh}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL engine-cap.selftest: $*" >&2; exit 1; }

# A fake engine: says its arguments and its view of the cap's environment.
mkdir -p "$tmp/real" "$tmp/links" "$tmp/run-user/$(id -u)"
cat > "$tmp/real/claude" <<'ENGINE'
#!/bin/sh
echo "args:$*"
echo "runtime:${XDG_RUNTIME_DIR-unset}"
cat /proc/self/cgroup
exit "${FAKE_EXIT:-0}"
ENGINE
chmod +x "$tmp/real/claude"
ln -s "$cap" "$tmp/links/claude"
base_path=/usr/bin:/bin
nobus=(env -u XDG_RUNTIME_DIR -u DBUS_SESSION_BUS_ADDRESS "ENGINE_CAP_RUN_USER=$tmp/run-user")

# The link is skipped; the real binary next on PATH runs, with its arguments and exit.
rc=0
FAKE_EXIT=7 PATH="$tmp/links:$tmp/real:$base_path" "${nobus[@]}" "$tmp/links/claude" a "b c" > "$tmp/out" 2> "$tmp/err" || rc=$?
[ "$rc" -eq 7 ] || fail "link: exit $rc, not the engine's 7: $(cat "$tmp/err")"
grep -qx "args:a b c" "$tmp/out" || fail "link: arguments lost: $(cat "$tmp/out")"

# No bus: uncapped, said once, on stderr alone.
[ "$(grep -c "UNCAPPED" "$tmp/err")" -eq 1 ] || fail "no bus: not said once: $(cat "$tmp/err")"
grep -q "^engine-cap: claude: running UNCAPPED: no systemd user bus" "$tmp/err" || fail "no bus: wrong line: $(cat "$tmp/err")"
! grep -q "engine-cap" "$tmp/out" || fail "no bus: said on stdout, which is the engine's: $(cat "$tmp/out")"

# Named as an argument, and ENGINE_CAP_REAL.
PATH="$tmp/real:$base_path" "${nobus[@]}" "$cap" claude x > "$tmp/out" 2> "$tmp/err" || fail "argument form: failed: $(cat "$tmp/err")"
grep -qx "args:x" "$tmp/out" || fail "argument form: $(cat "$tmp/out")"
PATH="$base_path" ENGINE_CAP_REAL="$tmp/real/claude" "${nobus[@]}" "$tmp/links/claude" y > "$tmp/out" 2> "$tmp/err" || fail "ENGINE_CAP_REAL: failed: $(cat "$tmp/err")"
grep -qx "args:y" "$tmp/out" || fail "ENGINE_CAP_REAL: $(cat "$tmp/out")"

# Not found: 127, and not the wrapper itself.
rc=0
PATH="$tmp/links:$base_path" "${nobus[@]}" "$tmp/links/claude" > "$tmp/out" 2> "$tmp/err" || rc=$?
[ "$rc" -eq 127 ] || fail "not found: exit $rc, not 127: $(cat "$tmp/err")"
grep -q "not found on PATH" "$tmp/err" || fail "not found: not said: $(cat "$tmp/err")"

# The opt-out names its variable.
PATH="$tmp/real:$base_path" ENGINE_MEMORY_MAX=none "${nobus[@]}" "$cap" claude > "$tmp/out" 2> "$tmp/err" || fail "opt-out: failed"
grep -q "^engine-cap: claude: running UNCAPPED: ENGINE_MEMORY_MAX=none" "$tmp/err" || fail "opt-out: not said: $(cat "$tmp/err")"

# with-engine-cap.sh puts a link per engine first on PATH, removed afterwards.
wrap=$(dirname "$cap")/with-engine-cap.sh
PATH="$tmp/real:$base_path" "${nobus[@]}" "$wrap" bash -c 'command -v claude; command -v opencode; claude w' > "$tmp/out" 2> "$tmp/err" || fail "with-engine-cap: failed: $(cat "$tmp/err")"
grep -q "/claude$" "$tmp/out" && grep -qx "args:w" "$tmp/out" || fail "with-engine-cap: claude not run through its link: $(cat "$tmp/out")"
linkdir=$(sed -n '1s|/claude$||p' "$tmp/out")
[ ! -e "$linkdir" ] || fail "with-engine-cap: its links are left at $linkdir"
grep -q "running UNCAPPED" "$tmp/err" || fail "with-engine-cap: the engine did not go through the wrapper: $(cat "$tmp/err")"

# A real user bus: the scope, its caps, the environment, a runaway.
if [ ! -S "/run/user/$(id -u)/bus" ] || ! command -v systemd-run > /dev/null 2>&1; then
    echo "SKIP engine-cap.selftest (the scope): no systemd user bus here"
    echo "ok   engine-cap.selftest (uncapped paths)"
    exit 0
fi
real_cgroup_file() { echo "/sys/fs/cgroup$(sed -n 's/^0:://p' <<< "$1")/$2"; }
run_engine() { PATH="$tmp/real:$base_path" env -u XDG_RUNTIME_DIR "$@" "$cap" claude z; }

cat > "$tmp/real/envprobe" <<'ENGINE'
#!/bin/sh
echo "invocation:${INVOCATION_ID-unset}"
ENGINE
chmod +x "$tmp/real/envprobe"
PATH="$tmp/real:$base_path" env -u XDG_RUNTIME_DIR "$cap" envprobe > "$tmp/out" 2> "$tmp/err" || fail "invocation: failed: $(cat "$tmp/err")"
grep -qx "invocation:unset" "$tmp/out" || fail "systemd's INVOCATION_ID reached the engine, whose environment is its own whole: $(cat "$tmp/out")"

run_engine > "$tmp/out" 2> "$tmp/err" || fail "scope: failed: $(cat "$tmp/err")"
grep -qx "runtime:unset" "$tmp/out" || fail "scope: XDG_RUNTIME_DIR reached the engine: $(cat "$tmp/out")"
cg=$(grep "^0::" "$tmp/out") || fail "scope: no cgroup: $(cat "$tmp/out")"
grep -q "ctxloom-engine-" <<< "$cg" || fail "scope: not in a ctxloom-engine scope: $cg"
[ ! -s "$tmp/err" ] || fail "scope: said something: $(cat "$tmp/err")"

# The caps the engine ran under: a probe engine that prints its scope's limits.
cat > "$tmp/real/probe" <<'ENGINE'
#!/bin/sh
cg=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)
echo "memory.max $(cat "$cg/memory.max")"
echo "memory.swap.max $(cat "$cg/memory.swap.max")"
ENGINE
chmod +x "$tmp/real/probe"
limits() { PATH="$tmp/real:$base_path" env -u XDG_RUNTIME_DIR "$@" "$cap" probe; }
limits > "$tmp/out" || fail "limits: failed"
grep -qx "memory.max 8589934592" "$tmp/out" || fail "default memory cap is not 8G: $(cat "$tmp/out")"
grep -qx "memory.swap.max 1073741824" "$tmp/out" || fail "default swap cap is not 1G: $(cat "$tmp/out")"
limits ENGINE_MEMORY_MAX=96M ENGINE_SWAP_MAX=0 > "$tmp/out" || fail "limits (env): failed"
grep -qx "memory.max 100663296" "$tmp/out" || fail "ENGINE_MEMORY_MAX=96M not applied: $(cat "$tmp/out")"
grep -qx "memory.swap.max 0" "$tmp/out" || fail "ENGINE_SWAP_MAX=0 not applied: $(cat "$tmp/out")"

# A runaway meets its own cap and dies alone; this script, and the next engine, go on.
cat > "$tmp/real/runaway" <<'ENGINE'
#!/bin/sh
x=$(/usr/bin/head -c 400000000 /dev/zero | /usr/bin/tr '\0' a)
echo survived
ENGINE
chmod +x "$tmp/real/runaway"
rc=0
( PATH="$tmp/real:$base_path" env -u XDG_RUNTIME_DIR ENGINE_MEMORY_MAX=64M ENGINE_SWAP_MAX=0 "$cap" runaway > "$tmp/out" 2> "$tmp/err"; exit $? ) 2> /dev/null || rc=$?
[ "$rc" -ne 0 ] || fail "runaway: ended 0: $(cat "$tmp/out")"
! grep -q survived "$tmp/out" || fail "runaway: ran to its end"
run_engine > "$tmp/out" 2> "$tmp/err" || fail "after a runaway the next engine failed: $(cat "$tmp/err")"
echo "ok   engine-cap.selftest"
