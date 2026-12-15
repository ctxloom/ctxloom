#!/usr/bin/env bash
# gates/tree-stamp.sh and the three hooks that read it (push-check, test-commit,
# merge-check),
# on a fixture repository whose `cargo` is a fake that fails every call, so a
# hook that runs its tests FAILS (cargo-nextest "is not installed") and one
# that trusts a stamp passes without ever calling it:
#   - a stamp recorded for a tree is found for that tree and says so
#     (`ok   push-check (tree <id> passed closeout-ratchet at <time>)`);
#   - a tree that differs by one byte is not found: push-check and test-commit
#     run their tests (and fail on the fake cargo);
#   - nothing is recorded for a working tree that is not its index, for red,
#     for a run with no test gate, or for a tree the index no longer holds;
#   - a stamp is never believed when it is missing, unreadable, of another
#     tree, old, red, without a test gate, or of another format;
#   - a staged tree is found by test-commit as a pushed commit's is: the one
#     tree the landing gate judged before it committed;
#   - a stamp recorded in a linked worktree (where closeout-ratchet runs) is found
#     from every other checkout of the repository (where the push runs).
# No environment variable or flag reaches the check: the stamp is the file.
set -euo pipefail
while IFS= read -r v; do unset "$v"; done < <(git rev-parse --local-env-vars)
here=$(cd "$(dirname "$0")" && pwd)
gates_dir=$(dirname "${GATES_JUST:-$here/../gates/gates.just}")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL tree-stamp.selftest: $*" >&2; exit 1; }
export TESTS_LOCK_FILE=$tmp/workspace-tests.lock GATES_STAGED_CACHE=$tmp/cache
unset GATES_TESTS_LOCK_HELD

