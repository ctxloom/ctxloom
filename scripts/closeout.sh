#!/usr/bin/env bash
# The mechanical part of closing out a batch: `just closeout [base] [commits]`.
# build, lint, lint-deps, test, lint-os, lint-proto (buf lint), proto-breaking (buf breaking against
# the base) and mutants-batch over base..HEAD (base defaults to the merge-base
# with main). Every gate runs, so one report shows everything that is red; each prints its own terse line (a pass is one
# `ok` line, a failure its FAIL line and extract), then a summary line. Exits
# non-zero when any gate failed.
#
# `commits` (SHAs, or @file) scopes the mutation gate to the lines those
# commits changed: an orchestrator's own commits, so the pass finishes and its
# survivors are its own (see scripts/mutants-batch.sh). Empty: the whole range.
#
# Environment: CLOSEOUT_GATES (space-separated recipe names; default the
# gates above; the self-test's seam) and the mutants-batch variables.
set -uo pipefail
top=$(git rev-parse --show-toplevel)
base=${1:-}
commits=${2:-}
read -ra gates <<< "${CLOSEOUT_GATES:-build lint lint-deps test lint-os lint-proto proto-breaking mutants-batch}"
start=$(date +%s)
failed=()
for gate in "${gates[@]}"; do
    args=()
    [ "$gate" = mutants-batch ] && args=("$base" HEAD "$commits")
    [ "$gate" = proto-breaking ] && args=("$(git merge-base "${base:-main}" HEAD)")
    if ! just --justfile "$top/justfile" "$gate" "${args[@]}" 2>&1; then
        failed+=("$gate")
    fi
done
secs=$(($(date +%s) - start))
if [ "${#failed[@]}" -eq 0 ]; then
    printf 'ok   closeout (%d gates) %ds\n' "${#gates[@]}" "$secs"
    exit 0
fi
printf 'FAIL closeout: %d of %d gates failed: %s (logs: target/logs/)\n' "${#failed[@]}" "${#gates[@]}" "${failed[*]}" >&2
exit 1
