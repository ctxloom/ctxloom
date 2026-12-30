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
# taskloom's data is in a directory of its own (~/.taskloom), no longer
# among ctxloom's files (~/.ctxloom): its lists and its registry are moved
# there by `taskloom manage migrate home`, run by the staged program (else
# the installed one) with TASKLOOM_HOME at the NEW directory, whatever the
# caller's holds (a shell of the earlier ctxloom has it at the old one).
# The move is repeatable, deletes nothing, and refuses a list in use, naming
# it.
#   pending STAGE DEST FROM TO
#       Exit 0 when a list or the registry is still to be moved (a preview
#       that would move, or one that refuses something), 1 when none is, no
#       older projects directory is there, or there is no taskloom. Asked before the daemon is stopped: a
#       ctxloom already in place whose install was cut short is finished
#       by the next run.
#   move STAGE DEST FROM TO
#       In the stop window, BEFORE any program is replaced: the move itself,
#       by the staged program (else the installed one). It is all or
#       nothing: if one list cannot go, taskloom changes nothing, names every
#       obstacle, and this fails the install LOUDLY (exit 1) with the old
#       programs and the old lists as they were; run again once a move has
#       succeeded, it succeeds at once. Only after it are the new programs
#       placed, so a cut between the two leaves an old taskloom that fails
#       with an error at the old place, and the next `just install` (whose
#       `pending` is then false) places what is left.
#
# A taskloom already installed that is NEWER than the pin is kept (owner
# ruling 2026-12-11, amending the above: a store moved to a newer format
# fails every command of an older taskloom, so an install must not
# downgrade). The refusal above of a CLI older than the registry ctxloom
# links is unchanged: an OLDER installed taskloom is replaced by the pin.
#   - Its rev is the 7-hex commit in `taskloom --version`. "Newer" means the
#     pin is a proper ancestor of that commit in the CHECKOUT
#     (`git merge-base --is-ancestor`); a diverged or older commit is not
#     newer, and the pin is installed over it as before.
#   - Kept only when the project registry is compatible: no change between
#     the pin and the installed rev under REGISTRY_CRATE (`git diff --quiet`,
#     the registry crate ctxloom links and the program reads). If it changed,
#     the install is REFUSED loudly (exit 1) and nothing is replaced: neither
#     a silent downgrade nor a silent keep of a program the linked library
#     may not agree with; repin ctxloom to a newer taskloom.
#   - A version stamp naming no commit (nothing installed, or an unreadable
#     one): not judged newer, the pin is installed. A commit the checkout
#     does not hold: newer-ness cannot be told, so REFUSED loudly (fetch it
#     there) rather than risk a downgrade.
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

# The crate of taskloom's project registry, relative to the checkout root.
REGISTRY_CRATE=crates/adapters/driven/project-registry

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

