#!/usr/bin/env bash
# Self-test of plain-destroy-check.sh and purge-present-check.sh: each goes RED
# when it cannot probe (no binary, a binary that knows nothing, under CI an API
# probe that cannot run) and when the binary is on the wrong side of the ruling (a
# destroy verb in the plain build, none in the purge build), and GREEN on a
# purge binary that has what it should. A gate that cannot fail measures nothing.
#
# Outside CI the plain check passes on its CLI half and declares the API half
# not run. The API half's green is the real plain binary under CI
# (`just build-plain`): it needs a daemon that serves, which a fixture does not fake.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
plain="$here/plain-destroy-check.sh"
purge="$here/purge-present-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# fake <name> <case body>: an executable `ctxloom` that answers by its argv.
fake() {
    local f="$work/$1"
    printf '#!/usr/bin/env bash\ncase "$*" in\n%s\nesac\nexit 48\n' "$2" > "$f"
    chmod +x "$f"
    echo "$f"
}
unknown='echo "error: unrecognized subcommand" >&2; exit 48'

# `\x60` is a backtick, which printf writes: a literal one inside the fake's double quotes would run.
refused_prune='printf "ctxloom: error: session prune: not available in the default \\x60ctxloom\\x60 build; this verb exists only in \\x60ctxloom-purge\\x60.\n" >&2; exit 48'
refused='printf "ctxloom: error: session remove: not available in the default \\x60ctxloom\\x60 build; this verb exists only in \\x60ctxloom-purge\\x60.\n" >&2; exit 48'
key_refused='printf "ctxloom: error: project key import --replace: not available in the default \\x60ctxloom\\x60 build; this verb exists only in \\x60ctxloom-purge\\x60.\n" >&2; exit 48'
disclaimer='Not available in the default \\x60ctxloom\\x60 build; this verb exists only in \\x60ctxloom-purge\\x60'

