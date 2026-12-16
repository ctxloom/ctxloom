#!/usr/bin/env bash
# The taskloom a test run puts first on every test's PATH
# (nextest-build-binaries.sh): ctxloom runs the `taskloom` program over the
# registry file its linked taskloom library writes, and one older than the
# library refuses it, so a test must never run whatever this machine has
# installed. Prints the directory holding that `taskloom` (its stdout, one
# line); the build's noise goes to stderr.
#
#   taskloom-for-tests.sh TOP TARGET
#
# The taskloom is built from exactly the source the test binaries link:
#   - unpatched, TOP's Cargo.lock pins taskloom by git rev
#     (scripts/taskloom-rev.sh): `cargo install --git` at that rev, kept
#     under TARGET/taskloom/<rev>;
#   - under a local pin (`cargo local-pins` patches taskloom's crates to a
#     checkout, so the lock names no rev, and an unpushed rev cannot be
#     fetched), taskloom's own `just install` builds the checkout the pin
#     patches to, AS IT STANDS (scripts/taskloom-pin.sh, as `just install`
#     finds it), kept under TARGET/taskloom/local-<HEAD>-<tree>. The key
#     holds the checkout's HEAD and a digest of every tracked and untracked
#     file's content, so a checkout that changed is built again, never served
#     from a stale root.
# Either is built into a scratch root renamed whole, only after the program
# says the commit it was built at; one that does not is refused, and kept
# nowhere.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
fail() { echo "FAIL taskloom for tests: $*" >&2; exit 1; }
. "$here/taskloom-pin.sh"
top=${1:?usage: taskloom-for-tests.sh TOP TARGET}
target=${2:?usage: taskloom-for-tests.sh TOP TARGET}
cargo=${CARGO:-cargo}

# Whether the taskloom at $1 says the commit $2 (`v0.1.0-<commit>`, a dirty
# tree's with `-<date>` after it).
says() { [ -x "$1" ] && "$1" --version 2> /dev/null | grep -Eq -- "-${2:0:7}(-|$)"; }

if local_pinned "$top"; then
    pinned=$(pin_root "$top") || exit 1
    rev=$(git -C "$pinned" rev-parse HEAD)
    tree=$(git -C "$pinned" ls-files -z --cached --others --exclude-standard |
        (cd "$pinned" && xargs -0 -r sha256sum 2> /dev/null) | sha256sum | cut -c1-16)
    key=local-${rev:0:12}-$tree
    build() {
        TASKLOOM_RS_ROOT=$1 just --justfile "$pinned/justfile" install > "$1.log" 2>&1 ||
            fail "taskloom's own install failed building the local pin $pinned (its log: $1.log)"
    }
else
    read -r git_url rev < <("$here/taskloom-rev.sh" "$top")
    key=$rev
    build() {
        env -u CARGO_TARGET_DIR "$cargo" install --quiet --locked --git "$git_url" --rev "$rev" --root "$1" taskloom >&2
    }
fi
root=$target/taskloom/$key
mkdir -p "$target/taskloom"
if [ ! -x "$root/bin/taskloom" ]; then
    rm -rf "$root.$$"
    build "$root.$$"
    says "$root.$$/bin/taskloom" "$rev" || {
        echo "FAIL taskloom for tests: $root.$$/bin/taskloom is not taskloom $rev" >&2
        rm -rf "$root.$$"
        exit 1
    }
    mv -T "$root.$$" "$root" 2> /dev/null || rm -rf "$root.$$"
fi
says "$root/bin/taskloom" "$rev" || fail "$root/bin/taskloom is not taskloom $rev"
echo "$root/bin"
