#!/usr/bin/env bash
# Self-test of scripts/user-oom-policy.sh: `apply` writes the drop-in under the
# config home, once (a second apply says unchanged and leaves the file as it
# was); `remove` deletes it; `check` reads the manager's default (against a
# fake systemctl) and exits 0 only for continue, 1 for stop, 2 with no manager;
# usage is refused. It touches nothing outside a temporary config home.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
script=${USER_OOM_POLICY:-$here/user-oom-policy.sh}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL user-oom-policy.selftest: $*" >&2; exit 1; }
export XDG_CONFIG_HOME=$tmp/config
conf=$tmp/config/systemd/user.conf.d/ctxloom-oom.conf

"$script" apply > "$tmp/out" || fail "apply failed"
grep -q "^ok   wrote $conf" "$tmp/out" || fail "apply: not said: $(cat "$tmp/out")"
grep -qx "DefaultOOMPolicy=continue" "$conf" || fail "apply: no policy: $(cat "$conf")"
grep -qx "\[Manager\]" "$conf" || fail "apply: not in [Manager]"
grep -q "daemon-reexec" "$tmp/out" || fail "apply: does not say how it takes effect"
before=$(stat -c %Y.%y "$conf")
"$script" apply > "$tmp/out" || fail "second apply failed"
grep -q "^ok   unchanged $conf" "$tmp/out" || fail "second apply: not unchanged: $(cat "$tmp/out")"
[ "$before" = "$(stat -c %Y.%y "$conf")" ] || fail "second apply rewrote the file"
"$script" remove > /dev/null || fail "remove failed"
[ ! -e "$conf" ] || fail "remove left the file"
"$script" remove > /dev/null || fail "remove of nothing failed"
! find "$tmp/config" -name '*.new' | grep -q . || fail "a .new file is left"

# check, against a fake systemctl answering for the user manager.
mkdir -p "$tmp/bin"
fake() { printf '#!/bin/sh\n%s\n' "$1" > "$tmp/bin/systemctl"; chmod +x "$tmp/bin/systemctl"; }
rc=0; fake 'echo continue'; PATH="$tmp/bin:$PATH" "$script" check > "$tmp/out" || rc=$?
[ "$rc" -eq 0 ] && grep -q "^ok " "$tmp/out" || fail "check continue: rc $rc: $(cat "$tmp/out")"
rc=0; fake 'echo stop'; PATH="$tmp/bin:$PATH" "$script" check > "$tmp/out" || rc=$?
[ "$rc" -eq 1 ] && grep -q "^warn .*stop" "$tmp/out" && grep -q "just guard-user-oom" "$tmp/out" || fail "check stop: rc $rc: $(cat "$tmp/out")"
rc=0; fake 'exit 1'; PATH="$tmp/bin:$PATH" "$script" check > "$tmp/out" || rc=$?
[ "$rc" -eq 2 ] && grep -q "^unknown" "$tmp/out" || fail "check no manager: rc $rc: $(cat "$tmp/out")"
rc=0; "$script" nonsense > /dev/null 2>&1 || rc=$?
[ "$rc" -eq 2 ] || fail "usage: rc $rc, not 2"
echo "ok   user-oom-policy.selftest"
