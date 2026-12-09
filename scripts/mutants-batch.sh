#!/usr/bin/env bash
# Mutation-test a batch of commits: `just mutants-batch [base] [head]`.
#
# MANUAL ONLY (owner ruling 2026-12-09): a human chasing a survivor by hand
# runs this. Agents and `just closeout` do not; mutation runs weekly on CI
# (.github/workflows/nightly.yml).
#
# Mutation-test a batch in one command. base defaults to the merge-base of
# `main` and head, head to HEAD. In a throwaway detached worktree at base the
# batch's diff (base..head) is applied to the index, and `just mutants-staged`
# is run there in a session of its own (setsid nohup, so a harness that
# backgrounds this script loses nothing), polled until it writes its `exit N`
# line. Only the terse verdict is printed:
#
#   ok   mutants-batch (<base>..<head>) 412.0s          (or)
#   FAIL mutants-batch: <summary> (full log: target/logs/mutants-batch/mutants-staged.log)
#     pass  crates/core/domain: 12/12 killed (100%), threshold 90%
#     surviving mutants (3, first 15 shown): ...
#
# The run's logs are copied to target/logs/mutants-batch/ before the worktree
# goes. The worktree and everything the run left running are always cleaned
# (trap), whatever ends this script. Exit: 0 on a pass, the gate's code (1 if
# it died or its code was 0 with no verdict) on a failure, 124 on a timeout.
#
# A third argument scopes the pass to chosen commits (whitespace-separated
# SHAs, or `@file` naming a file of them) instead of the whole range: the
# base is then not used, and the tree under test is the head's. Merge
# commits in the list are dropped. The staged diff becomes exactly the lines
# at the head that `git blame` attributes to a listed commit (each commit's
# own change against its first parent, as later commits left it), so others'
# commits touching the same files are not mutated. To get that, the worktree
# holds the head and its HEAD is a synthetic commit of the head's tree with
# those lines removed.
#
# Environment: MUTANTS_TIMEOUT seconds to wait (default 3600), MUTANTS_POLL
# seconds between polls (default 5), MUTANTS_SURVIVORS_MAX survivors listed
# (default 15), MUTANTS_GATE the command run in the worktree (default
# `just mutants-staged`; the self-test's seam).
set -euo pipefail

timeout=${MUTANTS_TIMEOUT:-3600}
poll=${MUTANTS_POLL:-5}
cap=${MUTANTS_SURVIVORS_MAX:-15}
read -ra gate <<< "${MUTANTS_GATE:-just mutants-staged}"

# Run from a git hook, git exports variables naming the real repository, and
# the throwaway worktree must not inherit them.
here=$(cd "$(dirname "$0")" && pwd)
scrub=(env)
while IFS= read -r var; do scrub+=(-u "$var"); done < <(git rev-parse --local-env-vars)
g() { "${scrub[@]}" git "$@"; }

top=$(g rev-parse --show-toplevel)
head=${2:-HEAD}
[ -n "$head" ] || head=HEAD
head_sha=$(g -C "$top" rev-parse --verify --quiet "$head^{commit}") || { echo "FAIL mutants-batch: $head is not a commit" >&2; exit 1; }
commits_arg=${3:-}
listed=()
if [ -n "$commits_arg" ]; then
    [ "${commits_arg:0:1}" != @ ] || commits_arg=$(cat "${commits_arg:1}") || { echo "FAIL mutants-batch: cannot read the commit list" >&2; exit 1; }
    for c in $commits_arg; do
        sha=$(g -C "$top" rev-parse --verify --quiet "$c^{commit}") || { echo "FAIL mutants-batch: $c is not a commit" >&2; exit 1; }
        [ "$(g -C "$top" rev-list --parents -n1 "$sha" | wc -w)" -le 2 ] && listed+=("$sha")
    done
    [ "${#listed[@]}" -gt 0 ] || { echo "FAIL mutants-batch: no non-merge commit in the list" >&2; exit 1; }
    base_sha=$head_sha
    scope="${#listed[@]} commits ..${head_sha:0:7}"
elif [ -n "${1:-}" ]; then
    base_sha=$(g -C "$top" rev-parse --verify --quiet "$1^{commit}") || { echo "FAIL mutants-batch: $1 is not a commit" >&2; exit 1; }
