#!/usr/bin/env bash
# `just install`'s taskloom (owner ruling 2026-12-09): taskloom and ctxloom
# install TOGETHER, the taskloom program at the rev ctxloom's Cargo.lock pins
# (scripts/taskloom-rev.sh). ctxloom links taskloom's project registry and
# runs the `taskloom` program, and both read the one registry file: a program
# older than the library refuses what the library writes. This holds at every
# repin, not once, so the step stays.
#
#   stage TOP CHECKOUT STAGE DEST
#       Nothing when DEST's taskloom already says the rev (`ok   unchanged`).
#       Else the taskloom CHECKOUT must be at the rev with its source
#       unchanged, or the install fails LOUDLY (exit 1, a FAIL line); it is
#       built by its own `just install` into the staging root STAGE, before
#       the daemon is stopped, so the stop is not held for a build.
#   place STAGE DEST
#       In the stop window, before the new daemon starts: STAGE's taskloom
#       renamed over DEST's (`ok   installed`); nothing when none was staged.
#
# DEST is the install root taskloom's own `just install` uses
# (TASKLOOM_RS_ROOT, ~/.local/share/taskloom-rs by default); its bin/ leads
# PATH.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
fail() { echo "FAIL taskloom install: $*" >&2; exit 1; }

# Whether the taskloom at $1 says the commit $2 in its version stamp
# (`v0.1.0-<commit>`, a dirty tree's with `-<date>` after it).
says() { [ -x "$1" ] && "$1" --version 2>/dev/null | grep -Eq -- "-${2:0:7}(-|$)"; }

stage() {
    local top=$1 checkout=$2 stage=$3 dest=$4 rev head changed
    rev=$("$here/taskloom-rev.sh" "$top" | cut -d' ' -f2)
    if says "$dest/bin/taskloom" "$rev"; then
        echo "ok   unchanged taskloom ${rev:0:7} ($dest/bin/taskloom)"
        return 0
    fi
    git -C "$checkout" rev-parse --git-dir > /dev/null 2>&1 ||
        fail "no taskloom checkout at $checkout: clone it there at $rev"
    head=$(git -C "$checkout" rev-parse HEAD)
    [ "$head" = "$rev" ] ||
        fail "the taskloom checkout $checkout is at $head, not $rev, the rev ctxloom pins: check that out there"
    changed=$(git -C "$checkout" status --porcelain -- crates Cargo.toml Cargo.lock)
    [ -z "$changed" ] ||
        fail "the taskloom checkout $checkout has its source changed, so it is not $rev: $(echo $changed)"
    rm -rf "$stage"
    mkdir -p "$stage"
    TASKLOOM_RS_ROOT=$stage just --justfile "$checkout/justfile" install > "$stage.log" 2>&1 ||
        fail "taskloom's own install failed building $rev (its log: $stage.log)"
    says "$stage/bin/taskloom" "$rev" ||
        fail "the taskloom built in $stage does not say $rev: $("$stage/bin/taskloom" --version 2>&1 | head -1)"
    echo "ok   built taskloom ${rev:0:7} ($stage/bin/taskloom)"
}

place() {
    local stage=$1 dest=$2 said
    [ -e "$stage/bin/taskloom" ] || return 0
    mkdir -p "$dest/bin"
    install -m 0755 "$stage/bin/taskloom" "$dest/bin/taskloom.new"
    mv -f "$dest/bin/taskloom.new" "$dest/bin/taskloom"
    rm -f "$stage/bin/taskloom"
    said=$("$dest/bin/taskloom" --version 2>&1 | head -1)
    echo "ok   installed taskloom $(sed -En 's/.*v[0-9.]+-([0-9a-f]{7}).*/\1/p' <<< "$said") ($dest/bin/taskloom)"
}

case "${1:-}" in
    stage) shift; [ $# = 4 ] || fail "usage: taskloom-install.sh stage TOP CHECKOUT STAGE DEST"; stage "$@" ;;
    place) shift; [ $# = 2 ] || fail "usage: taskloom-install.sh place STAGE DEST"; place "$@" ;;
    *) fail "usage: taskloom-install.sh stage TOP CHECKOUT STAGE DEST | place STAGE DEST" ;;
esac
