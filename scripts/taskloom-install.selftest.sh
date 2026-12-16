#!/usr/bin/env bash
# scripts/taskloom-rev.sh and scripts/taskloom-install.sh, as `just install`
# runs them, over a temp home only (HOME points there too): a fake ctxloom
# tree whose Cargo.lock pins taskloom at a rev, and a fake taskloom checkout
# (a git repository) whose `just install` writes a `taskloom` reporting the
# checkout's commit, as the real one's version stamp does. The install must
#   - read the rev from Cargo.lock, and refuse a lock with none or two;
#   - `stage`: build the rev into the staging root in a worktree of its own,
#     whatever commit the checkout is at and whatever edits it holds, and
#     leave the checkout as it was; fetch a rev the checkout lacks from its
#     origin; refuse LOUDLY (exit 1, a FAIL line) a missing checkout or a rev
#     that cannot be had; build nothing when the installed taskloom already
#     reports the rev;
#   - under a local pin (Cargo.lock holds project-registry by path), build
#     the program from the pinned checkout as it stands, edits included, and
#     stage nothing when it equals the installed one;
#   - an installed taskloom NEWER than the pin (the pin is its ancestor in
#     the checkout) is kept, never downgraded, when the project-registry
#     crate is unchanged between the pin and it; refused LOUDLY (exit 1)
#     when that crate changed, or when its commit is not in the checkout;
#     an OLDER one (or an unreadable stamp) is replaced by the pin as ever;
#   - `place`: rename the staged binary over the installed one, or do
#     nothing when nothing was staged.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
rev_of=$here/taskloom-rev.sh
install=$here/taskloom-install.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL taskloom-install.selftest: $*" >&2; exit 1; }
# rustup keeps its home when HOME moves; cargo gets a temp one, so the
# fixture's git fetches stay out of the account's.
export RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup} CARGO_HOME=$tmp/cargo-home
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
    cp {{justfile_directory()}}/crates/a.rs {{install_root}}/bin/source
J
echo one > "$checkout/crates/a.rs"
# The registry crate at its real path: the install's compatibility test reads it.
registry=crates/adapters/driven/project-registry
mkdir -p "$checkout/$registry/src"
printf '[package]\nname = "project-registry"\nversion = "0.1.0"\nedition = "2021"\n' > "$checkout/$registry/Cargo.toml"
: > "$checkout/$registry/src/lib.rs"
for crate in project-registry zz-unused; do
    mkdir -p "$checkout/crates/$crate/src"
    printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2021"\n' "$crate" > "$checkout/crates/$crate/Cargo.toml"
    : > "$checkout/crates/$crate/src/lib.rs"
done
git init -q -b main "$checkout"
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

# The checkout at another commit, its source changed too: the rev built in a
# worktree of its own, with the rev's source, the checkout left as it was.
g checkout -q "$first"
echo changed > "$checkout/crates/a.rs"
out=$("$install" stage "$top" "$checkout" "$stage" "$dest") || fail "a checkout at another commit failed: $out"
"$stage/bin/taskloom" --version | grep -q "${second:0:7}" || fail "the staged taskloom is not the rev's"
[ "$(cat "$stage/bin/source")" = two ] || fail "the staged taskloom was not built from the rev's source"
[ "$(g rev-parse HEAD)" = "$first" ] || fail "staging moved the checkout"
[ "$(cat "$checkout/crates/a.rs")" = changed ] || fail "staging touched the checkout's edits"
[ ! -e "$dest/bin/taskloom" ] || fail "staging put taskloom in place"
g checkout -q -- crates
g checkout -q "$second"

# Built again at another rev: the same worktree, moved.
out=$("$install" stage "$(pinned "$first")" "$checkout" "$stage" "$dest") || fail "staging at another rev failed: $out"
"$stage/bin/taskloom" --version | grep -q "${first:0:7}" || fail "the restaged taskloom is not the new rev's"
[ "$(cat "$stage/bin/source")" = one ] || fail "the restaged taskloom was not built from the new rev's source"
out=$("$install" stage "$top" "$checkout" "$stage" "$dest") || fail "staging back at the rev failed: $out"

