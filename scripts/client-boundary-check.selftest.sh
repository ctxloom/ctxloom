#!/usr/bin/env bash
# Self-test of the client-boundary ledger gate: arch-lint (a violation not in
# the ledger, a stale entry) and scripts/client-boundary-check.sh (an added
# entry, no `retires:`, a shrunk ledger, a base from before the ledger) each
# turn red on a fixture holding the fault and green on one without.
# ARCH_LINT names the arch-lint binary (the justfile passes it).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/client-boundary-check.sh"
lint=${ARCH_LINT:?ARCH_LINT must name the arch-lint binary}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL client-boundary selftest: $*" >&2; exit 1; }

# crate <dir> <name> [dep]
crate() {
  mkdir -p "$1/src"; : > "$1/src/lib.rs"
  { printf '[package]\nname = "%s"\nversion = "0.0.0"\nedition = "2021"\n' "$2"
    [ -z "${3:-}" ] || printf '[dependencies]\n%s = { path = "%s" }\n' "$3" "$4"
  } > "$1/Cargo.toml"
}
fixture() {
  local d=$1; rm -rf "$d"; mkdir -p "$d"; cd "$d"
  git init -q . ; git config user.email t@t; git config user.name t
  printf '[workspace]\nresolver = "2"\nmembers = ["crates/*/*/*"]\n' > Cargo.toml
  crate crates/core/application/uc uc
  crate crates/adapters/driving/fe fe uc ../../../core/application/uc
  crate crates/root/lib/wiring wiring uc ../../../core/application/uc
}
rules() { # rules <entries...> : each "from:to:reason"
  {
    printf 'layout = "crates"\n[roles."core/application"]\nallow = ["core/*"]\nrule = "x"\n'
    printf '[roles."adapters/driving"]\nallow = ["core/wire"]\nrule = "x"\n'
    printf '[roles."root/lib"]\nallow = ["adapters/driving"]\nrule = "x"\n'
    printf '# THE CLIENT-BOUNDARY LEDGER\n'
    for e in "$@"; do IFS=: read -r f t r <<< "$e"
      printf '[[exception]]\nfrom = "%s"\nto = "%s"\nreason = "%s"\n' "$f" "$t" "$r"; done
  } > arch-rules.toml
}
lints() { "$lint" --manifest-path Cargo.toml --rules arch-rules.toml > "$tmp/lint.out" 2>&1; }
said() { grep -q "$1" "$tmp/lint.out" || fail "arch-lint's report lacks '$1': $(cat "$tmp/lint.out")"; }
checks() { "$check" "$PWD" >/dev/null 2>&1; }

R='why; retires: RPC X'
fixture "$tmp/a"
rules "fe:uc:$R" "wiring:uc:$R"
lints || fail "arch-lint refused a ledgered fixture"
rules "fe:uc:$R"
lints && fail "arch-lint passed an edge that is not in the ledger"
said "wiring (root/lib) -> uc"
rules "fe:uc:$R" "wiring:uc:$R" "fe:wiring:$R"
lints && fail "arch-lint passed a stale ledger entry"
said "matches no finding"

rules "fe:uc:$R" "wiring:uc:$R"
git add -A; git commit -qm base
CLIENT_BOUNDARY_BASE=HEAD; export CLIENT_BOUNDARY_BASE
checks || fail "the check refused an unchanged ledger"
rules "fe:uc:$R"
checks || fail "the check refused a shrunk ledger"
rules "fe:uc:$R" "wiring:uc:$R" "fe:other:$R"
checks && fail "the check passed an added ledger entry"
rules "fe:uc:$R" "wiring:uc:no reason given"
checks && fail "the check passed an entry with no 'retires:'"
rules "fe:uc:$R" "wiring:uc:why; retires: "
checks && fail "the check passed an empty 'retires:'"

# A base from before the ledger accepts the first one.
git checkout -q -- arch-rules.toml; printf 'layout = "crates"\n' > arch-rules.toml
git add -A; git commit -qm old
rules "fe:uc:$R" "wiring:uc:$R"
checks || fail "the check refused the first ledger over a base with none"
echo "ok   client-boundary selftest (arch-lint: unledgered edge, stale entry; check: added, unretired, shrunk, first)"
