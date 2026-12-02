#!/usr/bin/env bash
# No crate under <root> declares a dependency its sources never name
# (`just lint-unused-deps`, part of `just lint`): cargo-machete over every
# Cargo.toml below <root>. It judges each crate's [dependencies] only: the
# pinned version does not report an unused dev-, build- or target-specific
# dependency. It reads manifests and sources only, so it needs no build.
#
# A dependency used where machete cannot see it (generated code pulled in by
# include!, a derive's expansion) is listed in its crate's
# [package.metadata.cargo-machete] ignored, with a comment saying where it is
# used. Nothing else is listed: a listed name machete would not report is dead
# weight, and an unused one listed is a lie.
#
# The tool is the released cargo-machete at the pinned version
# (UNUSED_DEPS_MACHETE_VERSION, the justfile's cargo_machete_version); another
# version, or none, fails rather than passing by not running.
#
# Exit: 0 when nothing is unused; 1 on an unused dependency, a missing or
# other-version tool, or a tool error.
set -euo pipefail

fail() { echo "FAIL lint-unused-deps: $*" >&2; exit 1; }

root=${1:?usage: unused-deps-check.sh <root>}
want=${UNUSED_DEPS_MACHETE_VERSION:?UNUSED_DEPS_MACHETE_VERSION is the cargo-machete pinned}
have=$(cargo-machete --version 2>/dev/null || true)
[ "$have" = "$want" ] \
    || fail "cargo-machete $want is needed, found '${have:-none}' (fix: cargo install --locked cargo-machete@$want)"

rc=0
cargo-machete --skip-target-dir "$root" || rc=$?
case $rc in
    0) ;;
    1) fail "unused dependencies above: delete each, or, where generated code uses it, list it in its crate's [package.metadata.cargo-machete] ignored with why" ;;
    *) fail "cargo-machete failed (exit $rc)" ;;
esac
