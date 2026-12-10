#!/usr/bin/env bash
# scripts/install-shutdown.sh, as `just install` and `install-windows` run
# it before they rename the new binary over the installed one (OD-62): over
# a fake `ctxloom` whose `daemon status` says FAKE_PID's daemon serves (or
# none, FAKE_PID empty) and whose `daemon stop` exits FAKE_STOP_RC, killing
# that daemon (a real `sleep`) unless FAKE_SURVIVES. The install must
#   - ask a PLAIN `daemon stop` (never a DURATION, `--drain`,
#     `--even-if-live`: those end the user's frontends),
#   - go on (exit 0) only once the old daemon's PROCESS exited,
#   - refuse (exit 1, a FAIL line, the binary kept) when the stop is refused
#     (children hosted), fails, or the process outlives it.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
script=$here/install-shutdown.sh
tmp=$(mktemp -d)
daemon_pid=
cleanup() {
    [ -n "$daemon_pid" ] && kill "$daemon_pid" 2>/dev/null || true
    rm -rf "$tmp"
}
trap cleanup EXIT
fail() { echo "FAIL install-shutdown.selftest: $*" >&2; exit 1; }

fake=$tmp/ctxloom
cat > "$fake" <<'S'
#!/usr/bin/env bash
echo "home $CTXLOOM_DATA_DIR args $*" >> "$FAKE_LOG"
case "$1 $2" in
    "daemon status")
        if [ -n "${FAKE_PID:-}" ]; then
            echo "{\"daemons\":[{\"name\":\"daemon\",\"pid\":$FAKE_PID,\"version\":\"v0\"}]}"
        else
            echo '{"daemons":[]}'
        fi
        ;;
    "daemon stop")
        echo "a stop step"
        echo "ctxloom: what stop said" >&2
        if [ "${FAKE_STOP_RC:-0}" = 0 ] && [ -z "${FAKE_SURVIVES:-}" ]; then
            [ -z "${FAKE_PID:-}" ] || kill "$FAKE_PID"
            [ -z "${FAKE_SUP:-}" ] || kill "$FAKE_SUP"
            [ -z "${FAKE_BROKER:-}" ] || kill "$FAKE_BROKER"
            for p in ${FAKE_PID:-} ${FAKE_SUP:-} ${FAKE_BROKER:-}; do
                while kill -0 "$p" 2>/dev/null; do sleep 0.05; done
            done
        fi
        exit "${FAKE_STOP_RC:-0}"
        ;;
    *) echo "unexpected: $*" >&2; exit 99 ;;
esac
S
chmod +x "$fake"

# run <pid-or-empty> <stop rc> [survives]: the script's exit, stdout, stderr.
run() {
    : > "$tmp/log"
    set +e
    FAKE_LOG=$tmp/log FAKE_SUP=${sup_pid:-} FAKE_BROKER=${broker_pid:-} FAKE_PID=$1 FAKE_STOP_RC=$2 FAKE_SURVIVES=${3:-} INSTALL_STOP_WAIT=2 \
        "$script" "$fake" "$tmp/home" > "$tmp/out" 2> "$tmp/err"
    got=$?
    set -e
}
start_daemon() {
    sleep 300 &
    daemon_pid=$!
    disown "$daemon_pid"
}

# No daemon serves: nothing is stopped, the install goes on.
run "" 0
[ "$got" = 0 ] || fail "no daemon: the install goes on, got $got"
grep -q "daemon stop" "$tmp/log" && fail "no daemon: a stop was asked: $(cat "$tmp/log")"
grep -qx "ok   no ctxloom daemon is serving" "$tmp/out" || fail "no daemon said: $(cat "$tmp/out")"

# A daemon serves and its stop ends its process: PLAIN stop, said, goes on.
start_daemon
run "$daemon_pid" 0
[ "$got" = 0 ] || fail "a stopped daemon: the install goes on, got $got ($(cat "$tmp/err"))"
grep -qx "home $tmp/home args daemon stop --format text" "$tmp/log" || fail "a plain stop on the home: $(cat "$tmp/log")"
grep -Eq "shutdown|--drain|--even-if-live" "$tmp/log" && fail "a stop that ends frontends or children was asked: $(cat "$tmp/log")"
grep -qx "ok   daemon stop: a stop step" "$tmp/out" || fail "stdout prefixed: $(cat "$tmp/out")"
grep -qx "ok   the old ctxloom daemon (pid $daemon_pid) exited" "$tmp/out" || fail "exit confirmed: $(cat "$tmp/out")"
grep -qx "ctxloom: what stop said" "$tmp/err" || fail "stderr as it is: $(cat "$tmp/err")"
kill -0 "$daemon_pid" 2>/dev/null && fail "the fake daemon still runs"