kept=
# Whether the taskloom installed at $3 is newer than the pin $2 in checkout
# $1, and fit to keep. Returns 0 (its commit in $kept) to keep it, 1 to go on
# and install the pin; fails the install when it is newer but its registry
# changed, or when its commit is not in the checkout.
keep_newer() {
    local checkout=$1 rev=$2 bin=$3 short full
    [ -x "$bin" ] || return 1
    short=$("$bin" --version 2> /dev/null | sed -En 's/.*-([0-9a-f]{7})(-.*)?$/\1/p' | head -1)
    [ -n "$short" ] || return 1
    full=$(git -C "$checkout" rev-parse --verify -q "$short^{commit}" 2> /dev/null) ||
        fail "the installed taskloom ($bin) says $short, which the taskloom checkout $checkout does not hold, so whether it is newer than the pin $rev cannot be told: fetch it there"
    git -C "$checkout" merge-base --is-ancestor "$rev" "$full" || return 1
    [ "$full" != "$rev" ] || return 1
    git -C "$checkout" diff --quiet "$rev" "$full" -- "$REGISTRY_CRATE" ||
        fail "the installed taskloom $short is newer than the pin ${rev:0:7} and its project registry ($REGISTRY_CRATE) changed since: not downgrading it, and not keeping it: repin ctxloom to a taskloom at or past $short"
    kept=$short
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
    if keep_newer "$checkout" "$rev" "$dest/bin/taskloom"; then
        # Nothing staged, a stale staged binary included: `place` would put it.
        rm -f "$stage/bin/taskloom"
        echo "ok   kept taskloom $kept, newer than the pin ${rev:0:7} with its registry unchanged ($dest/bin/taskloom)"
        return 0
    fi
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

# The program that moves the lists: the staged one, else the installed one.
mover() {
    if [ -x "$1/bin/taskloom" ]; then echo "$1/bin/taskloom"; else echo "$2/bin/taskloom"; fi
}

# `manage migrate home` of the program $1, moving from the directory $2 to
# $3 (the new one is TASKLOOM_HOME whatever the caller holds); the rest of
# the arguments after it. Its output and its exit code, which alone decide:
# 0 done, 16 nothing to move (a preview), 17 a preview that would move, 48 a
# refusal. `--detailed-exitcode` is what makes a preview exit 16 or 17: without
# it a preview that would move exits 0.
migrate() {
    local program=$1 from=$2 to=$3
    shift 3
    # Only a preview takes the flag: a real run exits 0 when it is done.
    [ "${1:-}" != --dry-run ] || set -- --detailed-exitcode "$@"
    TASKLOOM_HOME=$to "$program" manage migrate home --from "$from" --format text "$@" 2>&1
}

# Whether there is an older projects directory to move from: none (a new
# machine, or the old directory deleted) is nothing to move.
has_older() { [ -d "$1/projects" ]; }

# Fails the install for a move that refused or could not run, showing the
# program's whole answer: its words name every obstacle, and only its exit
# code decides what kind of failure this is.
refusal() {
    local rc=$1 out=$2 program=$3
    if grep -qE 'tasks-cli-usage|command line is wrong|unrecognized subcommand|unexpected argument' <<< "$out"; then
        fail "$program has no \`manage migrate home\` (exit $rc), so it cannot move taskloom's lists: install taskloom from its own checkout first: \`just install\` there, then run this again. Its answer: $out"
    fi
    case $rc in
        48) fail "taskloom's lists are not moved and nothing was changed: the old programs and lists stand. taskloom's answer, which names what stands in the way: $out
stop what uses them, then run just install again" ;;
        *) fail "taskloom's move stopped half way (exit $rc), which a second run finishes: remove the cause named below (a full disk, a failing directory), then run just install again. taskloom's answer: $out" ;;
    esac
}

pending() {
    local stage=$1 dest=$2 from=$3 to=$4 program rc=0 out
    program=$(mover "$stage" "$dest")
    [ -x "$program" ] || return 1
    has_older "$from" || return 1
    out=$(migrate "$program" "$from" "$to" --dry-run) || rc=$?
    case $rc in
        0 | 16) return 1 ;;
        17 | 48) return 0 ;;
        *) refusal "$rc" "$out" "$program" ;;
    esac
}

move() {
    local stage=$1 dest=$2 from=$3 to=$4 program rc=0 out
    program=$(mover "$stage" "$dest")
    [ -x "$program" ] || fail "no taskloom to move the lists with: $program"
    if ! has_older "$from"; then
        echo "ok   no taskloom lists to move: $from/projects is not there"
        return 0
    fi
    out=$(migrate "$program" "$from" "$to") || rc=$?
    case $rc in
        0) echo "ok   moved taskloom's lists to $to"; echo "$out" | sed 's/^/ok   taskloom: /' ;;
        *) refusal "$rc" "$out" "$program" ;;
    esac
}

case "${1:-}" in
    pending) shift; [ $# = 4 ] || fail "usage: taskloom-install.sh pending STAGE DEST FROM TO"; pending "$@" ;;
    move) shift; [ $# = 4 ] || fail "usage: taskloom-install.sh move STAGE DEST FROM TO"; move "$@" ;;
    stage) shift; [ $# = 4 ] || fail "usage: taskloom-install.sh stage TOP CHECKOUT STAGE DEST"; stage "$@" ;;
    place) shift; [ $# = 2 ] || fail "usage: taskloom-install.sh place STAGE DEST"; place "$@" ;;
    *) fail "usage: taskloom-install.sh stage TOP CHECKOUT STAGE DEST | place STAGE DEST | pending STAGE DEST FROM TO | move STAGE DEST FROM TO" ;;
esac
