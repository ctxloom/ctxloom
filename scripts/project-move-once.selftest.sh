#!/usr/bin/env bash
# scripts/project-move-once.py, as `just install` runs it around the new
# daemon's start, over a temp home only (HOME is pointed at it too). START is
# a fake that does or botches what the daemon's mover does: rename
# projects/<old> to projects/<new>, repair the checkout, record the alias in
# taskloom's registry index (in taskloom's own directory, not ctxloom's) and
# rewrite the marker (.ctxloom/project). The script must
#   - with a session lock held: name it, still run START, print one `skip`
#     line and exit 0;
#   - after a whole move: print one `ok` line naming old -> new;
#   - after a botched one: print one `warn` line naming what is left, what is
#     not repaired and the marker still naming the old id;
#   - with nothing split: say so;
#   - pass a failing START's status through, and refuse a malformed call.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
script=$here/project-move-once.py
tmp=$(mktemp -d)
holder=
cleanup() {
    [ -n "$holder" ] && kill "$holder" 2>/dev/null || true
    rm -rf "$tmp"
}
trap cleanup EXIT
fail() { echo "FAIL project-move-once.selftest: $*" >&2; exit 1; }
export HOME=$tmp/account GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
mkdir -p "$HOME"

# A home with project `old` split from its harp `new`: one linked checkout
# under projects/old/worktrees/s/repo, a lock file, a legacy worktrees/old,
# and a main checkout whose marker names `old`.
world() {
    home=$tmp/$1/home
    tl=$tmp/$1/taskloom
    main=$tmp/$1/main
    rm -rf "$tmp/$1"
    mkdir -p "$home/projects/old/locks" "$home/projects/old/worktrees/s" "$home/worktrees/old" "$tl/projects"
    git init -q "$main"
    git -C "$main" -c user.name=t -c user.email=t@t commit -q --allow-empty -m init
    git -C "$main" worktree add -q "$home/projects/old/worktrees/s/repo"
    mkdir -p "$main/.ctxloom"
    echo old > "$main/.ctxloom/project"
    : > "$home/projects/old/locks/s.lock"
    printf 'schema_version: 2\nprojects: []\n' > "$tl/projects/index.yaml"
}

# What the mover does; each STEP named in SKIP is botched.
fake=$tmp/start
cat > "$fake" <<'S'
#!/usr/bin/env bash
set -euo pipefail
home=$1 main=$2 tl=$3
echo started >> "$home/../started"
[ "${NOOP:-}" = 1 ] && exit "${RC:-0}"
mv "$home/projects/old" "$home/projects/new"
case " ${SKIP:-} " in *" legacy "*) ;; *) rmdir "$home/worktrees/old" ;; esac
case " ${SKIP:-} " in *" repair "*) ;; *) git -C "$home/projects/new/worktrees/s/repo" worktree repair 2>/dev/null ;; esac
case " ${SKIP:-} " in *" marker "*) ;; *) echo new > "$main/.ctxloom/project" ;; esac
printf 'schema_version: 2\nprojects: []\naliases:\n  old: new\n' > "$tl/projects/index.yaml"
exit "${RC:-0}"
S
chmod +x "$fake"

run() { python3 "$script" "$home" "$tl" "$main" -- "$fake" "$home" "$main" "$tl"; }

# A held lock: skipped, named, the daemon still started, the install not failed.
world live
flock "$home/projects/old/locks/s.lock" sleep 60 &
holder=$!
for _ in $(seq 50); do
    flock -n "$home/projects/old/locks/s.lock" true 2>/dev/null || break
    sleep 0.1
done
out=$(NOOP=1 run) || fail "a held lock failed the install"
[ "$(wc -l <<< "$out")" = 1 ] || fail "a held lock printed more than one line: $out"
case "$out" in "skip project move: live sessions hold $home/projects/old/locks/s.lock;"*) ;; *) fail "a held lock: $out" ;; esac
[ -f "$tmp/live/started" ] || fail "a held lock did not start the daemon"
kill "$holder"; wait "$holder" 2>/dev/null || true; holder=

# A whole move: one ok line naming it.
world whole
out=$(run) || fail "a whole move failed"
[ "$out" = "ok   project move: old -> new" ] || fail "a whole move: $out"

# A botched move: one warn line naming each fault.
world botched
out=$(SKIP="legacy repair marker" run) || fail "a botched move failed the install"
[ "$(wc -l <<< "$out")" = 1 ] || fail "a botched move printed more than one line: $out"
case "$out" in "warn project move: "*) ;; *) fail "a botched move: $out" ;; esac
case "$out" in *"$home/worktrees/old is left"*) ;; *) fail "a botched move did not name the legacy dir: $out" ;; esac
case "$out" in *"$home/projects/new/worktrees/s/repo is not repaired"*) ;; *) fail "a botched move did not name the checkout: $out" ;; esac
case "$out" in *"$main/.ctxloom/project still names old"*) ;; *) fail "a botched move did not name the marker: $out" ;; esac

# Only the marker botched: still a warn.
world marker
out=$(SKIP=marker run) || fail "a marker left failed the install"
case "$out" in "warn project move: $main/.ctxloom/project still names old") ;; *) fail "a marker left: $out" ;; esac

# Nothing split.
world nothing
out=$(NOOP=1 run) || fail "nothing to move failed"
[ "$out" = "ok   project move: nothing to move" ] || fail "nothing to move: $out"

# A failing start: its status, no line.
world failing
rc=0
out=$(NOOP=1 RC=3 run) || rc=$?
[ "$rc" = 3 ] || fail "a failing start exited $rc, not 3"
[ -z "$out" ] || fail "a failing start printed: $out"

# A malformed call.
rc=0
python3 "$script" "$home" "$tl" 2>/dev/null || rc=$?
[ "$rc" = 2 ] || fail "a call without -- exited $rc, not 2"

echo "ok   project-move-once.selftest"