# A supervisor whose server is in backoff: no daemon answers status, but the
# supervisor holds `daemon.lock` and recorded its pid beside it. The install
# stops it (a plain stop) and goes on only once it has let go; a supervisor
# that outlives the stop refuses the install.
mkdir -p "$tmp/home/daemon"
sleep 300 &
sup_pid=$!
disown "$sup_pid"
echo "$sup_pid" > "$tmp/home/daemon/supervisor.pid"
run "" 0
[ "$got" = 0 ] || fail "a supervisor in backoff: the install goes on once it ended, got $got ($(cat "$tmp/err"))"
grep -qx "home $tmp/home args daemon stop --format text" "$tmp/log" || fail "a supervisor in backoff was not stopped: $(cat "$tmp/log")"
grep -qx "ok   the supervisor (pid $sup_pid) let go of daemon.lock" "$tmp/out" || fail "the supervisor said: $(cat "$tmp/out")"
kill -0 "$sup_pid" 2>/dev/null && fail "the supervisor still runs"
# One that outlives the stop refuses the install.
sleep 300 &
sup_pid=$!
disown "$sup_pid"
echo "$sup_pid" > "$tmp/home/daemon/supervisor.pid"
run "" 0 survives
[ "$got" = 1 ] || fail "a supervisor that outlives the stop refuses the install: got $got"
grep -q "supervisor (pid $sup_pid).*still runs" "$tmp/err" || fail "the surviving supervisor said: $(cat "$tmp/err")"
kill "$sup_pid" 2>/dev/null || true
# A pid file a killed supervisor left names no process: nothing to stop.
echo "$sup_pid" > "$tmp/home/daemon/supervisor.pid"
while kill -0 "$sup_pid" 2>/dev/null; do sleep 0.05; done
run "" 0
[ "$got" = 0 ] || fail "a stale supervisor pid: the install goes on, got $got"
grep -qx "ok   no ctxloom daemon is serving" "$tmp/out" || fail "a stale pid said: $(cat "$tmp/out")"
rm -f "$tmp/home/daemon/supervisor.pid"
sup_pid=

# The supervisor's broker (a nats-server, `daemon.broker: on`) is stopped by
# the supervisor as it ends, and its recorded pid (`broker.pid`) is waited for
# too: the old broker must be gone before the new supervisor starts the
# pinned one, so no two share a store.
sleep 300 &
sup_pid=$!
disown "$sup_pid"
sleep 300 &
broker_pid=$!
disown "$broker_pid"
echo "$sup_pid" > "$tmp/home/daemon/supervisor.pid"
echo "$broker_pid" > "$tmp/home/daemon/broker.pid"
run "" 0
[ "$got" = 0 ] || fail "a stopped broker: the install goes on, got $got ($(cat "$tmp/err"))"
grep -qx "ok   the broker (pid $broker_pid) exited" "$tmp/out" || fail "the broker said: $(cat "$tmp/out")"
kill -0 "$broker_pid" 2>/dev/null && fail "the broker still runs"
# One that outlives the stop refuses the install, naming it.
sleep 300 &
sup_pid=$!
disown "$sup_pid"
sleep 300 &
broker_pid=$!
disown "$broker_pid"
echo "$sup_pid" > "$tmp/home/daemon/supervisor.pid"
echo "$broker_pid" > "$tmp/home/daemon/broker.pid"
set +e
FAKE_LOG=$tmp/log FAKE_SUP=$sup_pid FAKE_PID= FAKE_STOP_RC=0 INSTALL_STOP_WAIT=2 \
    "$script" "$fake" "$tmp/home" > "$tmp/out" 2> "$tmp/err"
got=$?
set -e
[ "$got" = 1 ] || fail "a broker that outlives the stop refuses the install: got $got"
grep -q "broker (pid $broker_pid).*still runs" "$tmp/err" || fail "the surviving broker said: $(cat "$tmp/err")"
kill "$broker_pid" 2>/dev/null || true
rm -f "$tmp/home/daemon/supervisor.pid" "$tmp/home/daemon/broker.pid"
sup_pid=
broker_pid=

# A daemon that hosts children refuses the stop (a decline, 48): the install
# is refused, the daemon and what it hosts untouched.
start_daemon
run "$daemon_pid" 48
[ "$got" = 1 ] || fail "a refused stop refuses the install: got $got"
grep -q "^FAIL install: " "$tmp/err" || fail "a refused stop said FAIL: $(cat "$tmp/err")"
grep -q "not replaced" "$tmp/err" || fail "the binary kept said: $(cat "$tmp/err")"
grep -q "hosts runs (children or one-shots)" "$tmp/err" || fail "the runs said: $(cat "$tmp/err")"
# The same exit is a STALLED daemon's refusal (it holds the store and does not
# answer its health check), so the fix names both causes, not only the runs.
grep -q "does not answer its health check" "$tmp/err" || fail "the stalled daemon said: $(cat "$tmp/err")"
kill -0 "$daemon_pid" 2>/dev/null || fail "a refused stop ended the daemon"

# Any other failed stop refuses the install too.
run "$daemon_pid" 1
[ "$got" = 1 ] || fail "a failed stop refuses the install: got $got"

