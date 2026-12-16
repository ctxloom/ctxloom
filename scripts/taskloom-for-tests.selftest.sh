#!/usr/bin/env bash
# scripts/taskloom-for-tests.sh, over a temp home only: the taskloom a test
# run puts first on every test's PATH must be built from exactly the source
# the test binaries link. The script must
#   - unpatched (Cargo.lock pins taskloom by git rev): use the one kept for
#     that rev under the target directory, building nothing when it is there
#     and saying the rev, and refuse one that does not say it;
#   - patched (a local pin: Cargo.lock holds project-registry by path):
#     build the checkout the pin patches to, as it stands, into a root keyed
#     by its HEAD and the content of its tree, so a checkout that changed
#     (an edit, a new file, a new commit) is built again, never served from
#     a stale root, and one that did not is not built again;
#   - refuse a built taskloom that does not say the commit it was built at.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
script=$here/taskloom-for-tests.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL taskloom-for-tests.selftest: $*" >&2; exit 1; }
export RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup} CARGO_HOME=$tmp/cargo-home
export HOME=$tmp/account GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
mkdir -p "$HOME"

# The fake taskloom checkout: its install writes a taskloom that says the
# commit it was built at (or $FAKE_STAMP), and logs each build.
checkout=$tmp/taskloom
g() { git -C "$checkout" -c user.name=t -c user.email=t@t "$@"; }
mkdir -p "$checkout/crates"
cat > "$checkout/justfile" <<'J'
install_root := env("TASKLOOM_RS_ROOT", "/nowhere")
install:
    mkdir -p {{install_root}}/bin
    echo built >> "$BUILD_LOG"
    printf '#!/bin/sh\necho "taskloom version v0.1.0-%s"\n' "${FAKE_STAMP:-$(git -C {{justfile_directory()}} rev-parse --short=7 HEAD)}" > {{install_root}}/bin/taskloom
    chmod +x {{install_root}}/bin/taskloom
    cp {{justfile_directory()}}/crates/a.rs {{install_root}}/bin/source
J
echo one > "$checkout/crates/a.rs"
for crate in project-registry zz-unused; do
    mkdir -p "$checkout/crates/$crate/src"
    printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2021"\n' "$crate" > "$checkout/crates/$crate/Cargo.toml"
    : > "$checkout/crates/$crate/src/lib.rs"
done
git init -q -b main "$checkout"
g add -A
g commit -q -m one
head=$(g rev-parse HEAD)
export BUILD_LOG=$tmp/builds
builds() { { [ -e "$BUILD_LOG" ] && wc -l < "$BUILD_LOG"; } || echo 0; }
target=$tmp/target
stderr=$tmp/stderr

# Unpatched: the lock pins taskloom at a rev; the root kept for it is used,
# and nothing is built (a cargo that fails proves it).
rev=0123456789abcdef0123456789abcdef01234567
top=$tmp/ctxloom-git; mkdir -p "$top"
cat > "$top/Cargo.lock" <<L
[[package]]
name = "project-registry"
version = "0.1.0"
source = "git+https://github.com/ctxloom/taskloom?rev=$rev#$rev"
L
mkdir -p "$target/taskloom/$rev/bin"
printf '#!/bin/sh\necho "taskloom version v0.1.0-%s"\n' "${rev:0:7}" > "$target/taskloom/$rev/bin/taskloom"
chmod +x "$target/taskloom/$rev/bin/taskloom"
printf '#!/bin/sh\necho "cargo was run: $*" >&2\nexit 9\n' > "$tmp/cargo-fails"; chmod +x "$tmp/cargo-fails"
out=$(CARGO=$tmp/cargo-fails "$script" "$top" "$target" 2> "$stderr") || fail "an unpatched lock with its rev kept failed: $(cat "$stderr")"
[ "$out" = "$target/taskloom/$rev/bin" ] || fail "an unpatched lock named $out"
# A kept taskloom that says another rev: refused.
printf '#!/bin/sh\necho "taskloom version v0.1.0-deadbee"\n' > "$target/taskloom/$rev/bin/taskloom"
rc=0; CARGO=$tmp/cargo-fails "$script" "$top" "$target" > /dev/null 2> "$stderr" || rc=$?
[ "$rc" = 1 ] || fail "a kept taskloom of another rev exited $rc"
grep -q "is not taskloom $rev" "$stderr" || fail "a kept taskloom of another rev said: $(cat "$stderr")"

