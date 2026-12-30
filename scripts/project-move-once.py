#!/usr/bin/env python3
"""The one-time move of a split project's directories, as `just install` runs it.

Usage: project-move-once.py HOME TASKLOOM [CHECKOUT...] -- START...

Runs while install has the daemon stopped. START is install's own start of
the new daemon (`daemon ensure`); the move itself is that daemon's
start-time mover, since only the daemon writes the store. This script only
says whether the move can happen, starts the daemon, and checks what it left.

  HOME is ctxloom's directory; TASKLOOM is taskloom's own, which holds its
  registry (projects/index.yaml) and its lists.

  - A live session lock (flock held) under HOME/projects/*/locks: names
    them, starts the daemon (its mover refuses the move too), prints one
    `skip` line and exits 0. The install never fails for it.
  - Otherwise, after START: every id taskloom's registry (under TASKLOOM)
    gained as an alias is a move. Each must leave no HOME/projects/<old> and no
    HOME/worktrees/<old>, every checkout under HOME/projects/<new>/worktrees
    must be connected both ways to its repository, and no registered
    or named CHECKOUT's .ctxloom/project may still name an alias (a
    checkout split before it was registered has no entry). One `ok` line,
    or one `warn` line naming what is wrong.

Exit status: START's, when it fails; else 0.
"""

import fcntl
import os
import subprocess
import sys
from pathlib import Path

MARKER = Path(".ctxloom") / "project"
# How deep a checkout sits under a project's worktrees directory
# (<session>/<repository>), with room for one more level.
CHECKOUT_DEPTH = 3


def held_locks(home):
    """Every session lock under HOME another process holds."""
    held = []
    for lock in sorted(home.glob("projects/*/locks/*.lock")):
        if not lock.is_file():
            continue
        try:
            with open(lock, "rb") as handle:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            held.append(str(lock))
        except OSError:
            continue
    return held


def registry(taskloom):
    """taskloom's registry index: (aliases, registered checkout paths)."""
    index = taskloom / "projects" / "index.yaml"
    if not index.is_file():
        return {}, []
    import yaml

    data = yaml.safe_load(index.read_text()) or {}
    aliases = dict(data.get("aliases") or {})
    paths = [p["path"] for p in data.get("projects") or [] if p.get("path")]
    return aliases, paths


def checkouts(root, depth=CHECKOUT_DEPTH):
    """Every linked checkout (a `.git` FILE) under root, to `depth`."""
    if depth == 0 or not root.is_dir():
        return []
    if (root / ".git").is_file():
        return [root]
    found = []
    for child in sorted(root.iterdir()):
        if child.is_dir() and not child.is_symlink():
            found.extend(checkouts(child, depth - 1))
    return found


def connected(checkout):
    """Whether checkout's repository knows it where it is, and it its repository."""
    try:
        out = subprocess.run(
            ["git", "-C", str(checkout), "rev-parse", "--absolute-git-dir"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
    except (subprocess.CalledProcessError, OSError):
        return False
    back = Path(out) / "gitdir"
    if not back.is_file():
        return False
    return Path(back.read_text().strip()) == checkout / ".git"


def problems_of(home, moves, aliases, paths):
    """What the moves left wrong, one phrase each."""
    problems = []
    for old, new in sorted(moves.items()):
        for left in (home / "projects" / old, home / "worktrees" / old):
            if left.exists():
                problems.append(f"{left} is left")
        for checkout in checkouts(home / "projects" / new / "worktrees"):
            if not connected(checkout):
                problems.append(f"{checkout} is not repaired")
    for path in paths:
        marker = Path(path) / MARKER
        try:
            said = marker.read_text().strip()
        except OSError:
            continue
        if said in aliases:
            problems.append(f"{marker} still names {said}")
    return problems


def main(argv):
    if "--" not in argv[3:] or argv[-1] == "--":
        print(
            "usage: project-move-once.py HOME TASKLOOM [CHECKOUT...] -- START...",
            file=sys.stderr,
        )
        return 2
    cut = argv.index("--", 3)
    home = Path(argv[1])
    taskloom = Path(argv[2])
    named = argv[3:cut]
    start = argv[cut + 1 :]
    held = held_locks(home)
    before, _ = registry(taskloom)
    status = subprocess.run(start).returncode
    if status != 0:
        return status
    if held:
        print(
            "skip project move: live sessions hold "
            + ", ".join(held)
            + "; it runs at the next daemon start"
        )
        return 0
    try:
        after, paths = registry(taskloom)
    except ImportError:
        print("warn project move: not checked, python3 has no yaml module")
        return 0
    moves = {old: new for old, new in after.items() if before.get(old) != new}
    problems = problems_of(home, moves, after, paths + named)
    if problems:
        print("warn project move: " + "; ".join(problems))
    elif moves:
        said = ", ".join(f"{old} -> {new}" for old, new in sorted(moves.items()))
        print(f"ok   project move: {said}")
    else:
        print("ok   project move: nothing to move")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
