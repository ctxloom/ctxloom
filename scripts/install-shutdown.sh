#!/usr/bin/env bash
# Before `just install` or `install-windows` renames the new binary over the
# installed one (OD-62: one ctxloom version runs at a time), the NEW binary
# stops the home's daemon with a PLAIN `ctxloom daemon stop`, and this script
# confirms the old daemon PROCESS exited before it reports success.
#
# A plain stop is REFUSED while the daemon hosts runs, and it leaves every
# frontend (a user's live terminal session) running: the next daemon adopts
# their leases. So an install never stops a session, and a daemon that hosts
# children is not stopped at all: the install is refused, naming them, and
# the installed binary stays. (A run hosted between that check and the
# daemon's loop taking the stop is ended by the loop, so the stop is never
# outlived; that window is the only way a plain stop ends what is hosted.)
#
#   exit 0: install. No daemon served, or it stopped, its process exited and
#           its supervisor let go of `daemon.lock`;
#   exit 1: do not install. The daemon hosts runs, could not be asked, or
#           its process outlived the stop; said with a FAIL line. (A daemon
#           that does not answer its health check is killed by the plain
#           stop after its grace, and only a survivor of that refuses.)
#
# Usage: install-shutdown.sh <built binary> <ctxloom home>
# INSTALL_STOP_WAIT: seconds to wait for the process to exit (default 60).
set -uo pipefail
built=$1 home=$2
wait_seconds=${INSTALL_STOP_WAIT:-60}
ctxloom() { CTXLOOM_DATA_DIR="$home" "$built" "$@"; }

# Whether process `$1` runs (a Windows pid, under Git Bash, is the OS's, not
# the shell's).
runs() {
    case "$(uname -s)" in
        MINGW* | MSYS* | CYGWIN*) tasklist //FI "PID eq $1" //NH 2>/dev/null | grep -q "[[:space:]]$1[[:space:]]" ;;
        *) kill -0 "$1" 2>/dev/null ;;
    esac
}

status=$(ctxloom daemon status --format json) || {
    echo "FAIL install: \`ctxloom daemon status\` failed (said above); the installed binary is not replaced" >&2
    exit 1
}
# The answer is one document, its `value` the daemons: the first `"pid"` of it
# is the serving daemon's.
pid=$(sed -n 's/.*"pid": *\([0-9][0-9]*\).*/\1/p' <<< "$status" | head -n 1)
# The supervisor (`daemon supervise`) holds `daemon.lock` for as long as it
# supervises, and records its pid beside it. It outlives its server by a
# moment, and with its server in backoff no daemon answers status at all, so
# the install waits for the LOCK to be free (its holder, the recorded pid,
# gone), never for the server's pid alone. A pid recorded by a supervisor
# that is gone names no running process.
supervisor=
if [ -r "$home/daemon/supervisor.pid" ]; then
    supervisor=$(tr -cd '0-9' < "$home/daemon/supervisor.pid")
    if [ -n "$supervisor" ] && ! runs "$supervisor"; then
        supervisor=
    fi
fi
# The broker the supervisor runs (`daemon.broker: on`, a nats-server) records
# its pid in `broker.pid`. The supervisor stops it as it ends, and the install
# waits for it too: the old broker must be gone before the new supervisor
# starts the pinned one, or two would share a store. Read only beside a
# daemon or supervisor that ends: a broker with neither is an orphan, which
# the next supervisor kills.
broker=
if [ -r "$home/daemon/broker.pid" ]; then
    broker=$(tr -cd '0-9' < "$home/daemon/broker.pid")
    if [ -n "$broker" ] && ! runs "$broker"; then
        broker=
    fi
fi
if [ -z "$pid" ] && [ -z "$supervisor" ]; then
    echo "ok   no ctxloom daemon is serving"
    exit 0
fi

ctxloom daemon stop --format text | sed 's/^/ok   daemon stop: /'
rc=${PIPESTATUS[0]}
if [ "$rc" != 0 ]; then
    echo "FAIL install: the ctxloom daemon (pid $pid) was not stopped (exit $rc, said above); the installed binary is not replaced" >&2
    echo "  fix: the error above says why. A daemon that hosts runs (children or one-shots) is never stopped by an install: end or hand over what it hosts (\`ctxloom daemon status\` names it). A daemon that does not answer its health check is stopped as that error says. Then install again" >&2
    exit 1
fi

for ((waited = 0; waited < wait_seconds; waited++)); do
    if { [ -z "$pid" ] || ! runs "$pid"; } && { [ -z "$supervisor" ] || ! runs "$supervisor"; } &&
        { [ -z "$broker" ] || ! runs "$broker"; }; then
        [ -n "$pid" ] && echo "ok   the old ctxloom daemon (pid $pid) exited"
        [ -n "$supervisor" ] && echo "ok   the supervisor (pid $supervisor) let go of daemon.lock"
        [ -n "$broker" ] && echo "ok   the broker (pid $broker) exited"
        exit 0
    fi
    sleep 1
done
echo "FAIL install: the old ctxloom daemon (pid ${pid:-none}), its supervisor (pid ${supervisor:-none}) and its broker (pid ${broker:-none}) were asked to stop but one still runs after ${wait_seconds}s; the installed binary is not replaced" >&2
echo "  fix: look at its log (\`ctxloom daemon status\`), stop it, then install again" >&2
exit 1
