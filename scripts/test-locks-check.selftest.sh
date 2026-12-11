#!/usr/bin/env bash
# Self-test of test-locks-check.sh against fixture repositories: no lock file
# passes; an untouched locked test passes; a locked test changed with `sed -i`
# (what the edit hook cannot see), renamed or deleted fails, naming the file;
# a lock file with no ltk on PATH fails (a gate that cannot run must not pass),
# and no lock file with no ltk passes. `--landing` refuses a present lock file
# without needing ltk, and passes without one.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/test-locks-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git_() { git -C "$1" -c user.name=t -c user.email=t@t "${@:2}"; }

fixture() { # name -> a repo with a committed test file, .ltk/config.yaml, no lock
  local d="$work/$1"
  mkdir -p "$d/crates/x" "$d/.ltk"
  git init -q "$d"
  echo 'rules: []' > "$d/.ltk/config.yaml"
  echo 'fn a() {}' > "$d/crates/x/a.test.rs"
  git_ "$d" add .
  git_ "$d" commit -qm red
  echo "$d"
}
locked() { # name -> the fixture with crates/x/a.test.rs locked
  local d
  d=$(fixture "$1")
  (cd "$d" && ltk lock crates/x/a.test.rs >/dev/null)
  echo "$d"
}
expect() { # code, label, then the check's arguments (env via NOPATH)
  local want=$1 label=$2 got=0 out
  shift 2
  out=$("$check" "$@" 2>&1) || got=$?
  if [ "$got" != "$want" ]; then
    echo "selftest FAIL: $label (exit $got, wanted $want)" >&2
    echo "$out" >&2
    exit 1
  fi
  LAST=$out
}
mentions() { grep -q -- "$2" <<< "$LAST" || { echo "selftest FAIL: $1: output lacks '$2': $LAST" >&2; exit 1; }; }

expect 0 "no lock file passes" "$(fixture none)"
expect 0 "an untouched locked test passes" "$(locked clean)"

d=$(locked sed)
sed -i s/a/b/ "$d/crates/x/a.test.rs"
expect 1 "a locked test changed by sed fails" "$d"
mentions "changed test" crates/x/a.test.rs

d=$(locked renamed)
git_ "$d" mv crates/x/a.test.rs crates/x/b.test.rs
expect 1 "a locked test renamed fails" "$d"
mentions "renamed test" crates/x/a.test.rs

d=$(locked deleted)
rm "$d/crates/x/a.test.rs"
expect 1 "a locked test deleted fails" "$d"
mentions "deleted test" crates/x/a.test.rs

bare=$work/bare-path
mkdir -p "$bare"
for tool in git bash dirname mktemp rm cat grep sed jq env; do
  p=$(command -v "$tool") && ln -s "$p" "$bare/$tool"
done
d=$(locked no-ltk)
got=0
out=$(PATH=$bare "$check" "$d" 2>&1) || got=$?
[ "$got" = 1 ] || { echo "selftest FAIL: locks with no ltk passed ($got): $out" >&2; exit 1; }
grep -q 'ltk' <<< "$out" || { echo "selftest FAIL: no-ltk failure does not name ltk: $out" >&2; exit 1; }
got=0
out=$(PATH=$bare "$check" "$(fixture none-no-ltk)" 2>&1) || got=$?
[ "$got" = 0 ] || { echo "selftest FAIL: no locks and no ltk failed ($got): $out" >&2; exit 1; }

got=0
out=$(PATH=$bare "$check" --landing "$d" 2>&1) || got=$?
[ "$got" = 1 ] || { echo "selftest FAIL: --landing with locks passed ($got): $out" >&2; exit 1; }
grep -q '.ltk/locks.yaml' <<< "$out" || { echo "selftest FAIL: --landing does not name the lock file: $out" >&2; exit 1; }
expect 0 "--landing without a lock file passes" --landing "$(fixture landing-none)"
echo "ok   test-locks-check selftest"
