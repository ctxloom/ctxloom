#!/usr/bin/env bash
# Run an engine binary (claude, opencode, any) in a transient systemd user scope
# of its own with a memory cap, so a runaway engine meets its own cap and is
# OOM-killed alone. A child shares its launcher's cgroup, and on a global OOM
# systemd's default OOMPolicy=stop then stops the WHOLE scope the launcher
# lives in: the terminal, the daemon and every session in it.
#
# usage:  engine-cap.sh <engine> [args...]     the real <engine> on PATH
#         <dir>/claude [args...]               a link to this script, named for
#                                              the engine (`just engine-links <dir>`)
#
# The real binary is the first <engine> on PATH that is not this script (a
# link to it, or the script itself, is skipped), or $ENGINE_CAP_REAL.
# Point ctxloom at the link through the engine's existing `command` setting
# (engines.<engine>.command), or put <dir> first on the PATH the engine is
# found on. This is a wrapper outside the product: nothing in ctxloom knows it.
#
# The scope: MemoryMax, MemorySwapMax and OOMPolicy=continue, exec'd, so the
# engine keeps this process's pid, stdio and signals (its stdout is a
# protocol, so this script says nothing there; what it says goes to stderr).
#
# Environment (the caps are the caller's to change, no code involved):
#   ENGINE_MEMORY_MAX  memory cap, a systemd size (default 8G); `none` runs the
#                      engine uncapped, said on stderr
#   ENGINE_SWAP_MAX    swap cap (default 1G)
#   ENGINE_CAP_REAL    the real binary, instead of searching PATH
#   ENGINE_CAP_RUN_USER  the directory holding the per-user runtime
#                      directories (default /run/user; the self-test's seam)
# ctxloom hands an engine only the variables its settings let through, so to
# change the cap for an engine ctxloom starts, name these in the engine's
# `child_env`; set in the shell, they reach every direct run.
#
# Where no systemd user manager is reachable (no systemd-run, no user bus: a
# container, macOS) it runs the engine uncapped and says so, once, on stderr.
# Never a failure for want of a cap. Self-test: scripts/engine-cap.selftest.sh.
set -euo pipefail
self=$(readlink -f "$0")
name=$(basename "$0")
if [ "$name" = engine-cap.sh ]; then
    [ $# -ge 1 ] || { echo "usage: engine-cap.sh <engine> [args...]" >&2; exit 2; }
    name=$1
    shift
fi

real=${ENGINE_CAP_REAL:-}
if [ -z "$real" ]; then
    IFS=: read -r -a dirs <<< "${PATH:-}"
    for dir in "${dirs[@]}"; do
        candidate=$dir/$name
        [ -x "$candidate" ] && [ ! -d "$candidate" ] || continue
        [ "$(readlink -f "$candidate")" != "$self" ] || continue
        real=$candidate
        break
    done
fi
[ -n "$real" ] || { echo "engine-cap: $name: not found on PATH (other than this wrapper)" >&2; exit 127; }

memory_max=${ENGINE_MEMORY_MAX:-8G}
swap_max=${ENGINE_SWAP_MAX:-1G}

if [ "$memory_max" = none ]; then
    echo "engine-cap: $name: running UNCAPPED: ENGINE_MEMORY_MAX=none" >&2
    exec "$real" "$@"
fi

if ! command -v systemd-run >/dev/null 2>&1; then
    echo "engine-cap: $name: running UNCAPPED: systemd-run is not on PATH" >&2
    exec "$real" "$@"
fi
# systemd adds INVOCATION_ID to a scope's processes, and the wrapper may add
# XDG_RUNTIME_DIR: the engine's environment is not to gain either.
unset_runtime=(env -u INVOCATION_ID)
if [ -z "${XDG_RUNTIME_DIR:-}" ]; then
    run_user=${ENGINE_CAP_RUN_USER:-/run/user}/$(id -u)
    if [ -S "$run_user/bus" ]; then
        export XDG_RUNTIME_DIR=$run_user
        unset_runtime=(env -u INVOCATION_ID -u XDG_RUNTIME_DIR)
    fi
fi
if [ ! -S "${XDG_RUNTIME_DIR:-/nonexistent}/bus" ] && [ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ]; then
    echo "engine-cap: $name: running UNCAPPED: no systemd user bus (no ${XDG_RUNTIME_DIR:-runtime directory}/bus)" >&2
    exec "$real" "$@"
fi

exec systemd-run --user --scope --quiet --collect \
    --unit "ctxloom-engine-$$-$RANDOM" \
    -p "MemoryMax=$memory_max" -p "MemorySwapMax=$swap_max" -p OOMPolicy=continue \
    -- "${unset_runtime[@]}" "$real" "$@"
