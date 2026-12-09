#!/usr/bin/env bash
# The lines a branch changes against its base, as Cherenkov places:
#
#     scripts/mutants-pr-scope.sh <base> <files-out> <places-out>
#
# `git diff -U0 <base>...HEAD` (the branch since its merge-base with <base>)
# over the Rust source (not `*.test.rs`; test code is not mutated). Each hunk
# that adds or changes lines is one place `FILE:FIRST-LAST` (Cherenkov's
# `--at`), of the lines as they stand at HEAD; a hunk that only deletes lines
# is none, and a deleted file is none. <files-out> lists the files with a
# place, one a line. Prints `<n> places in <m> files`. Exit 2 on a base that
# is not a commit.
set -euo pipefail
[ $# -eq 3 ] || { echo "usage: mutants-pr-scope.sh <base> <files-out> <places-out>" >&2; exit 2; }
base=$1 files_out=$2 at_out=$3
git rev-parse --verify --quiet "$base^{commit}" > /dev/null || { echo "FAIL mutants-pr-scope: $base is not a commit" >&2; exit 2; }
git diff -U0 --no-color --no-ext-diff --no-textconv --no-renames --diff-filter=d "$base...HEAD" -- '*.rs' ':(exclude)*.test.rs' \
    | awk '
        /^\+\+\+ b\// { file = substr($0, 7); next }
        /^@@ / {
            # @@ -a[,b] +c[,d] @@
            plus = $3; sub(/^\+/, "", plus)
            n = split(plus, p, ",")
            first = p[1]; count = (n > 1) ? p[2] : 1
            if (count > 0) printf "%s:%d-%d\n", file, first, first + count - 1
        }' > "$at_out"
sed 's/:[0-9]*-[0-9]*$//' "$at_out" | awk '!seen[$0]++' > "$files_out"
echo "$(grep -c '' "$at_out") places in $(grep -c '' "$files_out") files"
