# Pre-commit gates for ctxloom's cargo workspace. Each gate prints one line
# on a pass and, on a failure, the extract worth reading plus its full log in
# target/logs/<gate>.log.
#
# Red tests are allowed on a branch and kept out of the default branch: a
# commit off it may carry failing tests (`test-commit`),
# and the pre-merge-commit, pre-push and post-merge hooks (`test-commit`,
# `push-check`, `merge-check`) keep them from reaching it. Every other gate
# refuses on every branch.
#
# The repository's justfile imports this file:
#
#     import 'gates/gates.just'
#
# and its lefthook.yml extends lefthook.yml here. The justfile defines these
# variables, which parameterize every recipe below (none is optional; "" means
# none):
#
#   mutation_families    "<family>=<crate>,<crate> ..." the crates that have a
#                        Cherenkov run (and config, .cargo/mutants.<family>.toml)
#                        of their own; the crates of none are the default's,
#                        .cargo/mutants.toml. "" when every crate shares one.
#   mutation_thresholds  "<path>=<percent> ..." kill-rate thresholds by path
#                        prefix; a mutant is judged by the longest prefix its
#                        file is under, and one under none fails the gate.
#   workspace_wide       bash globs (`*` crossing `/`) of staged paths outside
#                        any crate that test the whole workspace.
#   staged_tree          where `_staged-tree` puts its throwaway worktree,
#                        relative to the checkout; `{name}` is replaced by the
#                        checkout directory's name. Inside target/ unless a
#                        relative path dependency needs the same depth.
#   feature_rules        "<package>=<feature> ...": a feature turned on whenever
#                        that package is tested. Never in the mutation run:
#                        `mutants-staged` refuses a non-empty one (a crate
#                        turns its own features on for its tests through a
#                        dev-dependency on itself).
#   test_feature_rules   "<package>=<package>/<feature> ...": as
#                        `feature_rules`, a feature turned on whenever that
#                        package is tested by the test gates (`_tests`), but
#                        never in the mutation run, which refuses only
#                        `feature_rules`: for a feature no dev-dependency can
#                        turn on, as one a host's build cannot have (it may
#                        be `if os() == ...`). Name it by its package, as
#                        cargo takes it under --workspace too. A test that
#                        needs it, in a run without it, is to be ignored
#                        (nextest's SKIP), never passed unrun.
#   features_prepare     a recipe of the justfile's, run before the tests
#                        whenever a feature rule turns a feature on.
#   red_judge            a recipe of the justfile's that `test-commit` asks,
#                        with the tests' exit code, before it lets red tests be
#                        committed off the default branch; its failure refuses
#                        the commit. It runs in the checkout, the staged index
#                        and target/logs/test-staged.log in place. "" lets
#                        every red commit through (whatever went red).
#   staged_tests_filter  a program, relative to the checkout, that narrows
#                        `test-staged`: given the staged paths, one per line
#                        on stdin, in the staged tree, it prints a nextest
#                        filterset (nothing: no narrowing) that the run of
#                        the selected crates, or of the workspace, is held
#                        to (`_tests --filter=<set>`). "" runs every test of
#                        what is selected. `test` and the landing gates are
#                        never narrowed.
#   mutants_memory_max   the mutation run's memory cap (systemd's MemoryMax:
#                        `16G`, ...), or `none` to run it uncapped, said in
#                        its log (gates/memory-cap.sh).
#   mutants_swap_max     its swap cap (systemd's MemorySwapMax).
#   tests_memory_max     the test gates' memory cap (`_tests`: `test`,
#                        `test-staged`, and every caller of `_tests`), or
#                        `none` to run them uncapped, said in their log.
#   tests_swap_max       its swap cap.
#
# and this recipe, which the hooks call: `lint` (clippy, through `_run`).
#
# Needs bash, git, jq, flock, setsid, ps and pkill (util-linux, procps; with
# no flock the whole-workspace test lock alone is skipped, and said, so that
# `test` runs on macOS and Windows),
# systemd-run and journalctl with a reachable systemd user manager (the
# mutation run's and the test gates' memory caps), cargo-nextest, cargo-deny, cherenkov (with gdb 14 or later), gitleaks and lefthook. A missing
# tool fails its gate; nothing skips.

