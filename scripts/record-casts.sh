#!/usr/bin/env bash
# Record the `@cast` scenarios' real runs as asciicasts (popcorn-pickle).
#
# usage: scripts/record-casts.sh <absolute output dir>
#        CTXLOOM_LIVE=1 CTXLOOM_LANE_CLAUDE_TOKEN_FILE=<absolute token file> \
#            scripts/record-casts.sh <absolute output dir>
#
# Runs only the features that hold a `@cast` scenario, each narrowed to its
# tagged scenario(s) by id, so a cast exists only because its scenario passed.
# A cast shows real I/O, except redaction of declared secrets and the one
# approved rewrite of the scenario's temp project dir and HOME (/home/you).
# A scenario that fails writes no cast. Writes only under the output dir (and
# the build's target/).
#
# By default it records the hermetic `@cast` scenarios (the CLI's), which
# need no network and no credential.
#
# LIVE MODE. With CTXLOOM_LIVE=1 it also records the `@cast @live`
# scenarios, first: today the Quick Start journey's (j003000), which types
# `ctxloom init` at a real `sh -i` on a pseudo-terminal and runs a real
# Claude Code (on Haiku), so the agent's output in that cast is real, as is
# everything else it shows. It needs the `pty-unix` feature, which the test
# gates (`_tests`, `test_feature_rules`) turn on on Linux, and a Claude Code
# token: CLAUDE_CODE_OAUTH_TOKEN, else the file CTXLOOM_LANE_CLAUDE_TOKEN_FILE
# names (give its absolute path: under a ctxloom session HOME is remapped),
# else ~/.config/secrets/claude-oauth-token. The token is declared to the
# recorder, so no cast shows it. With no usable token the live scenario
# fails, naming the file it tried, and the script stops before recording
# anything; a live run that records no cast (its scenario skipped, as off
# Linux) fails too. Each live turn takes minutes; the whole run, several.
set -euo pipefail
# A live run starts a real claude: in a memory-capped scope of its own
# (engine-cap.sh), so a runaway meets its cap and dies alone.
if [ "${CTXLOOM_LIVE:-}" = 1 ] && [ -z "${ENGINE_CAP_WRAPPED:-}" ]; then
    export ENGINE_CAP_WRAPPED=1
    exec "$(dirname "$0")/with-engine-cap.sh" "$0" "$@"
fi
out=${1:?usage: record-casts.sh <absolute output dir>}
case $out in /*) ;; *) echo "the output dir must be absolute" >&2; exit 2 ;; esac
root=$(git rev-parse --show-toplevel)
run() { # <feature test path> <scenario id>
    GHERKIN_CASTS=$out GHERKIN_SCENARIO=$2 just --justfile "$root/justfile" _tests \
        "--filter=test(=tests::gherkin_features::features::$1)" ctxloom
}
if [ "${CTXLOOM_LIVE:-}" = 1 ]; then
    stamp=$(mktemp)
    trap 'rm -f "$stamp"' EXIT
    run journeys::j003000_quick_start "journeys/j003000_quick_start.feature :: Alice takes every default, and her configured agent fixes a compiler warning"
    if [ -z "$(find "$out/journeys/j003000_quick_start" -name '*.cast' -newer "$stamp" 2>/dev/null)" ]; then
        echo "record-casts: the live Quick Start scenario recorded no cast (skipped? it needs pty-unix, on Linux)" >&2
        exit 1
    fi
fi
run cli::init "cli/init.feature :: A first init registers ctxloom-default, and its default profile includes that remote's general bundles :: A first init with --bare registers no remote"
run cli::init "cli/init.feature :: Re-running init on an existing project changes nothing it did not ask to :: A second init reports the directory and leaves the configuration alone"
run cli::engine "cli/engine.feature :: engine list names the fixed set, each with the settings it will use :: The text rendering says the same, with the source beside each value"
