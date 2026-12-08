#!/usr/bin/env bash
# OS-specific code is a layer: it lives only in platform-adapter crates the
# allowlist (scripts/os-cfg-allow.txt) names, one crate per entry, each with
# its reason. OS-specific means three things, found under crates/:
#   - an OS in a cfg or cfg_attr (unix, windows, target_os, target_family)
#     or `cfg!(`;
#   - a platform-only API: `std::os::`, `split_paths`;
#   - a dependency declared for one platform (a `[target.` table in a
#     manifest).
# A hit belongs to the nearest crate above its file (the one whose Cargo.toml
# is closest). An OS word inside a string (a cargo feature named "pty-unix")
# is no OS: a hit counts only if it still matches with its strings emptied.
# It passes only if that crate is allowlisted. Tests are not
# exempt: a test file is part of its crate. An entry never widens: it names
# one crate directory, never a pattern, a parent directory or a file.
#
# Allowlist, one per line:   <crate dir> | <why>
# The crate dir is relative to the root, has a Cargo.toml, and sits under an
# `adapters/` ring. An entry whose crate holds no OS code any more fails, so
# the list stays true.
#
# Usage: os-cfg-check.sh [root]   (root defaults to the repository)
set -euo pipefail
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"
allow_file=scripts/os-cfg-allow.txt
pattern='cfg(_attr)?\((all\(|any\(|not\()*[^)]*\b(unix|windows|target_os|target_family)\b|cfg!\(|std::os::|split_paths'

trim() { local s=$1; s=${s#"${s%%[![:space:]]*}"}; s=${s%"${s##*[![:space:]]}"}; printf '%s' "$s"; }
fail_entry() { echo "FAIL lint-os: $allow_file: $1: $2" >&2; exit 1; }

crates=()
if [ -f "$allow_file" ]; then
  while IFS= read -r entry; do
    [[ -z ${entry//[[:space:]]/} || $entry == \#* ]] && continue
    dir=$(trim "${entry%%|*}")
    why=""
    [[ $entry == *'|'* ]] && why=$(trim "${entry#*|}")
    dir=${dir%/}
    [ -n "$why" ] || fail_entry "$entry" "an entry needs a reason: <crate dir> | <why>"
    [[ $why != *'|'* ]] || fail_entry "$entry" "one crate per entry: <crate dir> | <why>"
    [[ $dir != *[\*\?\[]* && $dir != */ ]] || fail_entry "$entry" "a crate directory, not a pattern"
    [ -f "$dir/Cargo.toml" ] || fail_entry "$entry" "$dir is not a crate (no Cargo.toml)"
    [[ /$dir/ == */adapters/* ]] || fail_entry "$entry" "OS code is for platform-adapter crates, under an adapters/ ring"
    for seen in "${crates[@]+"${crates[@]}"}"; do
      [ "$seen" != "$dir" ] || fail_entry "$entry" "$dir is listed twice"
    done
    crates+=("$dir")
  done < "$allow_file"
fi
used=()
for _ in "${crates[@]+"${crates[@]}"}"; do used+=(0); done

# The crate a file belongs to: the nearest directory up with a Cargo.toml.
owner() {
  local d
  d=$(dirname "$1")
  while [ "$d" != . ] && [ "$d" != / ]; do
    [ -f "$d/Cargo.toml" ] && { echo "$d"; return; }
    d=$(dirname "$d")
  done
}

# Judge one hit (`<file>:<line>:<text>`): allowed only inside a listed crate.
found=0
judge() {
  local hit=$1 file crate i
  file=${hit%%:*}
  crate=$(owner "$file")
  for i in "${!crates[@]}"; do
    if [ "$crate" = "${crates[$i]}" ]; then used[i]=1; return; fi
  done
  echo "$hit"
  found=$((found + 1))
}

if [ -d crates ]; then
  while IFS= read -r hit; do
    text=${hit#*:}; text=${text#*:}
    emptied=$(printf '%s' "$text" | sed -E 's/"([^"\\]|\\.)*"/""/g')
    printf '%s' "$emptied" | grep -qE "$pattern" || continue
    judge "$hit"
  done < <(grep -rnE --include='*.rs' "$pattern" crates || true)
  while IFS= read -r hit; do judge "$hit"; done \
    < <(find crates -name Cargo.toml -not -path '*/target/*' -print0 | xargs -0 -r grep -HnE '^\[target\.' || true)
fi

stale=0
for i in "${!crates[@]}"; do
  if [ "${used[$i]}" = 0 ]; then
    echo "$allow_file: ${crates[$i]} holds no OS-specific code now" >&2
    stale=$((stale + 1))
  fi
done

if [ "$found" -gt 0 ]; then
  echo "FAIL lint-os: $found OS-specific lines outside an allowed platform-adapter crate: put them in one (behind a port, chosen by a cargo feature) and list that crate in $allow_file with why" >&2
  exit 1
fi
if [ "$stale" -gt 0 ]; then
  echo "FAIL lint-os: $stale entries of $allow_file hold no OS code: remove them" >&2
  exit 1
fi
echo "ok   lint-os (workspace)"
