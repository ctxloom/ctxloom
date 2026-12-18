#!/usr/bin/env bash
# The counterpart of plain-destroy-check.sh: a `purge` build HAS the deleting
# verbs (owner ruling 2026-11-26: the purge flavour is built and released
# beside the plain one). This runs the binary a `--features purge` build made,
# in a temporary home, and refuses one where `session remove` or `project key import --replace`
# answers with the default build's refusal (R-purge-visible: the default build shows them too, so
# naming them proves nothing), or where `session remove` is an unknown
# subcommand, or whose `session --help` does not name it, or whose `project key
# import --help` does not name `--replace`; `session prune` is held to the same as `session remove`. `session purge` exists in no build
# (owner ruling 98) and `session sweep` was folded into `session remove`
# (`--older-than`, `--all`), and `session worktrees purge` was deleted: all three are held unknown here too.
#
# A check that cannot probe FAILS: no binary, or one that cannot list its own
# sessions, is no pass.
#
# Usage: purge-present-check.sh <ctxloom binary>
# Silent on a pass; on a failure the first line is the summary, then what the
# binary said; exit 1.
set -euo pipefail
# shellcheck source=destroy-check-lib.sh
. "$(dirname "$0")/destroy-check-lib.sh"
resolve_binary purge-present-check "${1:?usage: purge-present-check.sh <ctxloom binary>}"
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
windows=()
root=${SYSTEMROOT:-${SystemRoot:-}}
if [ -n "$root" ]; then
    native=$(cygpath -w "$home")
    windows=(USERPROFILE="$native" TEMP="$native" TMP="$native" SYSTEMROOT="$root" WINDIR="$root")
fi
ctxloom() { (cd "$home" && env -i PATH="$PATH" HOME="$home" TMPDIR="$home" ${windows[@]+"${windows[@]}"} "$bin" "$@"); }

rc=0
help=$(ctxloom session --help 2>&1) || rc=$?
require_askable purge-present-check "$help" "$rc"
for verb in remove prune; do
    if ! grep -qE "^\s+$verb\b" <<< "$help"; then
        echo "purge build: session --help does not name $verb"
        echo "$help"
        exit 1
    fi
    rc=0
    said=$(ctxloom session "$verb" --help 2>&1) || rc=$?
    if [ "$rc" -ne 0 ]; then
        echo "purge build: session $verb --help failed (exit $rc)"
        echo "$said"
        exit 1
    fi
done
# The default build shows `session remove` and `project key import --replace` and REFUSES them
# (R-purge-visible), so naming them proves nothing: a purge build must RUN them. Run with no
# HOME, a purge build fails at once on its home, opening nothing and asking no daemon, while the
# default build refuses before it looks at its home, in the one line that says so. A purge
# build that says that line is the default build. Nothing here opens a home or starts a daemon,
# so nothing needs a `daemon stop` after.
nohome=()
[ -n "$root" ] && nohome=(SYSTEMROOT="$root" WINDIR="$root")
for line in "session remove --session amber-swift-owl --yes" "session remove --older-than 90d --yes" "session prune --yes" "project key import --replace /nonexistent/key"; do
    rc=0
    # shellcheck disable=SC2086
    said=$(cd "$home" && env -i PATH="$PATH" TMPDIR="$home" ${nohome[@]+"${nohome[@]}"} "$bin" $line --format text 2>&1) || rc=$?
    if grep -qF "not available in the default" <<< "$said"; then
        echo "purge build: $line refuses as the default build does"
        echo "$said"
        exit 1
    fi
    if [ "$rc" -eq 0 ]; then
        echo "purge build: $line with no home exits 0, so it is not asking for its home as a running verb does"
        echo "$said"
        exit 1
    fi
done
# `project key import --replace` is the purge build's: its help names the flag.
help=$(ctxloom project key import --help 2>&1) || true
if ! grep -q -- "--replace" <<< "$help"; then
    echo "purge build: project key import --help does not name --replace"
    echo "$help"
    exit 1
fi
for verb in purge sweep; do
    rc=0
    said=$(ctxloom session "$verb" amber-swift-owl --yes --format text 2>&1) || rc=$?
    if [ "$rc" -ne 48 ] || ! grep -qi "unrecognized subcommand\|unknown verb\|did you mean\|unexpected argument" <<< "$said"; then
        echo "purge build: session $verb is not an unknown verb (exit $rc)"
        echo "$said"
        exit 1
    fi
done
# `session worktrees purge` was deleted from every build (owner ruling 2026-12-03).
rc=0
said=$(ctxloom session worktrees purge amber-swift-owl --yes --format text 2>&1) || rc=$?
if [ "$rc" -ne 48 ] || ! grep -qi "unrecognized subcommand\|unknown verb\|did you mean\|unexpected argument" <<< "$said"; then
    echo "purge build: session worktrees purge is not an unknown verb (exit $rc)"
    echo "$said"
    exit 1
fi