# With forward slashes: on Windows just gives `D:\a\...`, whose backslashes
# a bash recipe would read as escapes (the logs then landed nowhere findable).
gates_root := replace(justfile_directory(), '\', '/')

# Every recipe's MAKEFLAGS, so each cargo, nextest and Cherenkov run claims
# its job tokens from the machine's jobserver, steve, when /dev/steve is
# there and writable; a caller's own jobserver is kept, and with no steve the
# caller's MAKEFLAGS is passed as it is (gates/jobserver.sh says how). One
# place: an exported variable reaches every recipe and what it runs.
export MAKEFLAGS := shell('sh "$1"', gates_root / 'gates/jobserver.sh')

# What a recipe's processes see as MAKEFLAGS (scripts/jobserver.selftest.sh).
[private]
_jobserver-env:
    @printf '%s\n' "${MAKEFLAGS-}"

# Gate output is terse, because it lands in agents' context windows. Every
# gate runs through `_run`: a pass prints one line,
#     ok   <gate> (<scope>) <duration>
# and a failure prints
#     FAIL <gate>: <summary> (full log: target/logs/<gate>.log)
# then only the extract that matters, taken from the tool's own terse or
# structured output (nextest's failure output, cargo's short messages,
# rustfmt's file list, mutants.out). The full output is always in the log, and
# the exit code is the tool's. VERBOSE=1 runs each tool with its full output,
# shown as well as logged.

# Format the Rust: this workspace's crates only (`_members`), never a path
# dependency outside it, which `cargo fmt --all` would also format.
[group('format')]
[doc("Format the workspace's Rust (this workspace only)")]
fmt:
    #!/usr/bin/env bash
    set -euo pipefail
    mapfile -t packages < <(just --justfile '{{gates_root}}/justfile' _members)
    cargo fmt --manifest-path '{{gates_root}}/Cargo.toml' "${packages[@]}"

# Check the Rust is formatted, changing nothing: CI's check, scoped like
# `fmt`. Lists the files rustfmt would change (`-l`); VERBOSE=1 shows the
# diffs.
[no-exit-message]
[group('format')]
[doc("Check formatting, changing nothing (VERBOSE=1 shows diffs)")]
fmt-check:
    #!/usr/bin/env bash
    set -euo pipefail
    mapfile -t packages < <(just --justfile '{{gates_root}}/justfile' _members)
    terse=(-l)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    exec just --justfile '{{gates_root}}/justfile' _run fmt-check workspace fmt \
        cargo fmt --manifest-path '{{gates_root}}/Cargo.toml' "${packages[@]}" -- --check "${terse[@]}"

# This workspace's packages, as `--package <name>` arguments, one per line.
_members:
    @cargo metadata --format-version 1 --no-deps --offline --manifest-path '{{gates_root}}/Cargo.toml' \
        | jq -r '.packages[] | "--package\n\(.name)"'

# Format the staged Rust files: lefthook's pre-commit step, given the staged
# `*.rs` paths. What is formatted is each file's STAGED content, written back
# to the index (its mode kept), so the commit is formatted whatever the
# working tree holds. A file with no unstaged change gets the same content in
# its working copy. A partially staged file's working copy is left exactly as
# it was, and named: rewriting it would move its unstaged hunks, because
# lefthook (1.13.6) sets them aside as a context-free patch and re-applies it
# by line number after the hook. While the hook runs, lefthook has reset such
# a file to its staged content, so it is recognized by that patch
# (.git/info/lefthook-unstaged.patch) as well as by an unstaged diff.
[positional-arguments]
[no-exit-message]
[private]
[group('hook')]
[doc("pre-commit: format the staged Rust in the index")]
fmt-staged +files:
    #!/usr/bin/env bash
    set -euo pipefail
    logs=${GATE_LOG_DIR:-{{gates_root}}/target/logs}
    just --justfile '{{gates_root}}/justfile' _run fmt-staged "$# staged files" fmt-staged \
        just --justfile '{{gates_root}}/justfile' _fmt-files "$@"
    grep '^partially staged: ' "$logs/fmt-staged.log" || true

# Each file is formatted alone, read from stdin, so rustfmt does not follow
# its `mod` declarations into files that were not staged; the edition is that
# of the package owning the file.
[positional-arguments]
[no-exit-message]
_fmt-files +files:
    #!/usr/bin/env bash
    set -euo pipefail
    root='{{gates_root}}'
    cd "$root"
    declare -A edition_of=()
    # The second workspace's packages too, when a checkout has one (next/).
    manifests=("$root/Cargo.toml")
    [ ! -f "$root/next/Cargo.toml" ] || manifests+=("$root/next/Cargo.toml")
    for manifest in "${manifests[@]}"; do
        while IFS=$'\t' read -r dir edition; do edition_of[$dir]=$edition; done < <(cargo metadata --format-version 1 \
            --no-deps --offline --manifest-path "$manifest" | jq -r --arg root "$root/" \
            '.packages[] | "\(.manifest_path | ltrimstr($root) | rtrimstr("/Cargo.toml"))\t\(.edition)"')
    done
    lefthook_patch=$(git rev-parse --path-format=absolute --git-path info/lefthook-unstaged.patch)
    scratch=$(mktemp)
    trap 'rm -f "$scratch"' EXIT
    rc=0
    for file in "$@"; do
        read -r mode blob _ < <(git ls-files --stage -- "$file") || true
        case "${mode:-}" in
            100644|100755) ;;
            *) continue ;;
        esac
        owner=
        for dir in "${!edition_of[@]}"; do
            if [[ $file == "$dir"/* && ${#dir} -gt ${#owner} ]]; then owner=$dir; fi
        done
        if [ -z "$owner" ]; then
            echo "$file: no package of this workspace owns it, so its edition is unknown"
            rc=1
            continue
        fi
        if ! git cat-file blob "$blob" | rustfmt --edition "${edition_of[$owner]}" --emit stdout > "$scratch"; then
            echo "$file: rustfmt failed (above)"
            rc=1
            continue
        fi
        formatted=$(git hash-object -w --stdin < "$scratch")
        [ "$formatted" = "$blob" ] && continue
        partial=
        if ! git diff --quiet -- "$file" \
            || { [ -s "$lefthook_patch" ] && grep -qxF "diff --git a/$file b/$file" "$lefthook_patch"; }; then
            partial=1
        fi
        git update-index --cacheinfo "$mode,$formatted,$file"
        if [ -n "$partial" ]; then
            echo "partially staged: $file is committed formatted; its working copy is left as it was"
        else
            cat "$scratch" > "$file"
            echo "reformatted $file"
        fi
    done
    exit "$rc"

# Dependency policy: licenses, sources, bans and RustSec advisories (the
# repository's deny.toml). Fetches the advisory database, so it needs the
# network. The inclusion graphs are hidden (VERBOSE=1 shows them). bans'
# duplicate-version warnings do not fail the gate; they stay in the log.
[no-exit-message]
[group('check')]
[doc("cargo-deny: licenses, sources, bans, advisories")]
lint-deps:
    #!/usr/bin/env bash
    set -euo pipefail
    terse=(--hide-inclusion-graph)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    exec just --justfile '{{gates_root}}/justfile' _run lint-deps workspace deny \
        cargo deny --color never --manifest-path '{{gates_root}}/Cargo.toml' check "${terse[@]}"

# lint-deps over the STAGED tree (`_staged-tree`): lefthook's pre-commit `deps`
# step. The working tree's Cargo.lock is not what a commit holds: cargo
# local-pins leaves it patched to local checkouts (a git dependency appears as
# a path source, which deny's `sources` check passes) while the index holds the
# unpatched lock, and the throwaway tree has no gitignored .cargo/config.toml
# to patch it with.
[no-exit-message]
[private]
[group('hook')]
[doc("pre-commit: cargo-deny over the staged tree")]
lint-deps-staged:
    @just --justfile '{{gates_root}}/justfile' _staged-tree lint-deps

# Scan the STAGED changes for secrets: lefthook's pre-commit step. Rules and
# allowlists are the repository's .gitleaks.toml; output is redacted. A missing
# binary fails rather than skipping: a scan that passes by not running looked
# at nothing.
[no-exit-message]
[private]
[group('hook')]
[doc("pre-commit: gitleaks over the staged changes")]
secrets-scan-staged:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v gitleaks >/dev/null 2>&1; then
        echo "FAIL secrets-scan-staged: gitleaks is not on PATH; the secret scan cannot pass by not running." >&2
        exit 1
    fi
    # The config's `[extend] path` resolves from here.
    cd '{{gates_root}}'
    exec just --justfile '{{gates_root}}/justfile' _run secrets-scan-staged staged secrets \
        gitleaks git --pre-commit --staged --redact --verbose --no-banner --no-color \
        --config '{{gates_root}}/.gitleaks.toml' '{{gates_root}}'

# The repository's own .gitleaks.toml when it has one, else this one: a
# repository without a config still gets the apparent-secret rules.
[group('hook')]
[doc("gitleaks over a repository's whole history and working tree (default: this one)")]
secrets-scan repo='':
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v gitleaks >/dev/null 2>&1; then
        echo "FAIL secrets-scan: gitleaks is not on PATH; the secret scan cannot pass by not running." >&2
        exit 1
    fi
    repo=$(cd '{{ if repo == "" { gates_root } else { repo } }}' && pwd)
    config='{{gates_root}}/.gitleaks.toml'
    [ ! -f "$repo/.gitleaks.toml" ] || config="$repo/.gitleaks.toml"
    [ -d "$repo/.git" ] || [ -f "$repo/.git" ] || { echo "FAIL secrets-scan: $repo is not a git repository" >&2; exit 1; }
    # The repository's .gitleaks-baseline.json, when it has one, is the
    # findings already reviewed: only a NEW finding fails. It holds reviewed
    # fake fixtures only, and is never regenerated over a finding nobody has
    # reviewed: regenerating it would make a real secret the baseline.
    baseline=()
    [ ! -f "$repo/.gitleaks-baseline.json" ] || baseline=(--baseline-path "$repo/.gitleaks-baseline.json")
    cd "$(dirname "$config")"
    exec just --justfile '{{gates_root}}/justfile' _run secrets-scan "$(basename "$repo")" secrets \
        sh -c 'config=$1 repo=$2; shift 2; gitleaks git --redact --verbose --no-banner --no-color --config "$config" "$@" "$repo" && gitleaks dir --redact --verbose --no-banner --no-color --config "$config" "$@" "$repo"' \
        sh "$config" "$repo" ${baseline[@]+"${baseline[@]}"}

# pre-push: gitleaks over the commits being pushed (git's pushed refs on
# stdin, `<local ref> <local sha> <remote ref> <remote sha>`, lefthook's
# `{1}` the remote's name): every commit reachable from a pushed sha and from
# no ref of that remote. A secret in a commit made without the hook, or before
# a rule existed, still cannot leave the machine. A deletion pushes nothing.
[group('hook')]
[doc("pre-push: gitleaks over the commits being pushed")]
[positional-arguments]
secrets-scan-push remote *lefthook:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v gitleaks >/dev/null 2>&1; then
        echo "FAIL secrets-scan-push: gitleaks is not on PATH; the secret scan cannot pass by not running." >&2
        exit 1
    fi
    remote=$1
    shas=()
    while read -r _ local_sha _ _; do
        [ -n "${local_sha:-}" ] || continue
        [ "${local_sha//0/}" = "" ] && continue
        shas+=("$local_sha")
    done
    if [ "${#shas[@]}" -eq 0 ]; then
        echo "ok   secrets-scan-push (nothing pushed)"
        exit 0
    fi
    cd '{{gates_root}}'
    exec just --justfile '{{gates_root}}/justfile' _run secrets-scan-push pushed secrets \
        gitleaks git --redact --verbose --no-banner --no-color \
        --config '{{gates_root}}/.gitleaks.toml' \
        --log-opts "${shas[*]} --not --remotes=$remote" '{{gates_root}}'

# Refuse a commit message that carries an attribution trailer (owner ruling
# 170): a line that is a `Co-Authored-By:` trailer, in any case, anywhere in
# the message (the subject and body included, not only the trailer block),
# leading space and a space before the colon allowed. Prose that only names
# the words is not a trailer. What follows git's scissors line (`commit -v`'s
# diff) is not the message, and is not judged. lefthook's commit-msg step,
# given the message file.
[no-exit-message]
[private]
[group('hook')]
[doc("commit-msg: refuse an attribution trailer")]
commit-msg-check msgfile:
    @just --justfile '{{gates_root}}/justfile' _run commit-msg message trailers \
        just --justfile '{{gates_root}}/justfile' _no-trailers '{{msgfile}}'

# The judge of `commit-msg-check`: silent on a pass; on a failure, the summary
# line, then each offending line by its number; exit 1.
[no-exit-message]
[private]
[positional-arguments]
_no-trailers msgfile:
    #!/usr/bin/env bash
    set -euo pipefail
    found=$(awk '
        /^. -+ >8 -+$/ { exit }
        tolower($0) ~ /^[ \t]*co-authored-by[ \t]*:/ { printf "line %d: %s\n", NR, $0 }
    ' "$1")
    if [ -n "$found" ]; then
        echo "the message carries an attribution trailer (ruling 170: no attribution trailers); remove it and commit again"
        echo "$found"
        exit 1
    fi

# The commit-msg judge prints its own summary line, then a line per finding.
[positional-arguments]
_extract-trailers log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    cat "$1"

# Every test in the workspace, by cargo-nextest (`_tests`), every feature of
# `feature_rules` on, under the machine-wide test lock (`_test-workspace`).
[no-exit-message]
[group('check')]
[doc("Every test in the workspace (nextest)")]
test: (_require-nextest "test")
    @just --justfile '{{gates_root}}/justfile' _test-workspace test workspace

# Test what the commit changes: lefthook's pre-commit step. Runs the OWN
# tests of every crate with a staged change, and no dependent's (owner ruling
# of 2026-11-13, fast hooks: a library's change does not run the binary's
# acceptance suite; the landing gate, `closeout-ratchet`, runs every test).
# `scope` `dependents` adds the workspace crates depending on them, as
# `test-commit` asks on the default branch, where no red may be committed. A
# staged workspace-wide file (`workspace_wide`), or crate source no crate
# owns, tests the whole workspace. It judges the STAGED tree, built by
# `_staged-tree`, so unstaged edits cannot pass or fail it.
[no-exit-message]
[private]
[group('hook')]
[doc("Tests of the crates the staged change touches (with `dependents`, theirs too)")]
test-staged scope="own": (_require-nextest "test-staged")
    #!/usr/bin/env bash
    set -euo pipefail
    root='{{gates_root}}'
    scope='{{scope}}'
    case "$scope" in
        own|dependents) ;;
        *) echo "FAIL test-staged: scope is own or dependents, not $scope" >&2; exit 2 ;;
    esac
    read -ra wide <<< "{{workspace_wide}}"
    mapfile -t dirs < <(cargo metadata --format-version 1 --no-deps --offline --manifest-path "$root/Cargo.toml" \
        | jq -r --arg root "$root/" '.packages[] | .manifest_path | ltrimstr($root) | rtrimstr("/Cargo.toml")')
    while IFS= read -r -d '' path; do
        [[ $path == *.rs || $path == */Cargo.toml ]] && exec just --justfile "$root/justfile" _staged-tree _test-affected "$scope"
        for dir in "${dirs[@]}"; do
            [[ $path == "$dir"/* ]] && exec just --justfile "$root/justfile" _staged-tree _test-affected "$scope"
        done
        for pattern in "${wide[@]}"; do
            [[ $path == $pattern ]] && exec just --justfile "$root/justfile" _staged-tree _test-affected "$scope"
        done
    done < <(git -C "$root" diff --cached --name-only --no-renames -z HEAD)
    echo "ok   test-staged (nothing to test: no staged change is in a crate or a workspace-wide file)"

# The pre-commit clippy: the repository's own `lint`, run over the STAGED
# tree (owner ruling 2026-11-18, night), in the throwaway worktree that
# `_staged-tree` makes for `test-staged`, with its target dir
# (the shared staged target), so an unstaged edit can neither pass nor fail it, and
# a staged change to `lint` is run by the `lint` it stages.
[no-exit-message]
[private]
[group('hook')]
[doc("pre-commit clippy: the repository's lint over the staged tree")]
lint-staged:
    @just --justfile '{{gates_root}}/justfile' _staged-tree lint

# The tests of a commit: lefthook's pre-commit `tests` step, and its
# pre-merge-commit one. `test-staged` (off the default branch the changed
# crates' own tests; on it, and wherever the branch cannot be told, their
# dependents' too), under the red-on-branches rule: red
# tests (`_tests`' 100, a failing test, or 120, a failing doc test) are
# committed on any branch but the default one (`_red-allowed`), with a
# warning that the branch cannot merge until they pass, and refused on the
# default branch. Red tests are a step on the way and belong on a branch;
# `push-check` and `merge-check` keep them out of the default branch. Being
# off it is not enough when the justfile gives a `red_judge`: the judge says
# whether these red tests are ones the commit may carry (red it added, not
# green it broke), and its refusal refuses the commit; a fast-forward of the
# default branch to a green tip runs no hook, so a red commit the judge would
# refuse would otherwise reach the default branch's history. Any
# other failure (the tests do not build, a tool is missing) is refused on
# every branch, as every other gate's is. There is no way to skip it.
[no-exit-message]
[private]
[group('hook')]
[doc("pre-commit: test-staged; red tests allowed off the default branch")]
test-commit:
    #!/usr/bin/env bash
    set -euo pipefail
    # The staged tree already passed the landing gate's whole workspace run
    # (gates/tree-stamp.sh, recorded by closeout-ratchet before the commit): the
    # same content is not tested twice. Any other tree tests as ever.
    if stamp=$('{{gates_root}}/gates/tree-stamp.sh' check '{{gates_root}}' "$(git -C '{{gates_root}}' write-tree 2>/dev/null)" 2>/dev/null); then
        echo "ok   test-commit ($stamp)"
        exit 0
    fi
    rc=0 allowed=0
    where=$(just --justfile '{{gates_root}}/justfile' _red-allowed) || allowed=$?
    if [ "$allowed" -eq 0 ]; then
        just --justfile '{{gates_root}}/justfile' test-staged || rc=$?
    else
        just --justfile '{{gates_root}}/justfile' test-staged dependents || rc=$?
    fi
    case "$rc" in
        0) exit 0 ;;
        100|120) ;;
        *) exit "$rc" ;;
    esac
    if [ "$allowed" -eq 0 ]; then
        IFS=$'\t' read -r branch default <<< "$where"
        if [ -n "{{red_judge}}" ] && ! just --justfile '{{gates_root}}/justfile' {{red_judge}} "$rc"; then
            echo "FAIL tests: red tests cannot be committed: red_judge refused them, though $branch is off" \
                "the default branch (full log: target/logs/test-staged.log)" >&2
            exit "$rc"
        fi
        echo "RED  tests: red tests committed on $branch, which is allowed off the default branch;" \
            "$branch cannot merge into $default (or be pushed to it) until they pass"
        exit 0
    fi
    echo "FAIL tests: red tests cannot be committed here: $where. Commit them on a branch." >&2
    exit "$rc"

# Inside the staged tree: map the staged paths to crates through cargo
# metadata, close over workspace dependents when `scope` is `dependents`, and
# test them.
[no-exit-message]
_test-affected scope:
    #!/usr/bin/env bash
    set -euo pipefail
    root='{{gates_root}}'
    read -ra wide <<< "{{workspace_wide}}"
    meta=$(cargo metadata --format-version 1 --no-deps --offline --manifest-path "$root/Cargo.toml")
    declare -A dir_of=() selected=()
    while IFS=$'\t' read -r name dir; do dir_of[$name]=$dir; done < <(jq -r --arg root "$root/" \
        '.packages[] | "\(.name)\t\(.manifest_path | ltrimstr($root) | rtrimstr("/Cargo.toml"))"' <<< "$meta")
    whole=
    while IFS= read -r -d '' path; do
        for pattern in "${wide[@]}"; do [[ $path == $pattern ]] && whole="$path"; done
        owner= owner_dir=
        for name in "${!dir_of[@]}"; do
            dir=${dir_of[$name]}
            if [[ $path == "$dir"/* && ${#dir} -gt ${#owner_dir} ]]; then owner=$name owner_dir=$dir; fi
        done
        if [ -n "$owner" ]; then
            selected[$owner]=1
        elif [[ $path == *.rs || $path == */Cargo.toml ]]; then
            # Rust source no current crate owns: a crate moved or removed.
            whole="$path"
        fi
    done < <(git diff --cached --name-only --no-renames -z HEAD)
    # The narrowing `staged_tests_filter` gives, of the staged paths.
    narrow=() narrowed=
    if [ -n '{{staged_tests_filter}}' ]; then
        expr=$(git diff --cached --name-only --no-renames HEAD | "$root/{{staged_tests_filter}}") \
            || { echo "FAIL test-staged: {{staged_tests_filter}} did not say what to run" >&2; exit 121; }
        if [ -n "$expr" ]; then narrow=("--filter=$expr") narrowed="; narrowed by {{staged_tests_filter}}"; fi
    fi
    if [ -n "$whole" ]; then
        exec just --justfile "$root/justfile" _test-workspace test-staged "workspace: $whole is staged$narrowed" \
            ${narrow[@]+"${narrow[@]}"}
    fi
    if [ "${#selected[@]}" -eq 0 ]; then
        echo "ok   test-staged (nothing to test: the staged change is in no crate's sources or manifest)"
        exit 0
    fi
    changed=$(printf '%s ' "${!selected[@]}")
    changed=$(printf '%s\n' $changed | sort | tr '\n' ' ')
    if [ '{{scope}}' != dependents ]; then
        mapfile -t packages < <(printf '%s\n' "${!selected[@]}" | sort)
        exec just --justfile "$root/justfile" _run test-staged "changed: ${changed% }$narrowed" tests \
            just --justfile "$root/justfile" _tests-checked ${narrow[@]+"${narrow[@]}"} "${packages[@]}"
    fi
    # Dependents, transitively: every workspace crate depending (normal, dev or
    # build) on a selected one is selected too, until nothing changes.
    mapfile -t edges < <(jq -r '[.packages[].name] as $ws | .packages[] as $p
        | $p.dependencies[] | select(.path != null and (.name as $n | any($ws[]; . == $n)))
        | "\(.name)\t\($p.name)"' <<< "$meta")
    grew=1
    while [ -n "$grew" ]; do
        grew=
        for edge in "${edges[@]}"; do
            IFS=$'\t' read -r dep dependent <<< "$edge"
            if [ -n "${selected[$dep]:-}" ] && [ -z "${selected[$dependent]:-}" ]; then
                selected[$dependent]=1
                grew=1
            fi
        done
    done
    mapfile -t packages < <(printf '%s\n' "${!selected[@]}" | sort)
    exec just --justfile "$root/justfile" _run test-staged "changed: ${changed% }; with dependents: ${packages[*]}$narrowed" tests \
        just --justfile "$root/justfile" _tests-checked ${narrow[@]+"${narrow[@]}"} "${packages[@]}"

# The test run of `test` and `test-staged`: cargo-nextest over the packages
# named (or --workspace), held to the filterset of a leading
# `--filter=<set>` when one is given (`test-staged`'s, from
# `staged_tests_filter`; doc tests are not narrowed), each test in its own process, without stopping at
# the first failure; then the doc tests of those with a library, which nextest
# cannot run, once the rest pass. `feature_rules` and `test_feature_rules`
# turn on the features of the packages selected (all of them for
# --workspace), after `features_prepare`.
# The tests are built first by cargo, whose short messages nextest has no
# form of. Its exit is its own, never nextest's passed through (nextest's
# codes, https://docs.rs/nextest-metadata/latest/nextest_metadata/enum.NextestExitCode.html,
# give 102 to "cargo metadata failed", 105 to a failed setup script):
#   0    every test passed;
#   100  a test failed (nextest's TEST_RUN_FAILED);
#   101  the tests did not build (cargo's, or nextest's BUILD_FAILED);
#   120  a doc test failed (once every other test passed);
#   121  nextest failed some other way (any other code, a signal included),
#        named in the log on a line `nextest exited <code>`.
# (`test-staged` runs `_tests-checked`, which adds 122, gates/red-sanity.sh's
# refusal of red tests that are an environment's failure.)
# 100 and 120 are red tests, which `test-commit` allows off the default
# branch; 101 and 121 are not. Its self-test is scripts/tests-exit.selftest.sh.
# NEXTEST_PROFILE, when set, is the nextest profile (nextest reads it itself;
# said here so the run's log names it): CI's `ci-platform` narrows the run by
# its `default-filter` (.config/nextest.toml).
#
# The whole run, build and tests, is under the test gates' memory cap
# (gates/memory-cap.sh, owner ruling of 2026-11-16: a systemd user scope,
# MemoryMax=`tests_memory_max`, MemorySwapMax=`tests_swap_max`,
# OOMPolicy=continue), so a test that grows without bound is killed by the
# cap's OOM killer alone: nextest reports that test failed (100) and runs
# the rest, and the machine keeps its memory. The log ends with the scope's
# memory peak. With no user bus to reach the run FAILS before anything is
# built (121, the cap's FAIL line and its fix said); `tests_memory_max`
# `none` (TESTS_MEMORY_MAX=none) opts out, said in the log. Any exit of the
# capped run outside the codes above (the cap not taking) is 121 too.
#
# A whole-workspace run (`--workspace`) runs under the machine-wide test lock
# (gates/tests-lock.sh: one flock per user, so two agents' workspace runs on
# one machine never overlap; a waiter says so once), taken after the cap is
# had and around the capped run. Its callers through `_test-workspace`
# already hold it, and inside their run it is not taken again. A run of
# named packages takes no lock.
[positional-arguments]
[no-exit-message]
_tests +packages:
    #!/usr/bin/env bash
    set -euo pipefail
    root='{{gates_root}}'
    cap=(env MEMORY_CAP_OPT_OUT=TESTS_MEMORY_MAX "$root/gates/memory-cap.sh" tests '{{tests_memory_max}}' '{{tests_swap_max}}')
    "${cap[@]}" --check || exit 121
    lock=()
    whole=$1
    [[ $whole != --filter=* ]] || whole=${2:-}
    [ "$whole" != --workspace ] || lock=("$root/gates/tests-lock.sh" tests)
    rc=0
    ${lock[@]+"${lock[@]}"} "${cap[@]}" just --justfile "$root/justfile" _tests-capped "$@" || rc=$?
    case "$rc" in
        0|100|101|120|121) exit "$rc" ;;
        *) echo "the capped test run exited $rc: not a test failure"; exit 121 ;;
    esac

