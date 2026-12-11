#!/usr/bin/env bash
# scripts/nats-install.sh over a fake tree: `stage` fetches nothing when the
# installed nats-server already says the pin's version, else stages what
# scripts/nats-server.sh fetched; `place` puts it beside ctxloom in the stop
# window and only then; and a fetch that fails fails the stage, leaving the
# installed one alone. The fetch is a stub: nothing leaves the machine.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL nats-install.selftest: $*" >&2; exit 1; }

version=v9.9.9
top=$tmp/top
mkdir -p "$top/scripts" "$top/crates/root/compose/ctxloom-compose" "$tmp/lib"
printf 'version=%s\n' "$version" > "$top/crates/root/compose/ctxloom-compose/nats-server.pin"

# A fake nats-server of $1's version; $2 the file.
fake() { printf '#!/bin/sh\necho "nats-server: %s"\n' "$1" > "$2"; chmod +x "$2"; }

# The licence and the notices are the repository's, checked in beside the pin.
printf 'the licence\n' > "$top/crates/root/compose/ctxloom-compose/nats-server.LICENSE"
printf 'the notices\n' > "$top/crates/root/compose/ctxloom-compose/nats-server.NOTICES"

# The fetch stub puts a fake of the pinned version where the real one goes.
cat > "$top/scripts/nats-server.sh" <<S
#!/usr/bin/env bash
[ -z "\${FETCH_FAILS:-}" ] || { echo "no network" >&2; exit 1; }
mkdir -p "$top/target/nats-server/$version"
printf '#!/bin/sh\necho "nats-server: $version"\n' > "$top/target/nats-server/$version/nats-server"
chmod +x "$top/target/nats-server/$version/nats-server"
S
chmod +x "$top/scripts/nats-server.sh"
cp "$here/nats-install.sh" "$top/scripts/"
dest=$tmp/lib/nats-server
stage=$tmp/stage

# Nothing installed: staged, then placed, and the installed one says the pin.
"$top/scripts/nats-install.sh" stage "$top" "$stage" "$dest" > "$tmp/out" 2>&1 || fail "stage: $(cat "$tmp/out")"
[ ! -e "$dest" ] || fail "stage installed before the stop window"
[ -x "$stage/nats-server" ] || fail "stage staged nothing: $(cat "$tmp/out")"
"$top/scripts/nats-install.sh" place "$stage" "$dest" > "$tmp/out" 2>&1 || fail "place: $(cat "$tmp/out")"
"$dest" --version | grep -q "$version" || fail "the installed one is not the pin's"
[ ! -e "$stage/nats-server" ] || fail "place left the staged copy"
[ "$(cat "$dest.LICENSE")" = "the licence" ] || fail "the licence is not installed beside nats-server"
[ "$(cat "$dest.NOTICES")" = "the notices" ] || fail "the notices are not installed beside nats-server"

# Already the pinned version: nothing fetched, nothing staged, place a no-op.
rm -rf "$top/target"
"$top/scripts/nats-install.sh" stage "$top" "$stage" "$dest" > "$tmp/out" 2>&1 || fail "unchanged stage: $(cat "$tmp/out")"
grep -q "^ok   unchanged nats-server $version" "$tmp/out" || fail "unchanged said: $(cat "$tmp/out")"
[ ! -e "$top/target" ] || fail "an unchanged install fetched"
"$top/scripts/nats-install.sh" place "$stage" "$dest" > "$tmp/out" 2>&1 || fail "unchanged place: $(cat "$tmp/out")"
[ ! -s "$tmp/out" ] || fail "an unchanged place said: $(cat "$tmp/out")"

# The right version with its licence or notices missing or stale is not
# unchanged: they are installed too.
rm -f "$dest.LICENSE"
printf 'old notices\n' > "$dest.NOTICES"
"$top/scripts/nats-install.sh" stage "$top" "$stage" "$dest" > "$tmp/out" 2>&1 || fail "notices stage: $(cat "$tmp/out")"
grep -q "unchanged" "$tmp/out" && fail "a missing licence was called unchanged: $(cat "$tmp/out")"
"$top/scripts/nats-install.sh" place "$stage" "$dest" > "$tmp/out" 2>&1 || fail "notices place: $(cat "$tmp/out")"
[ "$(cat "$dest.LICENSE")" = "the licence" ] || fail "the licence was not restored"
[ "$(cat "$dest.NOTICES")" = "the notices" ] || fail "the notices were not refreshed"
rm -rf "$top/target"

# An installed one of another version is replaced.
fake v0.0.1 "$dest"
"$top/scripts/nats-install.sh" stage "$top" "$stage" "$dest" > "$tmp/out" 2>&1 || fail "old stage: $(cat "$tmp/out")"
"$dest" --version | grep -q v0.0.1 || fail "stage replaced the installed one before the stop window"
"$top/scripts/nats-install.sh" place "$stage" "$dest" > "$tmp/out" 2>&1 || fail "old place: $(cat "$tmp/out")"
"$dest" --version | grep -q "$version" || fail "an old nats-server was not replaced"

# A fetch that fails fails the stage and leaves the installed one alone.
fake v0.0.1 "$dest"
rm -rf "$top/target" "$stage"
if FETCH_FAILS=1 "$top/scripts/nats-install.sh" stage "$top" "$stage" "$dest" > "$tmp/out" 2>&1; then
    fail "a failed fetch was accepted"
fi
grep -q "^FAIL nats-server install:" "$tmp/out" || fail "a failed fetch said: $(cat "$tmp/out")"
"$dest" --version | grep -q v0.0.1 || fail "a failed fetch touched the installed one"

# The install recipe stages before the stop and places in the stop window,
# after the rename and before the new daemon starts, on both branches.
body=$(sed -n '/^install profile=/,/^    text=/p' "$here/../justfile")
line_of() { grep -n -- "$1" <<< "$body" | head -n "${2:-1}" | tail -n 1 | cut -d: -f1 || true; }
staged=$(line_of 'nats-install.sh" stage')
stop=$(line_of 'install-shutdown.sh')
renamed=$(line_of 'mv -f "\$program.new" "\$program"')
ensured=$(line_of 'daemon ensure')
first=$(line_of 'nats-install.sh" place' 1)
second=$(line_of 'nats-install.sh" place' 2)
[ -n "$staged" ] && [ -n "$first" ] && [ -n "$second" ] || fail "the install recipe does not stage and place twice ($staged, $first, $second)"
[ "$staged" -lt "$stop" ] || fail "nats-server is staged after the stop"
[ "$renamed" -lt "$second" ] && [ "$second" -lt "$ensured" ] || fail "nats-server is placed outside the stop window ($renamed, $second, $ensured)"

echo "ok   nats-install.selftest"