fx=$tmp/fx
mkdir -p "$fx/gates" "$tmp/bin"
cp "$gates_dir"/*.sh "$gates_dir"/gates.just "$fx/gates/"
cat > "$fx/justfile" <<'J'
TOP := `git rev-parse --show-toplevel`
import 'gates/gates.just'
staged_tree := "../.{name}.staged"
feature_rules := ""
test_feature_rules := ""
features_prepare := ""
red_judge := ""
staged_tests_filter := ""
mutation_families := ""
mutation_thresholds := "crates=90"
mutants_memory_max := "16G"
mutants_swap_max := "2G"
tests_memory_max := "none"
tests_swap_max := "0"
workspace_wide := "Cargo.toml"
J
printf '#!/bin/sh\nexit 1\n' > "$tmp/bin/cargo"
chmod +x "$tmp/bin/cargo"
export PATH="$tmp/bin:$PATH"
stamp=$fx/gates/tree-stamp.sh
g() { git -C "$fx" -c user.name=t -c user.email=t@t "$@"; }
g init -q -b main
printf 'target/\n' > "$fx/.gitignore"
printf 'one\n' > "$fx/f"
g add -A
g commit -qm base --no-verify
tree=$(g rev-parse 'HEAD^{tree}')
file=$(g rev-parse --absolute-git-dir)/ctxloom-passed-trees/$tree

# Nothing is believed with no stamp.
rc=0; "$stamp" check "$fx" "$tree" > "$tmp/out" || rc=$?
[ "$rc" -ne 0 ] && [ ! -s "$tmp/out" ] || fail "a tree with no stamp was believed"

# Nothing is recorded for a bad record.
rc=0; "$stamp" record "$fx" "$tree" closeout-ratchet 1 build test > /dev/null 2>&1 || rc=$?
[ "$rc" -ne 0 ] && [ ! -e "$file" ] || fail "a tree with red was recorded"
rc=0; "$stamp" record "$fx" "$tree" closeout-ratchet 0 build lint > /dev/null 2>&1 || rc=$?
[ "$rc" -ne 0 ] && [ ! -e "$file" ] || fail "a run with no test gate was recorded"
rc=0; "$stamp" record "$fx" "$(printf '%040d' 1)" closeout-ratchet 0 build test > /dev/null 2>&1 || rc=$?
[ "$rc" -ne 0 ] || fail "a tree the index does not hold was recorded"
printf 'two\n' > "$fx/f"
rc=0; "$stamp" record "$fx" "$tree" closeout-ratchet 0 build test > /dev/null 2>&1 || rc=$?
[ "$rc" -ne 0 ] && [ ! -e "$file" ] || fail "a working tree that is not its index was recorded"
printf 'one\n' > "$fx/f"
printf 'x\n' > "$fx/untracked"
rc=0; "$stamp" record "$fx" "$tree" closeout-ratchet 0 build test > /dev/null 2>&1 || rc=$?
[ "$rc" -ne 0 ] && [ ! -e "$file" ] || fail "a working tree with an untracked file was recorded"
rm "$fx/untracked"

# A clean tree that passed is recorded, found, and said by push-check.
"$stamp" record "$fx" "$tree" closeout-ratchet 0 build lint test > /dev/null || fail "a passed tree was not recorded"
out=$("$stamp" check "$fx" "$tree") || fail "a recorded tree was not found"
grep -q "^tree $tree passed closeout-ratchet at 20" <<< "$out" || fail "check line: $out"
push() { (cd "$fx" && printf 'refs/heads/main %s refs/heads/main %s\n' "$1" "$(printf '%040d' 0)" \
    | just --justfile "$fx/justfile" push-check origin 2>&1); }
head=$(g rev-parse HEAD)
out=$(push "$head") || fail "push-check refused a passed tree: $out"
grep -q "^ok   push-check (tree $tree passed closeout-ratchet at 20" <<< "$out" || fail "push-check line: $out"

# The same content in another commit (a rebuilt squash) is the same tree.
g commit -q --allow-empty -m same --no-verify
out=$(push "$(g rev-parse HEAD)") || fail "push-check refused a commit of a passed tree: $out"
grep -q "^ok   push-check (tree $tree passed" <<< "$out" || fail "same-tree line: $out"

# A tree differing by one byte runs the tests (the fake cargo fails them).
printf 'onf\n' > "$fx/f"
g commit -qam byte --no-verify
rc=0; out=$(push "$(g rev-parse HEAD)") || rc=$?
[ "$rc" -ne 0 ] || fail "push-check passed a tree no gate judged: $out"
! grep -q 'passed closeout-ratchet' <<< "$out" || fail "a tree one byte off was stamped: $out"
grep -q 'FAIL push-check' <<< "$out" || fail "push-check did not run its tests: $out"

# A stamp is never believed when it is not whole.
tree2=$(g rev-parse 'HEAD^{tree}')
file2=$(g rev-parse --absolute-git-dir)/ctxloom-passed-trees/$tree2
now=$(date +%s)
write() { printf '%s\n' "$@" > "$file2"; }
believed() { "$stamp" check "$fx" "$tree2" > /dev/null 2>&1; }
write "ctxloom-passed-tree 1" "tree $tree2" "source closeout-ratchet" "red 0" "gates build test" "at $now"
believed || fail "a whole stamp was not believed"
write "ctxloom-passed-tree 1" "tree $tree" "source closeout-ratchet" "red 0" "gates build test" "at $now"
! believed || fail "a stamp naming another tree was believed"
write "ctxloom-passed-tree 1" "tree $tree2" "source closeout-ratchet" "red 2" "gates build test" "at $now"
! believed || fail "a stamp with red was believed"
write "ctxloom-passed-tree 1" "tree $tree2" "source closeout-ratchet" "red 0" "gates build lint" "at $now"
! believed || fail "a stamp with no test gate was believed"
write "ctxloom-passed-tree 1" "tree $tree2" "source closeout-ratchet" "red 0" "gates build test" "at $((now - 200000))"
! believed || fail "an old stamp was believed"
write "ctxloom-passed-tree 1" "tree $tree2" "source closeout-ratchet" "red 0" "gates build test" "at $((now + 99999))"
! believed || fail "a stamp from the future was believed"
write "ctxloom-passed-tree 2" "tree $tree2" "source closeout-ratchet" "red 0" "gates build test" "at $now"
! believed || fail "a stamp of another format was believed"
write "ctxloom-passed-tree 1" "tree $tree2" "source closeout-ratchet" "gates build test" "at $now"
! believed || fail "a stamp with no red line was believed"
: > "$file2"
! believed || fail "an empty stamp was believed"
chmod 000 "$file2"
if [ "$(id -u)" -ne 0 ]; then ! believed || fail "an unreadable stamp was believed"; fi
rm -f "$file2"
mkdir "$file2"
! believed || fail "a directory was believed as a stamp"
rmdir "$file2"
# No variable reaches the check.
out=$(TREE_STAMP_MAX_AGE=999999999 SKIP=1 push "$(g rev-parse HEAD)") && fail "an environment variable skipped the tests: $out"

# merge-check (post-merge, a fast-forward of the default branch) trusts the
# tree the landing gate judged, and runs its tests for any other.
g update-ref ORIG_HEAD HEAD~1
merge_gate() { (cd "$fx" && just --justfile "$fx/justfile" merge-check 2>&1); }
rc=0; out=$(merge_gate) || rc=$?
[ "$rc" -ne 0 ] || fail "merge-check passed a tree no gate judged: $out"
grep -q 'FAIL merge-check' <<< "$out" || fail "merge-check did not run its tests: $out"
"$stamp" record "$fx" "$tree2" closeout-ratchet 0 build lint test > /dev/null || fail "the fast-forwarded tree was not recorded"
out=$(merge_gate) || fail "merge-check refused a tree that passed the landing gate: $out"
grep -q "^ok   merge-check (tree $tree2 passed closeout-ratchet at 20" <<< "$out" || fail "merge-check line: $out"
rm -f "$(g rev-parse --absolute-git-dir)/ctxloom-passed-trees/$tree2"

# test-commit trusts the staged tree the landing gate judged, and no other.
printf 'staged\n' > "$fx/f"
g add f
staged=$(g write-tree)
commit_gate() { (cd "$fx" && just --justfile "$fx/justfile" test-commit 2>&1); }
rc=0; out=$(commit_gate) || rc=$?
[ "$rc" -ne 0 ] || fail "test-commit passed a staged tree no gate judged: $out"
"$stamp" record "$fx" "$staged" closeout-ratchet 0 build lint test > /dev/null || fail "a clean staged tree was not recorded"
out=$(commit_gate) || fail "test-commit refused a staged tree that passed: $out"
grep -q "^ok   test-commit (tree $staged passed closeout-ratchet at 20" <<< "$out" || fail "test-commit line: $out"
printf 'staged!\n' > "$fx/f"
g add f
rc=0; out=$(commit_gate) || rc=$?
[ "$rc" -ne 0 ] || fail "test-commit passed a staged tree one byte off: $out"
# A stamp is the repository's, not one checkout's: recorded in a linked
# worktree, it is found from the main checkout.
wt=$tmp/wt
g worktree add -q -b landing "$wt"
printf 'landed\n' > "$wt/g"
git -C "$wt" -c user.name=t -c user.email=t@t add g
git -C "$wt" -c user.name=t -c user.email=t@t commit -qm landed --no-verify
wtree=$(git -C "$wt" rev-parse 'HEAD^{tree}')
"$stamp" record "$wt" "$wtree" closeout-ratchet 0 build lint test > /dev/null || fail "a clean worktree's tree was not recorded"
"$stamp" check "$fx" "$wtree" > /dev/null || fail "a stamp recorded in a linked worktree is not found from the main checkout"
echo "ok   tree-stamp.selftest"
