#!/usr/bin/env bash
# Self-test of applier-skip-check.sh against fixture domain crates: a
# `mutants::skip` on an `#[applies]` whose event the domain's apply folds into
# state is flagged; one whose arm is empty, and an applier with no skip, pass.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/applier-skip-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
while IFS= read -r v; do unset "$v"; done < <(git rev-parse --local-env-vars)

# fixture NAME SKIP-LINE ARM: a domain crate whose aggregate applies `Opened`
# (with SKIP-LINE above it) and whose apply has ARM for it.
fixture() {
  local d="$work/$1" src="$work/$1/crates/core/domain/demo/src"
  mkdir -p "$src"
  git -C "$d" init -q
  cat > "$src/aggregate.rs" <<RS
impl DemoAggregate {
    // A comment between the attributes and the applier.
    $2
    #[applies(Opened)]
    fn opened(&mut self, event: Opened, page: &PageContext) {
        fold(&mut self.state, event.into(), page);
    }
}
RS
  cat > "$src/lib.rs" <<RS
pub fn apply(state: &mut State, event: &DemoEvent) {
    match event {
        $3
        DemoEvent::Closed(_) => {}
    }
}
RS
  git -C "$d" add -A
  echo "$d"
}
expect() { # code, dir, label
  local got=0
  "$check" "$2" >/dev/null 2>&1 || got=$?
  if [ "$got" != "$1" ]; then echo "selftest FAIL: $3 (exit $got, wanted $1)" >&2; exit 1; fi
}

skip='#[cfg_attr(test, mutants::skip)]'
expect 1 "$(fixture folds "$skip" 'DemoEvent::Opened(opened) => { state.open = opened.at; }')" "a skip on an event the apply folds into state"
expect 1 "$(fixture grouped "$skip" 'DemoEvent::Opened(_) | DemoEvent::Reopened(_) => state.n += 1,')" "a skip on an event in a grouped non-empty arm"
expect 1 "$(fixture guarded "$skip" 'DemoEvent::Opened(o) if o.at > 0 => { state.open = o.at; }')" "a skip on an event in a guarded non-empty arm"
expect 0 "$(fixture empty "$skip" 'DemoEvent::Opened(_) => {}')" "a skip on an event whose arm folds nothing"
expect 0 "$(fixture grouped-empty "$skip" 'DemoEvent::Opened(_) | DemoEvent::Reopened(_) => {}')" "a skip on an event in a grouped empty arm"
expect 0 "$(fixture empty-comment "$skip" 'DemoEvent::Opened(_) => { /* nothing */ }')" "an empty arm with a comment"
expect 0 "$(fixture unskipped "" 'DemoEvent::Opened(opened) => { state.open = opened.at; }')" "no skip at all"
echo "ok   applier-skip-check selftest"
