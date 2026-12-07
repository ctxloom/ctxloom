#!/usr/bin/env bash
# The vendored apparent-credential rules equal rust-support's file at the
# commit this repository pins. gitleaks' `[extend] url` is not implemented, so
# the rules are a copy, and a copy that drifts from the shared file is the
# failure this check exists for.
# Usage: secret-rules-check.sh <vendored file> <rust-support rev>
# SECRET_RULES_BASE overrides the repository URL (a file:// URL in the
# self-test); the file is <base>/<rev>/templates/gitleaks-apparent.toml.
# The fetch has a deadline: it must not hang a commit.
set -euo pipefail
vendored=$1 rev=$2
base=${SECRET_RULES_BASE:-https://raw.githubusercontent.com/benjaminabbitt/rust-support}
want=$(mktemp)
trap 'rm -f "$want"' EXIT
if ! curl -fsS --max-time 30 -o "$want" "$base/$rev/templates/gitleaks-apparent.toml" 2>/dev/null; then
  echo "FAIL lint-secret-rules: rust-support has no templates/gitleaks-apparent.toml at $rev (or it could not be fetched); bump the rust-support pin to a commit that has it" >&2
  exit 1
fi
if ! cmp -s "$vendored" "$want"; then
  echo "FAIL lint-secret-rules: $vendored differs from rust-support's templates/gitleaks-apparent.toml at $rev; copy that file over it" >&2
  diff -u "$want" "$vendored" | head -20 >&2 || true
  exit 1
fi
echo "ok   lint-secret-rules ($rev)"
