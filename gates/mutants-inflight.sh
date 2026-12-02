#!/usr/bin/env bash
# Name what a mutation run had in flight when it died: `mutants-inflight.sh
# <events.jsonl> <left.txt> [max]`.
#
# <events.jsonl> is Cherenkov's event stream as far as it got; <left.txt> is
# `ps -o pid=,args=` of the processes the dead run left running (the session
# sweep of `_cherenkov-judge`). The test programs among them (matched against
# the stream's `program.prepared` paths; a defunct process shows only its comm,
# cut to 15 characters, so a prefix matches) are named, and for each program's
# crate the mutants the stream PLANNED but never DECIDED are listed (at most
# <max> a crate, default 15; the rest counted).
#
# Limit: Cherenkov emits no per-mutant start event and exposes no mutant id
# while one runs (the mutant is applied inside a debugger session), and its
# decisions arrive out of plan order. So the mutant itself cannot be named
# from here: the crate can, and `mutants-shard <k/n> <out> <package>` hunts
# that crate's mutants whole.
set -euo pipefail
events=${1:?usage: mutants-inflight.sh <events.jsonl> <left.txt> [max]}
left=${2:?usage: mutants-inflight.sh <events.jsonl> <left.txt> [max]}
max=${3:-15}

echo "in flight when the run died (Cherenkov's events carry no per-mutant start, so this does not name the mutant; its crate's undecided mutants are the candidates):"
programs=$(jq -r 'select(.event == "program.prepared") | .program' "$events" 2>/dev/null || true)
seen=" "
found=0
while read -r _ rest; do
    [ -n "${rest:-}" ] || continue
    token=${rest%% *}
    token=${token#[}; token=${token%]}
    token=${token##*/}
    case "$token" in '' | gdb | sleep | sh | bash) continue ;; esac
    program=
    while IFS= read -r p; do
        [ -n "$p" ] || continue
        base=${p##*/}
        case "$base" in "$token"*) program=$base; break ;; esac
    done <<< "$programs"
    if [ -z "$program" ]; then
        case "$seen" in *" $token "*) continue ;; esac
        seen+="$token "
        echo "  $token: matches no test program of the run"
        found=1
        continue
    fi
    case "$seen" in *" $program "*) continue ;; esac
    seen+="$program "
    found=1
    crate=$(sed -E 's/-[0-9a-f]{16}$//' <<< "$program")
    echo "  test program $program (crate $crate):"
    jq -r --arg crate "$crate" --argjson max "$max" -s '
        (map(select(.event == "mutant.decided") | .id) | map({key: ., value: true}) | from_entries) as $done
        | [.[] | select(.event == "mutant.planned" and ($done[.id] | not)
            and ((.file | capture("^crates/[^/]+/[^/]+/(?<c>[^/]+)/") // {c: ""} | .c | gsub("-"; "_")) == $crate))] as $open
        | ($open[:$max][] | "    \(.id) \(.file):\(.line) \(.function): \(.description)"),
          (if ($open | length) > $max then "    +\($open | length - $max) more undecided in this crate" else empty end)' \
        "$events"
done < "$left"
[ "$found" = 1 ] || echo "  the run left no test program running"
