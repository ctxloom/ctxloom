#!/usr/bin/env bash
# Self-test of test-doc-check.sh against fixture trees: a test fn with no doc, a
# `//` comment only, or a doc cut off by a blank line is refused (every
# `#[..test]` form, with attributes between), and a doc directly above the fn or
# above its attributes passes. A `#[test]` inside a string literal is no test.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/test-doc-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fixture() { # name, source
  local d="$work/$1"
  mkdir -p "$d/crates/core/x/src"
  printf '%s\n' "$2" > "$d/crates/core/x/src/lib.rs"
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

expect 1 "$(fixture bare '#[test]
fn t() {}')" "a bare test fn"
expect 1 "$(fixture tokio-bare '#[tokio::test]
async fn t() {}')" "a bare tokio test"
expect 1 "$(fixture tokio-args '#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t() {}')" "a bare tokio test with arguments"
expect 1 "$(fixture plain-comment '// checks the thing
#[test]
fn t() {}')" "only a // comment"
expect 1 "$(fixture blank '/// Does the thing.

#[test]
fn t() {}')" "a doc separated from the test by a blank line"
expect 1 "$(fixture blank-below-attr '/// Does the thing.
#[ignore]

#[test]
fn t() {}')" "a blank line between the doc and the attributes"
expect 1 "$(fixture other-fn '/// Docs another fn.
fn helper() {}
#[test]
fn t() {}')" "a doc that belongs to the item above"
expect 1 "$(fixture multiline-attr '#[tokio::test(
    flavor = "multi_thread"
)]
async fn t() {}')" "a bare test with a multi-line attribute"
expect 1 "$(fixture one-of-two '/// Documented.
#[test]
fn a() {}

#[test]
fn b() {}')" "one undocumented test beside a documented one"
expect 0 "$(fixture doc-above '/// Does the thing.
#[test]
fn t() {}')" "a doc above the test"
expect 0 "$(fixture doc-above-attrs '/// Does the thing.
#[ignore]
#[cfg(unix)]
#[should_panic]
#[test]
fn t() {}')" "a doc above several attributes"
expect 0 "$(fixture doc-above-tokio '/// Does the thing.
#[tokio::test(flavor = "current_thread")]
async fn t() {}')" "a doc above a tokio test"
expect 0 "$(fixture doc-multiline-attr '/// Does the thing.
#[tokio::test(
    flavor = "multi_thread"
)]
async fn t() {}')" "a doc above a multi-line attribute"
expect 0 "$(fixture doc-comment-between '/// Does the thing.
// a note
#[test]
fn t() {}')" "a doc with a plain comment between it and the test"
expect 0 "$(fixture not-a-test '#[cfg(test)]
fn helper() {}
fn t() { let s = r#"
#[test]
fn inner() {}
"#; }')" "no test fn: a cfg(test) helper and a #[test] inside a string"
expect 0 "$(fixture empty 'fn main() {}')" "no tests at all"
echo "ok   test-doc-check selftest"
