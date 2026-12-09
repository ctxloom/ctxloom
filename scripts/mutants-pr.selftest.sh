#!/usr/bin/env bash
# Self-test of the PR mutation gate (`just mutants-pr <base>`), which mutates
# ONLY the lines a branch changes against its base and fails on any survivor
# among them. Three links, each held where a gate that ignored a hunk would
# pass:
#   1. scripts/mutants-pr-scope.sh turns `git diff -U0 base...HEAD` into one
#      FILE:FIRST-LAST place per hunk (a pure deletion, a test file and a
#      non-Rust file are none), and the files of those places;
#   2. `_cherenkov-judge`, given the places, hands Cherenkov one `--at` per
#      place of each file, to the plan guard too, and still refuses a mutant
#      decided outside the changed files (exit 5);
#   3. `_mutants-pr-verdict` fails on one survivor, and on a run that found
#      mutants and judged none, and passes a run that killed them all.
set -euo pipefail
while IFS= read -r v; do unset "$v"; done < <(git rev-parse --local-env-vars)
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL mutants-pr.selftest: $*" >&2; exit 1; }

# 1. The scope of a diff.
r=$tmp/r
git init -q "$r"
g() { git -C "$r" -c user.name=t -c user.email=t@t "$@"; }
mkdir -p "$r/src"
seq 1 30 | sed 's/^/l/' > "$r/src/a.rs"
seq 1 10 | sed 's/^/l/' > "$r/src/gone.rs"
seq 1 10 | sed 's/^/l/' > "$r/src/shrink.rs"
seq 1 10 | sed 's/^/l/' > "$r/src/a.test.rs"
seq 1 10 | sed 's/^/l/' > "$r/notes.md"
g add -A; g commit -qm base
base=$(g rev-parse HEAD)
g checkout -q -b topic
# a.rs: lines 3 changed, 10-11 added after line 9, line 25 appended-in-place.
sed -i -e '3s/.*/changed3/' -e '9a added10\nadded11' -e 's/^l23$/changed25/' "$r/src/a.rs"
git -C "$r" rm -q src/gone.rs
sed -i '4,5d' "$r/src/shrink.rs"
echo changed >> "$r/src/a.test.rs"; echo changed >> "$r/notes.md"
echo "fn n() {}" > "$r/src/new.rs"
g add -A; g commit -qm topic
scope() { (cd "$r" && "$here/mutants-pr-scope.sh" "$1" "$tmp/files" "$tmp/at"); }
scope "$base" > /dev/null || fail "the scope script failed on a plain diff"
want=$(printf '%s\n' src/a.rs:3-3 src/a.rs:10-11 src/a.rs:25-25 src/new.rs:1-1)
[ "$(cat "$tmp/at")" = "$want" ] || fail "places (one per hunk, none for deletions, tests or non-Rust):
$(cat "$tmp/at")"
[ "$(cat "$tmp/files")" = "$(printf '%s\n' src/a.rs src/new.rs)" ] || fail "files: $(cat "$tmp/files")"
# The base is the merge-base: a commit on the base after the fork is not the branch's.
g checkout -q -b other "$base"; echo x >> "$r/src/shrink.rs"; g commit -qam moved; g checkout -q topic
scope other > /dev/null; [ "$(cat "$tmp/at")" = "$want" ] || fail "the base's own commits leaked into the scope: $(cat "$tmp/at")"
scope nosuchref > /dev/null 2>&1 && fail "an unknown base passed" || true

