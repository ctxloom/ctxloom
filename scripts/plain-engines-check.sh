#!/usr/bin/env bash
# A plain build (no `test-support`) knows only the real engines (ruling 52):
# the mock engine and the mock-* test engines are compiled and registered only
# under the `test-support` feature the acceptance tests build with. This runs
# the binary a plain `cargo build` made, in a temporary home, and refuses one
# for which `init --engine mock` (judged against the library's list, which the
# refusal names) is not the unknown-engine refusal. It reaches no daemon: init
# judges `--engine` before it asks one.
#
# The unit tests cannot see this: a workspace test build unifies features, so
# every crate there has `test-support` on. Only a build without the
# dev-dependencies (`just build`) makes the binary that ships.
#
# It also refuses a binary that holds the name of a test-support switch file.
#
# Usage: plain-engines-check.sh <ctxloom binary>
# Silent on a pass; on a failure the first line is the summary, then what the
# binary said; exit 1.
set -euo pipefail
bin=${1:?usage: plain-engines-check.sh <ctxloom binary>}
# Windows names the binary <name>.exe (cargo's target/debug/ctxloom.exe).
[ -f "$bin.exe" ] && bin=$bin.exe
bin=$(realpath "$bin")
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
# On Windows (SYSTEMROOT set; never on unix, where nothing is added) the
# binary's home is USERPROFILE and its temporary directory TEMP or TMP, in
# Windows' own form, and a Windows program needs SYSTEMROOT and WINDIR.
windows=()
root=${SYSTEMROOT:-${SystemRoot:-}}
if [ -n "$root" ]; then
    native=$(cygpath -w "$home")
    windows=(USERPROFILE="$native" TEMP="$native" TMP="$native" SYSTEMROOT="$root" WINDIR="$root")
fi
# An empty array is spelled ${a[@]+"${a[@]}"}: macOS's bash 3.2 calls a bare
# "${a[@]}" of an empty one unbound under set -u.
# A Windows jq ends its lines CRLF; its answers here are compared as text.
jq() { command jq "$@" | tr -d '\r'; }

# The library's list: `init --engine` on an engine the list does not hold is
# refused, before any daemon is asked, naming the list.
project="$home/project"
mkdir -p "$project"
inproject() { (cd "$project" && env -i PATH="$PATH" HOME="$home" TMPDIR="$home" ${windows[@]+"${windows[@]}"} "$bin" "$@"); }
for engine in mock mock-launch mock-lossy mock-noskills; do
    rc=0
    # A refusal is the `error` of the one document on stdout.
    said=$(inproject init --bare --engine "$engine" --format json) || rc=$?
    code=$(jq -r '.error.code? // empty' <<< "$said" 2>/dev/null || true)
    known=$(jq -r '.error.ext.args.known? // empty' <<< "$said" 2>/dev/null || true)
    if [ "$rc" -eq 0 ] || [ "$code" != setup-cli-unknown-engine ]; then
        echo "plain build: init --engine $engine is not refused as an unknown engine (exit $rc)"
        echo "$said"
        exit 1
    fi
    if grep -q mock <<< "$known"; then
        echo "plain build: the engines known name a test engine: $known"
        exit 1
    fi
done

# The test-support switch files the daemon reads (`test-clock-skew` moves its
# lease clock on) are compiled only under `test-support`: a plain binary holds
# no reader of them, so a file by that name in a home changes nothing there.
# Its name is no text in the binary.
for switch in test-clock-skew; do
    if grep -aq "$switch" "$bin"; then
        echo "plain build: the binary reads the test-support switch file $switch"
        exit 1
    fi
done
