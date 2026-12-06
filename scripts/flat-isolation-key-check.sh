#!/usr/bin/env bash
# No tracked file outside .plan/ names a flat `isolation_*` config key. The one
# image setting is `base` under a container variant of `runtime` (it was `isolation.base` before config generation 11); the five
# unread flat keys were deleted before it. A prompt, asset, Fluent message,
# feature or fixture that tells a user to set a flat key sends them to a key
# the loader refuses as unknown.
#
# Exempt by path: .plan/ (design history), this script and its selftest, and the
# schema's own test, which names each deleted key to prove it is refused.
#
# Usage: flat-isolation-key-check.sh [root]   (root defaults to the repository)
set -euo pipefail
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"
pattern='isolation_(base|images|devcontainer_service|engines|memory_limit|pids_limit)'
hits=$(git ls-files -z -- . ':!:.plan' ':!:scripts/flat-isolation-key-check.sh' \
    ':!:scripts/flat-isolation-key-check.selftest.sh' \
    ':!:crates/core/read-model/library/src/config/schema.test.rs' \
  | xargs -0 -r grep -nE -- "$pattern" 2>/dev/null || true)
if [ -n "$hits" ]; then
  echo "$hits" >&2
  echo "FAIL lint-flat-isolation-key: a flat isolation key is named; the image setting is base under a container variant of runtime" >&2
  exit 1
fi
echo "ok   lint-flat-isolation-key (workspace)"
