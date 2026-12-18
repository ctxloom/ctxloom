#!/usr/bin/env bash
# A plain build (no `purge`) cannot delete a session (owner rulings 94, 94b, 98;
# the verb's visibility, owner ruling 2026-12-12): `session remove`, which
# destroys a session (its stream, its runs' streams, its directory and lock)
# and, with no session named, sweeps by age, is SHOWN in `session --help` with
# the line that says it exists only in `ctxloom-purge`, and REFUSES: exit 48,
# that line as its typed diagnostic, nothing sent to a daemon and nothing made
# in the home; `session prune` and `project key import --replace` are held to the same
# (owner ruling 2026-12-18: one convention, shown and refused). `session purge`, `session sweep`
# and `session worktrees purge` exist in no build. This runs the binary a plain `cargo build`
# made, in a temporary home, and refuses one where `session remove` (either form) or
# `session prune` does anything but refuse so, or where `session --help` does not say so, or
# where `session purge` or `session sweep` is anything but clap's unknown subcommand.
#
# The unit tests cannot see this: a workspace test build unifies features.
# Only a build without the dev-dependencies (`just build`) makes the binary
# that ships.
#
# The API too (owner M5): the plain binary's daemon answers the `Ctxloom`
# service's DeleteSession, SweepSessions and PruneSessions UNIMPLEMENTED (grpc-status 12)
# to the user bearer, while the service itself is mounted and gated first
# (owner, after step 5: GetDaemon and DeleteSession without the bearer are
# both UNAUTHENTICATED, 16). ReplaceSealKey, which replaces a project's key,
# is held to the same: UNIMPLEMENTED to the bearer, UNAUTHENTICATED without. The probe is curl over HTTP/2 to the endpoint
# the daemon logs (`-k`: nothing is trusted here, only a status read back),
# presenting the bearer read from the daemon's discovery file (its field 5,
# a 64-hex string: the bytes `*@` then the hex; given to curl from a 0600
# file, never on its command line).
#
# The gate too (R-purge-plain): the user bearer's removal intent, the
# `RemoveSession` command sent as a raw `Handle` of the command handler
# coordinator, is answered as the plain daemon's gate answers a command no
# allowlist carries (the same book with a type nothing lists), before any
# decider sees it: the user's allowlist has `RemoveSession` and
# `RecordRemovalStepDone` only under `purge`, since a removal's `PurgeStreams`
# step is one no plain code would ever resume. The two frames are the books
# `runs-application`'s test `the_plain_destroy_checks_frames_are_these_books`
# encodes; a change to any fails that test until `removal_book_hex`,
# `unlisted_book_hex` and `listed_book_hex` below are the new encodings.
#
# Two halves. The CLI half (the verbs and the flag above) always runs. The
# API half is DECLARED CI-only: the plain binary takes the ACCOUNT's real
# daemon lock and writes its real discovery file (its account home is the
# system's, never a variable), so run elsewhere it would touch a live daemon.
# Without `CI` set the check says, on stderr, that the API half was not run
# and why, never "ok" for it, and exits 0 on the CLI half alone. Under `CI` the
# API half runs, and a check that cannot probe FAILS (exit 1): no binary, a
# binary that cannot list its own sessions (nothing it says about the destroy
# verbs means anything), curl without HTTP/2, a daemon that never serves, or
# no bearer in its discovery file.
#
# Usage: plain-destroy-check.sh <ctxloom binary>
# Silent on a pass; on a failure the first line is the summary, then what the
# binary said; exit 1.
set -euo pipefail
# shellcheck source=destroy-check-lib.sh
. "$(dirname "$0")/destroy-check-lib.sh"
resolve_binary plain-destroy-check "${1:?usage: plain-destroy-check.sh <ctxloom binary>}"
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
# On Windows (SYSTEMROOT set; never on unix, where nothing is added) the
# binary's home is USERPROFILE and its temporary directory TEMP or TMP, in
# Windows' own form, and a Windows program needs SYSTEMROOT and WINDIR.
windows=()
root=${SYSTEMROOT:-${SystemRoot:-}}
if [ -n "$root" ]; then
    native=$(cygpath -w "$home")
    windows=(USERPROFILE="$native" TEMP="$native" TMP="$native" SYSTEMROOT="$root" WINDIR="$root")