# `_tests`, then, when it exits 100 or 120 (red tests), gates/red-sanity.sh's
# rule on its output, inside the tree it ran in: a run whose staged worktree,
# target directory or test programs are gone (R0), or in which over 100 tests
# of packages that had tests at HEAD failed, half or more of them (R1), is
# not red tests but a broken environment, and exits 122, which `test-commit`
# refuses on every branch. `test-staged` runs this, `test` runs `_tests`.
[positional-arguments]
[no-exit-message]
_tests-checked +packages:
    #!/usr/bin/env bash
    set -uo pipefail
    root='{{gates_root}}'
    tmp=$(mktemp)
    trap 'rm -f "$tmp"' EXIT
    just --justfile "$root/justfile" _tests "$@" 2>&1 | tee "$tmp"
    rc=${PIPESTATUS[0]}
    case "$rc" in
        100|120) "$root/gates/red-sanity.sh" "$tmp" "$rc" || exit $? ;;
    esac
    exit "$rc"

# `_tests`' run, inside its memory cap.
[positional-arguments]
[no-exit-message]
_tests-capped +packages:
    #!/usr/bin/env bash
    set -euo pipefail
    root='{{gates_root}}'
    # An array that may be empty is spelled ${a[@]+"${a[@]}"}: macOS's bash
    # 3.2 calls a bare "${a[@]}" of an empty one unbound under set -u.
    # The quiet output itself is the nextest profile's (.config/nextest.toml);
    # only the progress bar and cargo's own chatter are flags. VERBOSE=1 asks
    # for nextest's own defaults over the profile's.
    terse=(--hide-progress-bar --cargo-quiet)
    cargo_terse=(-q --message-format=short)
    if [ "${VERBOSE:-}" = 1 ]; then
        terse=(--status-level pass --final-status-level flaky --success-output never --failure-output immediate)
        cargo_terse=()
    fi
    read -ra rules <<< "{{feature_rules}} {{test_feature_rules}}"
    features=() narrow=()
    # `--filter=<set>` first: the nextest filterset the run is held to.
    # A run with no filter may hold no test (a crate without one) and passes;
    # a filter that matches no test is a mistake, and fails: it tested nothing.
    no_tests=pass
    if [[ $1 == --filter=* ]]; then
        narrow=(-E "${1#--filter=}") no_tests=fail
        shift
    fi
    if [ "$1" = --workspace ]; then
        selection=(--workspace)
        doc=(--workspace)
        for rule in ${rules[@]+"${rules[@]}"}; do features+=(--features "${rule#*=}"); done
    else
        selection=() doc=()
        for name in "$@"; do
            selection+=(--package "$name")
            for rule in ${rules[@]+"${rules[@]}"}; do
                [ "${rule%%=*}" = "$name" ] && features+=(--features "${rule#*=}")
            done
        done
        # `cargo test --doc` refuses a package without a library (a proc-macro
        # crate is one: its doc examples, compile_fail ones too, run).
        while IFS= read -r name; do doc+=(--package "$name"); done < <(cargo metadata --format-version 1 --no-deps \
            --offline --manifest-path "$root/Cargo.toml" | jq -r --args '.packages[] | select(.name as $n | $ARGS.positional
            | index($n)) | select(any(.targets[]; .kind | index("lib") or index("proc-macro"))) | .name' "$@")
    fi
    if [ "${#features[@]}" -gt 0 ] && [ -n "{{features_prepare}}" ]; then
        just --justfile "$root/justfile" {{features_prepare}}
    fi
    [ -n "${NEXTEST_PROFILE:-}" ] && echo "nextest profile: $NEXTEST_PROFILE"
    cargo test --manifest-path "$root/Cargo.toml" --no-run ${cargo_terse[@]+"${cargo_terse[@]}"} ${selection[@]+"${selection[@]}"} ${features[@]+"${features[@]}"}
    rc=0
    # Under one of steve's tokens (gates/jobserver.sh): the tests claim none.
    "$root/gates/jobserver.sh" cargo nextest run --manifest-path "$root/Cargo.toml" --no-fail-fast --no-tests="$no_tests" ${terse[@]+"${terse[@]}"} \
        ${selection[@]+"${selection[@]}"} ${features[@]+"${features[@]}"} ${narrow[@]+"${narrow[@]}"} || rc=$?
    case "$rc" in
        0|100|101) ;;
        4)
            echo "nextest exited 4: the filter matched no test, so nothing was tested"
            exit 121
            ;;
        *)
            echo "nextest exited $rc: not a test failure (its codes:" \
                "https://docs.rs/nextest-metadata/latest/nextest_metadata/enum.NextestExitCode.html)"
            exit 121
            ;;
    esac
    # After a failed test, the doc tests would only bury it. Everything they
    # need was built above, so their failing is a red doc test (one that does
    # not compile included), not a build failure: 120, not cargo's 101.
    if [ "$rc" -eq 0 ] && [ "${#doc[@]}" -gt 0 ]; then
        "$root/gates/jobserver.sh" cargo test --manifest-path "$root/Cargo.toml" --doc ${cargo_terse[@]+"${cargo_terse[@]}"} ${doc[@]+"${doc[@]}"} ${features[@]+"${features[@]}"} || rc=120
    fi
    exit "$rc"

