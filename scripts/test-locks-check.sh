#!/usr/bin/env bash
# The backstop of the test lock (.plan/test-lock.design.md): a reviewed red
# test is locked in .ltk/locks.yaml by `ltk lock`, ltk's edit hook refuses an
# agent's Edit of it, and this gate catches what the hook cannot see, a shell
# write (sed -i, a redirect, mv, rm, git checkout): `ltk locks check` fails
# when a locked file's content differs or the file moved or was deleted.
#
#   test-locks-check.sh [root]             the lint gate: no lock file passes;
#                                          a lock file needs ltk on PATH (a
#                                          gate that cannot run must not pass)
#   test-locks-check.sh --landing [root]   the landing gate: the locks belong
#                                          to the branch and main carries none,
#                                          so a lock file still present fails
#
# Usage: test-locks-check.sh [--landing] [root]   (root defaults to the repository)
set -euo pipefail
landing=0
if [ "${1:-}" = --landing ]; then landing=1; shift; fi
top=${1:-$(git rev-parse --show-toplevel)}
lock_file=.ltk/locks.yaml
name=lint-test-locks
[ "$landing" = 0 ] || name=test-locks-landing
cd "$top"

if [ ! -e "$lock_file" ]; then
  echo "ok   $name (no $lock_file)"
  exit 0
fi
if [ "$landing" = 1 ]; then
  echo "FAIL $name: $lock_file is present; the branch's test locks do not land. Drop it once the implementation is green: git rm $lock_file" >&2
  exit 1
fi
command -v ltk >/dev/null 2>&1 || {
  echo "FAIL $name: $lock_file is present but ltk (with \`ltk locks check\`) is not on PATH" >&2
  exit 1
}
out=$(ltk locks check --format json 2>&1) || {
  echo "FAIL $name: a locked test changed, moved or was deleted (ask the owner to \`ltk unlock\` it first):" >&2
  echo "$out" >&2
  exit 1
}
echo "ok   $name"