else
    for trunk in main origin/main; do
        g -C "$top" rev-parse --verify --quiet "$trunk^{commit}" >/dev/null && break
        trunk=
    done
    [ -n "$trunk" ] || { echo "FAIL mutants-batch: no base given and no main to take the merge-base with" >&2; exit 1; }
    base_sha=$(g -C "$top" merge-base "$trunk" "$head_sha") || { echo "FAIL mutants-batch: no merge-base of $trunk and $head" >&2; exit 1; }
fi
[ -n "${scope:-}" ] || scope="${base_sha:0:7}..${head_sha:0:7}"

logs=$top/target/logs/mutants-batch
mkdir -p "$top/target" "$logs"
exec 8> "$top/target/.mutants-batch.lock"
flock 8

wt=$(dirname "$top")/.$(basename "$top").mutants-batch
inner=$(dirname "$wt")/.$(basename "$wt").staged
work=$(mktemp -d)
runlog=$work/run.log
pidfile=$work/session
: > "$runlog"

stop_session() {
    local sid
    sid=$(cat "$pidfile" 2>/dev/null) || sid=
    [ -n "$sid" ] || return 0
    # TERM first: the gate's own traps reap the Cherenkov session they made.
    pkill -TERM -s "$sid" 2>/dev/null || true
    for _ in 1 2 3 4 5 6 7 8 9 10; do pgrep -s "$sid" >/dev/null 2>&1 || break; sleep 1; done
    pkill -KILL -s "$sid" 2>/dev/null || true
    # What the gate started in sessions of its own: whatever runs in, or was
    # started with a path of, the throwaway trees.
    local proc cwd
    for proc in /proc/[0-9]*; do
        cwd=$(readlink "$proc/cwd" 2>/dev/null) || continue
        case "$cwd/" in "$wt"/* | "$inner"/*) kill -KILL "${proc#/proc/}" 2>/dev/null || true ;; esac
    done
    pkill -KILL -f -- "$wt" 2>/dev/null || true
    pkill -KILL -f -- "$inner" 2>/dev/null || true
}
remove_tree() {
    local t
    for t in "$inner" "$wt"; do
        [ -e "$t" ] || continue
        g -C "$t" reset --hard -q 2>/dev/null || true
        g -C "$t" clean -fdq -e target 2>/dev/null || true
    done
    # Each tree and its own record only, never a repository-wide prune (in a
    # container that mounts only this checkout it deletes every other
    # worktree's record): gates/drop-worktree.sh.
    for t in "$inner" "$wt"; do "${scrub[@]}" "$here/../gates/drop-worktree.sh" "$top" "$t"; done
}
cleanup() {
    trap '' INT TERM HUP
    stop_session
    remove_tree
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM HUP

remove_tree
g -C "$top" worktree add --quiet --detach --no-checkout "$wt" "$base_sha"
g -C "$wt" read-tree -u --reset HEAD
if [ "${#listed[@]}" -gt 0 ]; then
    # blame_lines FILE: the head's line numbers of FILE blamed to a listed commit.
    blame_lines() {
        g -C "$wt" blame --line-porcelain "$head_sha" -- "$1" 2>/dev/null | awk -v want="$(printf '%s ' "${listed[@]}")" '
            BEGIN { n = split(want, w, " "); for (i = 1; i <= n; i++) ours[w[i]] = 1 }
            !/^\t/ && length($1) == 40 && $2 ~ /^[0-9]+$/ && $3 ~ /^[0-9]+$/ { if ($1 in ours) print $3 }'
    }
    idx=$work/synthetic.index
    # g unsets GIT_INDEX_FILE; gi sets it after, for the synthetic index.
    gi() { "${scrub[@]}" GIT_INDEX_FILE="$idx" git "$@"; }
    gi -C "$wt" read-tree "$head_sha"
    # The files the listed commits touched, as they stand at the head.
    files=$(for c in "${listed[@]}"; do g -C "$top" diff-tree --no-commit-id --name-only -r --no-renames "$c^!"; done | sort -u)
    while IFS= read -r f; do
        [ -n "$f" ] && g -C "$wt" cat-file -e "$head_sha:$f" 2>/dev/null || continue
        lines=$(blame_lines "$f")
        [ -n "$lines" ] || continue
        kept=$(g -C "$wt" show "$head_sha:$f" | awk -v lines="$(tr '\n' ' ' <<< "$lines")" '
            BEGIN { n = split(lines, l, " "); for (i = 1; i <= n; i++) drop[l[i]] = 1 }
            !(NR in drop) { print }' | { g -C "$wt" hash-object -w --stdin; })
        total=$(g -C "$wt" show "$head_sha:$f" | wc -l)
        if [ "$(wc -l <<< "$lines")" -ge "$total" ]; then
            gi -C "$wt" update-index --force-remove -- "$f"
        else
            mode=$(g -C "$wt" ls-tree "$head_sha" -- "$f" | cut -d' ' -f1)
            gi -C "$wt" update-index --add --cacheinfo "$mode,$kept,$f"
        fi
    done <<< "$files"
    synthetic=$(g -C "$wt" commit-tree -p "$head_sha" -m "mutants-batch: the head without the listed commits' lines" "$(gi -C "$wt" write-tree)")
    g -C "$wt" reset --soft "$synthetic"
else
    g -C "$top" diff --binary --full-index --no-color --no-ext-diff --no-textconv --no-renames \
        --src-prefix=a/ --dst-prefix=b/ "$base_sha" "$head_sha" > "$work/batch.patch"
    if [ -s "$work/batch.patch" ]; then
        g -C "$wt" apply --index --binary --whitespace=nowarn "$work/batch.patch"
    fi
fi

start=$(date +%s)
setsid nohup bash -c 'echo $$ > "$1"; cd "$2"; shift 2; "$@"; rc=$?; echo "exit $rc"' \
    mutants-batch "$pidfile" "$wt" "${gate[@]}" >> "$runlog" 2>&1 8>&- 9>&- < /dev/null &

rc=
timed_out=0
while :; do
    if line=$(grep -x 'exit [0-9]*' "$runlog" | tail -1) && [ -n "$line" ]; then
        rc=${line#exit }
        break
    fi
    sid=$(cat "$pidfile" 2>/dev/null || true)
    if [ -n "$sid" ] && ! kill -0 "$sid" 2>/dev/null && ! grep -qx 'exit [0-9]*' "$runlog"; then
        rc=1
        echo "the run died before writing its exit line" >> "$runlog"
        break
    fi
    if [ $(($(date +%s) - start)) -ge "$timeout" ]; then
        timed_out=1
        rc=124
        break
    fi
    sleep "$poll"
done
secs=$(($(date +%s) - start))

# Keep the run's logs; the worktree they were written in is about to go.
rm -rf "$logs"
mkdir -p "$logs"
cp "$runlog" "$logs/run.log"
[ -f "$wt/target/logs/mutants-staged.log" ] && cp "$wt/target/logs/mutants-staged.log" "$logs/mutants-staged.log"
[ -d "$wt/target/logs/mutants-staged" ] && cp -r "$wt/target/logs/mutants-staged" "$logs/mutants-staged"
log_rel=target/logs/mutants-batch/mutants-staged.log
[ -f "$logs/mutants-staged.log" ] || log_rel=target/logs/mutants-batch/run.log

tiers=
if [ -f "$logs/mutants-staged.log" ]; then
    tiers=$(sed -n '/kill rate by tier:/,$p' "$logs/mutants-staged.log" | grep -E '^ +(pass|FAIL) ' || true)
fi

if [ "$rc" -eq 0 ]; then
    printf 'ok   mutants-batch (%s) %d.0s\n' "$scope" "$secs"
    if [ -n "$tiers" ]; then
        printf '%s\n' "$tiers"
    else
        grep -E '^(ok  |mutants-staged: no mutants)' "$runlog" | tail -1 | sed 's/^/  /' || true
    fi
    exit 0
fi

if [ "$timed_out" -eq 1 ]; then
    summary="timed out after ${timeout}s"
elif [ -s "$logs/mutants-staged/verdict.txt" ]; then
    summary=$(head -1 "$logs/mutants-staged/verdict.txt")
else
    summary="mutants-staged failed (exit $rc)"
fi
printf 'FAIL mutants-batch: %s (full log: %s)\n' "$summary" "$log_rel" >&2
[ -n "$tiers" ] && printf '%s\n' "$tiers" >&2
missed=$logs/mutants-staged/mutants.out/missed.txt
if [ -s "$missed" ]; then
    n=$(grep -c . "$missed")
    echo "  surviving mutants ($n, first $((n < cap ? n : cap)) shown):" >&2
    head -n "$cap" "$missed" | sed 's/^ */    /' >&2
    [ "$n" -gt "$cap" ] && echo "    ... and $((n - cap)) more in target/logs/mutants-batch/mutants-staged/mutants.out/missed.txt" >&2
fi
[ "$rc" -eq 124 ] && exit 124
exit "$rc"
