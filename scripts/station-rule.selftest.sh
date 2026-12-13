#!/usr/bin/env bash
# Self-test of the site station's dependency rule (S9): arch-lint, over the REAL
# arch-rules.toml, refuses a crate that is not listed depending on site-station,
# whether it is another application crate or a command path of the CLI (a
# driving adapter), and passes the listed one (ctxloom-compose, which runs the
# hidden verb). The fixture workspace holds site-station and one dependent:
# `intruder` (core/application) and `cli-intruder` (adapters/driving) must be
# found; `ctxloom-compose` (root/compose, listed) must not be.
# ARCH_LINT names the arch-lint binary (the justfile passes it); RULES the
# rules file (default: the repository's).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
lint=${ARCH_LINT:?ARCH_LINT must name the arch-lint binary}
rules=${RULES:-$here/../arch-rules.toml}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL station-rule selftest: $*" >&2; exit 1; }

crate() { # crate <dir> <name> [dep-name dep-path]
  mkdir -p "$1/src"; : > "$1/src/lib.rs"
  { printf '[package]\nname = "%s"\nversion = "0.0.0"\nedition = "2021"\n' "$2"
    [ -z "${3:-}" ] || printf '[dependencies]\n%s = { path = "%s" }\n' "$3" "$4"
  } > "$1/Cargo.toml"
}
fixture() { # fixture <role> <dependent-name>
  local d=$tmp/$2; mkdir -p "$d"; cd "$d"
  printf '[workspace]\nresolver = "2"\nmembers = ["crates/*/*/*"]\n' > Cargo.toml
  crate crates/core/site-station/site-station site-station
  crate "crates/$1/$2" "$2" site-station "../../../core/site-station/site-station"
  cp "$rules" arch-rules.toml
}
lints() { "$lint" --manifest-path Cargo.toml --rules arch-rules.toml > "$tmp/lint.out" 2>&1; }

for violating in "core/application intruder" "adapters/driving cli-intruder"; do
  set -- $violating
  fixture "$1" "$2"
  if lints; then fail "arch-lint passed $2 ($1) depending on site-station: $(cat "$tmp/lint.out")"; fi
  grep -q "$2 ($1) -> site-station" "$tmp/lint.out" \
    || fail "arch-lint's report does not name $2's edge: $(cat "$tmp/lint.out")"
done

fixture root/compose ctxloom-compose
lints || true
if grep -q "ctxloom-compose (root/compose) -> site-station" "$tmp/lint.out"; then
  fail "arch-lint refused the listed dependent: $(cat "$tmp/lint.out")"
fi
echo "ok   station-rule selftest"
