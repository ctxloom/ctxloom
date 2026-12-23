#!/usr/bin/env python3
"""The one-time move of an old-generation store, as `just install` runs it.

Usage: store-move-once.py [--stamp YYYYMMDD-HHMMSS] BINARY HOME

Runs while install has the daemon stopped, before the new daemon starts.
BINARY is the build being installed; HOME is its ctxloom home. The judgment
of the store is the build's own (`ctxloom store judge`, the one its daemon
refuses an old store by): this script never reads a store itself.

  - No store, or one the build opens: nothing moves and nothing is said.
  - A store of the previous generation, which the build cannot open: its
    ctxloom.db, ctxloom.db-wal and ctxloom.db-shm, and the holds under
    HOME/held (facts held for sessions only the old store knew, which the
    new daemon would refuse one by one), are moved by rename into one new
    directory HOME/old-store-<stamp> (-2, -3 ... when the name is taken).
    Never deleted, never copied, never over a file. One `ok` line says what
    moved, where, its size, and the command that puts it back.
  - It stops the install (exit 1, the old store as it was) when a daemon
    still holds its lock, a process has the store open, the build could not
    judge the store, or a rename fails: what was moved is renamed back.

What stays where it is: tasks and the project registry, the library, config,
credentials, session directories and their transcripts, the daemon's
read-model files (each is stamped with the store it was folded from and is
cleared by the daemon when that store is another), the broker's cache.

Exit status: 0, or 1 after a `FAIL` line on stderr.
"""

import errno
import fcntl
import os
import re
import shlex
import subprocess
import sys
import time
from pathlib import Path

STORE = "ctxloom.db"
SIDES = ("ctxloom.db-wal", "ctxloom.db-shm")
HELD = "held"
LOCKS = ("daemon/daemon.lock", "daemon/supervisor.lock")
PREFIX = "old-store-"


def fail(what, fix):
    print(f"FAIL install: {what}", file=sys.stderr)
    print(f"  fix: {fix}", file=sys.stderr)
    return 1


def judged(binary, home):
    """What the build says of the store: ('absent'|'current', None), ('previous', level), or None."""
    env = dict(os.environ, CTXLOOM_DATA_DIR=str(home))
    try:
        ran = subprocess.run(
            [binary, "store", "judge"], env=env, capture_output=True, text=True
        )
    except OSError as error:
        sys.stderr.write(f"cannot run {binary}: {error}\n")
        return None
    if ran.returncode != 0:
        sys.stderr.write(ran.stderr)
        return None
    said = ran.stdout.strip()
    previous = re.fullmatch(r"previous ([0-9]+)", said)
    if previous:
        return "previous", int(previous.group(1))
    if said in ("absent", "current"):
        return said, None
    sys.stderr.write(f"`store judge` said {said!r}, which is no verdict\n")
    return None


def daemon_lock_held(home):
    """The lock file a running daemon or supervisor holds, if one does."""
    for name in LOCKS:
        lock = home / name
        if not lock.is_file():
            continue
        try:
            with open(lock, "rb") as handle:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return lock
        except OSError:
            continue
    return None


def holders(paths):
    """Other processes with any of `paths` open, as `pid N`; none where /proc is not there."""
    wanted = {os.path.realpath(path) for path in paths}
    found = set()
    proc = Path("/proc")
    if not proc.is_dir():
        return []
    for process in proc.iterdir():
        if not process.name.isdigit() or int(process.name) == os.getpid():
            continue
        try:
            for fd in (process / "fd").iterdir():
                if os.path.realpath(os.readlink(fd)) in wanted:
                    found.add(int(process.name))
        except OSError:
            continue
    return [f"pid {pid}" for pid in sorted(found)]


def size_text(count):
    for unit in ("B", "KiB", "MiB", "GiB"):
        if count < 1024 or unit == "GiB":
            return f"{count} B" if unit == "B" else f"{count:.1f} {unit}"
        count /= 1024
    raise AssertionError("unreachable")


def tree_size(path):
    if path.is_dir() and not path.is_symlink():
        return sum(tree_size(child) for child in path.iterdir())
    try:
        return path.lstat().st_size
    except OSError:
        return 0


def made_directory(home, stamp):
    """A new directory under home named for the stamp; a taken name gets -2, -3 ..."""
    n = 1
    while True:
        dest = home / (f"{PREFIX}{stamp}" if n == 1 else f"{PREFIX}{stamp}-{n}")
        try:
            os.mkdir(dest, 0o700)
            return dest
        except FileExistsError:
            n += 1


def moved(home, dest, names):
    """Rename each name into dest. None when all moved; else (error, name, stuck) after renaming back
    what had moved, `stuck` naming what could not be put back."""
    done = []
    for name in names:
        try:
            os.rename(home / name, dest / name)
            done.append(name)
        except OSError as error:
            stuck = []
            for back in reversed(done):
                try:
                    os.rename(dest / back, home / back)
                except OSError:
                    stuck.append(back)
            if not stuck:
                try:
                    os.rmdir(dest)
                except OSError:
                    stuck.append(str(dest))
            return error, name, stuck
    return None


def main(argv):
    stamp = time.strftime("%Y%m%d-%H%M%S")
    args = argv[1:]
    if len(args) >= 2 and args[0] == "--stamp":
        stamp, args = args[1], args[2:]
    if len(args) != 2:
        print("usage: store-move-once.py [--stamp STAMP] BINARY HOME", file=sys.stderr)
        return 2
    binary, home = args[0], Path(args[1])
    if not os.path.lexists(home / STORE):
        return 0
    verdict = judged(binary, home)
    if verdict is None:
        return fail(
            f"the new ctxloom could not judge the store {home / STORE} (said above); nothing is moved",
            "look at what it said, then install again",
        )
    if verdict[0] != "previous":
        return 0
    held = daemon_lock_held(home)
    if held:
        return fail(
            f"a ctxloom daemon still holds {held}; the old store at {home / STORE} is not moved",
            "stop it (`ctxloom daemon stop`), then install again",
        )
    store_files = [home / n for n in (STORE, *SIDES) if os.path.lexists(home / n)]
    users = holders(store_files)
    if users:
        return fail(
            f"{', '.join(users)} has the old store {home / STORE} open; it is not moved",
            "end that process, then install again",
        )
    names = [n for n in (*SIDES, STORE, HELD) if os.path.lexists(home / n)]
    size = sum(tree_size(home / n) for n in names)
    dest = made_directory(home, stamp)
    failed = moved(home, dest, names)
    if failed:
        error, name, stuck = failed
        left = (
            "everything moved so far was put back"
            if not stuck
            else f"these could NOT be put back and are in {dest}: {', '.join(stuck)}"
        )
        reason = "another filesystem" if error.errno == errno.EXDEV else error.strerror
        return fail(
            f"could not move {home / name} into {dest}: {reason}; {left}",
            "the old binary and the old store stay in use; see the error, then install again",
        )
    shown = ", ".join(
        n + "/" if n == HELD else n for n in (STORE, *SIDES, HELD) if n in names
    )
    back = f"mv -n {shlex.quote(str(dest))}/* {shlex.quote(str(home))}/"
    print(
        f"ok   old store moved aside: {shown} ({size_text(size)}) from {home} to {dest}; "
        f"to put it back, with the daemon stopped and no {home / STORE}: {back}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
