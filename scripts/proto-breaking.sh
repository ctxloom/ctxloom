#!/usr/bin/env bash
# `buf breaking` of the protos against a base (proto/buf.yaml: the WIRE_JSON
# rules): `just proto-breaking <base> [<head>]`. A change that breaks what an
# older client or daemon speaks (a renumbered or retyped field, a removed
# field or rpc, a renamed json name) fails; the base is the SAME commit the
# landing gate (`closeout-ratchet`, `closeout`), `push-check` and `merge-check`
# judge against. <head> is a commit to judge (push-check judges the pushed
# commit, not the checkout); without it, the working tree.
#
# A base from before the protos were a buf module (no proto/buf.yaml at it)
# has nothing to compare: that is SAID, `skip: ...`, and passes. A head that
# is not a buf module fails.
#
# Exit 0 no breaking change (or the skip), 1 a breaking change or a check that
# failed, 2 usage.
set -uo pipefail
if [ $# -lt 1 ] || [ $# -gt 2 ]; then
    echo "usage: proto-breaking.sh <base> [<head>]" >&2
    exit 2
fi
top=$(git rev-parse --show-toplevel)
module=proto
base_sha=$(git -C "$top" rev-parse --verify --quiet "$1^{commit}") || { echo "FAIL proto-breaking: $1 is not a commit" >&2; exit 2; }

if ! git -C "$top" cat-file -e "$base_sha:$module/buf.yaml" 2>/dev/null; then
    echo "ok   proto-breaking (skip: base ${base_sha:0:7} has no buf module, $module/buf.yaml: nothing to compare)"
    exit 0
fi

# buf reads a commit of a worktree through the repository's common git
# directory, which is where `.git` points for a plain checkout and not for a
# linked worktree.
gitdir=$(git -C "$top" rev-parse --path-format=absolute --git-common-dir)
if [ -n "${2:-}" ]; then
    head_sha=$(git -C "$top" rev-parse --verify --quiet "$2^{commit}") || { echo "FAIL proto-breaking: $2 is not a commit" >&2; exit 2; }
    if ! git -C "$top" cat-file -e "$head_sha:$module/buf.yaml" 2>/dev/null; then
        echo "FAIL proto-breaking: ${head_sha:0:7} has no $module/buf.yaml, though base ${base_sha:0:7} has" >&2
        exit 1
    fi
    input="$gitdir#ref=$head_sha,subdir=$module"
else
    [ -f "$top/$module/buf.yaml" ] || { echo "FAIL proto-breaking: $module/buf.yaml is gone, though base ${base_sha:0:7} has it" >&2; exit 1; }
    input="$top/$module"
fi

out=$(cd "$top" && buf breaking "$input" --against "$gitdir#ref=$base_sha,subdir=$module" 2>&1)
rc=$?
if [ "$rc" -ne 0 ]; then
    printf '%s\n' "$out" >&2
    echo "FAIL proto-breaking: $(grep -c '' <<< "$out") lines of findings against ${base_sha:0:7} (buf breaking, $module/buf.yaml)" >&2
    exit 1
fi
echo "ok   proto-breaking (no breaking change against ${base_sha:0:7})"
