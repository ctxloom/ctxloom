#!/usr/bin/env bash
# Self-test of cli-output-docs.sh against fixture trees: the freshness gate
# of docs/cli-output.md.
#
# The contract:
#   cli-output-docs.sh generate [root]   rewrites the GENERATED block of
#       root/docs/cli-output.md (creating the file, with an empty hand-written
#       part, when there is none) and leaves everything outside the block alone.
#       The block runs from the line `<!-- generated:begin -->` to the line
#       `<!-- generated:end -->`, markers included.
#   cli-output-docs.sh check [root]      exits 0 when the file holds exactly the
#       block `generate` would write, 1 when it is missing, has no block, or its
#       block is stale (the code changed since, or the block was edited by
#       hand). The hand-written part is not judged.
# The block holds the type catalogue: each `<prog>.cli.v1.<Name>` named by a
# `schema!(... = "<type>")` declaration under root/crates, with the declaring
# source file. (The per-verb lists share the block; their derivation is the
# implementer's, so no case here pins them.)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
gen="$here/cli-output-docs.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fail() { echo "selftest FAIL: $1" >&2; exit 1; }
expect() { # code, label, args...
  local want=$1 label=$2 got=0
  shift 2
  "$@" >/dev/null 2>&1 || got=$?
  [ "$got" = "$want" ] || fail "$label (exit $got, wanted $want)"
}

tree() { # name -> a fixture repository with one declared type
  local d="$work/$1"
  mkdir -p "$d/crates/a/src" "$d/docs"
  cat > "$d/crates/a/src/lib.rs" <<'RS'
ctxloom_presentation::schema!(
    /// `thing`'s value.
    ThingDoc = "ctxloom.cli.v1.Thing"
);
RS
  echo "$d"
}

# A repository with no page is stale.
d=$(tree missing)
expect 1 "a missing docs/cli-output.md is stale" "$gen" check "$d"

# Generating writes the page, and the page is then fresh.
d=$(tree fresh)
expect 0 "generate succeeds" "$gen" generate "$d"
[ -f "$d/docs/cli-output.md" ] || fail "generate wrote no docs/cli-output.md"
grep -q 'ctxloom.cli.v1.Thing' "$d/docs/cli-output.md" || fail "the catalogue lacks ctxloom.cli.v1.Thing"
grep -q '<!-- generated:begin -->' "$d/docs/cli-output.md" || fail "no begin marker"
grep -q '<!-- generated:end -->' "$d/docs/cli-output.md" || fail "no end marker"
expect 0 "a freshly generated file is fresh" "$gen" check "$d"

# Generating twice changes nothing.
cp "$d/docs/cli-output.md" "$work/once.md"
expect 0 "generate again" "$gen" generate "$d"
cmp -s "$work/once.md" "$d/docs/cli-output.md" || fail "generate is not idempotent"

# The code gains a type: the page is stale until regenerated.
cat >> "$d/crates/a/src/lib.rs" <<'RS'
ctxloom_presentation::schema!(
    /// `other`'s value.
    OtherDoc = "ctxloom.cli.v1.Other"
);
RS
expect 1 "a type added to the code makes the page stale" "$gen" check "$d"
expect 0 "regenerate" "$gen" generate "$d"
grep -q 'ctxloom.cli.v1.Other' "$d/docs/cli-output.md" || fail "the new type is not in the catalogue"
expect 0 "fresh again after regenerating" "$gen" check "$d"

# A type removed from the code goes stale too, and leaves the catalogue.
sed -i '/OtherDoc/d' "$d/crates/a/src/lib.rs"
expect 1 "a type removed from the code makes the page stale" "$gen" check "$d"
expect 0 "regenerate after removal" "$gen" generate "$d"
if grep -q 'ctxloom.cli.v1.Other' "$d/docs/cli-output.md"; then fail "a removed type stays in the catalogue"; fi

# A hand edit inside the generated block is stale.
sed -i 's/ctxloom.cli.v1.Thing/ctxloom.cli.v1.Edited/' "$d/docs/cli-output.md"
expect 1 "an edit inside the generated block is stale" "$gen" check "$d"
expect 0 "regenerate over the edit" "$gen" generate "$d"
expect 0 "fresh after regenerating over the edit" "$gen" check "$d"

# The hand-written part outside the block is kept by generate and not judged
# by check.
{
  echo '# The CLI JSON contract'
  echo 'Hand-written prose.'
  cat "$d/docs/cli-output.md"
  echo 'More prose after the block.'
} > "$work/page.md"
cp "$work/page.md" "$d/docs/cli-output.md"
expect 0 "prose outside the block is not judged" "$gen" check "$d"
expect 0 "generate with prose around the block" "$gen" generate "$d"
grep -q '^Hand-written prose\.$' "$d/docs/cli-output.md" || fail "generate lost the prose before the block"
grep -q '^More prose after the block\.$' "$d/docs/cli-output.md" || fail "generate lost the prose after the block"

# A page with no block is stale.
printf '# The CLI JSON contract\nHand-written only.\n' > "$d/docs/cli-output.md"
expect 1 "a page without the generated block is stale" "$gen" check "$d"

echo "ok   cli-output-docs selftest"
