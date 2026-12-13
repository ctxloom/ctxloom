#!/usr/bin/env bash
# Run a command with every engine on its PATH capped: `with-engine-cap.sh
# <command>...` puts a directory of links to scripts/engine-cap.sh, named for
# each engine (claude, opencode), first on PATH, so a `claude` or `opencode`
# the command (or what it starts) finds by name runs in a memory-capped scope
# of its own. The caps are engine-cap.sh's (ENGINE_MEMORY_MAX, ENGINE_SWAP_MAX).
# For a probe, a live test or a recipe that starts a real engine binary.
# Not for a command that starts engines by absolute path: those are not found
# by name and run uncapped. Self-test: scripts/engine-cap.selftest.sh.
set -euo pipefail
[ $# -ge 1 ] || { echo "usage: with-engine-cap.sh <command>..." >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
links=$(mktemp -d)
trap 'rm -rf "$links"' EXIT
for engine in claude opencode; do
    ln -s "$here/engine-cap.sh" "$links/$engine"
done
# Not exec'd: the links are removed when the command ends.
PATH="$links:$PATH" "$@"
