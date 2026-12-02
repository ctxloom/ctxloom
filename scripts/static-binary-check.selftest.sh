#!/usr/bin/env bash
# Self-test of static-binary-check.sh on fixture binaries: a statically linked
# executable passes; a dynamically linked one, a file that is not an ELF
# executable and a missing path are refused.
#
# With --artifact <path> it checks the shipped musl artifact instead
# (`the_musl_binary_has_no_interpreter`): red while `just build-static` has
# not made it.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/static-binary-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

expect() { # code, binary, label
  local got=0
  "$check" "$2" >/dev/null 2>&1 || got=$?
  if [ "$got" != "$1" ]; then echo "selftest FAIL: $3 (exit $got, wanted $1)" >&2; exit 1; fi
}

if [ "${1:-}" = --artifact ]; then
  expect 0 "${2:?usage: static-binary-check.selftest.sh --artifact <path>}" "the_musl_binary_has_no_interpreter"
  echo "ok   the_musl_binary_has_no_interpreter"
  exit 0
fi

# rustc's musl target links statically with its own bundled libc.
printf 'fn main() {}\n' > "$work/s.rs"
rustc --target x86_64-unknown-linux-musl -o "$work/static" "$work/s.rs"
rustc -o "$work/dynamic" "$work/s.rs"
printf 'not an elf\n' > "$work/text"

expect 0 "$work/static" "a static musl executable"
expect 1 "$work/dynamic" "a glibc executable names a dynamic interpreter"
expect 1 "$work/text" "a file that is not an ELF"
expect 1 "$work/absent" "a missing path"
echo "ok   static-binary-check selftest"