fi
ctxloom() { (cd "$home" && env -i PATH="$PATH" HOME="$home" TMPDIR="$home" ${windows[@]+"${windows[@]}"} "$bin" "$@"); }

rc=0
help=$(ctxloom session --help 2>&1) || rc=$?
require_askable plain-destroy-check "$help" "$rc"
disclaimer='Not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`'
if ! grep -qE "^\s+remove\b.*${disclaimer}" <<< "$help"; then
    echo "plain build: session --help does not show remove with its disclaimer"
    echo "$help"
    exit 1
fi
if ! grep -qE "^\s+prune\b.*${disclaimer}" <<< "$help"; then
    echo "plain build: session --help does not show prune with its disclaimer"
    echo "$help"
    exit 1
fi
for form in "remove --session amber-swift-owl --yes" "remove --older-than 90d --yes" "remove --all" "remove" "prune" "prune --yes" "prune --all --yes"; do
    rc=0
    # shellcheck disable=SC2086
    said=$(ctxloom session $form --format text 2>&1) || rc=$?
    verb=${form%% *}
    if [ "$rc" -ne 48 ] || ! grep -qF "session $verb: not available in the default \`ctxloom\` build; this verb exists only in \`ctxloom-purge\`." <<< "$said"; then
        echo "plain build: session $form does not refuse as the default build's verb (exit $rc)"
        echo "$said"
        exit 1
    fi
    if grep -qi "daemon" <<< "$said" || [ -n "$(ls -A "$home")" ]; then
        echo "plain build: session $form touched a daemon or its home before refusing"
        echo "$said"
        ls -A "$home"
        exit 1
    fi
done
for verb in purge sweep; do
    rc=0
    said=$(ctxloom session "$verb" amber-swift-owl --yes --format text 2>&1) || rc=$?
    if [ "$rc" -ne 48 ] || ! grep -qi "unrecognized subcommand\|unknown verb\|did you mean\|unexpected argument" <<< "$said"; then
        echo "plain build: session $verb is not an unknown verb (exit $rc)"
        echo "$said"
        exit 1
    fi
    if grep -qE "^\s+$verb\b" <<< "$help"; then
        echo "plain build: session --help names $verb"
        echo "$help"
        exit 1
    fi
done

# `session worktrees purge` exists in no build (owner ruling 2026-12-03).
rc=0
said=$(ctxloom session worktrees purge amber-swift-owl --yes --format text 2>&1) || rc=$?
if [ "$rc" -ne 48 ] || ! grep -qi "unrecognized subcommand\|unknown verb\|did you mean\|unexpected argument" <<< "$said"; then
    echo "plain build: session worktrees purge is not an unknown verb (exit $rc)"
    echo "$said"
    exit 1
fi

# `project key import --replace` installs a key over a project's own, so what the old key
# sealed no longer opens: like `session remove` it is SHOWN (in `project key import --help`,
# with the disclaimer) and REFUSED (exit 48, the typed line, nothing made in the home).
rc=0
said=$(ctxloom project key import --replace /nonexistent/key --format text 2>&1) || rc=$?
if [ "$rc" -ne 48 ] || ! grep -qF "project key import --replace: not available in the default \`ctxloom\` build; this verb exists only in \`ctxloom-purge\`." <<< "$said"; then
    echo "plain build: project key import --replace does not refuse as the default build's verb (exit $rc)"
    echo "$said"
    exit 1
fi
if grep -qi "daemon" <<< "$said" || [ -n "$(ls -A "$home")" ]; then
    echo "plain build: project key import --replace touched a daemon or its home before refusing"
    echo "$said"
    ls -A "$home"
    exit 1
