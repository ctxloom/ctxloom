#!/usr/bin/env bash
# Self-test of rule 6's gate (owner ruling 2026-12-05, D25): arch-lint, over
# the REAL arch-rules.toml, refuses a crate outside the listed set that
# depends on agent-feed-port, and passes a listed one. The fixture workspace
# holds the feed port and one dependent: `intruder` (listed nowhere) must be
# found, `daemon-application` (listed) must not be.
# ARCH_LINT names the arch-lint binary (the justfile passes it); RULES the
# rules file (default: the repository's).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
lint=${ARCH_LINT:?ARCH_LINT must name the arch-lint binary}
rules=${RULES:-$here/../arch-rules.toml}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL feed-port-rule selftest: $*" >&2; exit 1; }

crate() { # crate <dir> <name> [dep-name dep-path]
  mkdir -p "$1/src"; : > "$1/src/lib.rs"
  { printf '[package]\nname = "%s"\nversion = "0.0.0"\nedition = "2021"\n' "$2"
    [ -z "${3:-}" ] || printf '[dependencies]\n%s = { path = "%s" }\n' "$3" "$4"
  } > "$1/Cargo.toml"
}
fixture() { # fixture <dependent-name>
  local d=$tmp/$1; mkdir -p "$d"; cd "$d"
  printf '[workspace]\nresolver = "2"\nmembers = ["crates/*/*/*"]\n' > Cargo.toml
  crate crates/core/feed/agent-feed-port agent-feed-port
  crate "crates/core/application/$1" "$1" agent-feed-port ../../feed/agent-feed-port
  cp "$rules" arch-rules.toml
}
lints() { "$lint" --manifest-path Cargo.toml --rules arch-rules.toml > "$tmp/lint.out" 2>&1; }

fixture intruder
if lints; then fail "arch-lint passed a crate outside the set depending on agent-feed-port: $(cat "$tmp/lint.out")"; fi
grep -q "intruder (core/application) -> agent-feed-port" "$tmp/lint.out" \
  || fail "arch-lint's report does not name the intruder's edge: $(cat "$tmp/lint.out")"

fixture daemon-application
lints || true
if grep -q "daemon-application (core/application) -> agent-feed-port" "$tmp/lint.out"; then
  fail "arch-lint refused a listed dependent: $(cat "$tmp/lint.out")"
fi
echo "ok   feed-port-rule selftest"
