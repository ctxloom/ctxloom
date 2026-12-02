#!/usr/bin/env bash
# Self-test of flat-isolation-key-check.sh against fixture repositories: each
# deleted flat name is flagged in a tracked file; the sectioned key, .plan/ and
# an untracked file pass.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/flat-isolation-key-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
while IFS= read -r v; do unset "$v"; done < <(git rev-parse --local-env-vars)

fixture() { # name, tracked-file path, content
  local d="$work/$1"
  mkdir -p "$d/$(dirname "$2")"
  git -C "$d" init -q
  printf '%s\n' "$3" > "$d/$2"
  git -C "$d" add -A
  echo "$d"
}
expect() { # code, dir, label
  local got=0
  "$check" "$2" >/dev/null 2>&1 || got=$?
  if [ "$got" != "$1" ]; then echo "selftest FAIL: $3 (exit $got, wanted $1)" >&2; exit 1; fi
}

expect 0 "$(fixture clean docs/a.md 'set isolation.base to devcontainer')" "the sectioned key"
for name in isolation_base isolation_images isolation_devcontainer_service isolation_engines isolation_memory_limit isolation_pids_limit; do
  expect 1 "$(fixture "flat-$name" docs/a.md "set $name to x")" "$name in a tracked file"
done
expect 0 "$(fixture plan .plan/design.md 'isolation_base was the flat key')" ".plan/ is history"
d=$(fixture untracked docs/a.md 'fine')
printf 'isolation_base\n' > "$d/scratch.txt"
expect 0 "$d" "an untracked file"
echo "ok   flat-isolation-key-check selftest"
