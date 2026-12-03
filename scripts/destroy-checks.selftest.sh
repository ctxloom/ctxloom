#!/usr/bin/env bash
# Self-test of plain-destroy-check.sh and purge-present-check.sh: each goes RED
# when it cannot probe (no binary, a binary that knows nothing, an API probe
# that cannot run) and when the binary is on the wrong side of the ruling (a
# destroy verb in the plain build, none in the purge build), and GREEN on a
# purge binary that has what it should. A gate that cannot fail measures nothing.
#
# The plain check's green is the real plain binary under CI (`just build-plain`):
# its API probe needs a daemon that serves, which a fixture does not fake.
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
no_flag='echo "error: unexpected argument '"'--replace'"'" >&2; exit 48'

# The plain build as it should be: the destroy verbs unknown, `list` known, no
# daemon that serves.
plain_ok='"session --help") printf "Commands:\n  list  List\n"; exit 0 ;;
"session remove "*|"session purge "*|"session sweep "*) '"$unknown"' ;;
"key import --replace "*) '"$no_flag"' ;;
"key import --help") echo "Usage: ctxloom key import"; exit 0 ;;
"daemon stop") exit 0 ;;
"daemon serve "*) exit 1 ;;'
good_plain=$(fake good-plain "$plain_ok")
# Everything unknown, even `session --help`: a binary that cannot be asked.
blind=$(fake blind '*) '"$unknown"' ;;')
# A plain build that has `session remove`.
leaky=$(fake leaky '"session remove "*) echo removed; exit 0 ;;
'"$plain_ok")
# A plain build that accepts `key import --replace`.
leaky_key=$(fake leaky-key '"key import --replace "*) exit 0 ;;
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
clean() { env -u CI -u CTXLOOM_PROBE_ACCOUNT_DAEMON "$@"; }

# plain-destroy-check: blind
expect 1 "cannot run" "plain: no binary" clean "$plain" "$work/absent"
expect 1 "cannot probe" "plain: a binary that knows nothing" clean "$plain" "$blind"
expect 1 "API probe cannot run" "plain: outside CI the API probe is a failure, not a skip" \
    clean PATH="$bins/h2:$PATH" "$plain" "$good_plain"
expect 1 "API probe cannot run" "plain: curl without HTTP/2 is a failure, not a skip" \
    clean CI=1 PATH="$bins/noh2:$PATH" "$plain" "$good_plain"
expect 1 "never served" "plain: a daemon that never serves is a failure" \
    clean CI=1 PATH="$bins/h2:$PATH" "$plain" "$good_plain"
expect 1 "never served" "plain: the explicit opt-in runs the probe outside CI" \
    clean CTXLOOM_PROBE_ACCOUNT_DAEMON=1 PATH="$bins/h2:$PATH" "$plain" "$good_plain"
# plain-destroy-check: a destroy verb
expect 1 "session remove is not an unknown verb" "plain: a build with session remove" \
    clean PATH="$bins/h2:$PATH" "$plain" "$leaky"
expect 1 "key import --replace is not an unknown flag" "plain: a build with key import --replace" \
    clean PATH="$bins/h2:$PATH" "$plain" "$leaky_key"

# purge-present-check
purge_ok='"session --help") printf "Commands:\n  list  L\n  remove  R\n  sweep  S\n"; exit 0 ;;
"session remove --help"|"session sweep --help") exit 0 ;;
"key import --help") printf "  --replace  Replace\n"; exit 0 ;;
"session purge "*) '"$unknown"' ;;'
good_purge=$(fake good-purge "$purge_ok")
no_sweep=$(fake no-sweep '"session --help") printf "Commands:\n  list  L\n  remove  R\n"; exit 0 ;;
'"$purge_ok")
expect 0 "" "purge: a binary with the destroy verbs" "$purge" "$good_purge"
expect 1 "cannot run" "purge: no binary" "$purge" "$work/absent"
expect 1 "cannot probe" "purge: a binary that knows nothing" "$purge" "$blind"
expect 1 "does not name sweep" "purge: a binary without session sweep" "$purge" "$no_sweep"
expect 1 "does not name remove" "purge: the plain build" "$purge" "$good_plain"
echo "ok   destroy-checks selftest"
