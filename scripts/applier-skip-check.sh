#!/usr/bin/env bash
# No `mutants::skip` on an `#[applies(Event)]` whose event a domain's `apply`
# folds into state. A skip says "equivalent mutant: this applier changes
# nothing"; it is true only for an event whose fold arm is empty (`=> {}`). One
# on an event with a non-empty arm blinds the mutation gate to the state that
# arm builds (an applier replaced by nothing then survives unseen).
#
# For every crate under crates/core/domain, an applier that carries
# `mutants::skip` is judged against every match arm in the crate's non-test
# sources that names its event (`SomeEvent::Name(..)`, alone or in a `|`
# group, with or without a guard): the skip is refused when any such arm has a
# body other than an empty block.
#
# Usage: applier-skip-check.sh [root]   (root defaults to the repository)
set -euo pipefail
top=${1:-$(git rev-parse --show-toplevel)}
cd "$top"
exec python3 -I - "$top" <<'PY'
import pathlib, re, sys

root = pathlib.Path(sys.argv[1])
SKIP = re.compile(r"#\[cfg_attr\(test, mutants::skip\)\]")
APPLIES = re.compile(r"#\[applies\((\w+)\)\]")


def sources(crate):
    return [p for p in sorted((crate / "src").rglob("*.rs"))
            if not p.name.endswith(".test.rs") and not p.name.endswith("_test_support.rs")]


def strip_comments(text):
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    return re.sub(r"//[^\n]*", "", text)


def skipped_appliers(text):
    """Event names whose applier carries a skip among the attributes above it."""
    found = []
    for applies in APPLIES.finditer(text):
        above = text[:applies.start()].rstrip().splitlines()
        window = []
        for line in reversed(above):
            stripped = line.strip()
            if stripped.startswith("#[") or stripped.startswith("//") or not stripped:
                window.append(stripped)
                continue
            break
        if any(SKIP.search(line) for line in window):
            found.append(applies.group(1))
    return found


def balanced(text, at, open_ch, close_ch):
    """Index after the group opening at `at`, or None."""
    depth = 0
    for i in range(at, len(text)):
        if text[i] == open_ch:
            depth += 1
        elif text[i] == close_ch:
            depth -= 1
            if depth == 0:
                return i + 1
    return None


def arm_bodies(text, event):
    """The body of each match arm whose pattern names `event`."""
    bodies = []
    for hit in re.finditer(r"\b\w+Event::" + re.escape(event) + r"\s*\(", text):
        # Pattern start: walk back over `|`-joined alternatives is unneeded; only
        # the text after the hit matters: the rest of the alternatives, a guard
        # and `=>`.
        i = balanced(text, hit.end() - 1, "(", ")")
        if i is None:
            continue
        while True:
            m = re.compile(r"\s*\|\s*[\w:]+\s*(\()?").match(text, i)
            if not m:
                break
            i = balanced(text, m.end() - 1, "(", ")") if m.group(1) else m.end()
            if i is None:
                break
        if i is None:
            continue
        guard = re.compile(r"\s*if\b").match(text, i)
        if guard:
            j = text.find("=>", i)
            if j == -1 or any(c in text[i:j] for c in ";{}"):
                continue
            i = j
        arrow = re.compile(r"\s*=>\s*").match(text, i)
        if not arrow:
            continue
        j = arrow.end()
        if text.startswith("{", j):
            end = balanced(text, j, "{", "}")
            bodies.append(text[j + 1:end - 1].strip() if end else "x")
        else:
            bodies.append(text[j:j + 40].strip() or "x")
    return bodies


failures = []
for crate in sorted(root.glob("crates/core/domain/*")):
    files = sources(crate)
    texts = {p: p.read_text() for p in files}
    for path, text in texts.items():
        for event in skipped_appliers(text):
            for other in texts.values():
                if any(body != "" for body in arm_bodies(strip_comments(other), event)):
                    failures.append(
                        f"{path.relative_to(root)}: mutants::skip on #[applies({event})], "
                        f"but the apply folds {event} into state")
                    break

if failures:
    print("\n".join(failures), file=sys.stderr)
    print("FAIL lint-applier-skips: a skip hides an applier whose fold changes state; "
          "delete the skip and kill the mutant with a test", file=sys.stderr)
    sys.exit(1)
print("ok   lint-applier-skips (workspace)")
PY
