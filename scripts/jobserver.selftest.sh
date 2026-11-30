#!/usr/bin/env bash
# Self-test of gates/jobserver.sh and the justfile's `export MAKEFLAGS`
# (gates/gates.just), through which every gate's cargo, nextest and Cherenkov
# claim their job tokens from the machine's jobserver, steve (/dev/steve;
# STEVE_JOBSERVER names another path, this test's seam). Checks:
#   - a writable jobserver FIFO there and no MAKEFLAGS: MAKEFLAGS names it;
#   - beside other make flags, it is added to them;
#   - a caller's MAKEFLAGS that already names a jobserver is left as it is;
#   - no jobserver at the path (CI, macOS, Windows), or one not writable:
#     MAKEFLAGS is the caller's, unchanged (empty when she set none);
#   - the command form (`jobserver.sh CMD...`) runs CMD under `stevie` when steve
#     is there (a stub stevie stands in), directly when not, passing exit codes
#     and signals (128+n) through;
#   - the justfile's MAKEFLAGS, which every recipe inherits, is the script's.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/.." && pwd)
js=${JOBSERVER_SH:-$top/gates/jobserver.sh}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL jobserver.selftest: $*" >&2; exit 1; }
[ -f "$js" ] || fail "$js is missing"

fifo=$tmp/steve
mkfifo "$fifo"
want="--jobserver-auth=fifo:$fifo"
got() { env -u MAKEFLAGS "$@" sh "$js"; }

out=$(got STEVE_JOBSERVER="$fifo")
[ "$out" = "$want" ] || fail "a writable jobserver: got '$out', want '$want'"

out=$(got STEVE_JOBSERVER="$fifo" MAKEFLAGS="-k")
[ "$out" = "-k $want" ] || fail "beside other flags: got '$out', want '-k $want'"

for theirs in "--jobserver-auth=fifo:/elsewhere" "-j8 --jobserver-auth=3,4" "--jobserver-fds=3,4 -j"; do
    out=$(got STEVE_JOBSERVER="$fifo" MAKEFLAGS="$theirs")
    [ "$out" = "$theirs" ] || fail "the caller's jobserver was changed: got '$out', want '$theirs'"
done

out=$(got STEVE_JOBSERVER="$tmp/absent")
[ -z "$out" ] || fail "no jobserver: got '$out', want nothing"
out=$(got STEVE_JOBSERVER="$tmp/absent" MAKEFLAGS="-k")
[ "$out" = "-k" ] || fail "no jobserver beside the caller's flags: got '$out', want '-k'"

if [ "$(id -u)" != 0 ]; then
    ro=$tmp/ro; mkfifo -m 0400 "$ro"
    out=$(got STEVE_JOBSERVER="$ro")
    [ -z "$out" ] || fail "a jobserver not writable: got '$out', want nothing"
fi

plain=$tmp/plain; : > "$plain"
out=$(got STEVE_JOBSERVER="$plain")
[ -z "$out" ] || fail "a regular file is no jobserver: got '$out', want nothing"

# The justfile's own variable: what every recipe is given.
out=$(cd "$top" && env -u MAKEFLAGS STEVE_JOBSERVER="$fifo" just --justfile "$top/justfile" --evaluate MAKEFLAGS)
[ "$out" = "$want" ] || fail "the justfile's MAKEFLAGS: got '$out', want '$want'"
out=$(cd "$top" && STEVE_JOBSERVER="$fifo" MAKEFLAGS="--jobserver-auth=fifo:/elsewhere" just --justfile "$top/justfile" --evaluate MAKEFLAGS)
[ "$out" = "--jobserver-auth=fifo:/elsewhere" ] || fail "the justfile changed the caller's jobserver: got '$out'"
out=$(cd "$top" && env -u MAKEFLAGS STEVE_JOBSERVER="$tmp/absent" just --justfile "$top/justfile" --evaluate MAKEFLAGS)
[ -z "$out" ] || fail "the justfile with no jobserver: got '$out', want nothing"
# A recipe's process sees it in its environment.
out=$(cd "$top" && env -u MAKEFLAGS STEVE_JOBSERVER="$fifo" just --justfile "$top/justfile" _jobserver-env)
[ "$out" = "$want" ] || fail "a recipe's environment: got '$out', want '$want'"

# The command form: a heavy command that claims no token runs under `stevie`
# when steve is there, as it is when not. A stub `stevie` first on PATH records
# what it was given and runs the command, as the real one does after it holds a
# token.
stubs=$tmp/stubs; mkdir -p "$stubs"
cat > "$stubs/stevie" <<'STUB'
#!/bin/sh
# stub: stevie --jobserver <dev> CMD...
[ "$1" = "--jobserver" ] || exit 99
printf 'stevie %s\n' "$2" >> "$STUB_LOG"
shift 2
exec "$@"
STUB
chmod 755 "$stubs/stevie"
export STUB_LOG=$tmp/stub.log

: > "$STUB_LOG"
out=$(PATH="$stubs:$PATH" STEVE_JOBSERVER="$fifo" sh "$js" printf '%s|' a "b c")
[ "$out" = "a|b c|" ] || fail "under stevie: the command's output or arguments changed: '$out'"
[ "$(cat "$STUB_LOG")" = "stevie $fifo" ] || fail "under stevie: stevie was not given the jobserver: '$(cat "$STUB_LOG")'"

: > "$STUB_LOG"
out=$(PATH="$stubs:$PATH" STEVE_JOBSERVER="$tmp/absent" sh "$js" printf '%s|' a "b c")
[ "$out" = "a|b c|" ] || fail "no jobserver: the command's output changed: '$out'"
[ ! -s "$STUB_LOG" ] || fail "no jobserver: stevie was used"

: > "$STUB_LOG"
PATH="$stubs:$PATH" STEVE_JOBSERVER="$plain" sh "$js" true
[ ! -s "$STUB_LOG" ] || fail "a regular file is no jobserver: stevie was used"

# steve there, stevie not on PATH: the command runs, and it is said.
nostevie=$tmp/nostevie; mkdir -p "$nostevie"
ln -s "$(command -v sh)" "$nostevie/sh"; ln -s /usr/bin/true "$nostevie/true"
err=$(PATH="$nostevie" STEVE_JOBSERVER="$fifo" "$nostevie/sh" "$js" true 2>&1 >/dev/null) \
    || fail "stevie missing: the command did not run"
case "$err" in *"stevie is not on PATH"*) ;; *) fail "stevie missing: no note said: '$err'" ;; esac

# Exit codes pass through, a signal's as 128+n, with and without stevie.
for mode in steve none; do
    dev=$fifo; [ "$mode" = none ] && dev=$tmp/absent
    for code in 0 1 17 48 122; do
        rc=0; PATH="$stubs:$PATH" STEVE_JOBSERVER="$dev" sh "$js" sh -c "exit $code" || rc=$?
        [ "$rc" = "$code" ] || fail "$mode: exit $code came back as $rc"
    done
    rc=0; PATH="$stubs:$PATH" STEVE_JOBSERVER="$dev" sh "$js" sh -c 'kill -TERM $$' 2>/dev/null || rc=$?
    [ "$rc" = 143 ] || fail "$mode: a command killed by SIGTERM came back as $rc, want 143"
done

echo "ok   jobserver.selftest"
