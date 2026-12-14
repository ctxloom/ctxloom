#!/usr/bin/env bash
# Self-test of keepalive-check.sh against fixture trees: a tonic Server or
# Endpoint built by hand, a pinned channel dialed with a keepalive of its own,
# and a server's Limits that sets its own keepalive are each refused in
# production code; the shared setting everywhere, a test's own server, and
# mentions in comments pass.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/keepalive-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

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
src=crates/adapters/driven/x/src/lib.rs

expect 0 "$(fixture shared 'async fn f() { let _ = local_dial::pinned_channel(&e, &c, t, Keepalive::default()).await; }' $src)" "a channel dialed with the shared keepalive"
expect 0 "$(fixture shared-multiline 'async fn f() {
    let _ = local_dial::pinned_channel(
        &e,
        &c,
        t,
        local_record::Keepalive::default(),
    )
    .await;
}' $src)" "the shared keepalive on its own line"
expect 0 "$(fixture limits 'use local_serve::Limits;
fn f() { let _ = Limits { request_timeout: T, ..Limits::default() }; }' $src)" "a server whose limits keep the default keepalive"
expect 0 "$(fixture other-limits 'struct Limits { n: u32 }
fn f() { let _ = Limits { n: 1 }; }' $src)" "another crate's limits of the same name"
expect 0 "$(fixture test-server 'fn f() { let _ = Server::builder(); }' crates/adapters/driven/x/src/lib.test.rs)" "a test file's own tonic server"
expect 0 "$(fixture tests-dir 'fn f() { let _ = Endpoint::from_shared(u); }' crates/root/compose/x/tests/lane.rs)" "an integration test's own endpoint"
expect 0 "$(fixture comment '// Server::builder() and Endpoint::from_shared are rust-support'"'"'s
fn f() {}' $src)" "a mention in a comment"
expect 1 "$(fixture server 'fn f() { let _ = tonic::transport::Server::builder(); }' $src)" "a tonic server built by hand"
expect 1 "$(fixture server-short 'use tonic::transport::Server;
fn f() { let _ = Server::builder().add_service(s); }' $src)" "a tonic server built by hand, the name imported"
expect 1 "$(fixture endpoint 'fn f() { let _ = Endpoint::from_shared(u); }' $src)" "a tonic endpoint built by hand"
expect 1 "$(fixture endpoint-static 'fn f() { let _ = Endpoint::from_static("http://x"); }' $src)" "a tonic endpoint from a static"
expect 1 "$(fixture channel 'fn f() { let _ = Channel::from_shared(u); }' $src)" "a tonic channel built by hand"
expect 1 "$(fixture own-keepalive 'async fn f() { let _ = local_dial::pinned_channel(&e, &c, t, Keepalive::new(a, b)).await; }' $src)" "a channel dialed with a keepalive of its own"
expect 1 "$(fixture own-keepalive-multiline 'async fn f() {
    let _ = local_dial::pinned_channel(
        &e,
        &c,
        t,
        k,
    )
    .await;
}' $src)" "a channel dialed with a keepalive that is not the shared one"
expect 1 "$(fixture own-limits 'use local_serve::Limits;
fn f() { let _ = Limits { keepalive: Keepalive::new(a, b), ..Limits::default() }; }' $src)" "a server that sets its own keepalive"
expect 1 "$(fixture limits-no-default 'use local_serve::Limits;
fn f() { let _ = Limits { request_timeout: T, max_concurrent_streams: M, tls_handshake_timeout: H, keepalive: k }; }' $src)" "limits built field by field"
echo "ok   keepalive-check selftest"