# Fail, never skip, when cargo-nextest is missing: tests that pass by not
# running tested nothing.
[no-exit-message]
_require-nextest gate:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! cargo nextest --version >/dev/null 2>&1; then
        echo "FAIL {{gate}}: cargo-nextest is not installed; the tests cannot pass by not running." >&2
        echo "Install it: cargo install cargo-nextest --locked" >&2
        exit 1
    fi

# Mutation-test what the commit changes, while tests are written and
# judged; no git hook runs it, and neither does close-out: `mutants-batch`
# drives it, by hand, for a human chasing a survivor (owner ruling 2026-12-09;
# CI runs mutation weekly, nightly.yml). Cherenkov (debugger-driven mutation testing,
# `cherenkov run`) over the `.rs` source files (not `*.test.rs`) the staged
# diff changes, in the STAGED tree (`_staged-tree`), judged by
# `mutation_thresholds`; it fails with the per-tier verdict and the surviving
# mutants listed. The run is scoped BY FILE (`-f`, one per changed file),
# never by `--in-diff`, which has mutated files outside the diff
# (`_cherenkov-judge`). Cherenkov's events are the log, converted to the
# verdict's input (`gates/cherenkov-outcomes.sh`) and kept in
# target/logs/mutants-staged/; its config (excludes, test_workspace) is the
# repository's .cargo/mutants.toml, which Cherenkov reads as cargo-mutants
# does. A missing cherenkov (on PATH, with gdb 14 or later) fails rather than
# skipping: a mutation run that passes by not running tested nothing.
#
# Red tests fail it, on every branch: when the staged tree's tests fail
# unmutated (Cherenkov's `program.failed`, exit 4 here), no mutant can be
# judged, and a run that judged nothing has shown nothing; judge the commit
# that turns the tests green. A non-empty `feature_rules` is refused before
# anything runs (`_mutants-no-features`).
[no-exit-message]
[private]
[group('hook')]
[doc("Mutation-test the staged diff against the tier thresholds (mutants-batch drives it, by hand)")]
mutants-staged: _mutants-no-features
    #!/usr/bin/env bash
    set -euo pipefail
    just --justfile '{{gates_root}}/justfile' _require-cherenkov mutants-staged
    if [ -z "$(git -C '{{gates_root}}' diff --cached --name-only HEAD -- '*.rs' ':(exclude)*.test.rs')" ]; then
        echo "ok   mutants-staged (no mutants: the staged change touches no Rust source)"
        exit 0
    fi
    # The run's memory cap (gates/memory-cap.sh), before the staged tree is
    # built: no user bus is a failure here, never an uncapped run.
    '{{gates_root}}/gates/memory-cap.sh' mutants-staged '{{mutants_memory_max}}' '{{mutants_swap_max}}' --check
    exec just --justfile '{{gates_root}}/justfile' _staged-tree _mutants-affected

# Mutation-test what a branch changes against its base, on CI's pull requests
# (.github/workflows/ci.yml), in place in the checkout (a CI checkout is
# throwaway): ONLY the lines `git diff -U0 <base>...HEAD` adds or changes
# (scripts/mutants-pr-scope.sh; `_cherenkov-judge`'s `at`), with every guard
# of that judge. The verdict is `_mutants-pr-verdict`: any surviving mutant
# in those lines fails, whatever the tier's threshold; a survivor elsewhere in
# a touched file is not judged. Its self-test is scripts/mutants-pr.selftest.sh.
[no-exit-message]
[group('closeout')]
[doc("CI's PR mutation gate: mutate only the lines changed against <base>; any survivor fails: mutants-pr <base>")]
mutants-pr base: _mutants-no-features
    #!/usr/bin/env bash
    set -euo pipefail
    just --justfile '{{gates_root}}/justfile' _require-cherenkov mutants-pr
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    cd '{{gates_root}}'
    scripts/mutants-pr-scope.sh '{{base}}' "$work/files" "$work/at" > "$work/said"
    if [ ! -s "$work/at" ]; then
        echo "ok   mutants-pr (no mutants: the branch changes no Rust source line)"
        exit 0
    fi
    '{{gates_root}}/gates/memory-cap.sh' mutants-pr '{{mutants_memory_max}}' '{{mutants_swap_max}}' --check
    just --justfile '{{gates_root}}/justfile' _run mutants-pr "$(cat "$work/said")" mutants \
        just --justfile '{{gates_root}}/justfile' _mutants-pr-run "$work/files" "$work/at"

# `_cherenkov-judge` over the changed lines, then `_mutants-pr-verdict`.
[no-exit-message]
_mutants-pr-run files at:
    #!/usr/bin/env bash
    set -euo pipefail
    out=${GATE_LOG_DIR:-{{gates_root}}/target/logs}/mutants-pr
    just --justfile '{{gates_root}}/justfile' _cherenkov-judge mutants-pr '{{files}}' "$out" no '{{at}}'
    just --justfile '{{gates_root}}/justfile' _mutants-pr-verdict "$out" 0

# The PR gate's verdict from the mutants.out `_cherenkov-judge` converted: a
# red baseline (`rc` 4) is the gate's exit too, a run that ended before a
# verdict fails, no mutant in the changed lines passes, and otherwise every
# mutant judged must be killed (caught or timed out). A mutant found but never
# tested, or a run that found mutants and judged none (all unviable), fails: a
# gate that passes by not judging has shown nothing. The failure goes to
# <out>/verdict.txt, for `_extract-mutants`.
[no-exit-message]
_mutants-pr-verdict out rc:
    #!/usr/bin/env bash
    set -euo pipefail
    out='{{out}}' rc='{{rc}}'
    outcomes=$out/mutants.out/outcomes.json
    verdict() { mkdir -p "$out"; printf '%s\n' "$@" | tee -a "$out/verdict.txt"; }
    case "$rc" in
        0|2|3) ;;
        4) verdict "the tree's tests fail unmutated (the mutation baseline); fix them first"; exit 4 ;;
        *) verdict "the mutation run failed before a verdict (exit $rc)"; exit 1 ;;
    esac
    if [ ! -f "$outcomes" ] || [ "$(jq '.total_mutants // 0' "$outcomes")" -eq 0 ]; then
        echo "mutants-pr: no mutants: the changed lines hold no mutable code."
        exit 0
    fi
    found=$(jq '.total_mutants' "$outcomes")
    tested=$(jq '[.outcomes[] | select(.scenario | type == "object")] | length' "$outcomes")
    missed=$(jq '[.outcomes[] | select(.summary == "MissedMutant")] | length' "$outcomes")
    killed=$(jq '[.outcomes[] | select(.summary == "CaughtMutant" or .summary == "Timeout")] | length' "$outcomes")
    if [ "$tested" -ne "$found" ]; then
        verdict "$found mutants found but $tested tested; nothing is judged until every one is"
        exit 1
    fi
    if [ "$missed" -gt 0 ]; then
        verdict "$missed surviving mutant(s) in the lines this branch changes (no test failed with the change applied); $killed killed"
        exit 1
    fi
    if [ "$killed" -eq 0 ]; then
        verdict "the run judged nothing: $found mutants found and none judged (every one unviable)"
        exit 1
    fi
    echo "mutants-pr: $killed mutants in the changed lines, all killed."

