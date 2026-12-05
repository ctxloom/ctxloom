#!/usr/bin/env bash
# `buf lint` of ctxloom's own protos (proto/buf.yaml: the STANDARD ruleset,
# the vendored third_party protos left out and nothing else): `just lint-proto`.
# A finding is a name, a layout or an import that buf's STANDARD ruleset
# refuses; the findings are printed, one a line, then the FAIL line.
#
# Exit 0 no finding, 1 a finding or a lint that failed.
set -uo pipefail
if [ $# -ne 0 ]; then
    echo "usage: lint-proto.sh" >&2
    exit 2
fi
top=$(git rev-parse --show-toplevel)
module=proto
[ -f "$top/$module/buf.yaml" ] || { echo "FAIL lint-proto: $module/buf.yaml is not there" >&2; exit 1; }
out=$(cd "$top/$module" && buf lint 2>&1)
rc=$?
if [ "$rc" -ne 0 ]; then
    printf '%s\n' "$out" >&2
    echo "FAIL lint-proto: $(grep -c '' <<< "$out") lines of findings (buf lint, $module/buf.yaml)" >&2
    exit 1
fi
echo "ok   lint-proto (buf lint, STANDARD, no finding)"