# 2. The judge: one --at per place, to the run and to the plan guard.
stub=$tmp/bin
mkdir -p "$stub"
cat > "$stub/cherenkov" <<'S'
#!/usr/bin/env bash
case "$1" in
    --version) echo "cherenkov stub"; exit 0 ;;
    plan) echo "$*" >> "$STUB_REC.plan"; echo "$STUB_FILE:1:1: replace f with ()"; exit 0 ;;
    run)
        echo "$*" >> "$STUB_REC.run"
        for spec in $STUB_MUTANTS; do
            file=${spec%%:*} verdict=${spec#*:}
            jq -nc --arg f "$file" '{event:"mutant.planned",id:"m",file:$f,line:1,column:1,function:"f",description:"d"}'
            jq -nc --arg f "$file" --arg v "$verdict" '{event:"mutant.decided",id:"m",file:$f,line:1,column:1,function:"f",description:"d",verdict:$v}'
        done ;;
esac
S
chmod +x "$stub/cherenkov"
F=crates/root/bin/ctxloom/src/main.rs
printf '%s\n' "$F" > "$tmp/jfiles"
printf '%s\n' "$F:3-3" "$F:11-12" "other/not-a-changed-file.rs:1-1" > "$tmp/jat"
judge() { # mutants -> rc; out in $tmp/out
    rm -f "$tmp"/rec.*
    PATH="$stub:$PATH" STUB_REC=$tmp/rec STUB_FILE=$F STUB_MUTANTS="$1" MUTANTS_MEMORY_MAX=none \
        just --justfile "$top/justfile" _cherenkov-judge mutants-pr "$tmp/jfiles" "$tmp/out" no "$tmp/jat" > "$tmp/said" 2>&1
}
rc=0; judge "$F:killed" || rc=$?
[ "$rc" = 0 ] || fail "a scoped run exited $rc: $(cat "$tmp/said")"
for call in run plan; do
    for place in "$F:3-3" "$F:11-12"; do
        grep -q -- "--at $place" "$tmp/rec.$call" || fail "cherenkov $call was not given --at $place: $(cat "$tmp/rec.$call")"
    done
    ! grep -q 'other/not-a-changed-file' "$tmp/rec.$call" || fail "cherenkov $call was given a place of a file not in the run"
    grep -q -- "-f $F" "$tmp/rec.$call" || fail "cherenkov $call lost its -f: $(cat "$tmp/rec.$call")"
done
# Without places the run is the file-scoped one it always was.
rm -f "$tmp"/rec.*
PATH="$stub:$PATH" STUB_REC=$tmp/rec STUB_FILE=$F STUB_MUTANTS="$F:killed" MUTANTS_MEMORY_MAX=none \
    just --justfile "$top/justfile" _cherenkov-judge mutants-pr "$tmp/jfiles" "$tmp/out" no > "$tmp/said" 2>&1 || fail "an unscoped run failed: $(cat "$tmp/said")"
! grep -q -- '--at' "$tmp/rec.run" || fail "an unscoped run was given --at"
# The scope guard still holds: a mutant decided outside the changed files fails.
rc=0; judge "$F:killed crates/other/x.rs:killed" || rc=$?
[ "$rc" = 5 ] || fail "a mutant outside the changed files exited $rc, not 5: $(cat "$tmp/said")"

# 3. The verdict: any survivor fails; every kill passes; judging nothing fails.
verdict() { # specs... -> rc
    local d=$tmp/v; rm -rf "$d"; mkdir -p "$d"
    printf '%s\n' "$F" > "$tmp/vfiles"
    local n=0 spec; : > "$tmp/v.jsonl"
    for spec in "$@"; do
        n=$((n + 1))
        jq -nc --arg v "${spec#*:}" --arg f "${spec%%:*}" --arg id "m$n" '{event:"mutant.planned",id:$id,file:$f,line:1,column:1,function:"f",description:"d"}' >> "$tmp/v.jsonl"
        jq -nc --arg v "${spec#*:}" --arg f "${spec%%:*}" --arg id "m$n" '{event:"mutant.decided",id:$id,file:$f,line:1,column:1,function:"f",description:"d",verdict:$v}' >> "$tmp/v.jsonl"
    done
    "$top/gates/cherenkov-outcomes.sh" "$tmp/vfiles" "$d" "$tmp/v.jsonl"
    vrc=0; just --justfile "$top/justfile" _mutants-pr-verdict "$d" 0 > "$tmp/vsaid" 2>&1 || vrc=$?
}
verdict "$F:killed" "$F:killed" "$F:timeout"; [ "$vrc" = 0 ] || fail "all killed failed: $(cat "$tmp/vsaid")"
verdict "$F:killed" "$F:survived"; [ "$vrc" = 1 ] || fail "one survivor passed ($vrc): $(cat "$tmp/vsaid")"
grep -q '1 surviving mutant' "$tmp/v/verdict.txt" || fail "verdict.txt does not say the survivor: $(cat "$tmp/v/verdict.txt")"
verdict "$F:killed" "$F:not-reached"; [ "$vrc" = 1 ] || fail "an unreached mutant passed"
verdict "$F:unviable" "$F:unviable"; [ "$vrc" = 1 ] || fail "a run that judged nothing passed"
verdict "$F:killed" "$F:unviable"; [ "$vrc" = 0 ] || fail "an unviable one beside a kill failed: $(cat "$tmp/vsaid")"
mkdir -p "$tmp/v0"; vrc=0; just --justfile "$top/justfile" _mutants-pr-verdict "$tmp/v0" 4 > "$tmp/vsaid" 2>&1 || vrc=$?
[ "$vrc" = 4 ] || fail "a red baseline exited $vrc, not 4"
vrc=0; just --justfile "$top/justfile" _mutants-pr-verdict "$tmp/v0" 0 > "$tmp/vsaid" 2>&1 || vrc=$?
[ "$vrc" = 0 ] || fail "a diff with no mutants failed: $(cat "$tmp/vsaid")"
echo "ok   mutants-pr.selftest"