# Fail, never skip, when cherenkov is missing (the debugger-driven mutation
# tester, on PATH; it needs gdb 14 or later).
[positional-arguments]
[no-exit-message]
_require-cherenkov gate:
    #!/usr/bin/env bash
    set -euo pipefail
    if ! cherenkov --version >/dev/null 2>&1; then
        echo "FAIL $1: cherenkov is not installed; the mutation gate cannot pass by not running." >&2
        echo "Install cherenkov (on PATH, with gdb 14 or later)." >&2
        exit 1
    fi

# No feature rule reaches the mutation run (owner ruling 99): a feature rule
# for one crate is a configuration error for every other (the hollow pass of
# 2026-11-10, 300 builds unviable). A crate whose tests need a feature of its
# own turns it on through a dev-dependency on itself.
[no-exit-message]
_mutants-no-features:
    #!/usr/bin/env bash
    if [ -n "{{feature_rules}}" ]; then
        echo "FAIL mutants-staged: feature_rules is set (\"{{feature_rules}}\"), and no feature rule may reach the mutation run; a crate turns its own features on for its tests through a dev-dependency on itself" >&2
        exit 1
    fi

# Inside the staged tree: `_cherenkov-judge` over the staged diff's changed
# source files, run as the gate.
[no-exit-message]
_mutants-affected:
    #!/usr/bin/env bash
    set -euo pipefail
    files=$(mktemp)
    trap 'rm -f "$files"' EXIT
    git -C '{{gates_root}}' diff --cached --name-only --no-renames --diff-filter=d HEAD -- '*.rs' ':(exclude)*.test.rs' > "$files"
    just --justfile '{{gates_root}}/justfile' _run mutants-staged "staged diff" mutants just --justfile '{{gates_root}}/justfile' _cherenkov-judge mutants-staged "$files"