# A stop that answers 0 but leaves the process running is not success.
run "$daemon_pid" 0 survives
[ "$got" = 1 ] || fail "a daemon that outlives its stop refuses the install: got $got"
grep -q "pid $daemon_pid.*still runs" "$tmp/err" || fail "the survivor said: $(cat "$tmp/err")"
grep -q "ok   the old ctxloom daemon" "$tmp/out" && fail "a survivor said exited"
kill -0 "$daemon_pid" 2>/dev/null || fail "the survivor is gone"

# A status that fails refuses the install: nothing is known of the daemon.
cat > "$tmp/broken" <<'S'
#!/usr/bin/env bash
echo "ctxloom: no home" >&2
exit 2
S
chmod +x "$tmp/broken"
set +e
"$script" "$tmp/broken" "$tmp/home" > "$tmp/out" 2> "$tmp/err"
got=$?
set -e
[ "$got" = 1 ] || fail "an unknown daemon refuses the install: got $got"

# scripts/install-guard.sh, run first by both install recipes: refuses (48,
# a FAIL line and a fix naming the terminal and `!`) inside a session, goes
# on when CTXLOOM_SESSION is unset or empty.
guard=$here/install-guard.sh
rc=0
CTXLOOM_SESSION=projects/p/sessions/s "$guard" > "$tmp/gout" 2> "$tmp/gerr" || rc=$?
[ "$rc" = 48 ] || fail "in a session the guard did not refuse with 48: got $rc"
grep -q "^FAIL install: refused inside a ctxloom session" "$tmp/gerr" || fail "guard FAIL line: $(cat "$tmp/gerr")"
grep -q "own terminal.*\`!\`" "$tmp/gerr" || fail "guard fix: $(cat "$tmp/gerr")"
env -u CTXLOOM_SESSION "$guard" || fail "outside a session the guard refused"
CTXLOOM_SESSION= "$guard" || fail "an empty CTXLOOM_SESSION refused"
# Both recipes call it before anything is built.
for r in "^install[ :]" "^install-windows:"; do
    sed -n "/$r/,/install-guard.sh/p" "$here/../justfile" | grep -q 'install-guard.sh' || fail "recipe $r does not call the guard"
    sed -n "/$r/,/install-guard.sh/p" "$here/../justfile" | grep -q 'cargo build\|install-build' && fail "recipe $r builds before the guard"
done
# Both recipes put the new binary beside the old one, stop the daemon (the
# new binary kept off the installed path on a refusal: the `.new` copy is
# removed), only then rename it into place, and finally start the new
# binary's daemon (`daemon ensure`), which replaces any older idle one a
# surviving session started between the stop and the rename.
line_of() { grep -n -- "$1" <<< "$body" | head -n "${2:-1}" | tail -n 1 | cut -d: -f1 || true; }
for r in "^install[ :]" "^install-windows:"; do
    body=$(sed -n "/$r/,/^    user_var()\|^    text=/p" "$here/../justfile")
    beside=$(line_of '\.new"')
    stop=$(line_of 'install-shutdown.sh')
    refused=$(grep -n 'rm -f "\$program.new"' <<< "$body" | head -n 1 | cut -d: -f1 || true)
    renamed=$(grep -n 'mv -f "\$program.new" "\$program"' <<< "$body" | head -n 1 | cut -d: -f1 || true)
    ensured=$(grep -n 'daemon ensure' <<< "$body" | head -n 1 | cut -d: -f1 || true)
    [ -n "$beside" ] && [ -n "$stop" ] || fail "recipe $r: no beside copy or no stop ($beside, $stop)"
    [ -n "$refused" ] && [ -n "$renamed" ] || fail "recipe $r: no refusal cleanup or no rename ($refused, $renamed)"
    [ -n "$ensured" ] || fail "recipe $r never starts the new binary's daemon (\`daemon ensure\`)"
    [ "$beside" -lt "$stop" ] || fail "recipe $r stops the daemon before the new binary is beside the old one"
    [ "$stop" -lt "$refused" ] || fail "recipe $r removes the .new copy before the stop that may refuse"
    [ "$stop" -lt "$renamed" ] || fail "recipe $r renames the new binary into place before the daemon is stopped"
    [ "$renamed" -lt "$ensured" ] || fail "recipe $r starts the new daemon before the new binary is in place"
done
# On Windows the survivors keep running the moved-aside exe, so the next
# install cannot move the next one over a fixed `.old` name: each aside is
# named uniquely, and older asides are swept best-effort.
body=$(sed -n "/^install-windows:/,/^    user_var()/p" "$here/../justfile")
grep -q 'aside="\$program.old\.\$(date +%s)"' <<< "$body" || fail "install-windows: the aside is not named uniquely (.old.<epoch>)"
grep -q 'mv -f "\$program" "\$aside"' <<< "$body" || fail "install-windows: the installed exe is not moved to the unique aside"
grep -q '"\$program".old.\*' <<< "$body" || fail "install-windows: older asides are not swept"
grep -q 'mv -f "\$program" "\$program.old"' <<< "$body" && fail "install-windows: a fixed .old name is back"

echo "ok   install-shutdown.selftest"
