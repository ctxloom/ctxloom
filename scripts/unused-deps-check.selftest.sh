#!/usr/bin/env bash
# Self-test of unused-deps-check.sh against temp crates: a declared dependency
# no source names fails, a used one or one listed in
# [package.metadata.cargo-machete] ignored passes, and a cargo-machete other
# than the pinned version fails whatever the tree holds.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/unused-deps-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
pinned=${UNUSED_DEPS_MACHETE_VERSION:?UNUSED_DEPS_MACHETE_VERSION is the cargo-machete pinned}

fixture() { # name, manifest tail, lib.rs
  local d="$work/$1"
  mkdir -p "$d/src"
  printf '[package]\nname = "a"\nversion = "0.1.0"\nedition = "2021"\n%s\n' "$2" > "$d/Cargo.toml"
  printf '%s\n' "$3" > "$d/src/lib.rs"
  echo "$d"
}
expect() { # code, version, dir, label
  local got=0
  UNUSED_DEPS_MACHETE_VERSION=$2 "$check" "$3" >/dev/null 2>&1 || got=$?
  if [ "$got" != "$1" ]; then echo "selftest FAIL: $4 (exit $got, wanted $1)" >&2; exit 1; fi
}

deps='[dependencies]
serde = "1"'

expect 1 "$pinned" "$(fixture unused "$deps" '')" "a dependency no source names"
expect 0 "$pinned" "$(fixture used "$deps" 'pub use serde as _;')" "a dependency the source names"
expect 0 "$pinned" "$(fixture ignored "$deps
[package.metadata.cargo-machete]
ignored = [\"serde\"]" '')" "an unused dependency listed as ignored"
expect 1 0.0.0 "$(fixture other-version '' '')" "a cargo-machete other than the pinned one"

echo "ok   unused-deps-check selftest"
