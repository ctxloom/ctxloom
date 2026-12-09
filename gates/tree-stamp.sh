#!/usr/bin/env bash
# The record of a tree that passed the landing gate, so no later hook runs
# the same whole-workspace tests on the same content again.
#
#   tree-stamp.sh record <repo> <tree> <source> <red> <gate>...
#   tree-stamp.sh check  <repo> <tree>
#
# A stamp is a file named by the git TREE id, in <repo>'s common git directory,
# shared by every worktree (`<git common dir>/ctxloom-passed-trees/<tree>`), written only by `record` and
# read only by `check`. Nothing reads an environment variable or a flag: the
# one way to a stamp is to pass the gate that records it, and no gate fails
# open: a stamp that is missing, unreadable, of another tree, older than
# MAX_AGE, naming no `test` gate or any red scenario is no stamp, and the
# caller runs its tests.
#
# record: <tree> is the tree the gate judged. It is recorded only when the
# index still holds it AND the working tree is exactly the index (no
# unstaged change, no untracked file that is not ignored), because the gate
# tested the working tree; else it says why and records nothing (exit 1).
# <red> must be 0 and the gates must include `test`. The file is written
# beside itself and renamed in.
#
# check: prints `tree <id> passed <source> at <UTC time>` and exits 0 for a
# valid stamp; exits 1, printing nothing on stdout, for anything else.
set -uo pipefail
MAX_AGE=172800
verb=${1:-}
repo=${2:-}
tree=${3:-}
usage() { echo "usage: tree-stamp.sh record <repo> <tree> <source> <red> <gate>... | check <repo> <tree>" >&2; exit 2; }
[ -n "$repo" ] && [ -n "$tree" ] || usage
[[ $tree =~ ^([0-9a-f]{40}|[0-9a-f]{64})$ ]] || { echo "note tree-stamp: $tree is no tree id" >&2; exit 1; }
# The repository's common git dir, shared by every worktree: closeout-ratchet
# records in the worktree it runs in, and the push checks from another.
gitdir=$(git -C "$repo" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || { echo "note tree-stamp: $repo is no git checkout" >&2; exit 1; }
dir=$gitdir/ctxloom-passed-trees
file=$dir/$tree

case "$verb" in
record)
    source=${4:-}
    red=${5:-}
    [ -n "$source" ] && [ -n "$red" ] && [ "$#" -ge 6 ] || usage
    shift 5
    [[ $source =~ ^[a-z-]+$ ]] || { echo "note tree-stamp: not recorded: bad source $source" >&2; exit 1; }
    [ "$red" = 0 ] || { echo "note tree-stamp: not recorded: $red red scenarios" >&2; exit 1; }
    case " $* " in *" test "*) ;; *) echo "note tree-stamp: not recorded: no test gate ran" >&2; exit 1 ;; esac
    now=$(git -C "$repo" write-tree 2>/dev/null) || { echo "note tree-stamp: not recorded: the index does not write a tree" >&2; exit 1; }
    [ "$now" = "$tree" ] || { echo "note tree-stamp: not recorded: the index moved from the tree judged" >&2; exit 1; }
    git -C "$repo" diff --quiet || { echo "note tree-stamp: not recorded: the working tree differs from the index" >&2; exit 1; }
    [ -z "$(git -C "$repo" ls-files --others --exclude-standard)" ] \
        || { echo "note tree-stamp: not recorded: untracked files are in the working tree" >&2; exit 1; }
    mkdir -p "$dir" || exit 1
    tmp=$(mktemp "$dir/.new.XXXXXX") || exit 1
    printf 'ctxloom-passed-tree 1\ntree %s\nsource %s\nred 0\ngates %s\nat %s\n' "$tree" "$source" "$*" "$(date +%s)" > "$tmp" \
        && mv "$tmp" "$file" || { rm -f "$tmp"; exit 1; }
    echo "ok   tree-stamp (tree $tree passed $source)"
    ;;
check)
    [ -f "$file" ] && [ -r "$file" ] || exit 1
    magic= t= source= red= gates= at=
    {
        IFS= read -r magic
        while IFS=' ' read -r key value; do
            case "$key" in
                tree) t=$value ;; source) source=$value ;; red) red=$value ;;
                gates) gates=$value ;; at) at=$value ;;
            esac
        done
    } < "$file" || exit 1
    [ "$magic" = "ctxloom-passed-tree 1" ] && [ "$t" = "$tree" ] && [ "$red" = 0 ] || exit 1
    [[ $source =~ ^[a-z-]+$ ]] && [[ $at =~ ^[0-9]+$ ]] || exit 1
    case " $gates " in *" test "*) ;; *) exit 1 ;; esac
    age=$(( $(date +%s) - at ))
    [ "$age" -ge -60 ] && [ "$age" -le "$MAX_AGE" ] || exit 1
    echo "tree $tree passed $source at $(date -u -d "@$at" +%FT%TZ)"
    ;;
*) usage ;;
esac
