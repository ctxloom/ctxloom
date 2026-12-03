#!/usr/bin/env bash
# Shared by plain-destroy-check.sh and purge-present-check.sh (sourced). A check
# that cannot probe its binary must fail, never pass: both checks judge a
# binary by what it SAYS, so a binary that cannot be run or asked says nothing
# and would pass every "is unknown" test.

# resolve_binary <check name> <path>: sets `bin` to the absolute path of the
# executable (Windows names it <path>.exe), or prints why the check cannot run
# and exits 1.
resolve_binary() {
    bin=$2
    [ -f "$bin.exe" ] && bin=$bin.exe
    if [ ! -f "$bin" ] || [ ! -x "$bin" ]; then
        echo "$1: no executable binary at $2; the check cannot run, so it cannot pass"
        exit 1
    fi
    bin=$(realpath "$bin")
}

# require_askable <check name> <help text> <exit code>: the positive control. A
# binary that answers `session --help` with a failure is not a ctxloom this
# check can ask, and its "unknown subcommand" answers would mean nothing.
require_askable() {
    if [ "$3" -ne 0 ] || ! grep -qE '^\s+list\b' <<< "$2"; then
        echo "$1: the binary's own 'session --help' (exit $3) does not name 'list', so the check cannot probe it"
        echo "$2"
        exit 1
    fi
}