# Patched, as `cargo local-pins` makes one: the lock holds project-registry
# with no source, and the crates are patched to the checkout.
local=$tmp/ctxloom-local
mkdir -p "$local/src" "$local/.cargo"
printf '[package]\nname = "fake-top"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\nproject-registry = { git = "file://%s", rev = "%s" }\n' "$checkout" "$head" > "$local/Cargo.toml"
printf '[patch."file://%s"]\nproject-registry = { path = "%s/crates/project-registry" }\nzz-unused = { path = "%s/crates/zz-unused" }\n' "$checkout" "$checkout" "$checkout" > "$local/.cargo/config.toml"
: > "$local/src/lib.rs"
(cd "$local" && cargo generate-lockfile -q) || fail "the local-pin fixture's lock was not made"
rm -rf "$target"
echo edited > "$checkout/crates/a.rs"
first=$("$script" "$local" "$target" 2> "$stderr") || fail "a patched lock failed: $(cat "$stderr")"
case "$first" in "$target"/taskloom/*/bin) ;; *) fail "a patched lock named $first" ;; esac
"$first/taskloom" --version | grep -q "${head:0:7}" || fail "the patched build does not say the checkout's commit"
[ "$(cat "$first/source")" = edited ] || fail "the patched build was not made from the checkout as it stands"
[ "$(builds)" = 1 ] || fail "the first patched run built $(builds) times"

# Nothing changed: the same root, not built again.
again=$("$script" "$local" "$target" 2> "$stderr") || fail "an unchanged patch failed: $(cat "$stderr")"
[ "$again" = "$first" ] && [ "$(builds)" = 1 ] || fail "an unchanged checkout was built again ($again, $(builds) builds)"

# An edit, a new file and a new commit each change the key: built again from
# what the checkout holds now, the earlier root left as it was.
echo edited-again > "$checkout/crates/a.rs"
second=$("$script" "$local" "$target" 2> "$stderr") || fail "an edited checkout failed: $(cat "$stderr")"
[ "$second" != "$first" ] && [ "$(builds)" = 2 ] || fail "an edit was served from the stale root ($second)"
[ "$(cat "$second/source")" = edited-again ] || fail "the edited checkout's build holds the old source"
echo new > "$checkout/crates/b.rs"
third=$("$script" "$local" "$target" 2> "$stderr") || fail "a new file failed: $(cat "$stderr")"
[ "$third" != "$second" ] && [ "$(builds)" = 3 ] || fail "a new file was served from the stale root"
g add -A; g commit -q -m two
fourth=$("$script" "$local" "$target" 2> "$stderr") || fail "a new commit failed: $(cat "$stderr")"
[ "$fourth" != "$third" ] && [ "$(builds)" = 4 ] || fail "a new commit was served from the stale root"
"$fourth/taskloom" --version | grep -q "$(g rev-parse --short=7 HEAD)" || fail "the new commit's build does not say it"

# A build that does not say the checkout's commit: refused loudly, and kept
# nowhere (the next run builds again).
echo changed > "$checkout/crates/a.rs"
rc=0; FAKE_STAMP=deadbee "$script" "$local" "$target" > /dev/null 2> "$stderr" || rc=$?
[ "$rc" = 1 ] || fail "a build of another commit exited $rc"
grep -q "is not taskloom" "$stderr" || fail "a build of another commit said: $(cat "$stderr")"
before=$(builds)
ok=$("$script" "$local" "$target" 2> "$stderr") || fail "the run after a refused build failed: $(cat "$stderr")"
[ "$(builds)" = $((before + 1)) ] || fail "a refused build was kept"
"$ok/taskloom" --version | grep -q "$(g rev-parse --short=7 HEAD)" || fail "the run after a refused build holds the wrong taskloom"

echo "ok   taskloom-for-tests.selftest"
