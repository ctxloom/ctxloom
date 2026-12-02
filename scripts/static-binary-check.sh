#!/usr/bin/env bash
# A static binary names no dynamic interpreter: its ELF program headers hold
# no PT_INTERP (`INTERP`). The Linux guest build (`just build-static`) runs in
# any container image, Debian or Alpine alike, only while that holds.
#
# Usage: static-binary-check.sh <binary>; exit 1, its reason on stderr, when
# the path is no ELF executable or names an interpreter.
set -euo pipefail
bin=${1:?usage: static-binary-check.sh <binary>}
[ -f "$bin" ] || { echo "static-binary-check: no binary at $bin" >&2; exit 1; }
headers=$(readelf -lW "$bin" 2>/dev/null) ||
    { echo "static-binary-check: $bin is not an ELF executable" >&2; exit 1; }
if grep -qE '^[[:space:]]*INTERP[[:space:]]' <<<"$headers"; then
    echo "static-binary-check: $bin names a dynamic interpreter (PT_INTERP)" >&2
    exit 1
fi
