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
#     nothing when nothing was staged;
#   - the move of taskloom's lists to its own directory (`manage migrate
#     home`), run by the staged program, else the installed one, always with
#     TASKLOOM_HOME at the new directory whatever the caller's holds:
#     `pending` says (by `--detailed-exitcode`) whether any list is left to
#     move, `move` does it, before
#     any program is replaced, and refuses LOUDLY, naming every obstacle,
#     when taskloom changed nothing; a program without the move is a failure
#     that says so.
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

# ---- the move of taskloom's lists: `pending`, `move` ----
#
# A taskloom that answers with what the REAL program answered
# (scripts/taskloom-install.answers/<case>.txt and .code, recorded from a
# build of taskloom's `manage migrate home` in throwaway directories) and
# records how it was run. Like the real one, a preview exits 0, not 16 or 17,
# without `--detailed-exitcode`.
answers=$here/taskloom-install.answers
mv_stage=$tmp/mv-stage
mv_dest=$tmp/mv-dest
old_home=$tmp/older
new_home=$tmp/newer
mkdir -p "$mv_stage/bin" "$mv_dest/bin" "$old_home/projects"
fake_taskloom() {
    cat > "$1" <<'T'
#!/bin/sh
here=$(dirname "$0")
{ echo "args: $*"; echo "TASKLOOM_HOME=$TASKLOOM_HOME"; } >> "$here/log"
cat "$here/says"
code=$(cat "$here/code")
case " $* " in
    *" --dry-run "*) case " $* " in *" --detailed-exitcode "*) ;; *) [ "$code" = 16 ] || [ "$code" = 17 ] && code=0 ;; esac ;;
esac
exit "$code"
T
    chmod +x "$1"
}
fake_taskloom "$mv_stage/bin/taskloom"
fake_taskloom "$mv_dest/bin/taskloom"
# `answer SIDE CASE`: SIDE's taskloom gives the real answer of CASE.
answer() { cp "$answers/$2.txt" "$1/bin/says"; cp "$answers/$2.code" "$1/bin/code"; }
export TASKLOOM_HOME=$old_home   # the caller's stale one: never what the move sees
for side in "$mv_stage" "$mv_dest"; do : > "$side/bin/log"; answer "$side" nothing; done

# Nothing left to move (the real answer, exit 16): not pending.
"$install" pending "$mv_stage" "$mv_dest" "$old_home" "$new_home" && fail "pending, with nothing to move"
grep -q -- "args: manage migrate home --from $old_home --format text --detailed-exitcode --dry-run" "$mv_stage/bin/log" || fail "pending did not preview the move with --detailed-exitcode: $(cat "$mv_stage/bin/log")"
grep -qx "TASKLOOM_HOME=$new_home" "$mv_stage/bin/log" || fail "the move saw the caller's TASKLOOM_HOME"
[ ! -s "$mv_dest/bin/log" ] || fail "the installed taskloom was asked while a staged one was there"
# A move waiting (the real answer, exit 17): pending. A refusal: pending.
answer "$mv_stage" would-move
"$install" pending "$mv_stage" "$mv_dest" "$old_home" "$new_home" || fail "not pending, with a list to move"
answer "$mv_stage" refused
"$install" pending "$mv_stage" "$mv_dest" "$old_home" "$new_home" || fail "not pending, with a list refused"
# Nothing staged: the installed program is asked.
rm "$mv_stage/bin/taskloom"
answer "$mv_dest" would-move
"$install" pending "$mv_stage" "$mv_dest" "$old_home" "$new_home" || fail "the installed taskloom was not asked"
fake_taskloom "$mv_stage/bin/taskloom"; : > "$mv_stage/bin/log"; answer "$mv_stage" nothing
# No taskloom at all, and no older projects directory: nothing to move.
"$install" pending "$tmp/no-stage" "$tmp/no-dest" "$old_home" "$new_home" && fail "pending, with no taskloom"
"$install" pending "$mv_stage" "$mv_dest" "$tmp/no-older" "$new_home" && fail "pending, with no older projects directory"

# `move` with a refusal: the program's WHOLE answer is shown, whatever its
# words, and nothing says the move was a preview.
: > "$mv_stage/bin/log"; answer "$mv_stage" refused
rc=0; out=$("$install" move "$mv_stage" "$mv_dest" "$old_home" "$new_home" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "a refused list exited $rc: $out"
while IFS= read -r line; do
    case "$out" in *"$line"*) ;; *) fail "the refusal hid a line of the program's answer ($line): $out" ;; esac