# The worktree deleted under its registration (a `cargo clean`): made again.
rm -rf "$stage-src"
out=$("$install" stage "$top" "$checkout" "$stage" "$dest") || fail "staging after the worktree was deleted failed: $out"
"$stage/bin/taskloom" --version | grep -q "${second:0:7}" || fail "the taskloom staged after the worktree was deleted is not the rev's"

# No checkout: refused.
rc=0; out=$("$install" stage "$top" "$tmp/absent" "$stage" "$dest" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "a missing checkout exited $rc: $out"
case "$out" in *"FAIL taskloom install:"*"$tmp/absent"*) ;; *) fail "a missing checkout: $out" ;; esac

# A rev the checkout lacks: fetched from its origin; refused when the origin
# lacks it too.
origin=$tmp/origin.git
git -c init.defaultBranch=main clone -q --bare "$checkout" "$origin"
git clone -q "$origin" "$tmp/origin-wt"
echo three > "$tmp/origin-wt/crates/a.rs"
git -C "$tmp/origin-wt" -c user.name=t -c user.email=t@t commit -q -am three
git -C "$tmp/origin-wt" push -q origin HEAD:refs/heads/third
third=$(git -C "$tmp/origin-wt" rev-parse HEAD)
g remote add origin "$origin"
out=$("$install" stage "$(pinned "$third")" "$checkout" "$stage" "$dest") || fail "a rev only the origin has failed: $out"
"$stage/bin/taskloom" --version | grep -q "${third:0:7}" || fail "the fetched rev's taskloom is not the rev's"
nowhere=0123456789abcdef0123456789abcdef01234567
rc=0; out=$("$install" stage "$(pinned "$nowhere")" "$checkout" "$stage" "$dest" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "a rev nobody has exited $rc: $out"
case "$out" in *"FAIL taskloom install:"*"$nowhere"*) ;; *) fail "a rev nobody has: $out" ;; esac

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

# An installed taskloom NEWER than the pin (its rev descends from the pin).
# The pin is the first commit, `newer` a later one, `regchanged` one that
# touches the registry crate.
g checkout -q "$second"
echo four > "$checkout/crates/a.rs"
g commit -q -am four
newer=$(g rev-parse HEAD)
echo changed > "$checkout/$registry/src/lib.rs"
g commit -q -am registry
regchanged=$(g rev-parse HEAD)
g checkout -q "$second"
stamp() { printf '#!/bin/sh\necho "taskloom version v0.1.0-%s"\n' "${1:0:7}" > "$dest/bin/taskloom"; chmod +x "$dest/bin/taskloom"; }
mkdir -p "$dest/bin"; rm -rf "$stage"

# Newer, registry unchanged: kept, nothing staged (a stale staged binary
# removed so `place` cannot put it over the newer one).
stamp "$newer"
mkdir -p "$stage/bin"; echo stale > "$stage/bin/taskloom"
out=$("$install" stage "$top" "$checkout" "$stage" "$dest") || fail "a newer installed taskloom failed: $out"
case "$out" in "ok   kept taskloom ${newer:0:7}"*) ;; *) fail "a newer installed taskloom: $out" ;; esac
[ ! -e "$stage/bin/taskloom" ] || fail "a newer installed taskloom left a staged one"
"$install" place "$stage" "$dest" > /dev/null
"$dest/bin/taskloom" --version | grep -q "${newer:0:7}" || fail "a newer installed taskloom was replaced"

# Newer, registry changed since the pin: refused loudly, left in place.
stamp "$regchanged"
rc=0; out=$("$install" stage "$top" "$checkout" "$stage" "$dest" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "a newer taskloom with a changed registry exited $rc: $out"
case "$out" in *"FAIL taskloom install:"*"${regchanged:0:7}"*"project-registry"*) ;; *) fail "a newer taskloom with a changed registry: $out" ;; esac
[ ! -e "$stage/bin/taskloom" ] || fail "a refused install staged a taskloom"
"$dest/bin/taskloom" --version | grep -q "${regchanged:0:7}" || fail "a refused install touched the installed taskloom"

# Installed commit unknown to the checkout: newer-ness cannot be told, refused.
stamp deadbee0123456789
rc=0; out=$("$install" stage "$top" "$checkout" "$stage" "$dest" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "an installed taskloom unknown to the checkout exited $rc: $out"
case "$out" in *"FAIL taskloom install:"*deadbee*) ;; *) fail "an unknown installed commit: $out" ;; esac