fi
help=$(ctxloom project key import --help 2>&1) || true
if ! grep -qF -- "--replace" <<< "$help" || ! grep -qF "$disclaimer" <<< "$help"; then
    echo "plain build: project key import --help does not show --replace with its disclaimer"
    echo "$help"
    exit 1
fi

# The API probe (M5): CI's alone, declared (see the header).
if [ -z "${CI:-}" ]; then
    echo "plain-destroy-check: CLI half passed; API half NOT RUN here (it takes the account's daemon lock; CI runs it)" >&2
    exit 0
fi
if ! curl --version 2>/dev/null | grep -qi 'http2'; then
    echo "plain-destroy-check: curl cannot speak HTTP/2, so the API probe cannot run, and a check that cannot probe does not pass"
    exit 1
fi
# One daemon per OS USER: the probe's daemon takes the account's real lock
# and writes its real discovery file, the runner's own under CI.
if [ -n "$root" ]; then
    account=$(cygpath -u "${USERPROFILE:?}")
else
    account=$(bash -c "echo ~$(id -un)")
fi
# Its ctxloom home is the temporary one; it serves that, under the
# account's lock.
(cd "$home" && env -i PATH="$PATH" HOME="$home" CTXLOOM_DATA_DIR="$home/.ctxloom" TMPDIR="$home" ${windows[@]+"${windows[@]}"} "$bin" daemon serve --idle-seconds 30 >/dev/null 2>&1) &
daemon=$!
trap 'kill "$daemon" 2>/dev/null || true; rm -rf "$home"' EXIT
log="$home/.ctxloom/daemon/daemon.log"
endpoint=""
for _ in $(seq 1 200); do
    endpoint=$( { sed -n 's/.*ready at \(https:[^ ]*\).*/\1/p' "$log" 2>/dev/null || true; } | tail -1)
    [ -n "$endpoint" ] && break
    kill -0 "$daemon" 2>/dev/null || break
    sleep 0.05
done
if [ -z "$endpoint" ]; then
    echo "plain build: its daemon never served"
    cat "$log" 2>/dev/null || true
    exit 1
