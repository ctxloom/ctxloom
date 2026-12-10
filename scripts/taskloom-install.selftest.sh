#!/usr/bin/env bash
# scripts/taskloom-rev.sh and scripts/taskloom-install.sh, as `just install`
# runs them, over a temp home only (HOME points there too): a fake ctxloom
# tree whose Cargo.lock pins taskloom at a rev, and a fake taskloom checkout
# (a git repository) whose `just install` writes a `taskloom` reporting the
# checkout's commit, as the real one's version stamp does. The install must
#   - read the rev from Cargo.lock, and refuse a lock with none or two;
#   - `stage`: refuse LOUDLY (exit 1, a FAIL line) a checkout that is missing,
#     at another commit, or with its source changed; build one that is at the
#     rev into the staging root; build nothing when the installed taskloom
#     already reports the rev;
#   - `place`: rename the staged binary over the installed one, or do
#     nothing when nothing was staged.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
rev_of=$here/taskloom-rev.sh
install=$here/taskloom-install.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL taskloom-install.selftest: $*" >&2; exit 1; }
export HOME=$tmp/account GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
mkdir -p "$HOME"
g() { git -C "$checkout" -c user.name=t -c user.email=t@t "$@"; }

# The fake taskloom checkout: its install writes a taskloom that says the
# commit it was built at.
checkout=$tmp/taskloom
mkdir -p "$checkout/crates"
cat > "$checkout/justfile" <<'J'
install_root := env("TASKLOOM_RS_ROOT", "/nowhere")
install:
    mkdir -p {{install_root}}/bin
    printf '#!/bin/sh\necho "taskloom version v0.1.0-%s"\n' "$(git -C {{justfile_directory()}} rev-parse --short=7 HEAD)" > {{install_root}}/bin/taskloom
    chmod +x {{install_root}}/bin/taskloom
J
echo one > "$checkout/crates/a.rs"
git init -q "$checkout"
g add -A
g commit -q -m one
first=$(g rev-parse HEAD)
echo two > "$checkout/crates/a.rs"
g commit -q -am two
second=$(g rev-parse HEAD)

# A ctxloom tree whose Cargo.lock pins taskloom at `$1`.
pinned() {
    top=$tmp/ctxloom-$1
    mkdir -p "$top"
    cat > "$top/Cargo.lock" <<L
[[package]]
name = "harp-names"
version = "0.1.0"
source = "git+https://github.com/ctxloom/taskloom?rev=$1#$1"

[[package]]
name = "project-registry"
version = "0.1.0"
source = "git+https://github.com/ctxloom/taskloom?rev=$1#$1"

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
L
    echo "$top"
}

# The rev and the repository, from Cargo.lock.
top=$(pinned "$second")
[ "$("$rev_of" "$top")" = "https://github.com/ctxloom/taskloom $second" ] || fail "the rev read: $("$rev_of" "$top")"
# None pinned (a local patch), or two: refused.
none=$tmp/none; mkdir -p "$none"; printf '[[package]]\nname = "serde"\n' > "$none/Cargo.lock"
"$rev_of" "$none" 2>/dev/null && fail "a lock pinning no taskloom was read"
two=$(pinned "$first"); sed -n '1,5p' "$(pinned "$second")/Cargo.lock" | sed "s/harp-names/ports/" >> "$two/Cargo.lock"
"$rev_of" "$two" 2>/dev/null && fail "a lock pinning taskloom at two revs was read"

dest=$tmp/installed
stage=$tmp/stage

# The checkout at another commit: refused loudly, nothing built.
g checkout -q "$first"
rc=0; out=$("$install" stage "$top" "$checkout" "$stage" "$dest" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "a checkout at another commit exited $rc: $out"
case "$out" in *"FAIL taskloom install:"*"$first"*"$second"*) ;; *) fail "a checkout at another commit: $out" ;; esac
[ ! -e "$stage/bin/taskloom" ] || fail "a checkout at another commit was built"

# The checkout at the rev but its source changed: refused.
g checkout -q "$second"
echo changed > "$checkout/crates/a.rs"
rc=0; out=$("$install" stage "$top" "$checkout" "$stage" "$dest" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "a changed checkout exited $rc: $out"
case "$out" in *"FAIL taskloom install:"*"changed"*) ;; *) fail "a changed checkout: $out" ;; esac
g checkout -q -- crates

# No checkout: refused.
rc=0; out=$("$install" stage "$top" "$tmp/absent" "$stage" "$dest" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "a missing checkout exited $rc: $out"
case "$out" in *"FAIL taskloom install:"*"$tmp/absent"*) ;; *) fail "a missing checkout: $out" ;; esac

# At the rev: built into the staging root, not yet in place.
out=$("$install" stage "$top" "$checkout" "$stage" "$dest") || fail "staging at the rev failed: $out"
"$stage/bin/taskloom" --version | grep -q "${second:0:7}" || fail "the staged taskloom is not the rev's"
[ ! -e "$dest/bin/taskloom" ] || fail "staging put taskloom in place"

# Placed: renamed over the installed one, the stage emptied.
mkdir -p "$dest/bin"; echo old > "$dest/bin/taskloom"
out=$("$install" place "$stage" "$dest") || fail "placing failed: $out"
"$dest/bin/taskloom" --version | grep -q "${second:0:7}" || fail "the placed taskloom is not the rev's"
[ ! -e "$stage/bin/taskloom" ] || fail "the stage still holds taskloom"
case "$out" in "ok   installed taskloom ${second:0:7}"*) ;; *) fail "placing said: $out" ;; esac

# Installed at the rev already: nothing built, even with no checkout, and
# nothing to place.
out=$("$install" stage "$top" "$tmp/absent" "$stage" "$dest") || fail "an installed taskloom at the rev failed: $out"
case "$out" in "ok   unchanged taskloom ${second:0:7}"*) ;; *) fail "an installed taskloom at the rev: $out" ;; esac
[ ! -e "$stage/bin/taskloom" ] || fail "an installed taskloom at the rev was built again"
out=$("$install" place "$stage" "$dest") || fail "placing nothing failed: $out"
[ -z "$out" ] || fail "placing nothing said: $out"

# A dirty-tree build's stamp (`-<commit>-<date>`) says the rev too.
printf '#!/bin/sh\necho "taskloom version v0.1.0-%s-20261209T000000"\n' "${second:0:7}" > "$dest/bin/taskloom"
out=$("$install" stage "$top" "$tmp/absent" "$stage" "$dest") || fail "a dirty-stamped taskloom at the rev failed: $out"
case "$out" in "ok   unchanged taskloom ${second:0:7}"*) ;; *) fail "a dirty-stamped taskloom at the rev: $out" ;; esac

echo "ok   taskloom-install.selftest"