# Run Cherenkov over exactly the files listed in `files` (one path a line,
# relative to the tree's root), in place in this throwaway tree, and judge each
# tier's kill rate (`_mutants-verdict`) as `gate`, whose log directory
# (<GATE_LOG_DIR>/<gate>/, or `out` when given) holds the events, the
# converted mutants.out and verdict.txt. One Cherenkov run per family
# (`mutation_families`), each with its family's config
# (.cargo/mutants.<family>.toml; the crates of no family are the default's,
# .cargo/mutants.toml) and a `-f` for each changed file of its crates; a file
# belongs to the crate whose directory is its longest prefix. Each mutant is
# judged by its own crate's tests alone (`--test-workspace false`, whatever
# the config says): the thresholds judge whether a crate tests itself.
# Exit 4 when the tree's tests fail unmutated (`program.failed`).
#
# Guards on the tool itself, each a FAIL, never a pass: a mutant decided in a
# file outside the list fails the gate (exit 5: `cherenkov run --in-diff` was
# seen to mutate files outside its diff, so scope is checked, not trusted); an
# `error` verdict, or one the converter does not know, fails it (exit 1); any
# change to the tree beyond target/ (from the tree as the run found it) once
# the run ends fails it (exit 7:
# Cherenkov mutates in the debugger and must leave every file as it found
# it); and a file `cherenkov plan` has mutants for that the run planned none
# of fails it (exit 8: not built, a feature or cfg off; a gate that passes by
# not judging has shown nothing). A mutant it cannot run (`unsupported`)
# counts neither way, as an unviable one does, and is listed in
# unsupported.txt; a run whose every mutant is such judged nothing and fails.
# A Cherenkov that fails before a verdict (no program run, no event stream) is
# exit 1.
#
# `at` (a file of `FILE:FIRST-LAST` places, scripts/mutants-pr-scope.sh) narrows
# the run to the mutants whose span touches those lines of the listed files
# (`--at`, beside each `-f`); the scope and tree guards hold unchanged.
#
# `verdict` "no" (the nightly's shards) stops after the conversion: the
# shards' mutants.out are scored together by `mutants-score`.
#
# The run is in a session of its own (setsid) under the mutation run's memory
# cap (gates/memory-cap.sh: a systemd user scope, MemoryMax=
# `mutants_memory_max`, MemorySwapMax=`mutants_swap_max`, OOMPolicy=continue),
# so a mutant whose test grows without bound is killed by the cap's OOM killer
# (its test fails: caught) and the run goes on; `mutants_memory_max` `none`
# opts out, and says so. AFTER EACH MUTANT (owner ruling 2026-11-25),
# `MEMORY_CAP_REAP=3` makes the cap's watcher kill, every 3 s, whatever the
# scope's cgroup holds beyond Cherenkov's own process tree (a detached
# leftover of a finished mutant's test), logging each. Whatever is left in
# the session when the run ends, or when the gate is interrupted, is killed
# (`reap`) and named in the log. No such process can hold the throwaway
# tree's lock either: fd 9 is closed for the run.
[positional-arguments]
[no-exit-message]
_cherenkov-judge gate files out="" verdict="yes" at="": _mutants-no-features
    #!/usr/bin/env bash
    set -euo pipefail
    gate=$1 files=$2 out=${3:-} judge=${4:-yes} at=${5:-}
    root='{{gates_root}}'
    [ -n "$out" ] || out=${GATE_LOG_DIR:-$root/target/logs}/$gate
    rm -rf "$out"
    mkdir -p "$out" "$out/events"
    work=$(mktemp -d)
    session="$work/session"
    reap() {
        local sid left
        sid=$(cat "$session" 2>/dev/null) || return 0
        [ -n "$sid" ] || return 0
        left=$(ps -o pid=,args= -s "$sid" 2>/dev/null) || true
        if [ -n "$left" ]; then
            printf '%s\n' "$left" >> "$work/left"
            echo "$gate: killed what the run left running:"
            sed 's/^ */  /' <<< "$left"
            pkill -KILL -s "$sid" || true
        fi
    }
    trap 'reap; rm -rf "$work"' EXIT
    trap 'exit 130' INT TERM HUP
    cp "$files" "$out/files.txt"
    # The tree as it stands (a staged tree holds the staged change as its own
    # modifications): the run must leave exactly this.
    git -C "$root" status --porcelain --untracked-files=all | grep -v ' target/' > "$work/tree.before" || true
    # package name -> directory, and the family of each package.
    declare -A family_of=() dir_of=()
    for entry in {{mutation_families}}; do
        for crate in $(tr ',' ' ' <<< "${entry#*=}"); do family_of[$crate]=${entry%%=*}; done
    done
    while read -r name dir; do dir_of[$name]=${dir#"$root"/}; done < <(
        cargo metadata --format-version 1 --no-deps --offline --manifest-path "$root/Cargo.toml" \
            | jq -r '.packages[] | "\(.name) \(.manifest_path | sub("/Cargo.toml$"; ""))"')
    declare -A files_of=()
    while IFS= read -r file; do
        [ -n "$file" ] || continue
        best= bestlen=0
        for name in "${!dir_of[@]}"; do
            d=${dir_of[$name]}
            if [[ $file == "$d"/* && ${#d} -gt $bestlen ]]; then best=$name bestlen=${#d}; fi
        done
        fam=default
        [ -z "$best" ] || fam=${family_of[$best]:-default}
        files_of[$fam]+="$file"$'\n'
    done < "$files"
    # The tests run under libtest here, not nextest, so nextest's `guard-homes`
    # never runs: give them the same guard (every inherited home is a file,
    # CTXLOOM_TEST_HARNESS=1) from the one source of that list.
    mapfile -t guard_env < <(cd "$root" && scripts/nextest-guard-homes.sh --print)
    # The line scope (`at`: a file of FILE:FIRST-LAST places): one --at for
    # each place of a file this run's family holds, so only the mutants whose
    # span touches a listed line are run, and the unbuilt-file guard below
    # plans the same set. With no `at` the run is the files' whole.
    at_scope=()
    line_scope() {
        at_scope=()
        [ -n "$at" ] || return 0
        local place
        while IFS= read -r place; do
            [ -z "$place" ] || ! grep -qxF -- "${place%:*}" <<< "$1" || at_scope+=(--at "$place")
        done < "$at"
    }
    config_of() { if [ "$1" = default ]; then echo "$root/.cargo/mutants.toml"; else echo "$root/.cargo/mutants.$1.toml"; fi; }
    rc=0
    for fam in "${!files_of[@]}"; do
        config=$(config_of "$fam")
        scope=()
        while IFS= read -r file; do [ -z "$file" ] || scope+=(-f "$file"); done <<< "${files_of[$fam]}"
        line_scope "${files_of[$fam]}"
        fam_rc=0
        setsid --wait bash -c 'echo $$ > "$1"; shift; exec "$@"' cherenkov-session "$session" \
            env MEMORY_CAP_REAP=3 "${guard_env[@]}" "$root/gates/memory-cap.sh" "$gate" '{{mutants_memory_max}}' '{{mutants_swap_max}}' \
            cherenkov run --format json --ephemeral --config "$config" --test-workspace false "${scope[@]}" "${at_scope[@]}" "$root" \
            > "$out/events/$fam.jsonl" 2> "$out/events/$fam.stderr" 9>&- &
        wait "$!" || fam_rc=$?
        reap
        # Anything the run's wrapper said on its stdout (the memory cap's peak
        # line) is not an event: it is told, and kept apart from the stream.
        grep -v '^{' "$out/events/$fam.jsonl" > "$out/events/$fam.said" || true
        if [ -s "$out/events/$fam.said" ]; then
            cat "$out/events/$fam.said"
            grep '^{' "$out/events/$fam.jsonl" > "$work/events.only" || true
            mv "$work/events.only" "$out/events/$fam.jsonl"
        fi
        if [ "$fam_rc" -ne 0 ] || jq -e 'select(.event == "program.failed" or (.event == "run.finished" and .status == "failed"))' "$out/events/$fam.jsonl" >/dev/null 2>&1; then
            if jq -e 'select(.event == "program.failed" and .output_tail != null)' "$out/events/$fam.jsonl" >/dev/null 2>&1; then
                # A test program failed unmutated and said what it printed: a red baseline.
                rc=4
                mkdir -p "$out/mutants.out/log"
                jq -r 'select(.event == "program.failed") | (.reason // ""), (.output_tail // "")' "$out/events/$fam.jsonl" >> "$out/mutants.out/log/baseline.log"
            else
                # The debugger could not run a program (no test output): not a verdict on the tests.
                jq -r 'select(.event == "program.failed") | "cherenkov could not run \(.program // "a test program"): \(.reason)"' "$out/events/$fam.jsonl" >> "$out/run-failure.txt" 2>/dev/null || true
                [ "$rc" = 4 ] || rc=1
                echo "cherenkov ($fam) exit $fam_rc; stderr tail:" >> "$out/run-failure.txt"
                tail -n 20 "$out/events/$fam.stderr" >> "$out/run-failure.txt"
                # What the memory cap reaped (its own log lines) and what the sweep
                # above killed are the test programs in flight at the death.
                { cat "$work/left" 2>/dev/null || true
                  sed -n 's/^[^:]*: reaped pid \([0-9]*\) (\([^)]*\)).*/\1 [\2]/p' "$out/events/$fam.stderr"; } > "$work/inflight"
                '{{gates_root}}/gates/mutants-inflight.sh' "$out/events/$fam.jsonl" "$work/inflight" >> "$out/run-failure.txt"
            fi
        fi
    done
    # A file `cherenkov plan` has mutants for but the run planned none of is a
    # file the run did not build (a cargo feature off, a cfg): its mutants were
    # not judged, and a gate that passes by not judging has shown nothing.
    if [ "$rc" = 0 ]; then
        for fam in "${!files_of[@]}"; do
            config=$(config_of "$fam")
            scope=()
            while IFS= read -r file; do [ -z "$file" ] || scope+=(-f "$file"); done <<< "${files_of[$fam]}"
            line_scope "${files_of[$fam]}"
            cherenkov plan --names --config "$config" --exclude '*.test.rs' "${scope[@]}" "${at_scope[@]}" "$root" 2>/dev/null | grep -E '^[^ ]+\.rs:[0-9]+:[0-9]+: replace ' | cut -d: -f1 | sort -u > "$work/expected" || true
            jq -r 'select(.event == "mutant.planned") | .file' "$out/events/$fam.jsonl" | sort -u > "$work/got"
            comm -23 "$work/expected" "$work/got" >> "$out/unbuilt.txt"
        done
        if [ -s "$out/unbuilt.txt" ]; then
            { echo "cherenkov planned mutants for these files but the run judged none of them (feature-gated or cfg'd out of the build?):"; sed 's/^/  /' "$out/unbuilt.txt"; } | tee "$out/verdict.txt"
            exit 8
        fi
    fi
    # The tree must be as it was: Cherenkov leaves every file alone.
    git -C "$root" status --porcelain --untracked-files=all | grep -v ' target/' > "$work/tree.after" || true
    dirty=$(diff "$work/tree.before" "$work/tree.after" || true)
    if [ -n "$dirty" ]; then
        { echo "cherenkov changed the tree beyond target/ (it must leave every file as it found it):"; sed 's/^/  /' <<< "$dirty"; } | tee "$out/verdict.txt"
        exit 7
    fi
    if [ "$rc" = 0 ] || [ "$rc" = 4 ]; then
        events=("$out"/events/*.jsonl)
        conv=0
        if [ "$rc" = 0 ]; then
            "$root/gates/cherenkov-outcomes.sh" "$out/files.txt" "$out" "${events[@]}" || conv=$?
        fi
        case "$conv" in
            0) ;;
            5) { echo "cherenkov judged files outside the changed files:"; sed 's/^/  /' "$out/outside.txt"; } | tee "$out/verdict.txt"; exit 5 ;;
            *) { echo "cherenkov could not judge or errored on mutants:"; sed 's/^/  /' "$out/errors.txt" 2>/dev/null || echo "  (its event stream did not convert)"; } | tee "$out/verdict.txt"; exit 1 ;;
        esac
    else
        { echo "cherenkov failed before a verdict"; cat "$out/run-failure.txt" 2>/dev/null; } | tee "$out/verdict.txt"
        exit 1
    fi
    if [ -s "$out/mutants.out/unsupported.txt" ]; then
        echo "$gate: $(wc -l < "$out/mutants.out/unsupported.txt") mutants cherenkov could not run (counted neither way): see $out/mutants.out/unsupported.txt"
    fi
    if [ "$judge" != yes ]; then
        [ "$rc" = 0 ] || exit "$rc"
        exit 0
    fi
    just --justfile "$root/justfile" _mutants-verdict "$out" "$rc"

# The mutation verdict, from the mutants.out `_cherenkov-judge` converted
# from Cherenkov's events (the shape cargo-mutants wrote: outcomes.json) and
# the run's exit code alone (owner ruling 99: no log is read). `rc` 4, the
# baseline (the tests fail unmutated), is the gate's exit too; any but 0, 2
# and 3 is a run that ended before a verdict. Then every mutant found
# (`total_mutants`) must have been tested (an entry of `outcomes[]`), each
# mutant's file must be under a threshold (the longest prefix of
# `thresholds` it is under), and each tier must reach its threshold. Killed
# = caught or timed out (a mutant the tests could not finish under changed
# behaviour); unviable (did not build) counts neither way, but a run that
# found mutants and judged none of them at all (every one unviable) has shown
# nothing, and fails (owner ruling 120, amending 99: the whole run's rule; a
# tier all unviable beside one that judged passes, its row saying it judged
# none). A failing
# verdict goes to <out>/verdict.txt beside mutants.out: its summary line, then
# the kill rate by tier, for `_extract-mutants`. Its self-test is
# scripts/mutants-verdict.selftest.sh (`just selftest`).
[no-exit-message]
_mutants-verdict out rc thresholds=mutation_thresholds:
    #!/usr/bin/env bash
    set -euo pipefail
    out='{{out}}' rc='{{rc}}'
    outcomes=$out/mutants.out/outcomes.json
    verdict() { printf '%s\n' "$@" | tee -a "$out/verdict.txt"; }
    case "$rc" in
        0|2|3) ;;
        4)
            verdict "the tree's tests fail unmutated (the mutation baseline); fix them first" \
                "baseline log: target/logs/mutants-staged/mutants.out/log/baseline.log"
            exit 4 ;;
        *)
            verdict "the mutation run failed before a verdict (exit $rc)"
            exit 1 ;;
    esac
    if [ ! -f "$outcomes" ] || [ "$(jq '.total_mutants // 0' "$outcomes")" -eq 0 ]; then
        echo "mutants-staged: no mutants: the staged diff changes no mutable code."
        exit 0
    fi
    # Each mutant judged, with its tier (null: under no threshold); then the
    # count found, the count judged, the untiered files and each tier's tally.
    judged=$(jq --arg tiers '{{thresholds}}' '
        ($tiers | split(" ") | map(select(. != "") | split("=") | {prefix: .[0], min: (.[1] | tonumber)})) as $t
        | [.outcomes[] | select(.scenario | type == "object") | {file: .scenario.Mutant.file, summary}
            | . as $m | . + {tier: ([$t[] | select(. as $tier | $m.file | startswith($tier.prefix + "/"))] | max_by(.prefix | length))}]
        | {tested: length, untiered: (map(select(.tier == null) | .file) | unique),
           tiers: (map(select(.tier != null)) | group_by(.tier.prefix) | map({prefix: .[0].tier.prefix, min: .[0].tier.min,
               killed: (map(select(.summary == "CaughtMutant" or .summary == "Timeout")) | length),
               missed: (map(select(.summary == "MissedMutant")) | length),
               unviable: (map(select(.summary == "Unviable")) | length),
               timeout: (map(select(.summary == "Timeout")) | length),
               found: length}))}' "$outcomes")
    found=$(jq '.total_mutants' "$outcomes")
    tested=$(jq '.tested' <<< "$judged")
    if [ "$tested" -ne "$found" ]; then
        verdict "$found mutants found but $tested tested (exit $rc); nothing is judged until every one is" \
            "run log: target/logs/mutants-staged.log"
        exit 1
    fi
    untiered=$(jq -r '.untiered | join(" ")' <<< "$judged")
    if [ -n "$untiered" ]; then
        verdict "no threshold in mutation_thresholds (justfile) for: $untiered"
        exit 1
    fi
    report=$(jq -r '.tiers[] | (.killed + .missed) as $viable
        | "\(if .killed * 100 >= .min * $viable then "pass" else "FAIL" end)  \(.prefix): "
            + (if $viable == 0 then "none judged"
               else "\(.killed)/\($viable) killed (\(.killed * 100 / $viable | floor)%), threshold \(.min)%" end)
            + (if .unviable > 0 then "; \(.unviable) unviable, not counted" else "" end)
            + (if .timeout > 0 then "; \(.timeout) timed out, counted killed" else "" end)' <<< "$judged")
    echo "mutants-staged: kill rate by tier:"
    sed 's/^/  /' <<< "$report"
    if [ "$(jq '[.tiers[] | .killed + .missed] | add' <<< "$judged")" -eq 0 ]; then
        verdict "the run judged nothing: $found mutants found and none judged (every one unviable)" \
            "a mutant that cannot build is skipped by #[cfg_attr(test, mutants::skip)] with its reason, never by a lower bar" \
            "kill rate by tier:" "$(sed 's/^/  /' <<< "$report")"
        exit 1
    fi
    if grep -q '^FAIL' <<< "$report"; then
        verdict "below the kill-rate threshold: $(grep '^FAIL' <<< "$report" | sed 's/^FAIL  //; s/;.*//' | paste -sd ';' | sed 's/;/; /g')" \
            "kill rate by tier:" "$(sed 's/^/  /' <<< "$report")"
        exit 1
    fi

# Run a recipe of the STAGED tree: HEAD checked out into a throwaway git
# worktree with `git diff --cached` applied on top, so the recipe sees what the
# commit will contain and nothing else (no unstaged edit, no untracked file),
# and nothing here writes the working tree, the index or the stash.
[positional-arguments]
[no-exit-message]
_staged-tree +recipe:
    @just --justfile '{{gates_root}}/justfile' _scratch-tree staged "$@"

# Run a recipe of a commit's tree, checked out alone in the throwaway
# worktree: what `push-check` and `merge-check` test.
[positional-arguments]
[no-exit-message]
_commit-tree commit +recipe:
    @just --justfile '{{gates_root}}/justfile' _scratch-tree "$@"

# The throwaway worktree of `_staged-tree` (`source` is `staged`) and
# `_commit-tree` (`source` is the commit). It is at `staged_tree`. Its name is
# fixed per checkout, and every build of it, in every checkout and worktree of
# the user, goes into ONE target dir, `<cache>/staged-target`, under ONE lock,
# `<cache>/staged-tree.lock`, so a second committer waits (and says so) and
# the disk holds one staged build, not one per worktree (a staged target is
# 13-66 GB). `<cache>` is `$GATES_STAGED_CACHE` (the self-tests' seam), else
# `${XDG_CACHE_HOME:-<the account's home>/.cache}/ctxloom/gates`, the account's
# home from the passwd database and never from `$HOME`, which a session may
# have relocated (gates/account-cache.sh, shared with tests-lock.sh).
# Worktrees' trees differ, so cargo rebuilds what changed.
# Its recipes are its own tree's, so a staged change to these gates is run by
# the gates it stages. Gate logs go to this checkout's target/logs
# (GATE_LOG_DIR), not the throwaway tree's.
[positional-arguments]
[no-exit-message]
_scratch-tree source +recipe:
    #!/usr/bin/env bash
    set -euo pipefail
    top='{{gates_root}}'
    source=$1
    shift
    # git exports GIT_INDEX_FILE (and, under some commits, GIT_DIR and friends)
    # into a hook. Reading the staged change needs it: under `git commit -a` it
    # is git's temporary index, holding exactly what will be committed. Every
    # git touching the throwaway worktree must not inherit it, or it writes the
    # real index. git names its own repository-locating variables.
    scrub=(env)
    while IFS= read -r var; do scrub+=(-u "$var"); done < <(git rev-parse --local-env-vars)
    cache=${GATES_STAGED_CACHE:-$("$top/gates/account-cache.sh")}
    mkdir -p "$top/target" "$cache"
    lock=$cache/staged-tree.lock
    # `>>`, never `>`: opening must not truncate the holder's note away.
    exec 9>> "$lock"
    if ! flock -n 9; then
        holder=$(head -c 512 "$lock" 2> /dev/null | tr -d '\n' || true)
        echo "wait staged-tree: another commit gate holds the staged-tree lock shared by every checkout $lock (${holder:-pid unknown}); waiting for it" >&2
        flock 9
    fi
    printf 'pid %s: %s in %s\n' "$$" "$source" "$top" > "$lock"
    relative='{{staged_tree}}'
    tree=$(realpath -m "$top/${relative//\{name\}/$(basename "$top")}")
    scratch=$(mktemp -d)
    # Only this tree and its own record: never a repository-wide prune, which
    # in a container that mounts only this checkout deletes every other
    # worktree's record (gates/drop-worktree.sh).
    remove_tree() { "${scrub[@]}" "$top/gates/drop-worktree.sh" "$top" "$tree"; }
    # Still holding the lock: the next holder writes its own note.
    trap 'remove_tree; rm -rf "$scratch"; : > "$lock"' EXIT
    remove_tree
    base=HEAD
    if [ "$source" = staged ]; then
        git diff --cached --binary --full-index --no-color --no-ext-diff --no-textconv \
            --no-renames --src-prefix=a/ --dst-prefix=b/ HEAD > "$scratch/staged.patch"
    else
        base=$(git -C "$top" rev-parse --verify --quiet "$source^{commit}") || {
            echo "_scratch-tree: $source is not a commit" >&2
            exit 1
        }
        : > "$scratch/staged.patch"
    fi
    # --no-checkout, then read-tree: a checkout would run post-checkout hooks
    # for a tree nobody works in.
    "${scrub[@]}" git -C "$top" worktree add --quiet --detach --no-checkout "$tree" "$base"
    "${scrub[@]}" git -C "$tree" read-tree -u --reset HEAD
    # --index, so the recipe's `git diff --cached HEAD` is the staged change.
    if [ -s "$scratch/staged.patch" ]; then
        "${scrub[@]}" git -C "$tree" apply --index --binary --whitespace=nowarn "$scratch/staged.patch"
    fi
    cd "$tree"
    # The lock is this shell's alone (9>&-): bash opens it without
    # close-on-exec, so a recipe given it would hand it to everything it
    # starts, and a process that outlives the gate (a test's detached
    # daemon) would hold the next commit's gate (2026-11-15).
    # The staged tree is built once per commit and thrown away, so rustc's
    # incremental cache (over half a target's size) is written and never
    # read: off (2026-11-27, the owner's ruling).
    "${scrub[@]}" "CARGO_TARGET_DIR=$cache/staged-target" "CARGO_INCREMENTAL=0" "GATE_LOG_DIR=$top/target/logs" just --justfile "$tree/justfile" "$@" 9>&-

# The red-on-branches rule: red tests may be committed on any branch but the
# default one, and never reach it. `test-commit` allows them off it;
# `push-check` (pre-push) refuses a push to it, and
# `merge-check` (post-merge) reports a fast-forward of it, whose tests fail.
# A merge commit into it is `test-commit`'s (pre-merge-commit).

# The default branch: <remote>/HEAD when the remote has one (`git remote
# set-head origin --auto` records it), else the first local branch of
# init.defaultBranch, main and master, which covers a repository with no
# remote. Exits 1, printing nothing, when there is none of them: the callers
# then treat every branch as the default one.
[no-exit-message]
_default-branch remote="origin":
    #!/usr/bin/env bash
    set -euo pipefail
    cd '{{gates_root}}'
    remote='{{remote}}'
    if head=$(git symbolic-ref --quiet --short "refs/remotes/$remote/HEAD" 2>/dev/null); then
        echo "${head#"$remote"/}"
        exit 0
    fi
    for name in "$(git config --get init.defaultBranch || true)" main master; do
        if [ -n "$name" ] && git rev-parse --verify --quiet "refs/heads/$name^{commit}" > /dev/null; then
            echo "$name"
            exit 0
        fi
    done
    exit 1

# Whether the commit being made lands off the default branch, where red tests
# are allowed: exits 0 printing "<branch>\t<default>" if so, else exits 1
# printing why not. A rebase's commit lands on the branch being rebased.
# Whatever cannot be told (a detached HEAD, no default branch found) is
# treated as the default branch: the strict side.
[no-exit-message]
_red-allowed:
    #!/usr/bin/env bash
    set -euo pipefail
    cd '{{gates_root}}'
    branch=$(git symbolic-ref --quiet --short HEAD) || branch=
    if [ -z "$branch" ]; then
        for state in rebase-merge rebase-apply; do
            file=$(git rev-parse --git-path "$state/head-name")
            if [ -f "$file" ]; then branch=$(sed 's|^refs/heads/||' "$file"); fi
        done
    fi
    if [ -z "$branch" ]; then
        echo "HEAD is detached, so the branch the commit lands on is unknown"
        exit 1
    fi
    if ! default=$(just --justfile '{{gates_root}}/justfile' _default-branch); then
        echo "no default branch was found (no origin/HEAD, and none of init.defaultBranch, main or master is a branch)," \
            "so $branch is held to it"
        exit 1
    fi
    if [ "$branch" = "$default" ]; then
        echo "$branch is the default branch"
        exit 1
    fi
    printf '%s\t%s\n' "$branch" "$default"

# lefthook's pre-push step, given the remote's name and git's pushed refs on
# stdin: refuse a push to the remote's default branch (`_default-branch
# <remote>`) unless the whole workspace's tests pass on the commit pushed,
# tested alone in the throwaway tree (`_commit-tree`). Pushes to other
# branches, red ones included, and deletions go through. When the remote's
# default branch is unknown, every pushed branch is held to it. `lefthook`
# is what lefthook.yml passes to stop lefthook skipping it, and is ignored.
[positional-arguments]
[no-exit-message]
[private]
[group('hook')]
[doc("pre-push: refuse red tests on a push to the default branch")]
push-check remote *lefthook:
    #!/usr/bin/env bash
    set -euo pipefail
    root='{{gates_root}}'
    remote=$1
    default=$(just --justfile "$root/justfile" _default-branch "$remote") || default=
    tested=0
    while read -r local_ref local_sha remote_ref _; do
        [ -n "${local_sha:-}" ] || continue
        [ "${local_sha//0/}" = "" ] && continue  # a deletion
        if [ -n "$default" ] && [ "$remote_ref" != "refs/heads/$default" ]; then continue; fi
        target=${remote_ref#refs/heads/}
        # The pushed commit's tree already passed the landing gate's whole
        # workspace run (gates/tree-stamp.sh): the same content is not tested
        # twice. Any other tree, or a stamp that is not whole, tests as ever.
        if stamp=$("$root/gates/tree-stamp.sh" check "$root" "$(git -C "$root" rev-parse "$local_sha^{tree}")"); then
            echo "ok   push-check ($stamp)"
            tested=1
            continue
        fi
        just --justfile "$root/justfile" _require-nextest push-check
        rc=0
        just --justfile "$root/justfile" _commit-tree "$local_sha" _test-workspace push-check \
            "$(git -C "$root" rev-parse --short "$local_sha") to $remote/$target" || rc=$?
        if [ "$rc" -ne 0 ]; then
            if [ -z "$default" ]; then
                echo "No default branch of $remote was found, so $target is held to it (git remote set-head $remote --auto)." >&2
            fi
            echo "FAIL push-check: $local_ref cannot be pushed to $remote/$target: its tests do not pass. Make them pass on a branch first." >&2
            exit 1
        fi
        tested=1
    done
    [ "$tested" = 1 ] || echo "ok   push-check (no push to $remote/${default:-?}: nothing to test)"

# Every test of the workspace, as the gate named: `test`, `test-staged`'s
# workspace leg, and inside a commit's tree (`_commit-tree`) `push-check`'s
# and `merge-check`'s. Under the machine-wide test lock
# (gates/tests-lock.sh), taken outside `_run` so that a run waiting on it
# says so on the terminal, not in the gate's log, and so that the gate's
# duration is the run's, not the wait's. `narrow`, `test-staged`'s alone,
# is `--filter=<set>` (`staged_tests_filter`'s).
[positional-arguments]
[no-exit-message]
_test-workspace gate scope *narrow:
    #!/usr/bin/env bash
    set -euo pipefail
    gate=$1 scope=$2
    shift 2
    exec '{{gates_root}}/gates/tests-lock.sh' "$gate" just --justfile '{{gates_root}}/justfile' _run "$gate" "$scope" tests \
        just --justfile '{{gates_root}}/justfile' _tests"$([ "$gate" != test-staged ] || echo -checked)" "$@" --workspace

# lefthook's post-merge step. A fast-forward runs no hook git has, so no
# hook can refuse one; this checks the default branch just after one. When a
# merge fast-forwarded the default branch to local work (commits no
# remote-tracking branch holds: a pull brings commits its pusher's
# `push-check` tested), the whole workspace's tests run on the new HEAD unless
# the landing gate already passed its tree (gates/tree-stamp.sh), and
# on a failure the way back is named. A merge commit was `test-commit`'s
# (pre-merge-commit), and a squash merge commits through pre-commit.
[positional-arguments]
[no-exit-message]
[private]
[group('hook')]
[doc("post-merge: test a fast-forward of the default branch")]
merge-check squash="0":
    #!/usr/bin/env bash
    set -euo pipefail
    root='{{gates_root}}'
    cd "$root"
    [ "${1:-0}" = 1 ] && exit 0
    branch=$(git symbolic-ref --quiet --short HEAD) || exit 0
    default=$(just --justfile "$root/justfile" _default-branch) || default=$branch
    [ "$branch" = "$default" ] || exit 0
    orig=$(git rev-parse --verify --quiet ORIG_HEAD) || exit 0
    head=$(git rev-parse HEAD)
    [ "$orig" != "$head" ] || exit 0
    # A merge commit on top of ORIG_HEAD: pre-merge-commit tested it.
    [ "$(git rev-parse --verify --quiet HEAD^2 || true)" != "" ] && [ "$(git rev-parse HEAD^1)" = "$orig" ] && exit 0
    if [ -n "$(git for-each-ref --contains HEAD refs/remotes)" ]; then
        echo "ok   merge-check (fast-forward to commits a remote holds)"
        exit 0
    fi
    # The fast-forwarded tree already passed the landing gate's whole workspace
    # run (gates/tree-stamp.sh): the same content is not tested twice. Any
    # other tree, or a stamp that is not whole, tests as ever.
    if stamp=$("$root/gates/tree-stamp.sh" check "$root" "$(git rev-parse "$head^{tree}")"); then
        echo "ok   merge-check ($stamp)"
        exit 0
    fi
    just --justfile "$root/justfile" _require-nextest merge-check
    rc=0
    just --justfile "$root/justfile" _commit-tree "$head" _test-workspace merge-check \
        "fast-forward of $branch to $(git rev-parse --short "$head")" || rc=$?
    if [ "$rc" -ne 0 ]; then
        echo "FAIL merge-check: $branch was fast-forwarded to commits whose tests fail, and no hook can refuse a fast-forward." >&2
        echo "Undo it: git reset --keep $orig   (then merge once the tests pass)" >&2
        exit 1
    fi

# Run one gate: `command` with all its output to <GATE_LOG_DIR>/<gate>.log
# (default target/logs), timed. A pass prints `ok   <gate> (<scope>)
# <duration>`; a failure prints `FAIL <gate>: <summary> (full log: ...)` and
# the extract, both from `_extract-<extractor> <log> <exit code>`, whose first
# line is the summary. Exits with the command's code. VERBOSE=1 shows the
# output as it is logged, and the summary line after it.
[positional-arguments]
[no-exit-message]
_run gate scope extractor +command:
    #!/usr/bin/env bash
    set -euo pipefail
    gate=$1 scope=$2 extractor=$3
    shift 3
    logs=${GATE_LOG_DIR:-{{gates_root}}/target/logs}
    mkdir -p "$logs"
    log="$logs/$gate.log"
    start=$(date +%s%N)
    rc=0
    if [ "${VERBOSE:-}" = 1 ]; then
        set +e
        "$@" 2>&1 | tee "$log"
        rc=${PIPESTATUS[0]}
        set -e
    else
        "$@" > "$log" 2>&1 || rc=$?
    fi
    ms=$((($(date +%s%N) - start) / 1000000))
    if [ "$rc" -eq 0 ]; then
        printf 'ok   %s (%s) %d.%ds\n' "$gate" "$scope" $((ms / 1000)) $((ms % 1000 / 100))
        exit 0
    fi
    extract=$(just --justfile '{{gates_root}}/justfile' _extract-"$extractor" "$log" "$rc" 2>&1) || true
    printf 'FAIL %s: %s (full log: target/logs/%s.log)\n' "$gate" "${extract%%$'\n'*}" "$gate" >&2
    if [ "${VERBOSE:-}" != 1 ] && [[ $extract == *$'\n'* ]]; then
        # At most GATE_EXTRACT_MAX lines (default 40) of extract: the rest is
        # in the log, named by the FAIL line.
        body=${extract#*$'\n'}
        cap=${GATE_EXTRACT_MAX:-40}
        total=$(grep -c '' <<< "$body")
        # A here-string, not a pipe: head stopping early would SIGPIPE the
        # writer, and under pipefail the gate would exit 141, not "$rc".
        head -n "$cap" <<< "$body" >&2
        [ "$total" -le "$cap" ] || printf '+%d more lines, see the log\n' $((total - cap)) >&2
    fi
    exit "$rc"

# The extractors: given a gate's log and exit code, print a one-line summary,
# then the part of the log worth reading. Each gate runs its tool in a terse
# or structured mode, so an extract is that output, not a search of prose.

# cargo build/clippy with --message-format=short: a line per diagnostic. Only
# the diagnostics (file:line:col: error|warning: message), the first 20.
[positional-arguments]
_extract-cargo log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    errors=$(grep -cE '^[^ ]+:[0-9]+:[0-9]+: error' "$1" || true)
    case "$errors" in
        0) echo "failed (exit $2)" ;;
        1) echo "1 error" ;;
        *) echo "$errors errors" ;;
    esac
    diag=$(grep -E '^[^ ]+:[0-9]+:[0-9]+: (error|warning)|^error(\[[A-Z0-9]+\])?: ' "$1" || true)
    if [ -z "$diag" ]; then tail -n 20 "$1"; exit 0; fi
    head -n 20 <<< "$diag"
    total=$(grep -c '' <<< "$diag")
    [ "$total" -le 20 ] || echo "+$((total - 20)) more, see the log"

# path-deps-check.sh prints its own summary line, then a line per finding.
[positional-arguments]
_extract-path-deps log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    cat "$1"

# lint-unused-deps' failure: the crates and the names machete reported.
[positional-arguments]
_extract-unused-deps log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    n=$(grep -c $'^\t' "$1" || true)
    if [ "$n" -gt 0 ]; then echo "$n unused dependencies:"; grep -E $' -- |^\t' "$1"; else cat "$1"; fi

# rustfmt -l: a line per file it would change.
[positional-arguments]
_extract-fmt log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    echo "files rustfmt would change: $(grep -c . "$1" || true); run just fmt"
    sed 's|^{{gates_root}}/||' "$1"

# fmt-staged: the files rustfmt could not format, and why.
[positional-arguments]
_extract-fmt-staged log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    echo "rustfmt could not format a staged file"
    cat "$1"

# nextest's terse run: the failing tests' output, then its summary.
[positional-arguments]
_extract-tests log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    case "$2" in
        100) echo "tests failed: $(grep -m1 -E '^ *Summary \[' "$1" | sed 's/^.*\] *//')" ;;
        101) echo "the tests did not build ($(grep -cE '^[^ ]+:[0-9]+:[0-9]+: error' "$1" || true) errors)" ;;
        120) echo "doc tests failed: $(grep -m1 -E '^test result: FAILED' "$1" || echo 'see the log')" ;;
        121) echo "the test runner failed, not a test: $(grep -m1 -oE '^nextest exited [0-9]+' "$1" || echo 'see the log')" ;;
        122) echo "not red tests, the environment's failure: $(grep -m1 -E '^red-sanity: ' "$1" | sed 's/^red-sanity: //' || echo 'see the log')" ;;
        *) echo "the test run failed (exit $2)" ;;
    esac
    # The failing tests' names first (never a passing one), then their output;
    # `_run` caps the whole.
    grep -E '^ +(FAIL|SIGABRT|TIMEOUT|SIGSEGV) ' "$1" | sed 's/^ *//; s/ *\[[^]]*\] */ /' | sort -u | head -n 15 || true
    # The panic and assertion output only: the harness chatter, separators,
    # run header, per-test banners (the thread line names the test), blank
    # lines and the backtrace hint are dropped.
    grep -vE '^ +(PASS|SLOW|LEAK|START|Starting|Compiling|Finished|FAIL|SIGABRT|TIMEOUT|SIGSEGV|Summary|Nextest run)|^─+$|^ +(stdout|stderr) ─|^ *running [0-9]+ tests?$|^ *test .* \.\.\. (FAILED|ok)$|^ *failures:$|^ *tests::|^ *test result:|RUST_BACKTRACE|^ *$' "$1" || true