done < "$answers/refused.txt"
case "$out" in *"FAIL taskloom install:"*"nothing was changed"*"run just install again"*) ;; *) fail "a refusal: $out" ;; esac
grep -q -- '--dry-run' "$mv_stage/bin/log" && fail "move was a preview"
# A taskloom with no such move (its real usage answer, the pin's own program
# while an older one is installed): install it from its own checkout, not "run again".
answer "$mv_stage" usage
rc=0; out=$("$install" move "$mv_stage" "$mv_dest" "$old_home" "$new_home" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "a program without the move exited $rc: $out"
case "$out" in *"install taskloom from its own checkout first: \`just install\` there, then run this again"*) ;; *) fail "a program without the move: $out" ;; esac
# A move that stopped half way (a full disk): the advice is to run again.
printf 'taskloom: cannot write /x: No space left on device\n' > "$mv_stage/bin/says"; echo 1 > "$mv_stage/bin/code"
rc=0; out=$("$install" move "$mv_stage" "$mv_dest" "$old_home" "$new_home" 2>&1) || rc=$?
[ "$rc" = 1 ] || fail "a half-way failure exited $rc: $out"
case "$out" in *"second run finishes"*"No space left"*) ;; *) fail "a half-way failure: $out" ;; esac
case "$out" in *repin*) fail "a half-way failure was put down to the program: $out" ;; esac

# `move`, nothing staged: the installed program runs it, and runs it again.
: > "$mv_dest/bin/log"; answer "$mv_dest" moved
out=$("$install" move "$tmp/no-stage" "$mv_dest" "$old_home" "$new_home" 2>&1) || fail "the move failed: $out"
grep -q -- "args: manage migrate home --from $old_home --format text$" "$mv_dest/bin/log" || fail "the move was a preview or had other arguments: $(cat "$mv_dest/bin/log")"
grep -qx "TASKLOOM_HOME=$new_home" "$mv_dest/bin/log" || fail "the move saw the caller's TASKLOOM_HOME"
case "$out" in "ok   moved taskloom's lists"*) ;; *) fail "the move said: $out" ;; esac
"$install" move "$tmp/no-stage" "$mv_dest" "$old_home" "$new_home" > /dev/null || fail "the move run again failed"
# No older projects directory (a machine that never had one): goes through.
: > "$mv_dest/bin/log"
out=$("$install" move "$tmp/no-stage" "$mv_dest" "$tmp/no-older" "$new_home" 2>&1) || fail "an install with no ~/.ctxloom/projects failed: $out"
[ ! -s "$mv_dest/bin/log" ] || fail "taskloom was run with nothing to move from"

# Against the real program, when one that has the move is there (TASKLOOM_PROGRAM,
# else `taskloom` on PATH): a throwaway home, two lists, one in use. The refusal
# shows the program's own words and changes nothing; the move done, a preview
# says nothing is left and the install's `pending` agrees.
real=${TASKLOOM_PROGRAM:-$(command -v taskloom || true)}
if [ -n "$real" ] && "$real" manage migrate home --help > /dev/null 2>&1; then
    rh=$tmp/real; mkdir -p "$rh/work" "$rh/older"; git init -q "$rh/work"
    rt() { (cd "$rh/work" && env -i PATH=/usr/bin:/bin HOME="$rh/home" TASKLOOM_HOME="$1" "$real" "${@:2}"); }
    rt "$rh/older" tasks add one --format json > /dev/null
    rt "$rh/older" tasks add two --project bold-heron --format json > /dev/null
    mkdir -p "$rh/stage/bin"; ln -s "$real" "$rh/stage/bin/taskloom"
    "$install" pending "$rh/stage" "$tmp/none" "$rh/older" "$rh/newer" || fail "the real program: a move waiting was not seen"
    flock "$rh/older/projects/bold-heron/state.db.lock" sleep 20 & holder=$!
    sleep 1
    rc=0; out=$(TASKLOOM_HOME= "$install" move "$rh/stage" "$tmp/none" "$rh/older" "$rh/newer" 2>&1) || rc=$?
    pkill -P "$holder" 2> /dev/null || true; kill "$holder" 2> /dev/null || true; wait "$holder" 2> /dev/null || true
    [ "$rc" = 1 ] || fail "the real program: a list in use exited $rc: $out"
    case "$out" in *"bold-heron"*"nothing was changed"*) ;; *) fail "the real program's refusal was hidden: $out" ;; esac
    [ ! -e "$rh/newer" ] || fail "the real program changed something on a refusal"
    "$install" move "$rh/stage" "$tmp/none" "$rh/older" "$rh/newer" > /dev/null || fail "the real program's move failed"
    "$install" pending "$rh/stage" "$tmp/none" "$rh/older" "$rh/newer" && fail "the real program: a move done is still waiting"
    "$install" move "$rh/stage" "$tmp/none" "$rh/older" "$rh/newer" > /dev/null || fail "the real program's move, run again, failed"
else
    echo "skip taskloom-install.selftest: no taskloom with \`manage migrate home\` (set TASKLOOM_PROGRAM): the real program was not run"
fi

echo "ok   taskloom-install.selftest"
