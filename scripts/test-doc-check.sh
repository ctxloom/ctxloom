#!/usr/bin/env bash
# Owner ruling 2026-12-10: every Rust test carries a `///` doc comment saying in
# English what it tests, and this is the gate that keeps it true.
#
# ast-grep (scripts/test-doc-rules/) finds the test functions structurally: any
# fn whose attributes include one whose path ends in `test` (`#[test]`,
# `#[tokio::test]`, `#[tokio::test(flavor = ..)]`), so a `#[test]` inside a
# string literal or a comment is not mistaken for one. ast-grep cannot say
# "the line directly above, past the attributes", so a small python step walks
# up from each fn over attribute lines (a multi-line attribute included) and
# plain `//` comments and demands a `///` line (or a `#[doc ..]` attribute)
# next. A blank line, or any other code, before the doc is reached means the
# doc is not attached, and the test is an offender.
#
# Scanned: every .rs under crates/, `*.test.rs` included; crates/target (build
# output, where generated code lives) is skipped.
#
# Usage: test-doc-check.sh [root]   (root defaults to the repository)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"
config="$here/test-doc-rules/sgconfig.yml"

command -v ast-grep >/dev/null 2>&1 || {
  echo "FAIL lint-test-docs: ast-grep is not on PATH (cargo install ast-grep)" >&2
  exit 1
}
command -v jq >/dev/null 2>&1 || { echo "FAIL lint-test-docs: jq is not on PATH" >&2; exit 1; }
[ -d crates ] || { echo "ok   lint-test-docs (nothing to scan)"; exit 0; }

ast-grep scan --config "$config" --globs '!crates/target/**' --json=stream crates 2>/dev/null \
  | jq -r '[.file, (.range.start.line + 1), .text] | @json' \
  | python3 -I -c '
import json, re, sys

FN = re.compile(r"\bfn\s+(\w+)")
files = {}
offenders = []
for raw in sys.stdin:
    path, line, text = json.loads(raw)
    lines = files.setdefault(path, open(path, encoding="utf-8").read().splitlines())
    i, in_attr = line - 2, False
    documented = False
    while i >= 0:
        s = lines[i].strip()
        if in_attr:
            in_attr = not s.startswith("#[")
        elif s.startswith("///") and not s.startswith("////"):
            documented = True
            break
        elif s.startswith("#[doc"):
            documented = True
            break
        elif s.startswith("#["):
            pass
        elif s.endswith("]"):
            in_attr = True
        elif s.startswith("//"):
            pass
        else:
            break
        i -= 1
    if not documented:
        offenders.append((path, line, FN.search(text).group(1)))

offenders.sort()
for path, line, name in offenders:
    print(f"{path}:{line}: {name}")
if offenders:
    print(f"FAIL lint-test-docs: {len(offenders)} test fn(s) without a `///` doc comment "
          "directly above (past any attributes); say in English what the test covers",
          file=sys.stderr)
    sys.exit(1)
print("ok   lint-test-docs (every test fn has a doc comment)")
'