# cargo-deny: its own rendering at error level, without the inclusion graphs,
# offline, from the database the run just fetched; its last line is deny's
# summary.
[positional-arguments]
_extract-deny log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    errors=$(cargo deny --offline --color never --log-level error --manifest-path '{{gates_root}}/Cargo.toml' \
        check --hide-inclusion-graph 2>&1 || true)
    grep . <<< "$errors" | tail -1
    printf '%s\n' "$errors"

# gitleaks --verbose --redact: the redacted findings.
[positional-arguments]
_extract-secrets log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    echo "gitleaks found a secret, or could not scan (redacted below)"
    cat "$1"
    echo "A real credential: remove it from what you commit or push, and rotate it. A test fixture: end its line with 'gitleaks:allow'."

# The mutants verdict (`_mutants-judge`), then the survivors and timeouts from
# mutants.out's missed.txt and timeout.txt.
[positional-arguments]
_extract-mutants log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    dir=${1%.log}
    if [ -s "$dir/verdict.txt" ]; then cat "$dir/verdict.txt"; else echo "the mutation run failed (exit $2)"; fi
    missed=$dir/mutants.out/missed.txt timeout=$dir/mutants.out/timeout.txt
    if [ -s "$missed" ]; then
        n=$(grep -c . "$missed")
        echo "surviving mutants ($n; no test failed with the change applied):"
        head -n 15 "$missed" | sed 's/^/  /'
        [ "$n" -le 15 ] || echo "  +$((n - 15)) more: target/logs/mutants-staged/mutants.out/missed.txt"
    fi
    if [ -s "$timeout" ]; then
        echo "timed out (counted killed):"
        sed 's/^/  /' "$timeout"
    fi
    if [ -s "$missed" ]; then
        echo "Add or sharpen the test that would kill each survivor, stage it, and commit again."
    fi
