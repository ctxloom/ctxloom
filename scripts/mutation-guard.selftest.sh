#!/usr/bin/env bash
# The mutation gate runs the tests under libtest, not nextest, so nextest's
# `guard-homes` setup script never runs there. Holds that the gate gives its
# tests the same guard, from the one list in scripts/nextest-guard-homes.sh:
# every inherited home is the guard file and CTXLOOM_TEST_HARNESS is set.
set -euo pipefail
top=$(cd "$(dirname "$0")/.." && pwd)
fail() { echo "FAIL mutation-guard.selftest: $*" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

# The gate's way of taking the guard, under a shell that carries real homes.
mapfile -t guard_env < <(
    CARGO_TARGET_DIR="$work/target" "$top/scripts/nextest-guard-homes.sh" --print)
seen=$(CTXLOOM_DATA_DIR=/real TASKLOOM_HOME=/real CLAUDE_CONFIG_DIR=/real XDG_DATA_HOME=/real \
    env "${guard_env[@]}" bash -c 'for n in CTXLOOM_DATA_DIR TASKLOOM_HOME CLAUDE_CONFIG_DIR OPENCODE_CONFIG_DIR XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME CTXLOOM_TEST_HARNESS; do echo "$n=${!n-<unset>}"; done')
guard=$work/target/test-guard/inherited-home
[ -f "$guard" ] || fail "no guard file at $guard"
while IFS='=' read -r name value; do
    if [ "$name" = CTXLOOM_TEST_HARNESS ]; then
        [ "$value" = 1 ] || fail "CTXLOOM_TEST_HARNESS is '$value', not 1"
    else
        [ "$value" = "$guard" ] || fail "$name is '$value', not the guard file"
    fi
done <<< "$seen"

# nextest's mode writes the very same lines.
NEXTEST_ENV=$work/nextest.env CARGO_TARGET_DIR="$work/target" "$top/scripts/nextest-guard-homes.sh"
[ "$(printf '%s\n' "${guard_env[@]}")" = "$(cat "$work/nextest.env")" ] || fail "nextest mode and --print differ"

# The gate takes the guard and hands it to the cherenkov run.
grep -q 'nextest-guard-homes.sh --print' "$top/gates/gates.just" || fail "_cherenkov-judge does not ask the guard script"
grep -q '"\${guard_env\[@\]}" "\$root/gates/memory-cap.sh"' "$top/gates/gates.just" || fail "_cherenkov-judge does not pass the guard to the run"
echo "ok   mutation-guard.selftest"
