#!/usr/bin/env bash
# Self-test of secret-rules-check.sh against a file:// stand-in for rust-support:
# an equal copy passes; a drifted copy and a rev that has no such file fail.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/secret-rules-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rev=0123456789abcdef0123456789abcdef01234567
mkdir -p "$work/base/$rev/templates"
printf '[extend]\nuseDefault = true\n' > "$work/base/$rev/templates/gitleaks-apparent.toml"
export SECRET_RULES_BASE="file://$work/base"
expect() { # code, vendored file, rev, label
  local got=0
  "$check" "$2" "$3" >/dev/null 2>&1 || got=$?
  if [ "$got" != "$1" ]; then echo "selftest FAIL: $4 (exit $got, wanted $1)" >&2; exit 1; fi
}
cp "$work/base/$rev/templates/gitleaks-apparent.toml" "$work/same.toml"
printf '# drift\n' >> "$work/same.toml" && cp "$work/same.toml" "$work/drifted.toml"
cp "$work/base/$rev/templates/gitleaks-apparent.toml" "$work/equal.toml"
expect 0 "$work/equal.toml" "$rev" "an equal copy"
expect 1 "$work/drifted.toml" "$rev" "a drifted copy"
expect 1 "$work/equal.toml" fedcba9876543210fedcba9876543210fedcba98 "a rev without the file"
echo "ok   secret-rules-check selftest"