# The plain build as it should be: `session remove` listed with its disclaimer and refused, the
# other destroy verbs unknown, `list` known, no daemon that serves.
plain_ok='"session --help") printf "Commands:\n  list    List\n  remove  Destroy a session. '"$disclaimer"'\n  prune   Destroy gone sessions. '"$disclaimer"'\n"; exit 0 ;;
"session remove --help"|"session prune --help") exit 0 ;;
"session remove "*) '"$refused"' ;;
"session prune"|"session prune "*) '"$refused_prune"' ;;
"session purge "*|"session sweep "*|"session worktrees purge "*) '"$unknown"' ;;
"project key import --replace "*) '"$key_refused"' ;;
"project key import --help") printf "Usage: ctxloom project key import\n      --replace  Install over the key. '"$disclaimer"'\n"; exit 0 ;;
"daemon stop") exit 0 ;;
"daemon serve "*) exit 1 ;;'
good_plain=$(fake good-plain "$plain_ok")
# Everything unknown, even `session --help`: a binary that cannot be asked.
blind=$(fake blind '*) '"$unknown"' ;;')
# A plain build whose `session remove` runs.
leaky=$(fake leaky '"session remove "*) echo removed; exit 0 ;;
'"$plain_ok")
# A plain build that refuses, but only after it wrote into its home.
refuses_late=$(fake refuses-late '"session remove --session "*) touch "$HOME/x"; '"$refused"' ;;
'"$plain_ok")
# A plain build that refuses `--session` but runs the sweep form.
leaky_sweep_form=$(fake leaky-sweep-form '"session remove --older-than "*) echo swept; exit 0 ;;
'"$plain_ok")
# A plain build that hides `session remove` from its help.
hidden=$(fake hidden '"session --help") printf "Commands:\n  list  List\n"; exit 0 ;;
'"$plain_ok")
# A plain build whose `key import --replace` runs.
leaky_key=$(fake leaky-key '"project key import --replace "*) exit 0 ;;
'"$plain_ok")
# A plain build that hides `session prune` from its help.
hidden_prune=$(fake hidden-prune '"session --help") printf "Commands:\n  list  List\n  remove  Destroy. '"$disclaimer"'\n"; exit 0 ;;
'"$plain_ok")
# A plain build that hides `--replace` from the import help.
hidden_key=$(fake hidden-key '"project key import --help") echo "Usage: ctxloom project key import"; exit 0 ;;
'"$plain_ok")
# A plain build whose `session prune` runs.
leaky_prune=$(fake leaky-prune '"session prune"|"session prune "*) echo pruned; exit 0 ;;
'"$plain_ok")
# A plain build that still has `session worktrees purge`.
leaky_wt=$(fake leaky-wt '"session worktrees purge "*) echo purged; exit 0 ;;
'"$plain_ok")

bins="$work/bins"
mkdir -p "$bins/h2" "$bins/noh2"
printf '#!/usr/bin/env bash\necho "curl 8.0 (x) Features: HTTP2"\n' > "$bins/h2/curl"
printf '#!/usr/bin/env bash\necho "curl 8.0 (x) Features: SSL"\n' > "$bins/noh2/curl"
chmod +x "$bins/h2/curl" "$bins/noh2/curl"

# expect <exit code> <message fragment> <label> <command...>
expect() {
    local want=$1 frag=$2 label=$3 got=0 out
    shift 3
    out=$("$@" 2>&1) || got=$?
    if [ "$got" != "$want" ]; then
        echo "selftest FAIL: $label (exit $got, wanted $want)" >&2
        echo "$out" >&2
        exit 1
    fi
    if [ -n "$frag" ] && ! grep -qF -- "$frag" <<< "$out"; then
        echo "selftest FAIL: $label (output lacks '$frag')" >&2
        echo "$out" >&2
        exit 1
    fi
}
clean() { env -u CI "$@"; }

# plain-destroy-check: blind
expect 1 "cannot run" "plain: no binary" clean "$plain" "$work/absent"
expect 1 "cannot probe" "plain: a binary that knows nothing" clean "$plain" "$blind"
expect 1 "API probe cannot run" "plain: under CI, curl without HTTP/2 is a failure, not a skip" \
    clean CI=1 PATH="$bins/noh2:$PATH" "$plain" "$good_plain"
expect 1 "never served" "plain: under CI, a daemon that never serves is a failure" \
    clean CI=1 PATH="$bins/h2:$PATH" "$plain" "$good_plain"
# Outside CI the CLI half passes and the API half is declared not run, never "ok".
local_rc=0
local_out=$(clean PATH="$bins/h2:$PATH" "$plain" "$good_plain" 2>&1) || local_rc=$?
if [ "$local_rc" != 0 ]; then echo "selftest FAIL: plain: outside CI the CLI half does not pass (exit $local_rc)" >&2; echo "$local_out" >&2; exit 1; fi
grep -qF "API half NOT RUN" <<< "$local_out" || { echo "selftest FAIL: plain: outside CI does not declare the API half not run" >&2; echo "$local_out" >&2; exit 1; }
if grep -qiE '(^|[^a-z])ok([^a-z]|$)' <<< "$local_out"; then echo "selftest FAIL: plain: outside CI says ok for the API half" >&2; echo "$local_out" >&2; exit 1; fi
# plain-destroy-check: a destroy verb
expect 1 "does not refuse as the default build" "plain: a build whose session remove runs" \
    clean PATH="$bins/h2:$PATH" "$plain" "$leaky"
expect 1 "touched a daemon or its home" "plain: a build that refuses after writing into its home" \
    clean PATH="$bins/h2:$PATH" "$plain" "$refuses_late"
expect 1 "does not refuse as the default build" "plain: a build whose sweep form runs" \
    clean PATH="$bins/h2:$PATH" "$plain" "$leaky_sweep_form"
expect 1 "does not show remove with its disclaimer" "plain: a build that hides session remove" \
    clean PATH="$bins/h2:$PATH" "$plain" "$hidden"
expect 1 "session worktrees purge is not an unknown verb" "plain: a build with session worktrees purge" \
    clean PATH="$bins/h2:$PATH" "$plain" "$leaky_wt"
expect 1 "session prune does not refuse as the default build" "plain: a build whose session prune runs" \
    clean PATH="$bins/h2:$PATH" "$plain" "$leaky_prune"
expect 1 "does not show prune with its disclaimer" "plain: a build that hides session prune" \
    clean PATH="$bins/h2:$PATH" "$plain" "$hidden_prune"
expect 1 "project key import --replace does not refuse as the default build" "plain: a build whose key import --replace runs" \
    clean PATH="$bins/h2:$PATH" "$plain" "$leaky_key"

expect 1 "does not show --replace with its disclaimer" "plain: a build that hides key import --replace" \
    clean PATH="$bins/h2:$PATH" "$plain" "$hidden_key"

# purge-present-check
purge_ok='"session --help") printf "Commands:\n  list  L\n  remove  R\n  prune  P\n"; exit 0 ;;
"session remove --help"|"session prune --help") exit 0 ;;
"session remove "*|"session prune "*|"project key import --replace "*) echo "ctxloom: error: no home" >&2; exit 32 ;;
"project key import --help") printf "  --replace  Replace\n"; exit 0 ;;
"session purge "*|"session sweep "*|"session worktrees purge "*) '"$unknown"' ;;'
good_purge=$(fake good-purge "$purge_ok")
no_remove=$(fake no-remove '"session --help") printf "Commands:\n  list  L\n  prune  P\n"; exit 0 ;;
'"$purge_ok")
# A purge build without `session prune`.
no_prune=$(fake no-prune '"session --help") printf "Commands:\n  list  L\n  remove  R\n"; exit 0 ;;
'"$purge_ok")
# A purge build whose `session prune` refuses as the default build does.
refusing_prune=$(fake refusing-prune '"session prune --yes"*) '"$refused"' ;;
'"$purge_ok")
# A purge build that is really the default one: its remove and its --replace refuse.
refusing_purge=$(fake refusing-purge '"session remove --session "*|"project key import --replace "*) '"$refused"' ;;
'"$purge_ok")
# A purge build whose sweep form refuses as the default build does.
refusing_sweep=$(fake refusing-sweep '"session remove --older-than "*) '"$refused"' ;;
'"$purge_ok")
# A purge build whose `--replace` refuses as the default build does.
refusing_key=$(fake refusing-key '"project key import --replace "*) '"$key_refused"' ;;
'"$purge_ok")
# A purge build that still has `session sweep`.
leaky_sweep=$(fake leaky-sweep '"session sweep "*) echo swept; exit 0 ;;
'"$purge_ok")
# A purge build that still has `session worktrees purge`.
leaky_wt_purge=$(fake leaky-wt-purge '"session worktrees purge "*) echo purged; exit 0 ;;
'"$purge_ok")
expect 0 "" "purge: a binary with the destroy verbs" "$purge" "$good_purge"
expect 1 "cannot run" "purge: no binary" "$purge" "$work/absent"
expect 1 "cannot probe" "purge: a binary that knows nothing" "$purge" "$blind"
expect 1 "does not name remove" "purge: a binary without session remove" "$purge" "$no_remove"
expect 1 "does not name prune" "purge: a binary without session prune" "$purge" "$no_prune"
expect 1 "refuses as the default build does" "purge: a purge build whose session prune refuses" "$purge" "$refusing_prune"
expect 1 "session sweep is not an unknown verb" "purge: a binary that still has session sweep" "$purge" "$leaky_sweep"
expect 1 "session worktrees purge is not an unknown verb" "purge: a binary that still has session worktrees purge" "$purge" "$leaky_wt_purge"
expect 1 "refuses as the default build does" "purge: a purge build that refuses session remove" "$purge" "$refusing_purge"
expect 1 "refuses as the default build does" "purge: a purge build whose sweep form refuses" "$purge" "$refusing_sweep"
expect 1 "refuses as the default build does" "purge: a purge build whose key import --replace refuses" "$purge" "$refusing_key"
expect 1 "refuses as the default build does" "purge: the plain build" "$purge" "$good_plain"
echo "ok   destroy-checks selftest"
