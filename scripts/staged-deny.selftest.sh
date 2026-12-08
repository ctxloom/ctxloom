#!/usr/bin/env bash
# The pre-commit dependency check judges the STAGED Cargo.lock, never the
# working tree's. cargo-local-pins leaves the working lock patched to local
# checkouts (a patched git dependency appears as a path source, which
# cargo-deny's `sources` check does not see) while `repin --stage` puts the
# UNPATCHED lock in the index; a check that read the working tree would pass a
# commit whose real lock it refuses.
#
# The fixture: the committed lock is clean, the STAGED lock adds a git source
# deny.toml does not allow, and the WORKING lock is the patched one (the same
# package as a path source). The command run is the one gates/lefthook.yml
# declares for `deps`, so renaming the recipe cannot let the hook slip back to
# the working tree. cargo is a stand-in on PATH that judges the Cargo.lock
# beside the --manifest-path it is given, by cargo-deny's rule for git sources
# (a `git+` source whose repository deny.toml's allow-git does not list is
# refused); the real cargo-deny needs the network.
# The gates are gates/gates.just (or $GATES_JUST), the hook file
# gates/lefthook.yml (or $GATES_LEFTHOOK).
set -euo pipefail
while IFS= read -r v; do unset "$v"; done < <(git rev-parse --local-env-vars)
here=$(cd "$(dirname "$0")" && pwd)
gates=${GATES_JUST:-$here/../gates/gates.just}
hooks=${GATES_LEFTHOOK:-$here/../gates/lefthook.yml}
tmp=$(mktemp -d)
export GATES_STAGED_CACHE=$tmp/cache
export TESTS_LOCK_FILE=$tmp/workspace-tests.lock
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL staged-deny.selftest: $*" >&2; exit 1; }

deps_run=$(python3 -I -c '
import sys, yaml
print(yaml.safe_load(open(sys.argv[1]))["pre-commit"]["commands"]["deps"]["run"])' "$hooks")
[ -n "$deps_run" ] || fail "$hooks has no pre-commit deps command"

fx=$tmp/fx
mkdir -p "$fx/gates" "$tmp/bin"
cp "$gates" "$fx/gates/gates.just"
for f in drop-worktree jobserver memory-cap tests-lock account-cache red-sanity; do
    cp "$(dirname "$gates")/$f.sh" "$fx/gates/$f.sh"
done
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
cat > "$tmp/bin/cargo" <<'S'
#!/usr/bin/env bash
# Stand-in for `cargo deny --manifest-path M check`: judges M's sibling lock.
set -euo pipefail
[ "${1:-}" = deny ] || { echo "stub cargo: only deny" >&2; exit 2; }
manifest=
while [ $# -gt 0 ]; do
    [ "$1" = --manifest-path ] && manifest=$2
    shift
done
root=$(dirname "$manifest")
echo "judged $root/Cargo.lock" >> "$STUB_LOG"
rc=0
while IFS= read -r url; do
    grep -qF "\"$url\"" "$root/deny.toml" \
        || { echo "error[source-not-allowed]: $url is not in allow-git" >&2; rc=1; }
done < <(grep -oE '^source = "git\+[^?#"]+' "$root/Cargo.lock" | sed 's/^source = "git+//')
exit "$rc"
S
chmod +x "$tmp/bin/cargo"
export STUB_LOG=$tmp/judged.log
: > "$STUB_LOG"
PATH=$tmp/bin:$PATH

printf 'target/\n.cargo/\n' > "$fx/.gitignore"
printf '[package]\nname = "fx"\nversion = "0.1.0"\n' > "$fx/Cargo.toml"
printf '[sources]\nallow-git = []\n' > "$fx/deny.toml"
printf 'version = 4\n\n[[package]]\nname = "fx"\nversion = "0.1.0"\n' > "$fx/Cargo.lock"
git -C "$fx" init -q -b main
git -C "$fx" add -A
git -C "$fx" -c user.email=t@e -c user.name=t commit -q -m init

# Staged: a git dependency deny.toml does not allow. Working tree: the lock a
# local-pins patch leaves, the same package as a path source.
printf '\n[[package]]\nname = "dep"\nversion = "0.1.0"\nsource = "git+https://example.invalid/unlisted/dep?rev=abc#abc"\n' >> "$fx/Cargo.lock"
git -C "$fx" add Cargo.lock
printf 'version = 4\n\n[[package]]\nname = "fx"\nversion = "0.1.0"\n\n[[package]]\nname = "dep"\nversion = "0.1.0"\n' > "$fx/Cargo.lock"

rc=0
(cd "$fx" && sh -c "$deps_run" > "$tmp/out" 2>&1) || rc=$?
[ "$rc" -ne 0 ] || fail "the pre-commit deps check ($deps_run) passed a staged lock with an unlisted git source, because it judged the working tree's patched lock; it judged: $(cat "$STUB_LOG")"
grep -q 'source-not-allowed' "$tmp/out" \
    || fail "the deps check failed, but not for the staged lock's source: $(cat "$tmp/out")"

# The other half: a staged lock that is clean passes, whatever the working lock.
git -C "$fx" checkout -q HEAD -- Cargo.lock
printf 'version = 4\n\n[[package]]\nname = "fx"\nversion = "0.1.0"\n\n[[package]]\nname = "dep"\nversion = "0.1.0"\nsource = "git+https://example.invalid/unlisted/dep?rev=abc#abc"\n' > "$fx/Cargo.lock"
(cd "$fx" && sh -c "$deps_run" > "$tmp/out" 2>&1) \
    || fail "the deps check refused a clean staged lock because the working lock is not: $(cat "$tmp/out")"

# The arch step reads Cargo.toml through cargo metadata, so it too runs in the
# staged tree: the recipe lefthook.yml names for it goes through `_staged-tree`.
arch_run=$(python3 -I -c '
import sys, yaml
print(yaml.safe_load(open(sys.argv[1]))["pre-commit"]["commands"]["arch"]["run"])' "$here/../lefthook.yml")
arch_recipe=${arch_run#just }
just --justfile "$here/../justfile" --show "$arch_recipe" | grep -q '_staged-tree' \
    || fail "the pre-commit arch step ($arch_run) does not run in the staged tree"

echo "ok   staged-deny.selftest"