# Older than the pin: replaced by the pin, as ever.
stamp "$first"
out=$("$install" stage "$top" "$checkout" "$stage" "$dest") || fail "an older installed taskloom failed: $out"
case "$out" in "ok   built taskloom ${second:0:7}"*) ;; *) fail "an older installed taskloom: $out" ;; esac
"$stage/bin/taskloom" --version | grep -q "${second:0:7}" || fail "an older installed taskloom was not restaged at the pin"

# A stamp that names no commit: the pin is installed, as ever.
printf '#!/bin/sh\necho "taskloom version weird"\n' > "$dest/bin/taskloom"
out=$("$install" stage "$top" "$checkout" "$stage" "$dest") || fail "an unstamped installed taskloom failed: $out"
case "$out" in "ok   built taskloom ${second:0:7}"*) ;; *) fail "an unstamped installed taskloom: $out" ;; esac
stamp "$second"

# A git pin whose lock also holds an unused patch of project-registry (a
# [[patch.unused]] block, no source): not a local pin.
unused=$(pinned "$second")
printf '\n[[patch.unused]]\nname = "project-registry"\nversion = "0.1.0"\n' >> "$unused/Cargo.lock"
out=$("$install" stage "$unused" "$checkout" "$stage" "$dest") || fail "a git pin with an unused patch failed: $out"
case "$out" in "ok   unchanged taskloom ${second:0:7} ($dest"*) ;; *) fail "a git pin with an unused patch: $out" ;; esac

# A lock holding project-registry by path that cargo cannot place (no
# manifest): refused loudly, not built from a git rev.
lost=$tmp/lost; mkdir -p "$lost"
printf '[[package]]\nname = "project-registry"\nversion = "0.1.0"\n' > "$lost/Cargo.lock"
rc=0; out=$("$install" stage "$lost" "$checkout" "$stage" "$dest" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "an unplaceable local pin exited $rc: $out"
case "$out" in "FAIL taskloom install:"*"cargo metadata does not say where") ;; *) fail "an unplaceable local pin: $out" ;; esac

# A local pin, as `cargo local-pins` makes one: ctxloom depends on taskloom
# by git rev, and its own .cargo/config.toml patches the crates to the
# checkout, one of them unused, so the lock holds project-registry with no
# source and a [[patch.unused]] block after it. The program is built from
# that checkout as it stands, edits included; the CHECKOUT argument is not
# read.
local=$tmp/ctxloom-local
mkdir -p "$local/src" "$local/.cargo"
printf '[package]\nname = "fake-top"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\nproject-registry = { git = "file://%s", rev = "%s" }\n' "$checkout" "$second" > "$local/Cargo.toml"
printf '[patch."file://%s"]\nproject-registry = { path = "%s/crates/project-registry" }\nzz-unused = { path = "%s/crates/zz-unused" }\n' "$checkout" "$checkout" "$checkout" > "$local/.cargo/config.toml"
: > "$local/src/lib.rs"
(cd "$local" && cargo generate-lockfile -q) || fail "the local-pin fixture's lock was not made"
grep -q '^\[\[patch.unused\]\]' "$local/Cargo.lock" || fail "the local-pin fixture's lock holds no unused patch"
echo edited > "$checkout/crates/a.rs"
rm -rf "$dest"
out=$("$install" stage "$local" "$tmp/absent" "$stage" "$dest") || fail "staging a local pin failed: $out"
case "$out" in "ok   built taskloom ${second:0:7} from the local pin $checkout"*) ;; *) fail "staging a local pin said: $out" ;; esac
[ "$(cat "$stage/bin/source")" = edited ] || fail "the local pin's taskloom was not built from the checkout as it stands"
"$install" place "$stage" "$dest" > /dev/null || fail "placing the local pin's taskloom failed"
out=$("$install" stage "$local" "$tmp/absent" "$stage" "$dest") || fail "restaging an unchanged local pin failed: $out"
case "$out" in "ok   unchanged taskloom ${second:0:7} from the local pin"*) ;; *) fail "restaging an unchanged local pin said: $out" ;; esac
[ ! -e "$stage/bin/taskloom" ] || fail "an unchanged local pin's taskloom was staged"
g checkout -q -- crates

echo "ok   taskloom-install.selftest"
