#!/usr/bin/env bash
# Self-test of feed-cited-check.sh against fixture trees: a call of
# `Recorded::cited` anywhere but the runner's engine feed and the
# constructor's own tests is refused (in another file of that crate, in
# another crate, in another test file, by a qualified path, or taken as a
# value), and the two allowed files' calls, a token minted from an answer,
# and an unrelated `cited` pass.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/feed-cited-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

engine=crates/root/compose/ctxloom-compose/src/runner/engine.rs
own_tests=crates/core/feed/agent-feed-port/src/lib.test.rs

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

expect 0 "$(fixture in-engine 'fn f() { let _ = Recorded::cited(Gate::TurnQueued, &c); }' $engine)" "the runner's engine feed"
expect 0 "$(fixture warn-in-engine 'fn f() { let _ = Recorded::cited(Gate::OutageWarned, &grant); }' $engine)" "the engine feed, an outage warning's grant"
expect 0 "$(fixture qualified-in-engine 'fn f() { let _ = agent_feed_port::Recorded::cited(g, &c); }' $engine)" "the engine feed, a qualified path"
expect 0 "$(fixture own-tests 'fn f() { let _ = Recorded::cited(Gate::ClearHanded, &c); }' $own_tests)" "the constructor's own tests"
expect 0 "$(fixture answered 'fn f() { let _ = Recorded::applied(Gate::TurnQueued, true); let _ = daemon_application::answered(g, o); }' crates/core/application/x/src/lib.rs)" "tokens minted from an answer"
expect 0 "$(fixture unrelated 'fn f(m: &Page) { let _ = m.cited(s); let _ = Cited::new(); }' crates/core/application/x/src/lib.rs)" "an unrelated cited"
expect 0 "$(fixture a-comment '// Recorded::cited is the runner token
fn f() {}' crates/core/application/x/src/lib.rs)" "a mention in a comment"
expect 1 "$(fixture violation 'fn f() { let _ = Recorded::cited(g, &c); }' crates/core/application/x/src/lib.rs)" "a call in another crate"
expect 1 "$(fixture warn-outside 'fn f() { let _ = Recorded::cited(Gate::OutageWarned, &grant); }' crates/core/application/runner-core/src/runner.rs)" "an outage warning's grant cited in runner-core"
expect 1 "$(fixture withdraw-outside 'fn f() { let _ = Recorded::cited(Gate::OutageWithdrawn, &page); }' crates/core/application/runner-core/src/runner.rs)" "an outage withdrawal's page cited in runner-core"
expect 1 "$(fixture sibling 'fn f() { let _ = Recorded::cited(g, &c); }' crates/root/compose/ctxloom-compose/src/runner/link.rs)" "a call in another file of the runner"
expect 1 "$(fixture qualified 'fn f() { let _ = agent_feed_port::Recorded::cited(g, &c); }' crates/core/application/x/src/lib.rs)" "a qualified path"
expect 1 "$(fixture as-value 'fn f() { let make = Recorded::cited; let _ = make(g, &c); }' crates/core/application/x/src/lib.rs)" "taken as a value"
expect 1 "$(fixture engine-test 'fn f() { let _ = Recorded::cited(g, &c); }' crates/root/compose/ctxloom-compose/src/runner/engine.test.rs)" "a test file, the engine feed's own included"
expect 1 "$(fixture daemon 'fn f() { let _ = Recorded::cited(g, &c); }' crates/core/application/daemon-application/src/feed.rs)" "the daemon's feed module"
echo "ok   feed-cited-check selftest"
