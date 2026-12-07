#!/usr/bin/env bash
# Record the `@cast` scenarios' real runs as asciicasts (popcorn-pickle).
#
# usage: scripts/record-casts.sh <absolute output dir>
#
# Runs only the features that hold a `@cast` scenario, each narrowed to its
# tagged scenario(s) by id, so a cast exists only because its scenario passed.
# A cast shows real I/O, except redaction of declared secrets and the one
# approved rewrite of the scenario's temp project dir and HOME (/home/you).
# A scenario that fails writes no cast. Writes only under the output dir (and
# the build's target/).
set -euo pipefail
out=${1:?usage: record-casts.sh <absolute output dir>}
case $out in /*) ;; *) echo "the output dir must be absolute" >&2; exit 2 ;; esac
root=$(git rev-parse --show-toplevel)
run() { # <feature test path> <scenario id>
    GHERKIN_CASTS=$out GHERKIN_SCENARIO=$2 just --justfile "$root/justfile" _tests \
        "--filter=test(=tests::gherkin_features::features::$1)" ctxloom
}
run cli::init "cli/init.feature :: A first init registers ctxloom-default, and its default profile includes that remote's general bundles :: A first init with --bare registers no remote"
run cli::init "cli/init.feature :: Re-running init on an existing project changes nothing it did not ask to :: A second init reports the directory and leaves the configuration alone"
run cli::engine "cli/engine.feature :: engine list names the fixed set, each with the settings it will use :: The text rendering says the same, with the source beside each value"
