#!/usr/bin/env bash
# Self-test of the apparent-secret rules in .gitleaks.toml. A string that
# LOOKS like a vendor credential is refused whatever its length or entropy,
# because a reader, a scanner or a push-protection filter cannot tell a fake
# from a leak. Each vendor prefix is flagged by its own `apparent-*` rule; a
# line ending in `gitleaks:allow` passes; prose that merely names a prefix
# passes.
#
# The tokens are assembled here from two halves so that this file does not
# itself look like a credential to the whole-tree scan.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# The config's `[extend] path` resolves from the directory gitleaks runs in.
cd "$here/.."
config="$here/../.gitleaks.toml"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if ! command -v gitleaks >/dev/null 2>&1; then
  echo "selftest FAIL: gitleaks is not on PATH" >&2
  exit 1
fi

# scan <name> <line>: print the rule ids gitleaks reports for a one-line file.
scan() {
  local d="$work/$1" report="$work/$1.json"
  mkdir -p "$d"
  printf '%s\n' "$2" > "$d/f.txt"
  gitleaks dir --no-banner --no-color --redact --exit-code 0 \
    --config "$config" --report-format json --report-path "$report" "$d" >/dev/null 2>&1
  { grep -o '"RuleID": *"[^"]*"' "$report" || true; } | sed 's/.*: *"//; s/"$//' | sort -u
}
expect_rule() { # name, rule id, line
  if ! scan "$1" "$3" | grep -qx "$2"; then
    echo "selftest FAIL: $1: rule $2 did not fire" >&2
    exit 1
  fi
}
expect_clean() { # name, line
  local got
  got=$(scan "$1" "$2")
  if [ -n "$got" ]; then
    echo "selftest FAIL: $1: flagged by $(echo "$got" | tr '\n' ' ')" >&2
    exit 1
  fi
}

expect_rule anthropic-oauth apparent-anthropic-key "t = \"sk${A:--}ant-oat01-fixture\""
expect_rule anthropic-api apparent-anthropic-key "t = \"sk${A:--}ant-api03-fixture-not-real\""
expect_rule openai apparent-openai-key "t = \"sk${A:--}planted-value\""
expect_rule openai-project apparent-openai-key "t = \"sk${A:--}proj-Zx9Qw3Lm7Rt2\""
expect_rule github-pat apparent-github-token "t = \"ghp${A:-_}sekrit0123456789\""
expect_rule github-oauth apparent-github-token "t = \"gho${A:-_}sekrit0123456789\""
expect_rule github-server apparent-github-token "t = \"ghs${A:-_}sekrit0123456789\""
expect_rule github-fine apparent-github-token "t = \"github${A:-_}pat_fixturefixture\""
expect_rule aws apparent-aws-access-key "t = \"AK${A:-I}AFIXTUREFIXTURE\""
expect_rule aws-temp apparent-aws-access-key "t = \"AS${A:-I}AFIXTUREFIXTURE\""
expect_rule google apparent-google-api-key "t = \"AI${A:-z}afixturefixture\""
expect_rule slack-bot apparent-slack-token "t = \"xo${A:-x}b-fixture-not-real\""
expect_rule slack-user apparent-slack-token "t = \"xo${A:-x}p-fixture-not-real\""
expect_rule private-key apparent-private-key "-----BEGIN PRI${A:-V}ATE KEY-----"
expect_rule private-key-rsa apparent-private-key "-----BEGIN RSA PRI${A:-V}ATE KEY-----"

expect_clean allowed "t = \"sk${A:--}ant-oat01-fixture\" # gitleaks:allow"
expect_clean prose "the sk${A:--}ant- prefix, the ghp${A:-_} prefix and AKI${A:-A} keys"
# The shared rule (rust-support templates/gitleaks-apparent.toml) wants 8+
# characters after sk-ant-: a shorter tail is no key.
expect_clean anthropic-short "t = \"sk${A:--}ant-secret\""
expect_clean words "a risk-free task-based disk-backed ASIAN market"

# Pre-push range: the commits reachable from the pushed sha and from no ref of
# the remote. A token already on the remote is not rescanned; one in an unpushed
# commit is refused.
r="$work/range"
mkdir -p "$r/remote.git" "$r/clone"
git -C "$r/remote.git" init -q --bare
git -C "$r/clone" init -q
git -C "$r/clone" config user.email t@example.invalid
git -C "$r/clone" config user.name t
git -C "$r/clone" remote add origin "$r/remote.git"
printf "old = \"sk${A:--}ant-oat01-already-pushed\"\n" > "$r/clone/a.txt"
git -C "$r/clone" add a.txt && git -C "$r/clone" commit -q -m old
git -C "$r/clone" push -q origin HEAD:refs/heads/main
git -C "$r/clone" fetch -q origin
push_scan() { # exit code of a scan over what a push of HEAD to origin would send
  gitleaks git --no-banner --no-color --redact --config "$config" \
    --log-opts "$(git -C "$r/clone" rev-parse HEAD) --not --remotes=origin" "$r/clone" >/dev/null 2>&1
}
if ! push_scan; then echo "selftest FAIL: a token already on the remote was rescanned" >&2; exit 1; fi
printf "new = \"sk${A:--}ant-oat01-unpushed\"\n" > "$r/clone/b.txt"
git -C "$r/clone" add b.txt && git -C "$r/clone" commit -q -m new
if push_scan; then echo "selftest FAIL: a token in an unpushed commit was not refused" >&2; exit 1; fi

# Baseline: `just secrets-scan <repo>` passes a repository whose only findings
# are in its baseline, and still fails on a NEW apparent secret.
b="$work/baseline"
mkdir -p "$b"
git -C "$b" init -q
git -C "$b" config user.email t@example.invalid
git -C "$b" config user.name t
printf "old = \"sk${A:--}ant-oat01-reviewed-fake\"\n" > "$b/a.txt"
git -C "$b" add a.txt && git -C "$b" commit -q -m old
gitleaks git --no-banner --no-color --redact --exit-code 0 --config "$config" \
  --report-format json --report-path "$b/.gitleaks-baseline.json" "$b" >/dev/null 2>&1
git -C "$b" rm -q --cached a.txt && rm "$b/a.txt"
git -C "$b" add .gitleaks-baseline.json && git -C "$b" commit -q -m baseline
scan_repo() { GATE_LOG_DIR="$work/logs" just --justfile "$here/../justfile" secrets-scan "$b" >/dev/null 2>&1; }
if ! scan_repo; then echo "selftest FAIL: a baselined finding failed the scan" >&2; exit 1; fi
printf "new = \"sk${A:--}ant-oat01-unreviewed\"\n" > "$b/b.txt"
git -C "$b" add b.txt && git -C "$b" commit -q -m new
if scan_repo; then echo "selftest FAIL: a new apparent secret passed a baselined repository" >&2; exit 1; fi
echo "ok   secrets-rules selftest"
