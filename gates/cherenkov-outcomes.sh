#!/usr/bin/env bash
# Turn Cherenkov's JSON event streams (`cherenkov run --format json`) into the
# cargo-mutants-shaped output `_mutants-verdict` judges, so one verdict (one
# threshold rule, one failure extract) serves both tools:
#
#     gates/cherenkov-outcomes.sh <allowed-files> <out> <events.jsonl>...
#
# <allowed-files> lists, one a line, the files the run was scoped to with `-f`.
# Writes <out>/mutants.out/{outcomes.json,missed.txt,timeout.txt,caught.txt,
# unviable.txt,unsupported.txt}. Verdicts map as: killed -> CaughtMutant,
# timeout -> Timeout (counted killed), survived, not-called and not-reached ->
# MissedMutant (no test reached or noticed it), unviable and unsupported ->
# Unviable (counted neither way; unsupported ones are also listed in
# unsupported.txt so a run that could not judge them says so). `total_mutants`
# is the mutants PLANNED, so a mutant planned and never decided is "found but
# not tested", which the verdict fails.
#
# Exit 0 when the streams are well formed and every mutant is inside the
# allowed set; 5 when a mutant is in a file OUTSIDE it (listed in
# <out>/outside.txt: Cherenkov must never judge, or touch, a file the push did
# not change); 6 when a mutant's verdict is `error` or one this script does not
# know (listed in <out>/errors.txt).
set -euo pipefail
[ $# -ge 3 ] || { echo "usage: cherenkov-outcomes.sh <allowed-files> <out> <events.jsonl>..." >&2; exit 2; }
allowed=$1 out=$2
shift 2
mo=$out/mutants.out
mkdir -p "$mo"
: > "$out/errors.txt"
: > "$out/outside.txt"
# A stream that is no JSON, or a conversion that fails, is exit 6, never read as
# a scope finding (jq's own exit 5 is not this script's 5).
jq -s --rawfile allowed "$allowed" '
  def name: "\(.file):\(.line):\(.column): \(.function): \(.description) [\(.verdict)]";
  def summary: {killed: "CaughtMutant", timeout: "Timeout", survived: "MissedMutant",
                "not-called": "MissedMutant", "not-reached": "MissedMutant",
                unviable: "Unviable", unsupported: "Unviable"}[.verdict];
  ($allowed | split("\n") | map(select(. != ""))) as $ok
  | [.[] | select(.event == "mutant.planned")] as $planned
  | [.[] | select(.event == "mutant.decided")] as $decided
  | {
      total_mutants: ($planned | map(.id) | unique | length),
      outcomes: [$decided[] | select(summary != null) | {scenario: {Mutant: {file: .file, name: name}}, summary: summary}],
      outside: [$decided[] | select(.file as $f | $ok | index($f) | not) | .file] | unique,
      errors: [$decided[] | select(summary == null) | name],
      lists: {
        missed: [$decided[] | select(summary == "MissedMutant") | name],
        timeout: [$decided[] | select(.verdict == "timeout") | name],
        caught: [$decided[] | select(.verdict == "killed") | name],
        unviable: [$decided[] | select(.verdict == "unviable") | name],
        unsupported: [$decided[] | select(.verdict == "unsupported") | name]
      }
    }' "$@" > "$out/converted.json" || { echo "the event streams did not convert (jq failed)" > "$out/errors.txt"; exit 6; }
jq '{total_mutants, outcomes}' "$out/converted.json" > "$mo/outcomes.json"
for list in missed timeout caught unviable unsupported; do
    jq -r ".lists.$list[]" "$out/converted.json" > "$mo/$list.txt"
done
jq -r '.outside[]' "$out/converted.json" > "$out/outside.txt"
jq -r '.errors[]' "$out/converted.json" > "$out/errors.txt"
[ ! -s "$out/outside.txt" ] || exit 5
[ ! -s "$out/errors.txt" ] || exit 6
exit 0
