#!/usr/bin/env bash
# Self-test of feed-pending-check.sh against fixture trees: a call of
# `Recorded::pending` anywhere but the daemon's feed module is refused (in
# another file of that crate, in another crate, in a test file, by a qualified
# path, or taken as a value), and the feed module's own call, a token minted
# from an answer, and an unrelated `pending` pass.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/feed-pending-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

feed=crates/core/application/daemon-application/src/feed.rs

fixture() { # name, source, path under the fixture
  local d="$work/$1"
  mkdir -p "$d/$(dirname "$3")"
  printf '%s\n' "$2" > "$d/$3"
  echo "$d"
}
expect() { # code, dir, label
  local got=0 out
  out=$("$check" "$2" 2>&1) || got=$?
  if [ "$got" != "$1" ]; then
    echo "selftest FAIL: $3 (exit $got, wanted $1)" >&2
    echo "$out" >&2
    exit 1
  fi
}

expect 0 "$(fixture in-feed 'fn f() { let _ = Recorded::pending(); }' $feed)" "the feed module's own call"
expect 0 "$(fixture qualified-in-feed 'fn f() { let _ = agent_feed_port::Recorded::pending(); }' $feed)" "the feed module, a qualified path"
expect 0 "$(fixture answered 'fn f() { let _ = Recorded::applied(Gate::TurnQueued, true); let _ = daemon_application::answered(g, o); }' crates/core/application/x/src/lib.rs)" "tokens minted from an answer"
expect 0 "$(fixture unrelated 'fn f(m: &Pending) { let _ = m.pending(s); let _ = Pending::new(); let _ = PendingMessages::pending(&m); }' crates/core/application/x/src/lib.rs)" "an unrelated pending"
expect 0 "$(fixture a-comment '// Recorded::pending is the buffered token
fn f() {}' crates/core/application/x/src/lib.rs)" "a mention in a comment"
expect 1 "$(fixture violation 'fn f() { let _ = Recorded::pending(); }' crates/core/application/x/src/lib.rs)" "a call in another crate"
expect 1 "$(fixture sibling 'fn f() { let _ = Recorded::pending(); }' crates/core/application/daemon-application/src/daemon.rs)" "a call in another file of the daemon crate"
expect 1 "$(fixture qualified 'fn f() { let _ = agent_feed_port::Recorded::pending(); }' crates/core/application/x/src/lib.rs)" "a qualified path"
expect 1 "$(fixture as-value 'fn f() { let make = Recorded::pending; let _ = make(); }' crates/core/application/x/src/lib.rs)" "taken as a value"
expect 1 "$(fixture test-file 'fn f() { let _ = Recorded::pending(); }' crates/core/application/daemon-application/src/feed.test.rs)" "a test file, the feed module's own included"
expect 1 "$(fixture adapter 'fn f() { let _ = Recorded::pending(); }' crates/adapters/driven/engine-claude/src/child.test.rs)" "a test of an adapter"
expect 1 "$(fixture elsewhere-feed-rs 'fn f() { let _ = Recorded::pending(); }' crates/core/application/other/src/feed.rs)" "a feed.rs of another crate"
echo "ok   feed-pending-check selftest"
