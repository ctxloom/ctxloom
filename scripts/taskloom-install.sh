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
#       Else the rev is built by taskloom's own `just install` into the
#       staging root STAGE, before the daemon is stopped, so the stop is not
#       held for a build. It is built in a detached worktree of the taskloom
#       CHECKOUT kept beside STAGE (STAGE-src), moved to the rev: the
#       checkout's own HEAD, branch and edits are never read or touched, so
#       a checkout that has moved on still installs the pinned taskloom. A
#       rev the checkout lacks is fetched from its origin; a checkout that
#       is missing, or a rev that cannot be had, fails the install LOUDLY
#       (exit 1, a FAIL line).
#       Under a local pin (`cargo local-pins` patches taskloom's crates to a
#       checkout, so Cargo.lock names no taskloom rev), the program is built
#       from THAT checkout as it stands, edits and all, the source ctxloom
#       was just built against; CHECKOUT is not read. Built at every install
#       (its own build is incremental), and placed only when it differs.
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

# Whether Cargo.lock holds taskloom's project-registry with no source: a
# local pin patched it to a path.
local_pinned() {
    local top=$1
    # Every [[...]] block ends the one before it ([[patch.unused]] among
    # them); only a [[package]] block is judged.
    awk 'function judge(){if(pkg&&n=="project-registry"&&!src)f=1}
         /^\[\[/{judge();pkg=($0=="[[package]]");n="";src=0;next}
         /^name = /{n=$3;gsub(/"/,"",n)} /^source = /{src=1}
         END{judge();exit !f}' "$top/Cargo.lock"
}

# The root of the checkout the local pin patches taskloom to, as cargo itself
# resolves it. Run in a subshell: its caller exits on its failure.
pin_root() {
    local top=$1 manifest
    # From TOP: cargo reads its config (the local pins among it) from the
    # directory it runs in, not the manifest's.
    manifest=$(cd "$top" && cargo metadata --offline --format-version 1 --manifest-path "$top/Cargo.toml" 2> /dev/null |
        jq -r '.packages[] | select(.name == "project-registry") | .manifest_path' | head -1)
    [ -n "$manifest" ] || fail "$top/Cargo.lock holds taskloom's project-registry by path, and cargo metadata does not say where"
    git -C "$(dirname "$manifest")" rev-parse --show-toplevel 2> /dev/null ||
        fail "the local pin's project-registry ($manifest) is in no git checkout"
}

stage() {
    local top=$1 checkout=$2 stage=$3 dest=$4 rev src nohooks pinned head
    if local_pinned "$top"; then
        pinned=$(pin_root "$top") || exit 1
        head=$(git -C "$pinned" rev-parse HEAD)
        rm -rf "$stage"
        mkdir -p "$stage"
        TASKLOOM_RS_ROOT=$stage just --justfile "$pinned/justfile" install > "$stage.log" 2>&1 ||
            fail "taskloom's own install failed building the local pin $pinned (its log: $stage.log)"
        says "$stage/bin/taskloom" "$head" ||
            fail "the taskloom built in $stage does not say $head: $("$stage/bin/taskloom" --version 2>&1 | head -1)"
        if cmp -s "$stage/bin/taskloom" "$dest/bin/taskloom"; then
            rm -f "$stage/bin/taskloom"
            echo "ok   unchanged taskloom ${head:0:7} from the local pin $pinned ($dest/bin/taskloom)"
        else
            echo "ok   built taskloom ${head:0:7} from the local pin $pinned ($stage/bin/taskloom)"
        fi
        return 0
    fi
    rev=$("$here/taskloom-rev.sh" "$top" | cut -d' ' -f2)
    if says "$dest/bin/taskloom" "$rev"; then
        echo "ok   unchanged taskloom ${rev:0:7} ($dest/bin/taskloom)"
        return 0
    fi
    git -C "$checkout" rev-parse --git-dir > /dev/null 2>&1 ||
        fail "no taskloom checkout at $checkout: clone it there"
    git -C "$checkout" cat-file -e "$rev^{commit}" 2> /dev/null ||
        git -C "$checkout" fetch -q origin "$rev" 2> /dev/null || true
    git -C "$checkout" cat-file -e "$rev^{commit}" 2> /dev/null ||
        fail "the taskloom checkout $checkout has no commit $rev, the rev ctxloom pins, and its origin did not give it: fetch it there"
    # The build's own worktree, kept between installs so a repin's build is
    # incremental; hooks off, so the checkout's hooks never run on it.
    src=$stage-src
    nohooks=(-c core.hooksPath=/dev/null)
    if [ "$(git -C "$src" rev-parse --path-format=absolute --git-common-dir 2> /dev/null)" != \
        "$(git -C "$checkout" rev-parse --path-format=absolute --git-common-dir)" ]; then
        rm -rf "$src"
        # --force claims the path when an earlier one was registered there
        # and deleted (a `cargo clean`); no other worktree's record is read.
        git -C "$checkout" "${nohooks[@]}" worktree add -q --force --detach "$src" "$rev" ||
            fail "could not make a worktree of $checkout at $rev in $src"
    fi
    git -C "$src" "${nohooks[@]}" checkout -q --force --detach "$rev" ||
        fail "could not move the build worktree $src to $rev"
    git -C "$src" clean -q -f -d -- crates Cargo.toml Cargo.lock
    rm -rf "$stage"
    mkdir -p "$stage"
    TASKLOOM_RS_ROOT=$stage just --justfile "$src/justfile" install > "$stage.log" 2>&1 ||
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