fi
discovery="$account/.ctxloom/daemon/daemon.discovery"
user_bearer=$( { LC_ALL=C grep -ao '\*@[0-9a-f]\{64\}' "$discovery" 2>/dev/null || true; } | head -1)
user_bearer=${user_bearer#\*@}
if [ "${#user_bearer}" -ne 64 ]; then
    echo "plain build: its daemon's discovery file holds no user bearer"
    exit 1
fi
headers="$home/bearer.header"
(umask 077 && printf 'authorization: Bearer %s\n' "$user_bearer" > "$headers")
unset user_bearer
frame="$home/empty.grpc"
printf '\0\0\0\0\0' > "$frame"
# status <method> [<header file>]: the grpc-status the daemon answers.
status() {
    local auth=()
    [ -n "${2:-}" ] && auth=(-H "@$2")
    curl -sS -k --http2 --max-time 5 -o /dev/null -D - \
        -H 'content-type: application/grpc' -H 'te: trailers' \
        ${auth[@]+"${auth[@]}"} \
        --data-binary "@$frame" "$endpoint/ctxloom.v1.Ctxloom/$1" 2>&1 |
        tr -d '\r' | sed -n 's/^grpc-status: *//Ip' | head -1 || true
}
for method in GetDaemon DeleteSession PruneSessions ReplaceSealKey; do
    got=$(status "$method")
    if [ "$got" != 16 ]; then
        echo "plain build: its daemon's $method without a bearer is grpc-status '$got', not 16 (UNAUTHENTICATED)"
        exit 1
    fi
done
for method in DeleteSession SweepSessions PruneSessions ReplaceSealKey; do
    got=$(status "$method" "$headers")
    if [ "$got" != 12 ]; then
        echo "plain build: its daemon answers $method to the user bearer with grpc-status '$got', not 12 (UNIMPLEMENTED)"
        exit 1
    fi
done
# R-purge-plain: a removal intent, sent as the coordinator's Handle with the
# user bearer, is answered as the gate answers a command no allowlist carries
# (the same book with a type nothing lists): the same grpc-status AND the same
# grpc-message, not the status number alone, since a decider's refusal might
# share the gate's code. Without the bearer all are UNAUTHENTICATED. The
# plain build's list has no `RemoveSession`; under `purge` it does, and the
# decider would see the command and answer in its own words.
#
# The control proves the comparison can tell the two apart: the same book with
# a type the plain list DOES carry (`SetSessionTitle`) passes the gate and is
# refused by the decider, and its answer must differ from the unlisted
# command's. A check whose control answers alike cannot tell a gate from a
# decider, and fails.
removal_book_hex=0a1e0a0873657373696f6e7312120a1001010101010101010101010101010101123b0a390a222f6374786c6f6f6d2e73657373696f6e732e76312e52656d6f766553657373696f6e1213120f616d6265722d73776966742d6f776c2200
unlisted_book_hex=0a1e0a0873657373696f6e7312120a100101010101010101010101010101010112260a240a222f6374786c6f6f6d2e73657373696f6e732e76312e4e6f53756368436f6d6d616e64
listed_book_hex=0a1e0a0873657373696f6e7312120a100101010101010101010101010101010112280a260a242f6374786c6f6f6d2e73657373696f6e732e76312e53657453657373696f6e5469746c65
# frame <name> <hex>: a gRPC frame of the message `hex` spells, in "$home/<name>.grpc".
frame() {
    local len=$((${#2} / 2))
    printf '%b' "$(printf '%s' "00$(printf '%08x' "$len")$2" | sed 's/../\\x&/g')" > "$home/$1.grpc"
}
frame removal "$removal_book_hex"
frame unlisted "$unlisted_book_hex"
frame listed "$listed_book_hex"
# handle_answer <frame name> [<header file>]: what a Handle is answered, its
# grpc-status and grpc-message, on one line.
handle_answer() {
    local auth=() reply
    [ -n "${2:-}" ] && auth=(-H "@$2")
    reply=$(curl -sS -k --http2 --max-time 5 -o /dev/null -D - \
        -H 'content-type: application/grpc' -H 'te: trailers' \
        ${auth[@]+"${auth[@]}"} \
        --data-binary "@$home/$1.grpc" \
        "$endpoint/io.angzarr.transport.distributed.v1.CommandHandlerCoordinatorService/Handle" 2>&1 |
        tr -d '\r' || true)
    printf 'status=%s message=%s' \
        "$(sed -n 's/^grpc-status: *//Ip' <<< "$reply" | head -1)" \
        "$(sed -n 's/^grpc-message: *//Ip' <<< "$reply" | head -1)"
}
for name in removal unlisted listed; do
    got=$(handle_answer "$name")
    case "$got" in
        "status=16 "*) ;;
        *)
            echo "plain build: its daemon's $name Handle without a bearer is '$got', not status 16 (UNAUTHENTICATED)"
            exit 1
            ;;
    esac
done
removal=$(handle_answer removal "$headers")
unlisted=$(handle_answer unlisted "$headers")
listed=$(handle_answer listed "$headers")
case "$unlisted" in
    "status= "* | "status=0 "* | "status=16 "*)
        echo "plain build: its daemon's Handle of an unlisted command is '$unlisted', which says nothing of its gate"
        exit 1
        ;;
esac
if [ "$listed" = "$unlisted" ]; then
    echo "plain build: a listed command and an unlisted one are answered alike ('$listed'): this check cannot tell the gate from the decider"
    exit 1
fi
if [ "$removal" != "$unlisted" ]; then
    echo "plain build: its daemon answers a RemoveSession Handle '$removal', not as the gate answers an unlisted command, '$unlisted': the plain build's gate records a removal intent"
    exit 1
fi
(cd "$home" && env -i PATH="$PATH" HOME="$home" CTXLOOM_DATA_DIR="$home/.ctxloom" TMPDIR="$home" ${windows[@]+"${windows[@]}"} "$bin" daemon stop >/dev/null 2>&1) || true
wait "$daemon" 2>/dev/null || true
