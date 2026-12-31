# The pre-commit gates and their recipes (fmt, fmt-check, test, lint-deps; the
# private hook entry points fmt-staged, test-staged, test-commit,
# mutants-staged, secrets-scan-staged, secrets-scan-push, push-check, merge-check; and the `_run`
# machinery and extractors) are gates/gates.just, imported below; this file
# gives them ctxloom's parameters and keeps its own recipes (`build`,
# `lint`, `test-pkg`, `clean-target`, `mutants-batch` (manual), `closeout`,
# `selftest`). `just --list` shows the public ones by group; the private ones
# still run by name (`just test-staged`).
# cargo-deny's duplicate-version warnings stay in target/logs/lint-deps.log,
# not silenced in deny.toml.

TOP := `git rev-parse --show-toplevel`

import 'gates/gates.just'
import 'gates/os-gates.just'
import 'gates/fixture-gates.just'
import 'gates/arch-gates.just'
# Cross-project dependency automation (land, pins-check; moving pins is
# `cargo local-pins repin`): the shared dev module of rust-support's tools/dev, linked as .dev (gitignored;
# `tools/dev/install.sh` in a rust-support checkout). Optional: absent in a clone
# or CI without the sibling.
mod? dev '.dev'

# What gates/arch-gates.just takes from this justfile: the arch-lint binary, built
# from the same rust-support commit the workspace pins (arch_lint_rev, read
# from Cargo.toml: it is an error for there to be none or more than one) and installed once per
# commit under CARGO_HOME (which every engine launch gives its children as the
# user's own, while their HOME is a per-session one), shared by every worktree.
arch_lint_rev := ```
    revs=$(grep -oE 'rust-support", rev = "[0-9a-f]{40}"' Cargo.toml | grep -oE '[0-9a-f]{40}' | sort -u)
    if [ "$(printf '%s\n' "$revs" | grep -c .)" != 1 ]; then
        echo "FAIL arch_lint_rev: Cargo.toml must pin exactly one rust-support rev; found: ${revs:-none}" >&2
        exit 1
    fi
    printf '%s' "$revs"
    ```
# The nats-server ctxloom ships beside itself carries its licence and the notices of
# what it links (Apache-2.0 section 4): the checked-in notices were generated
# from the pinned binary (scripts/nats-notices.sh, its self-test in `just selftest`).
[group('check')]
[doc("The nats-server notices were generated from the pinned binary")]
[no-exit-message]
lint-nats-notices:
    @{{TOP}}/scripts/nats-notices.sh check {{TOP}}

# Not in `lint` or a hook yet: it needs the pinned rust-support commit to carry
# templates/gitleaks-apparent.toml.
[group('check')]
[doc("The vendored apparent-credential rules equal rust-support's file at the pinned commit")]
[no-exit-message]
lint-secret-rules:
    @{{TOP}}/scripts/secret-rules-check.sh {{TOP}}/gates/gitleaks-apparent.toml {{arch_lint_rev}}

arch_lint_root := env_var_or_default("CARGO_HOME", env_var("HOME") / ".cargo") / "ctxloom-arch-lint" / arch_lint_rev
arch_lint := arch_lint_root / "bin/arch-lint"

# The staged tree is a sibling of the checkout, not under target/: cargo
# reads .cargo/config.toml from every parent directory, so under the checkout
# it would pick up the `cargo local-pins` patch (.cargo/local-pins.toml) and gate
# the sibling checkouts instead of the commit's pinned dependencies.
staged_tree := "../.{name}.staged"

# No feature is turned on by what a commit changes, and the mutation run
# refuses any (owner ruling 99: `_mutants-no-features`). session-cli's tests
# turn on its `purge` themselves, by a dev-dependency on the crate.
feature_rules := ""
features_prepare := ""

# The test gates' own features (never the mutation run's, nor the shipped
# binary's): on Linux, the pseudo-terminal, so the terminal journeys
# (j003000, the Quick Start) and the pty contract tests run in every `just
# test` and `test-pkg`. Off it, they are ignored, and nextest lists them so.
# pty-process builds on no Windows, and a target-specific dependency is
# refused by `lint-os`, so no manifest can turn it on by OS.
test_feature_rules := if os() == "linux" { "ctxloom-acceptance=ctxloom-acceptance/pty-unix pty-unix=pty-unix/pty-process" } else { "" }

# No judge of a red commit (owner ruling of 2026-11-13, fast hooks): a red
# commit off the default branch goes through, and the landing gate's ratchet
# (`closeout-ratchet`) refuses red scenarios the branch added
# or green ones it broke.
red_judge := ""

# The pre-commit test gate runs no feature file the commit does not stage
# (2026-11-18): scripts/staged-features.sh narrows `test-staged` to every
# test but the feature runner's, and those of the staged feature files. The
# whole suite, every feature, is `test`'s, the landing gate's.
staged_tests_filter := "scripts/staged-features.sh"

# Mutation kill-rate thresholds, percent, by crate path: the one place they
# are stated. A mutant is judged by the longest prefix its file matches; one
# matching none fails the gate, so a new tier gets a threshold before it gets
# code. core/wire is not here: .cargo/mutants.toml excludes it (generated).
# root/bin at 0 reports its survivors and refuses nothing: the composition root
# holds no logic, and the binary's wiring is shown by running it, not by unit
# tests.
# The mutation run's memory cap (gates/memory-cap.sh): a systemd user scope
# with MemoryMax and MemorySwapMax, OOMPolicy=continue, so a mutant whose test
# grows without bound is killed by the cap's OOM killer (caught) instead of
# filling the machine (2026-11-15). MUTANTS_MEMORY_MAX=none opts out, said in
# the run's log; MUTANTS_MEMORY_MAX and MUTANTS_SWAP_MAX change the cap.
# 8G (owner ruling of 2026-11-16, down from 16G).
mutants_memory_max := env("MUTANTS_MEMORY_MAX", "16G")
mutants_swap_max := env("MUTANTS_SWAP_MAX", "2G")
# The test gates' memory cap, the same scope (owner ruling of 2026-11-16):
# every run of the gates' `_tests` (`test`, `test-pkg`, `test-staged`, and
# the test leg of `closeout` and `closeout-ratchet`) and the
# ratchet base's feature runner (scripts/ratchet-base.sh); the whole-workspace
# ones of them also under the machine-wide test lock (gates/tests-lock.sh,
# one at a time per machine; `test-pkg` takes none). TESTS_MEMORY_MAX=none
# opts out, said in the run's log; TESTS_MEMORY_MAX and TESTS_SWAP_MAX change
# the cap.
tests_memory_max := env("TESTS_MEMORY_MAX", "16G")
tests_swap_max := env("TESTS_SWAP_MAX", "2G")
# The shared staged target's size cap (scripts/land-sweep.sh, run at the end of
# a landing): its incremental directories go first, and what is still larger
# than this is removed whole (owner ruling 2026-11-24). STAGED_TARGET_CAP
# changes it.
staged_target_cap := env("STAGED_TARGET_CAP", "40G")

# The sweep of a checkout's target/ (scripts/trim-targets.sh) is the released
# cargo-sweep pinned at cargo_sweep_version (`cargo install --locked
# cargo-sweep@0.8.0`); any other version fails it.
cargo_sweep_version := "0.8.0"

# The unused-dependency gate (scripts/unused-deps-check.sh) is the released
# cargo-machete pinned at cargo_machete_version (`cargo install --locked
# cargo-machete@0.9.1`, as the dev container and CI install it); any other
# version fails it.
cargo_machete_version := "0.9.1"

# Cherenkov is run once per family, each with its own config
# (.cargo/mutants.<family>.toml): "<family>=<crate>,<crate> ...". ctxloom has
# one (.cargo/mutants.toml, every crate's), so none is named.
mutation_families := ""

mutation_thresholds := "crates/core/domain=90 crates/core/read-model=90 crates/core/ports=90 crates/core/application=90 crates/adapters=90 crates/root/compose=0 crates/root/daemon=0 crates/root/lib=0 crates/root/bin=0"

# Staged paths outside any crate that can change what every crate builds or
# tests (bash globs, `*` crossing `/`): one of these staged tests the whole
# workspace.
workspace_wide := "Cargo.toml Cargo.lock rust-toolchain.toml proto/* .cargo/config.toml .cargo/config .config/nextest.toml scripts/nextest-build-binaries.sh"

# The cargo arguments `check-windows` (gates/os-gates.just) compiles for a
# Windows target: driven adapters that use the platform seams, without C
# dependencies (those need a mingw C compiler). pty-unix is compiled as a
# Windows build has it: without its `pty-process` feature, refusing spawns.
windows_packages := "-p content-fs -p config-files -p cache-files -p surface-files -p remote-git -p liveness -p thread-cpu -p session-files -p deps-files -p editor-process -p pty-ports -p pty-unix -p engine-claude"

# Where this machine's checkout of rust-support's templates/clippy-disallowed.toml
# is, the canonical OS and filesystem list `lint-clippy-sync` compares
# clippy.toml with. A sibling checkout of the repository by default; set
# RUST_SUPPORT_TEMPLATE to the file's path elsewhere (a worktree).
clippy_template := env("RUST_SUPPORT_TEMPLATE", TOP + "/../rust-support/templates/clippy-disallowed.toml")

# Build every crate, in the PURGE flavour (owner ruling 2026-11-27: the local
# default builds and tests the flavour with the destroy verbs; CI builds the
# plain one too, `build-plain`). Needs protoc on PATH and access to
# github.com (angzarr-proto). Then the purge binary it made is held to its
# checks (`purge-binary`).
[group('check')]
[doc("Build every crate, purge flavour (needs protoc and github.com)")]
[no-exit-message]
build:
    #!/usr/bin/env bash
    set -euo pipefail
    terse=(-q --message-format=short)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    just --justfile {{TOP}}/justfile _run build workspace cargo \
        cargo build "${terse[@]}" --manifest-path {{TOP}}/Cargo.toml --workspace --features purge
    exec just --justfile {{TOP}}/justfile purge-binary

# The purge binary (a build of the workspace without its dev-dependencies,
# `--features purge`, as `build` makes it) is held to knowing only the real
# engines (ruling 52: the mocks are test-support's;
# scripts/plain-engines-check.sh) and to HAVING the destroy verbs
# (scripts/purge-present-check.sh). No test build can see the first, since a
# test build unifies features. The pre-commit gate after clippy (owner ruling
# 2026-11-18, evening; the purge flavour is the default since 2026-11-27), and
# the end of `build`. The plain flavour's own checks are `build-plain`'s.
[private]
[group('hook')]
[doc("pre-commit: the purge binary knows only the real engines and has the destroy verbs")]
[no-exit-message]
purge-binary:
    #!/usr/bin/env bash
    set -euo pipefail
    terse=(-q --message-format=short)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    target=${CARGO_TARGET_DIR:-{{TOP}}/target}
    exec just --justfile {{TOP}}/justfile _run purge-binary workspace plain-binary \
        bash -c 'cargo build "${@:3}" --manifest-path "$1/Cargo.toml" --workspace --features purge &&
            "$1/scripts/plain-engines-check.sh" "$2/debug/ctxloom" &&
            "$1/scripts/purge-present-check.sh" "$2/debug/ctxloom"' purge-binary {{TOP}} "$target" "${terse[@]}"

# The PLAIN flavour's build (the deleting verbs shown and refused), CI's alone (owner ruling
# 2026-11-27; the ci.yml and nightly.yml jobs call it): the workspace without
# its dev-dependencies and without `purge`, held to knowing only the real
# engines (scripts/plain-engines-check.sh) and to refusing every destroy (ruling
# 94b and the verb's visibility, 2026-12-12: scripts/plain-destroy-check.sh). It builds into the same
# `target/debug/ctxloom` as `build`, so a checkout that runs it must run
# `just build` again after.
[group('check')]
[doc("Build every crate, plain flavour, and hold the binary to refusing every destroy (CI)")]
[no-exit-message]
build-plain:
    #!/usr/bin/env bash
    set -euo pipefail
    terse=(-q --message-format=short)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    target=${CARGO_TARGET_DIR:-{{TOP}}/target}
    exec just --justfile {{TOP}}/justfile _run build-plain workspace plain-binary \
        bash -c 'cargo build "${@:3}" --manifest-path "$1/Cargo.toml" --workspace &&
            "$1/scripts/plain-engines-check.sh" "$2/debug/ctxloom" &&
            "$1/scripts/plain-destroy-check.sh" "$2/debug/ctxloom"' build-plain {{TOP}} "$target" "${terse[@]}"

# The extract of `purge-binary` and `build-plain` (both name it): a build's diagnostics as `cargo`'s are; else
# the failing check's own words, its summary first (each check is silent
# on a pass).
[private]
[positional-arguments]
_extract-plain-binary log rc:
    #!/usr/bin/env bash
    set -euo pipefail
    if grep -qE '^[^ ]+:[0-9]+:[0-9]+: error|^error(\[[A-Z0-9]+\])?: ' "$1"; then
        exec just --justfile '{{TOP}}/justfile' _extract-cargo "$1" "$2"
    fi
    # A build's warnings are not why it failed: the check's words are.
    said=$(grep -vE '^[^ ]+:[0-9]+:[0-9]+: warning|^warning: ' "$1" || true)
    if [ -n "$said" ]; then echo "$said"; else echo "failed (exit $2)"; fi

# Install the Rust ctxloom beside the Go one (owner ruling 164): the PLAIN
# binary (no test-support, the PURGE flavour, owner ruling 2026-11-27, held
# to the real engines and to having the destroy verbs by the two checks
# `just build` runs; installed under the plain name `ctxloom`, no suffix:
# the released archives alone are `ctxloom-purge-*`), in the profile `just build` uses (the workspace
# defines no release profile of its own), as
# ~/.local/lib/ctxloom/ctxloom, and the wrapper ~/.local/bin/ctxloom (ahead of
# a Go ctxloom in ~/go/bin on PATH) that runs it with the default home,
# CTXLOOM_DATA_DIR=~/.ctxloom (owner, 2026-11-30: Go is retired; its files there
# were archived and ~/.ctxloom-rs/.ctxloom moved in), named so a stale value
# inherited from an older install never wins. Its hooks call `ctxloom`,
# the running binary's file name (ruling 163), which leads the engine's PATH.
# Idempotent: a file already as it should be is left alone and said so. One
# line per action. One ctxloom version runs at a time (owner, OD-62): the
# changed binary is put BESIDE the installed one, the NEW binary stops the
# home's daemon with a PLAIN `ctxloom daemon stop` (refused while the daemon
# hosts runs, and it leaves every frontend, a live session, running: the next
# daemon adopts their leases), the old daemon's process is confirmed exited, and
# only then is the new binary renamed into place (atomic) and its own
# daemon started (`daemon ensure`: it replaces an idle older daemon that a
# surviving session started in between). A daemon that
# hosts children is not stopped: the install is refused, naming them, and the
# installed binary stays (scripts/install-shutdown.sh, its self-test in
# `just selftest`).
[group('install')]
[doc("Build the purge-flavour binary and the static guest ctxloom, install them (and the pinned nats-server) as ~/.local/lib/ctxloom/{ctxloom,ctxloom-guest,nats-server} behind ~/.local/bin/ctxloom (home ~/.ctxloom)")]
[no-exit-message]
install profile="dev":
    #!/usr/bin/env bash
    set -euo pipefail
    "{{TOP}}/scripts/install-guard.sh"
    terse=(-q --message-format=short)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    target=${CARGO_TARGET_DIR:-{{TOP}}/target}
    # cargo puts the dev profile in target/debug, any other in target/<profile>.
    dir={{ if profile == "dev" { "debug" } else { profile } }}
    built="$target/$dir/ctxloom"
    just --justfile {{TOP}}/justfile _run install-build ctxloom cargo \
        bash -c 'cargo build --profile {{profile}} "${@:4}" --manifest-path "$1/Cargo.toml" --package ctxloom --bin ctxloom --features purge &&
            "$1/scripts/plain-engines-check.sh" "$2" &&
            "$1/scripts/purge-present-check.sh" "$2"' install {{TOP}} "$built" "${terse[@]}"
    lib="$HOME/.local/lib/ctxloom"
    program="$lib/ctxloom"
    wrapper="$HOME/.local/bin/ctxloom"
    mkdir -p "$lib" "$HOME/.local/bin"
    # The daemon's binary leads every child's PATH: nobody but its owner may
    # write its directory, whatever umask made it (a 002 umask makes 775).
    chmod 0755 "$lib"
    # The static guest every container child runs, built from this same tree
    # and installed beside the daemon's own binary BEFORE the daemon is
    # replaced: a guest that cannot be built stops the install with nothing
    # replaced.
    just --justfile {{TOP}}/justfile install-guest "$built" "$lib"
    # taskloom installs WITH ctxloom (owner ruling 2026-12-09), at the rev
    # Cargo.lock pins: ctxloom links taskloom's project registry and runs the
    # `taskloom` program, both over the one registry file, and a program older
    # than the library refuses what it writes. Not one-time: every repin
    # needs it. Built here, before the daemon is stopped; put in place in the
    # stop window below, before the new daemon starts and writes the
    # registry. Pinned by rev, it is built in a worktree of its own at the
    # rev (target/taskloom-install-src), so where the taskloom checkout's
    # HEAD stands does not matter; under a local pin it is built from the
    # checkout the pin patches to, as it stands. A checkout missing or a rev
    # it cannot fetch fails the install, with nothing replaced
    # (scripts/taskloom-install.sh, its self-test in `just selftest`).
    taskloom_dest=${TASKLOOM_RS_ROOT:-$HOME/.local/share/taskloom-rs}
    taskloom_stage="$target/taskloom-install"
    "{{TOP}}/scripts/taskloom-install.sh" stage {{TOP}} "${TASKLOOM_CHECKOUT:-$HOME/workspace/ctxloom/taskloom}" "$taskloom_stage" "$taskloom_dest"
    # The supervisor's broker (`daemon.broker: on`) runs the nats-server BESIDE
    # ctxloom, at the version the pin names: staged here, placed with taskloom
    # in the stop window, so the old broker is gone (the stop script waits
    # for broker.pid) before the new supervisor starts the pinned one
    # (scripts/nats-install.sh, its self-test in `just selftest`).
    nats_stage="$target/nats-install"
    "{{TOP}}/scripts/nats-install.sh" stage {{TOP}} "$nats_stage" "$lib/nats-server"
    if cmp -s "$built" "$program"; then
        echo "ok   unchanged $program"
        # one-time: remove after it next runs (owner ruling 2026-12-22)
        # Stops nothing, so it moves nothing while a daemon runs: it stops the
        # install, naming the daemon, if a store this build cannot open is
        # there (scripts/store-move-once.py).
        "{{TOP}}/scripts/store-move-once.py" "$built" "$HOME/.ctxloom" || exit 1
        "{{TOP}}/scripts/taskloom-install.sh" place "$taskloom_stage" "$taskloom_dest"
        "{{TOP}}/scripts/nats-install.sh" place "$nats_stage" "$lib/nats-server"
    else
        # Beside it first; then the daemon is stopped by the new binary
        # (refused, the installed binary kept, while it hosts children), its
        # process confirmed exited; then renamed over it: a running ctxloom
        # keeps its file.
        install -m 0755 "$built" "$program.new"
        "{{TOP}}/scripts/install-shutdown.sh" "$built" "$HOME/.ctxloom" || {
            rm -f "$program.new"
            exit 1
        }
        # one-time: remove after it next runs (owner ruling 2026-12-22)
        # The daemon is stopped and the new binary not yet in place: a store
        # the new binary cannot open (the previous generation's) is moved, with
        # its -wal, -shm and the holds kept for its sessions, to a dated
        # directory beside it, never deleted (scripts/store-move-once.py). The
        # new daemon then starts on an empty store. A failure (a lock still
        # held, a file in use, a rename that fails) stops the install with the
        # old binary and the old store in place.
        "{{TOP}}/scripts/store-move-once.py" "$built" "$HOME/.ctxloom" || {
            rm -f "$program.new"
            exit 1
        }
        mv -f "$program.new" "$program"
        echo "ok   installed $program"
        "{{TOP}}/scripts/taskloom-install.sh" place "$taskloom_stage" "$taskloom_dest"
        "{{TOP}}/scripts/nats-install.sh" place "$nats_stage" "$lib/nats-server"
        # A session's MCP server that outlived the stop may have started the
        # OLD binary's daemon since: the new binary's `daemon ensure` replaces
        # an idle older daemon and starts its own. Not started, the next
        # ctxloom call starts it.
        # one-time: remove after it next runs (owner ruling 2026-12-09)
        # The start is wrapped by scripts/project-move-once.py: the new
        # daemon's start-time mover moves a split project's directories to
        # its one id, unless a live session lock is held (named, skipped,
        # the install not failed); the script checks what it left and says
        # so in one line. The main checkout is named for its marker.
        main=$(dirname "$(git -C "{{TOP}}" rev-parse --path-format=absolute --git-common-dir)")
        data="$HOME/.ctxloom"
        "{{TOP}}/scripts/project-move-once.py" "$data" "$main" -- \
            bash -c 'set -o pipefail; CTXLOOM_DATA_DIR="$1" "$2" daemon ensure --format text | sed "s/^/ok   daemon ensure: /"' \
            ensure "$data" "$program" ||
            echo "warn the new ctxloom daemon was not started (\`ctxloom daemon ensure\` said above)" >&2
    fi
    text='#!/bin/sh
    export CTXLOOM_DATA_DIR="$HOME/.ctxloom"
    exec "$HOME/.local/lib/ctxloom/ctxloom" "$@"'
    text=$(sed 's/^    //' <<< "$text")
    if [ -f "$wrapper" ] && [ "$(cat "$wrapper")" = "$text" ] && [ -n "$(find "$wrapper" -prune -perm 755)" ]; then
        echo "ok   unchanged $wrapper"
    else
        printf '%s\n' "$text" > "$wrapper.new"
        chmod 0755 "$wrapper.new"
        mv -f "$wrapper.new" "$wrapper"
        echo "ok   wrote $wrapper"
        # A recipe is a child process: it cannot clear the calling shell's
        # command hash, which may still map ctxloom to Go's binary.
        echo "note run 'rehash' (zsh) or 'hash -r' (bash) in shells that ran ctxloom before"
    fi
    # Said, never done: it configures the user's systemd manager.
    "{{TOP}}/scripts/user-oom-policy.sh" check || true

# Make a global OOM kill take only the runaway process, never the whole scope
# of a terminal (its daemon and sessions with it): the systemd user manager's
# DefaultOOMPolicy=continue, a drop-in under ~/.config/systemd/user.conf.d. It
# takes effect at the manager's next start or `systemctl --user daemon-reexec`
# (not run here). `just install` says when it is not set. See
# scripts/user-oom-policy.sh.
[group('install')]
[doc("Set the systemd user manager's DefaultOOMPolicy=continue, so an OOM kill no longer stops a whole terminal scope")]
[no-exit-message]
guard-user-oom:
    @{{TOP}}/scripts/user-oom-policy.sh apply

# Links to scripts/engine-cap.sh named claude and opencode in `dir`: an engine
# started from them runs in a memory-capped systemd scope of its own (caps:
# ENGINE_MEMORY_MAX, default 8G, ENGINE_SWAP_MAX, default 1G; `none` turns the
# cap off). Point ctxloom at a link with the engine's existing `command`
# setting, or put `dir` first on the PATH the engine is found on.
[group('install')]
[doc("Link claude and opencode in DIR to the memory-capped engine wrapper (scripts/engine-cap.sh)")]
[no-exit-message]
engine-links dir:
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p '{{dir}}'
    for engine in claude opencode; do
        ln -sfn '{{TOP}}/scripts/engine-cap.sh' '{{dir}}'"/$engine"
        echo "ok   {{dir}}/$engine -> {{TOP}}/scripts/engine-cap.sh"
    done

[group('install')]
[doc("`just install` with the release profile: an optimised daemon binary, same guard, guest and wrapper")]
[no-exit-message]
install-release: (install "release")

# Install the Rust ctxloom on Windows (owner ruling: the exe on PATH and a
# user CTXLOOM_DATA_DIR), under Git Bash: the PLAIN binary (`cargo build` of the
# package, no feature named), as %LOCALAPPDATA%\Programs\ctxloom\ctxloom.exe,
# and the USER variable CTXLOOM_DATA_DIR set to %USERPROFILE%\.ctxloom (the default, named) with
# `setx`, only when the user's own value (HKCU\Environment) is not that
# already. There is no wrapper: the home is the variable, which every new
# terminal and every engine's hook process (ruling 112's CTXLOOM_DATA_DIR) sees.
# The directory is put on nobody's PATH: when the current PATH lacks it, the
# recipe says how to add it to the user's Path, and edits no registry key for
# it. A running ctxloom.exe cannot be overwritten but can be renamed, so the
# old one is moved aside first. Idempotent, one line per action, like
# `install` (the purge flavour too). The two checks `install` runs are not run here: they
# run the binary with `env -i`, which on Windows leaves it no SYSTEMROOT and
# no USERPROFILE (`just install` and `just build` hold the same build to them
# on unix). Unverified: written without a Windows machine to run it on.
[group('install')]
[doc("On Windows (Git Bash): install ctxloom.exe in %LOCALAPPDATA%\\Programs\\ctxloom, CTXLOOM_DATA_DIR a user variable")]
[no-exit-message]
install-windows:
    #!/usr/bin/env bash
    set -euo pipefail
    "{{TOP}}/scripts/install-guard.sh"
    case "$(uname -s)" in
        MINGW*|MSYS*|CYGWIN*) ;;
        *) echo "FAIL install-windows: run it under Git Bash on Windows; elsewhere it is \`just install\`" >&2; exit 1 ;;
    esac
    : "${LOCALAPPDATA:?FAIL install-windows: LOCALAPPDATA is not set}"
    : "${USERPROFILE:?FAIL install-windows: USERPROFILE is not set}"
    terse=(-q --message-format=short)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    target=${CARGO_TARGET_DIR:-{{TOP}}/target}
    built="$target/debug/ctxloom.exe"
    just --justfile {{TOP}}/justfile _run install-build ctxloom cargo \
        bash -c 'cargo build "${@:2}" --manifest-path "$1/Cargo.toml" --package ctxloom --bin ctxloom --features purge' \
        install {{TOP}} "${terse[@]}"
    win_dir="$LOCALAPPDATA\\Programs\\ctxloom"
    dir=$(cygpath -u "$win_dir")
    program="$dir/ctxloom.exe"
    mkdir -p "$dir"
    if cmp -s "$built" "$program"; then
        echo "ok   unchanged $program"
    else
        # Beside it first; the daemon stopped by the new binary and its
        # process confirmed exited, as `just install` does (OD-62), the
        # installed file kept on a refusal; then the old exe moved aside (a
        # running exe can be renamed, not overwritten) and the new renamed in.
        cp "$built" "$program.new"
        "{{TOP}}/scripts/install-shutdown.sh" "$built" "$USERPROFILE\\.ctxloom" || {
            rm -f "$program.new"
            exit 1
        }
        # Surviving ctxloom processes keep running the moved-aside exe, so an
        # aside is named uniquely (the next install cannot move a second exe
        # over one still in use) and older asides are swept when they can be.
        aside="$program.old.$(date +%s)"
        [ -e "$program" ] && mv -f "$program" "$aside"
        mv -f "$program.new" "$program"
        for old in "$program".old.*; do
            [ "$old" = "$aside" ] || rm -f "$old" 2>/dev/null || true
        done
        echo "ok   installed $program"
        CTXLOOM_DATA_DIR="$USERPROFILE\\.ctxloom" "$program" daemon ensure --format text | sed 's/^/ok   daemon ensure: /' ||
            echo "warn the new ctxloom daemon was not started (\`ctxloom daemon ensure\` said above)" >&2
    fi
    # The user's own variables, as the registry holds them (not this shell's,
    # which an enclosing session may have set). MSYS2_ARG_CONV_EXCL keeps Git
    # Bash from reading `/v` as a path.
    user_var() {
        MSYS2_ARG_CONV_EXCL='*' reg query 'HKCU\Environment' /v "$1" 2>/dev/null | tr -d '\r' |
            awk -v name="$1" 'toupper($1) == toupper(name) { $1 = ""; $2 = ""; sub(/^ +/, ""); print }'
    }
    home="$USERPROFILE\\.ctxloom"
    if [ "$(user_var CTXLOOM_DATA_DIR)" = "$home" ]; then
        echo "ok   unchanged CTXLOOM_DATA_DIR=$home (user)"
    else
        MSYS2_ARG_CONV_EXCL='*' setx CTXLOOM_DATA_DIR "$home" >/dev/null
        echo "ok   set CTXLOOM_DATA_DIR=$home (user; a new terminal sees it)"
    fi
    case ":$PATH:" in
        *":$dir:"*) echo "ok   on PATH $win_dir" ;;
        *) echo "todo add $win_dir to your user Path (Settings > System > About > Advanced system settings > Environment Variables), then open a new terminal" ;;
    esac

# Build the binary that ships (owner ruling 2026-11-12): no test-support,
# stamped by build.rs from VERSION and git, in `profile`: `release` (the default;
# Cargo.toml's release profile, fat LTO with line tables, which
# `release-package` splits and strips) or `ci-artifact` (CI's per-push
# artifact on main: cargo's release defaults, no LTO, unstripped). `flavour`
# is `plain` (the default: append-only, the deleting verbs shown and refused; held to that by
# plain-destroy-check.sh, the one `just build-plain` runs too) or `purge` (the cargo feature of that name, the
# destroy verbs; held to RUNNING them, not refusing, by purge-present-check.sh). The two
# flavours build into one directory, so a caller packages one before it builds
# the other. The gate's `ok`/`FAIL` line goes to stderr; stdout is the binary's
# path alone (`ctxloom.exe` on Windows), for a caller to take with
# `$(just release-binary)`. CARGO_BUILD_TARGET, when set, is cargo's target (a
# cross build: ctxloom/ci's binaries workflow builds x86_64-apple-darwin on an
# arm64 macOS runner), and the binary is under target/<triple>/<profile>/.
[group('install')]
[doc("Build the shipped binary (profile release|ci-artifact, flavour plain|purge) and print its path")]
[no-exit-message]
release-binary profile="release" flavour="plain":
    #!/usr/bin/env bash
    set -euo pipefail
    case '{{profile}}' in
        release | ci-artifact) ;;
        *) echo "FAIL release-binary: profile '{{profile}}' is not release or ci-artifact" >&2; exit 1 ;;
    esac
    features=(); check='{{TOP}}/scripts/plain-destroy-check.sh'
    case '{{flavour}}' in
        plain) ;;
        purge) features=(--features purge); check='{{TOP}}/scripts/purge-present-check.sh' ;;
        *) echo "FAIL release-binary: flavour '{{flavour}}' is not plain or purge" >&2; exit 1 ;;
    esac
    terse=(-q --message-format=short)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    target=${CARGO_TARGET_DIR:-{{TOP}}/target}
    built="$target/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}{{profile}}/ctxloom"
    just --justfile {{TOP}}/justfile _run release-binary ctxloom cargo \
        bash -c 'top=$1; built=$2; profile=$3; check=$4; shift 4
            cargo build "$@" --profile "$profile" --manifest-path "$top/Cargo.toml" --package ctxloom --bin ctxloom &&
            "$top/scripts/plain-engines-check.sh" "$built" &&
            "$check" "$built"' release-binary {{TOP}} "$built" '{{profile}}' "$check" ${features[@]+"${features[@]}"} "${terse[@]}" >&2
    [ -f "$built.exe" ] && built=$built.exe
    echo "$built"

# `release-binary` for the purge flavour, under a recipe name of its own so a
# caller that takes a recipe name alone (ctxloom/ci's binaries workflow:
# `build-recipe`, `package-recipe`) can ask for it.
[group('install')]
[doc("Build the purge flavour of the shipped binary and print its path")]
[no-exit-message]
release-binary-purge profile="release":
    @just --justfile {{TOP}}/justfile release-binary '{{profile}}' purge

# The Linux guest build (S0): `release-binary` for x86_64-unknown-linux-musl, the one
# static target (aarch64 is a later landing), held to naming no dynamic
# interpreter (scripts/static-binary-check.sh) so it runs in any container image.
# The target comes from rust-toolchain.toml. Prints the binary's path. The default
# dev build stays glibc.
[group('install')]
[doc("Build the static Linux guest binary (x86_64 musl) and print its path: build-static [profile] [flavour]")]
[no-exit-message]
build-static profile="release" flavour="plain":
    #!/usr/bin/env bash
    set -euo pipefail
    built=$(CARGO_BUILD_TARGET=x86_64-unknown-linux-musl just --justfile {{TOP}}/justfile release-binary '{{profile}}' '{{flavour}}')
    {{TOP}}/scripts/static-binary-check.sh "$built" >&2
    echo "$built"

# The static guest ctxloom a container child runs: the one binary the container
# launcher mounts read-only at /usr/local/bin/ctxloom in each child (the agent
# image has no ctxloom, and the host's dynamic binary needs a newer libc than
# it). Built with the host's musl-gcc when there is one, else in the dev
# container. Prints the binary's path.
[group('install')]
[doc("Build the static guest ctxloom a container child runs and print its path")]
[no-exit-message]
guest-binary:
    #!/usr/bin/env bash
    set -euo pipefail
    if command -v musl-gcc >/dev/null 2>&1; then
        just --justfile {{TOP}}/justfile build-static release plain | tail -n 1
    else
        just --justfile {{TOP}}/justfile devcontainer build-static release plain >&2
        echo "{{TOP}}/target/devcontainer/x86_64-unknown-linux-musl/release/ctxloom"
    fi

# Install the guest binary as `ctxloom-guest` in `lib`, beside the daemon's
# binary (ctxloom-compose's `container_guest::GUEST_FILE`, where the daemon
# looks), when it is built from the same tree as `built`, the daemon's own
# binary: the same VERSION and commit. (A dirty tree's stamp carries the time
# its tracked files last changed, so the stamps are compared without it.) A
# child's `ctxloom version` is then the daemon's. `lib` is the install's, so a
# test installs to a scratch one.
[group('install')]
[doc("Build and install the static guest ctxloom beside the daemon's: install-guest <daemon binary> <lib dir>")]
[no-exit-message]
install-guest built lib:
    #!/usr/bin/env bash
    set -euo pipefail
    guest=$(just --justfile {{TOP}}/justfile guest-binary)
    stamp() { "$1" version --format json | jq -r .value.version | tr -d '\r' | sed -E 's/-[0-9]{8}T[0-9]{6}$//'; }
    daemon_stamp=$(stamp '{{built}}')
    guest_stamp=$(stamp "$guest")
    if [ "$daemon_stamp" != "$guest_stamp" ]; then
        echo "FAIL install-guest: the guest is $guest_stamp and the daemon's binary is $daemon_stamp: they were not built from the same tree" >&2
        echo "  fix: build both again from one checkout (\`just install\` does)" >&2
        exit 1
    fi
    mkdir -p '{{lib}}'
    target='{{lib}}/ctxloom-guest'
    if cmp -s "$guest" "$target"; then
        echo "ok   unchanged $target ($guest_stamp)"
    else
        install -m 0755 "$guest" "$target.new"
        mv -f "$target.new" "$target"
        echo "ok   installed $target ($guest_stamp)"
    fi

# A just recipe run in the dev container (.devcontainer/Containerfile, built and
# tagged ctxloom-dev:local first), for a build the host lacks the tools for:
# `just devcontainer build-static` needs musl-gcc, which only the image carries.
# The checkout and its git common directory are mounted at their own paths (the
# justfile's TOP and the build's version stamp read git), the caller's uid owns
# what it writes, and its cargo output goes to target/devcontainer, apart from
# the host's glibc build, with cargo's download caches beside it.
# CONTAINER_ENGINE picks podman (default) or docker.
[group('install')]
[doc("Run a just recipe in the dev container image: devcontainer <recipe> [args]")]
[no-exit-message]
devcontainer +args:
    #!/usr/bin/env bash
    set -euo pipefail
    engine=${CONTAINER_ENGINE:-podman}
    common=$(git -C {{TOP}} rev-parse --path-format=absolute --git-common-dir)
    out={{TOP}}/target/devcontainer
    mkdir -p "$out/cargo-registry" "$out/cargo-git"
    "$engine" build -q -t ctxloom-dev:local -f {{TOP}}/.devcontainer/Containerfile {{TOP}}/.devcontainer >&2
    userns=(); [ "$engine" = podman ] && userns=(--userns=keep-id)
    # A checkout that points a dependency at a local checkout of another
    # repository (.cargo/local-pins.toml, which the build reads from the
    # checkout) needs that checkout where the pin names it: each repository a
    # pin names is mounted read-only at its own path.
    pinned=()
    if [ -f {{TOP}}/.cargo/local-pins.toml ]; then
        while read -r repo; do
            pinned+=(-v "$repo:$repo:ro")
        done < <(sed -n 's/^[^#]*path = "\([^"]*\)".*/\1/p' {{TOP}}/.cargo/local-pins.toml |
            while read -r dir; do git -C "$dir" rev-parse --show-toplevel; done | sort -u)
    fi
    exec "$engine" run --rm "${userns[@]}" --user "$(id -u):$(id -g)" -e HOME=/tmp \
        -e CARGO_TARGET_DIR="$out" -v "$out/cargo-registry:/usr/local/cargo/registry" -v "$out/cargo-git:/usr/local/cargo/git" \
        ${pinned[@]+"${pinned[@]}"} \
        -v {{TOP}}:{{TOP}} -v "$common:$common" -w {{TOP}} \
        ctxloom-dev:local just {{args}}

# The release's files for `os` (linux, macos or windows): the release-profile
# binary, stripped, next to its debug file (linux `<name>.debug` by its
# .gnu_debuglink and build id, macOS `<name>.dSYM.zip`, Windows `<name>.exe`
# with `<name>.pdb`), in `out`, named `<name>` (release.yml's
# `ctxloom-<stamp>-<os>-<arch>`; by default `ctxloom-<stamp>-<os>-<machine>`,
# `ctxloom-purge-...` for the purge flavour).
# scripts/release-package.sh does the work; on linux it also proves the debug
# file resolves an address of the stripped binary to file:line when an
# llvm-symbolizer is found. stdout: the files' paths, one per line.
# `profile` is release-binary's: `ci-artifact` (debug = 0, nothing to split)
# packages the binary alone, copied as `<name>[.exe]`, one line.
[group('install')]
[doc("Package the release binary with its debug file: release-package <linux|macos|windows> [out] [name] [profile] [flavour]")]
[no-exit-message]
release-package os out="dist" name="" profile="release" flavour="plain":
    #!/usr/bin/env bash
    set -euo pipefail
    bin=$(just --justfile {{TOP}}/justfile release-binary '{{profile}}' '{{flavour}}')
    name='{{name}}'
    if [ -z "$name" ]; then
        stamp=$("$bin" version --format json | jq -r .value.version | tr -d '\r')
        prefix=ctxloom; [ '{{flavour}}' = plain ] || prefix="ctxloom-{{flavour}}"
        name="$prefix-$stamp-{{os}}-$(uname -m)"
    fi
    if [ '{{profile}}' = ci-artifact ]; then
        mkdir -p '{{out}}'
        ext=; [ "${bin%.exe}" != "$bin" ] && ext=.exe
        cp "$bin" "{{out}}/$name$ext"
        echo "$(cd '{{out}}' && pwd)/$name$ext"
        exit 0
    fi
    {{TOP}}/scripts/release-package.sh '{{os}}' "${bin%.exe}" '{{out}}' "$name"

# `release-package` for the purge flavour, under a recipe name of its own (see
# `release-binary-purge`).
[group('install')]
[doc("Package the purge flavour: release-package-purge <linux|macos|windows> [out] [name] [profile]")]
[no-exit-message]
release-package-purge os out="dist" name="" profile="release":
    @just --justfile {{TOP}}/justfile release-package '{{os}}' '{{out}}' '{{name}}' '{{profile}}' purge

# Install the arch-lint binary at the pinned rust-support commit, unless it is
# there.
[private]
_arch-lint-ready:
    #!/usr/bin/env bash
    set -euo pipefail
    {{TOP}}/scripts/arch-lint-install.sh '{{arch_lint_root}}' {{arch_lint_rev}} {{TOP}}/target/logs/arch-lint-install.log

# lint-arch over the STAGED tree: lefthook's pre-commit `arch` step. The gate
# reads Cargo.toml through `cargo metadata`, which a local-pins patch in the
# working tree's gitignored .cargo/config.toml (and any unstaged edit) changes;
# the throwaway tree holds what the commit will.
[no-exit-message]
[private]
lint-arch-staged:
    @just --justfile {{TOP}}/justfile _staged-tree lint-arch

# Clippy, warnings denied, including the core's purity rules
# (crates/core/clippy.toml), after `lint-os` and `lint-arch`: lefthook's `clippy` step. Clippy
# reads only the nearest clippy.toml, so the core's repeats the root's nesting
# threshold and every method the root's disallows (the file I/O the
# file-system seam holds); refuse to lint if they differ.
[group('check')]
[doc("Clippy, warnings denied, with the core's purity rules and the OS-cfg check, after the gate scripts' own self-tests")]
[no-exit-message]
lint: lint-secret-rules lint-nats-notices lint-arch lint-client-boundary lint-path-deps lint-unused-deps lint-handoffs lint-feed-pending lint-feed-cited lint-keepalive lint-applier-skips lint-test-docs lint-test-locks lint-one-writer lint-projectors lint-containment selftest
    #!/usr/bin/env bash
    set -euo pipefail
    root=$(grep '^excessive-nesting-threshold' {{TOP}}/clippy.toml)
    core=$(grep '^excessive-nesting-threshold' {{TOP}}/crates/core/clippy.toml)
    if [ "$root" != "$core" ]; then
        echo "FAIL lint: clippy.toml ($root) and crates/core/clippy.toml ($core) disagree on nesting" >&2
        exit 1
    fi
    paths() { grep -o 'path = "[^"]*"' "$1" | sort -u; }
    missing=$(comm -23 <(paths {{TOP}}/clippy.toml) <(paths {{TOP}}/crates/core/clippy.toml) | tr '\n' ' ')
    if [ -n "$missing" ]; then
        echo "FAIL lint: crates/core/clippy.toml does not disallow what clippy.toml does: $missing" >&2
        exit 1
    fi
    {{TOP}}/scripts/os-cfg-check.sh
    {{TOP}}/scripts/exec-mode-check.sh
    {{TOP}}/scripts/cli-output-docs.sh check
    {{TOP}}/scripts/flat-isolation-key-check.sh
    # The guest build is judged where `just build-static` made it, on the host or
    # in the dev container (`just devcontainer build-static`); a checkout that has
    # not built it has nothing to judge (the script's own proof is `selftest`).
    for musl in "${CARGO_TARGET_DIR:-{{TOP}}/target}" {{TOP}}/target/devcontainer; do
        musl=$musl/x86_64-unknown-linux-musl/release/ctxloom
        if [ -f "$musl" ]; then {{TOP}}/scripts/static-binary-check.sh "$musl"; fi
    done
    terse=(-q --message-format=short)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    exec just --justfile {{TOP}}/justfile _run lint workspace cargo \
        cargo clippy "${terse[@]}" --manifest-path {{TOP}}/Cargo.toml --workspace --all-targets -- -D warnings

# No in-memory hand-off between components (owner ruling 2026-11-25: aggregates,
# projectors and runners communicate exclusively by messages): ast-grep over
# crates/core/application and crates/root refuses a lock around a collection,
# a Condvar, a channel sender carrying a value and a boxed closure held as a
# field, static or trait parameter, unless scripts/handoff-allow.txt lists it
# with why (`debt:` for one to be replaced by a message). Part of `just lint`.
[group('check')]
[doc("No in-memory hand-off between components (ast-grep, allow list scripts/handoff-allow.txt)")]
[no-exit-message]
lint-handoffs:
    @{{TOP}}/scripts/handoff-check.sh

# Rule 6's buffered-entry token: ast-grep (scripts/feed-pending-rules/) refuses
# any `Recorded::pending`, tests included, outside the daemon's feed module
# (daemon-application's feed.rs). Part of `just lint`.
[group('check')]
[doc("Recorded::pending is taken only in the daemon's feed module (ast-grep, scripts/feed-pending-check.sh)")]
[no-exit-message]
lint-feed-pending:
    @{{TOP}}/scripts/feed-pending-check.sh

# Rule 6's cited token (design D12 (i)): ast-grep (scripts/feed-cited-rules/)
# refuses any `Recorded::cited`, tests included, outside the runner's engine
# feed (ctxloom-compose's runner/engine.rs) and the constructor's own tests.
# Part of `just lint`.
[group('check')]
[doc("Recorded::cited is taken only in the runner's engine feed (ast-grep, scripts/feed-cited-check.sh)")]
[no-exit-message]
lint-feed-cited:
    @{{TOP}}/scripts/feed-cited-check.sh

# HTTP/2 keepalive is one setting for every server and client (owner ruling
# R-stream-liveness): no tonic server or channel is built outside
# rust-support's `LocalServer` and `pinned_channel`, each pinned channel is
# dialed with `Keepalive::default()`, and no server's `Limits` sets its own
# (scripts/keepalive-check.sh). Part of `just lint`.
[group('check')]
[doc("every HTTP/2 server and channel carries the shared keepalive (scripts/keepalive-check.sh)")]
[no-exit-message]
lint-keepalive:
    @{{TOP}}/scripts/keepalive-check.sh

# No `mutants::skip` on an `#[applies]` whose event the domain's `apply` folds
# into state: a skip claims the applier changes nothing, and on one that does it
# blinds the mutation gate to that state. Part of `just lint`.
[group('check')]
[doc("No mutants::skip on an applier whose event the domain folds into state (scripts/applier-skip-check.sh)")]
[no-exit-message]
lint-applier-skips:
    @{{TOP}}/scripts/applier-skip-check.sh

# Owner ruling 2026-12-10: every Rust test carries a `///` doc comment saying in
# English what it tests. ast-grep (scripts/test-doc-rules/) finds the test fns
# under crates/; scripts/test-doc-check.sh refuses one with no doc directly
# above it, past its attributes. Part of `just lint`.
[group('check')]
[doc("Every test fn has a /// doc comment (ast-grep, scripts/test-doc-check.sh)")]
[no-exit-message]
lint-test-docs:
    @{{TOP}}/scripts/test-doc-check.sh

# A reviewed red test is locked in .ltk/locks.yaml (`ltk lock`), and ltk's edit
# hook refuses an agent's Edit of it. This catches a shell write the hook
# cannot see: a locked file whose content differs, or that moved or was deleted,
# fails. No lock file passes; one needs ltk on PATH. Part of `just lint`.
[group('check')]
[doc("A locked reviewed test is unchanged: ltk locks check (scripts/test-locks-check.sh)")]
[no-exit-message]
lint-test-locks:
    @{{TOP}}/scripts/test-locks-check.sh

# The client-boundary ledger (arch-rules.toml, owner ruling 2026-12-03) only
# shrinks: no entry the merge-base lacks, each naming the RPC or unit that
# retires it. arch-lint (lint-arch) holds the edges and stale entries. Part of
# `just lint`.
[group('check')]
[doc("The client-boundary ledger only shrinks (scripts/client-boundary-check.sh)")]
[no-exit-message]
lint-client-boundary:
    @{{TOP}}/scripts/client-boundary-check.sh

# The daemon is the store's one writer: clippy's disallowed-methods refuses a
# kernel started or the store opened outside it, and an allowed site lives in
# the daemon's crate or the store adapter, or is one test's own. Any other
# site, and any leftover "P2 one-writer debt", fails. Part of `just lint`.
[group('check')]
[doc("No store open or kernel start outside the daemon (clippy expects live in ctxloom-daemon)")]
[no-exit-message]
lint-one-writer:
    @{{TOP}}/scripts/one-writer-check.sh

# Projectors never communicate with each other (architecture rule 2):
# ast-grep (scripts/projector-rules/) finds every `impl Model` and
# `impl ProjectorHandler` type and refuses, in the file that defines it, the
# name of another crate's projector, handle or read model, unless
# scripts/projector-allow.txt lists it with why (`PENDING` for an open owner
# ruling, noted on every run). Pure fold and value-type reuse passes. Part of
# `just lint`.
[group('check')]
[doc("Projectors hold no other projector's handle or read model (ast-grep, allow list scripts/projector-allow.txt)")]
[no-exit-message]
lint-projectors:
    @{{TOP}}/scripts/projector-check.sh

# The containment gate (design containerization r11, section 7; G1-G6 and G9):
# only the container boundary (container-runtime, container-application,
# container-cli) names an engine, the axis words and variants are spelled only
# in isolation-axes, `isolation_axes::decide` has no caller, and no root flag or
# engine socket appears outside container-runtime; Rust outside tests and the
# user-facing text (Fluent, the README and the docs but for docs/reviews, docs/plans
# and docs/decisions) are scanned, test paths are exempt in
# scripts/containment-allow.txt. `just lint` runs it.
[group('check')]
[doc("Only the container boundary names an engine, an axis word or a root flag (ast-grep, allow list scripts/containment-allow.txt)")]
[no-exit-message]
lint-containment:
    @{{TOP}}/scripts/containment-check.sh

# No dependency, [patch] or [replace] entry reaches outside the repository by
# path, and no .cargo/config.toml is tracked (scripts/path-deps-check.sh): it
# judges the staged index. Local sibling checkouts go in the gitignored
# .cargo/local-pins.toml (`cargo local-pins`). Lefthook's pre-commit `path-deps` runs this.
[group('check')]
[doc("No dependency path reaches outside the repository")]
[no-exit-message]
lint-path-deps:
    @just --justfile {{TOP}}/justfile _run path-deps staged path-deps {{TOP}}/scripts/path-deps-check.sh {{TOP}}

# The second workspace, next/ (the new daemon and runner): its own manifest, lock,
# rules and clippy.toml, never the root's. Every recipe of it first runs the guard.

# No local angzarr reaches next/ (no cargo config in force for it patches, local-pins
# included), and what next/ commits holds no angzarr that is a path or not a pushed
# commit: scripts/path-deps-check.sh --next, tested by its selftest.
[group('next')]
[doc("next/: no local pin in force, no angzarr that is a path or not pushed")]
[no-exit-message]
next-guard:
    @just --justfile {{TOP}}/justfile _run next-guard next path-deps {{TOP}}/scripts/path-deps-check.sh --next {{TOP}}

[group('next')]
[doc("next/: build every crate")]
[no-exit-message]
next-build: next-guard
    @just --justfile {{TOP}}/justfile _run next-build next cargo cargo build -q --message-format=short --manifest-path {{TOP}}/next/Cargo.toml --workspace

# The cargo selection of next-test is cargo's own: `just next-test -p worker-rules -p supervisor`,
# every crate when none is given.
[group('next')]
[doc("next/: tests of the given cargo selection (-p crate ...), every crate when none (nextest)")]
[no-exit-message]
[positional-arguments]
next-test +selection="--workspace": next-guard
    @just --justfile {{TOP}}/justfile _run next-test next tests cargo nextest run --manifest-path {{TOP}}/next/Cargo.toml --no-fail-fast --hide-progress-bar --cargo-quiet "$@"

# test-support puts the shared clock and the named moments into the program; the tests that kill it at each step need them. They
# run apart, because next-test also proves that the program without the feature has neither.
[group('next')]
[doc("next/: everything that must pass before a change lands: build, lint, tests, and the tests of the program with its test seam")]
[no-exit-message]
next-check: next-build next-lint next-test (next-test "-p" "ctxloom-next" "--features" "test-support")

# The scenarios of next/features still tagged @pending, run apart from next-test: for each group of the plan how many are red and
# why (no daemon, not built, undecided, out of slice), and a failed run when one passes or has no step.
[group('next')]
[doc("next/: the @pending scenarios by group, how many are red and why; one that passes fails the run")]
[no-exit-message]
next-pending: next-guard
    @cargo run -q --manifest-path {{TOP}}/next/Cargo.toml -p next-acceptance --bin next-acceptance -- pending

[group('next')]
[doc("next/: format the Rust")]
[no-exit-message]
next-fmt:
    cargo fmt --manifest-path {{TOP}}/next/Cargo.toml --all

[group('next')]
[doc("next/: check the formatting, changing nothing")]
[no-exit-message]
next-fmt-check:
    @just --justfile {{TOP}}/justfile _run next-fmt-check next cargo cargo fmt --manifest-path {{TOP}}/next/Cargo.toml --all -- --check

[group('next')]
[doc("next/: the dependency edges against next/arch-rules.toml")]
[no-exit-message]
next-lint-arch: _arch-lint-ready
    @just --justfile {{TOP}}/justfile _run next-lint-arch next arch-lint {{arch_lint}} --manifest-path {{TOP}}/next/Cargo.toml --rules {{TOP}}/next/arch-rules.toml

[group('next')]
[doc("next/: clippy, warnings denied: as it is built, and with the test seams, which hide whole files from the first")]
[no-exit-message]
next-clippy:
    @just --justfile {{TOP}}/justfile _run next-clippy next cargo cargo clippy -q --message-format=short --manifest-path {{TOP}}/next/Cargo.toml --workspace --all-targets -- -D warnings
    @just --justfile {{TOP}}/justfile _run next-clippy-test-support next cargo cargo clippy -q --message-format=short --manifest-path {{TOP}}/next/Cargo.toml --workspace --all-targets --all-features -- -D warnings

[group('next')]
[doc("next/: the guard, the architecture rules, the formatting and clippy")]
[no-exit-message]
next-lint: next-guard next-lint-arch next-fmt-check next-clippy

# No crate declares a dependency its sources never name: cargo-machete, at
# cargo_machete_version, over the whole workspace (scripts/unused-deps-check.sh).
# A dependency only generated code uses is listed in its crate's
# [package.metadata.cargo-machete] ignored, with where it is used. Part of
# `just lint`.
[group('check')]
[doc("No unused dependency in any crate (cargo-machete, pinned; ignores in [package.metadata.cargo-machete])")]
[no-exit-message]
lint-unused-deps:
    @UNUSED_DEPS_MACHETE_VERSION='{{cargo_machete_version}}' just --justfile {{TOP}}/justfile _run lint-unused-deps workspace unused-deps {{TOP}}/scripts/unused-deps-check.sh {{TOP}}

# `buf lint` of ctxloom's own protos (proto/buf.yaml, scripts/lint-proto.sh):
# buf's STANDARD ruleset, the vendored third_party protos the only thing left
# out (owner ruling 2026-12-05, D23). A finding is fixed, never ignored.
# `closeout` and `closeout-ratchet` run it with
# `proto-breaking`; lefthook's pre-push and post-merge steps run it beside it.
[group('check')]
[doc("buf lint (STANDARD) of ctxloom's own protos")]
[no-exit-message]
lint-proto:
    @{{TOP}}/scripts/lint-proto.sh

# `buf breaking` of the protos against a base commit (proto/buf.yaml,
# scripts/proto-breaking.sh): a change a client or daemon speaking the base's
# protos would not survive fails. A base with no buf module is said and
# skipped. `closeout` and `closeout-ratchet` judge the slice
# against their base; `push-check` the pushed commit against what the remote
# holds; `merge-check` a fast-forward against where the branch was.
[group('check')]
[doc("buf breaking of the protos against a base: proto-breaking <base> [<head>]")]
[no-exit-message]
proto-breaking base head="":
    @{{TOP}}/scripts/proto-breaking.sh '{{base}}' {{head}}

# lefthook's pre-push step (`push-check`'s twin, given the remote's name and
# git's pushed refs on stdin): a push to the remote's default branch is judged
# by `proto-breaking`, the pushed commit against the tip the remote holds
# (the pushed ref's old sha); a new branch has no tip, and is said and passed.
# Other branches go through, as `push-check`'s do. When the remote's default
# branch is unknown, every pushed branch is held to it.
[positional-arguments]
[no-exit-message]
[private]
[group('hook')]
[doc("pre-push: buf breaking of the pushed commit against the remote's tip")]
push-proto-breaking remote *lefthook:
    #!/usr/bin/env bash
    set -euo pipefail
    default=$(just --justfile '{{TOP}}/justfile' _default-branch "$1") || default=
    judged=0
    while read -r local_ref local_sha remote_ref remote_sha _; do
        [ -n "${local_sha:-}" ] || continue
        [ "${local_sha//0/}" = "" ] && continue  # a deletion
        if [ -n "$default" ] && [ "$remote_ref" != "refs/heads/$default" ]; then continue; fi
        judged=1
        if [ "${remote_sha//0/}" = "" ]; then
            echo "ok   proto-breaking (skip: $remote_ref is new on $1, no tip to compare)"
            continue
        fi
        if ! {{TOP}}/scripts/proto-breaking.sh "$remote_sha" "$local_sha"; then
            echo "FAIL push-proto-breaking: $local_ref cannot be pushed to $1: it breaks the protos the remote holds." >&2
            exit 1
        fi
    done
    [ "$judged" = 1 ] || echo "ok   proto-breaking (no push to the default branch of $1: nothing to judge)"

# lefthook's post-merge step (`merge-check`'s twin): a merge into the default
# branch is judged by `proto-breaking`, HEAD against where the branch was
# (ORIG_HEAD). No hook can refuse a fast-forward, so a failure names the way
# back.
[positional-arguments]
[no-exit-message]
[private]
[group('hook')]
[doc("post-merge: buf breaking of a merge into the default branch against where it was")]
merge-proto-breaking squash="0":
    #!/usr/bin/env bash
    set -euo pipefail
    cd '{{TOP}}'
    [ "${1:-0}" = 1 ] && exit 0
    branch=$(git symbolic-ref --quiet --short HEAD) || exit 0
    default=$(just --justfile '{{TOP}}/justfile' _default-branch) || default=$branch
    [ "$branch" = "$default" ] || exit 0
    orig=$(git rev-parse --verify --quiet ORIG_HEAD) || exit 0
    [ "$orig" != "$(git rev-parse HEAD)" ] || exit 0
    if ! scripts/proto-breaking.sh "$orig" HEAD; then
        echo "FAIL merge-proto-breaking: $branch was merged to protos that break what it held." >&2
        echo "Undo it: git reset --keep $orig   (then merge once the change is compatible)" >&2
        exit 1
    fi

# The vendored protos (proto/third_party): googleapis and angzarr-project's options.proto, fetched at the
# commit their manifests (SHA256SUMS) pin, each refused unless its SHA-256 is
# the manifest's (scripts/vendor-protos.sh fetch). `scripts/vendor-protos.sh check`, in
# `selftest`, checks them without the network.
[group('setup')]
[doc("Fetch the vendored protos at their pinned commit, checked by SHA-256")]
[no-exit-message]
vendor-protos:
    @{{TOP}}/scripts/vendor-protos.sh fetch

# Wire lefthook's git hooks into the repository's .git/hooks. Worktrees share
# .git/hooks, so this is once per clone, and again whenever lefthook.yml or
# gates/lefthook.yml names a hook not installed yet (cargo-local-pins' hooks:
# docs/companions.md). Needs lefthook (1.13.6)
# and gitleaks (v8), both by `go install`; cargo-nextest and cargo-deny by
# `cargo install <name> --locked`; cherenkov (on PATH, with gdb 14 or later);
# jq, flock, setsid, ps and pkill.
[group('setup')]
[doc("Install the git hooks (once per clone)")]
hooks-install:
    lefthook install

# The tests of the named crates only, by cargo-nextest (the gates' `_tests`):
# the quick loop on one crate. `just test` runs every crate's.
[group('check')]
[doc("Tests of the named crates only (nextest)")]
[no-exit-message]
[positional-arguments]
test-pkg +packages: (_require-nextest "test-pkg")
    @just --justfile '{{TOP}}/justfile' _run test-pkg "$*" tests just --justfile '{{TOP}}/justfile' _tests "$@"

# The reconcile's bench (step 10a U2, plan O7): a library read's observation
# as the daemon makes it, on a repository of 100 000 files with 500 in
# .ctxloom, its p95 held to 50 ms for a read that sees nothing new and one
# that sees a hand edit. It builds its repository first (about half a
# minute); each case's p50, p95 and max are printed, the full run in
# target/logs/bench-reconcile.log.
[group('check')]
[doc("The reconcile's bench (O7): p95 under 50 ms on 100k files")]
[no-exit-message]
bench-reconcile: (_require-nextest "bench-reconcile")
    #!/usr/bin/env bash
    set -uo pipefail
    log='{{TOP}}/target/logs/bench-reconcile.log'
    mkdir -p "$(dirname "$log")"
    LIBRARY_BENCH=reconcile '{{TOP}}/gates/jobserver.sh' cargo nextest run --manifest-path '{{TOP}}/Cargo.toml' --package ctxloom-wiring \
        --no-fail-fast --no-tests=fail --success-output immediate --failure-output immediate --hide-progress-bar \
        --cargo-quiet -E 'test(a_reconcile_on_a_large_repository_is_within_its_budget)' > "$log" 2>&1
    rc=$?
    grep -E '^ *bench reconcile|over the budget' "$log" | sed 's/^ *//'
    # A bench that skipped measured nothing.
    [ "$rc" -ne 0 ] || grep -q 'bench reconcile' "$log" || rc=1
    if [ "$rc" -eq 0 ]; then echo "ok   bench-reconcile (O7)"; else echo "FAIL bench-reconcile: exit $rc (full log: target/logs/bench-reconcile.log)"; fi
    exit "$rc"

# The container lane's images, each pinned: alpine for the mount-plan scenarios
# (by its index digest, `podman pull`ed, never floating on the tag), and the
# opencode and claude-code agent images, which are ctxloom's own base
# Containerfile with the engine layer on it (container-application/assets),
# built here under the tags the lane tests look for. Pinned engine versions
# and checksums live in those layers.
lane_alpine := "docker.io/library/alpine:3.20@sha256:c64c687cbea9300178b30c95835354e34c4e4febc4badfe27102879de0483b5e"
lane_assets := TOP / "crates/core/application/container-application/assets"
lane_base := "localhost/ctxloom-lane-base:1"
lane_opencode := "localhost/ctxloom-lane-opencode:1"
lane_claude := "localhost/ctxloom-lane-claude:1"

[group('check')]
[doc("Pull the lane's pinned alpine and build its base, opencode and claude-code images")]
[no-exit-message]
lane-images:
    #!/usr/bin/env bash
    set -euo pipefail
    podman pull -q '{{lane_alpine}}' >/dev/null
    podman build -q -t '{{lane_base}}' -f '{{lane_assets}}/base.Containerfile' '{{lane_assets}}' >/dev/null
    podman build -q -t '{{lane_opencode}}' --build-arg 'BASE_IMAGE={{lane_base}}' -f '{{TOP}}/crates/adapters/driven/engine-opencode/assets/opencode.Containerfile' '{{lane_assets}}' >/dev/null
    podman build -q -t '{{lane_claude}}' --build-arg 'BASE_IMAGE={{lane_base}}' -f '{{TOP}}/crates/adapters/driven/engine-claude/assets/claude-code.Containerfile' '{{lane_assets}}' >/dev/null
    echo "ok   lane images: {{lane_alpine}} {{lane_opencode}} {{lane_claude}}"

# The container lane (CTXLOOM_LANE=container): the real-podman tests of
# ctxloom-compose (the mount-plan scenarios and the opencode child on the
# host's ollama) and ctxloom-daemon (a child started through the daemon). It
# FAILS, never skips, when no rootless podman is reachable
# (scripts/container-lane-preflight.sh), and a lane test that skipped anyway
# fails the run. Its images come from `lane-images`. The full log is
# target/logs/test-container.log.
[group('check')]
[doc("The container lane on a real rootless podman; fails without one")]
[no-exit-message]
test-container: (_require-nextest "test-container")
    #!/usr/bin/env bash
    set -uo pipefail
    '{{TOP}}/scripts/container-lane-preflight.sh' || exit $?
    just --justfile '{{TOP}}/justfile' lane-images || exit $?
    log='{{TOP}}/target/logs/test-container.log'
    mkdir -p "$(dirname "$log")"
    # The claude child's token is the file CTXLOOM_LANE_CLAUDE_TOKEN_FILE names
    # (else ~/.config/secrets/claude-oauth-token, mode 0600, from `claude
    # setup-token`), a `${file:}` source mounted read-only and never copied.
    CTXLOOM_LANE=container CTXLOOM_LANE_IMAGE='{{lane_alpine}}' CTXLOOM_LANE_OPENCODE_IMAGE='{{lane_opencode}}' \
        CTXLOOM_LANE_CLAUDE_IMAGE='{{lane_claude}}' \
        env MEMORY_CAP_OPT_OUT=TESTS_MEMORY_MAX '{{TOP}}/gates/memory-cap.sh' test-container '{{tests_memory_max}}' '{{tests_swap_max}}' \
        '{{TOP}}/gates/jobserver.sh' cargo nextest run --manifest-path '{{TOP}}/Cargo.toml' \
        --package ctxloom-compose --package ctxloom-daemon \
        --no-fail-fast --no-tests=fail --success-output immediate --failure-output immediate --hide-progress-bar \
        --cargo-quiet -E 'binary(container_lane) | binary(container_child) | test(a_container_child_is_started_through_the_daemon)' > "$log" 2>&1
    rc=$?
    # A lane test that skipped measured nothing.
    if grep -q 'SKIP' "$log"; then echo "FAIL test-container: a lane test skipped"; grep 'SKIP' "$log"; rc=1; fi
    if [ "$rc" -eq 0 ]; then echo "ok   test-container"; else echo "FAIL test-container: exit $rc (full log: target/logs/test-container.log)"; fi
    exit "$rc"

# MANUAL ONLY (owner ruling 2026-12-09: mutation runs weekly on CI, nightly.yml;
# agents and `closeout` do not run it): for a human chasing a survivor by hand.
# Mutation-test a batch (base..head; base defaults to the merge-base with main,
# head to HEAD; an optional commit list limits it to the lines those commits
# changed) in a throwaway worktree: scripts/mutants-batch.sh. Nothing else
# runs Cherenkov but the `mutants-staged` gate recipe it drives, and the
# nightly's whole-workspace scoring (`mutants-shard`, `mutants-score`).
[group('closeout')]
[doc("MANUAL ONLY, a human's (CI runs mutation weekly; agents and closeout do not): mutation-test a batch: mutants-batch [base] [head] [commits]; commits (SHAs, or @file) limits it to the lines those commits changed")]
[no-exit-message]
mutants-batch base="" head="HEAD" commits="":
    @{{TOP}}/scripts/mutants-batch.sh '{{base}}' '{{head}}' '{{commits}}'

# One shard of a mutation run over the WHOLE workspace (owner ruling
# 2026-11-12: the nightly's full mutation run, scored by tier), by Cherenkov
# (`_cherenkov-judge`, as `mutants-staged`'s): Cherenkov has no `--shard`, so a
# shard is a set of FILES. `cherenkov plan` counts each source file's mutants
# (`*.test.rs` and .cargo/mutants.toml's excludes left out); the files go,
# biggest first, each to the shard with the fewest mutants so far (ties to the
# lower shard), and shard k of n (k from 0) runs its files with a `-f` each,
# so the same tree shards the same way every run and a file's mutants are
# never split. No feature (`_mutants-no-features`), each mutant judged by its
# own crate's tests (`--test-workspace false`). Its converted mutants.out
# (outcomes.json, missed.txt, ...) and its exit (`exit`) go to `out`. Exit 0
# when Cherenkov judged; its own code otherwise (4: the tests fail unmutated;
# 5, 6, 7, 8: the run's own guards, `_cherenkov-judge`; 1: it failed before a
# verdict), and a shard that failed is a FAILED shard for `mutants-score`,
# never a pass. `mutants-score` judges the shards together. `package` narrows
# the run to that one crate's files (`0/1` for all of it): how one crate's
# mutants are run whole, as for a runaway mutant's hunt. It runs under the
# mutation run's memory cap (`mutants_memory_max`, gates/memory-cap.sh) and
# says the scope's memory peak.
#
# The ratchet (owner ruling 165): a shard holding mutants of the binary runs
# its feature runner, so on a tree that carries red spec on purpose (an
# integration branch) its unmutated baseline would fail (exit 4) and judge
# nothing. Such a shard first makes the tree's own scenario list (`just
# ratchet-base HEAD`, the runner alone in a throwaway worktree, cached by
# sha), and when that list has red the run is given it as
# GHERKIN_RATCHET_BASE: every run of the runner, the baseline and each
# mutant's, is judged against it in the test (a new red fails it, the
# tree's red passes), so the binary's tests still kill. A list with no red
# (main) sets nothing: the plain gate. A shard with no mutant of the binary
# runs no runner and makes no list.
[group('closeout')]
[doc("One shard of a mutation run (the workspace, or one package): mutants-shard <k/n> [out] [package]")]
[no-exit-message]
mutants-shard shard out="target/logs/mutants-shard" package="": _mutants-no-features
    #!/usr/bin/env bash
    set -euo pipefail
    out='{{out}}'
    case "$out" in /*) ;; *) out={{TOP}}/$out ;; esac
    shard='{{shard}}'
    k=${shard%%/*} n=${shard##*/}
    case "$k$n" in '' | *[!0-9]*) echo "FAIL mutants-shard: the shard is <k>/<n>, numbers: $shard" >&2; exit 2 ;; esac
    { [ "$n" -ge 1 ] && [ "$k" -lt "$n" ]; } || { echo "FAIL mutants-shard: shard $shard: k must be below n" >&2; exit 2; }
    just --justfile {{TOP}}/justfile _require-cherenkov mutants-shard
    rm -rf "$out"
    mkdir -p "$out"
    {{TOP}}/gates/memory-cap.sh mutants-shard '{{mutants_memory_max}}' '{{mutants_swap_max}}' --check
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    # Every source file with its mutant count, in the crate asked (or all).
    cherenkov plan --names --config {{TOP}}/.cargo/mutants.toml --exclude '*.test.rs' {{TOP}} \
        | grep -E '^[^ ]+\.rs:[0-9]+:[0-9]+: replace ' | cut -d: -f1 | sort | uniq -c | sed -E 's/^ *([0-9]+) (.*)$/\1 \2/' > "$work/counts"
    if [ -n '{{package}}' ]; then
        dir=$(cargo metadata --format-version 1 --no-deps --offline --manifest-path {{TOP}}/Cargo.toml \
            | jq -r --arg p '{{package}}' '.packages[] | select(.name == $p) | .manifest_path | sub("/Cargo.toml$"; "")')
        [ -n "$dir" ] || { echo "FAIL mutants-shard: no package named {{package}}" >&2; exit 2; }
        rel=${dir#{{TOP}}/}
        grep -E " $rel/" "$work/counts" > "$work/counts.pkg" || true
        mv "$work/counts.pkg" "$work/counts"
    fi
    [ -s "$work/counts" ] || { echo "FAIL mutants-shard: Cherenkov plans no mutant for the workspace (or the package): a run that judges nothing has shown nothing" >&2; exit 1; }
    sort -k1,1nr -k2,2 "$work/counts" \
        | awk -v n="$n" -v k="$k" '{ best = 0; for (i = 1; i < n; i++) if (load[i] < load[best]) best = i; load[best] += $1; if (best == k) print $2 }' \
        | sort > "$work/files"
    if [ ! -s "$work/files" ]; then
        echo "mutants-shard $shard: no file falls to this shard"
        mkdir -p "$out/mutants.out"
        echo '{"total_mutants": 0, "outcomes": []}' > "$out/mutants.out/outcomes.json"
        : > "$out/mutants.out/missed.txt"; : > "$out/mutants.out/timeout.txt"
        echo 0 > "$out/exit"
        exit 0
    fi
    ratchet=()
    if grep -q '^crates/root/bin/ctxloom-acceptance/' "$work/files"; then
        just --justfile {{TOP}}/justfile ratchet-base HEAD
        list={{TOP}}/target/ratchet/$(git -C {{TOP}} rev-parse HEAD).list
        red=$(grep -c '^red' "$list" || true)
        if [ "$red" -gt 0 ]; then
            ratchet=(env "GHERKIN_RATCHET_BASE=$list")
            echo "mutants-shard $shard: ratchet: the tree carries $red red scenarios; each feature-runner run is judged against them (GHERKIN_RATCHET_BASE)"
        fi
    fi
    rc=0
    "${ratchet[@]}" just --justfile {{TOP}}/justfile _cherenkov-judge mutants-shard "$work/files" "$out" no || rc=$?
    echo "$rc" > "$out/exit"
    found=$(jq '.total_mutants // 0' "$out/mutants.out/outcomes.json" 2>/dev/null || echo 0)
    echo "mutants-shard $shard: cherenkov exit $rc, $(wc -l < "$work/files") files, $found mutants"
    exit "$rc"

# Score a whole-workspace mutation run from its shards' `mutants-shard`
# outputs: their outcomes.json merged (mutants found and outcomes summed),
# then judged by the gates' own verdict (`_mutants-verdict`, against
# `mutation_thresholds`), the worst shard's exit as its rc (a shard that
# failed, or left no `exit`, fails the score).
# Writes `out`/verdict.log (the verdict's words) and `out`/scores.json (one
# object per tier: prefix, killed, viable, percent, threshold, pass; and the
# run's totals), and exits with the verdict's code.
[group('closeout')]
[doc("Score the shards of a whole-workspace mutation run: mutants-score <out> <shard dir>...")]
[no-exit-message]
mutants-score out +shards:
    #!/usr/bin/env bash
    set -euo pipefail
    out='{{out}}'
    rm -rf "$out"
    mkdir -p "$out/mutants.out"
    rc=0
    files=()
    for dir in {{shards}}; do
        [ -f "$dir/mutants.out/outcomes.json" ] || { echo "FAIL mutants-score: $dir holds no mutants.out/outcomes.json" >&2; exit 1; }
        files+=("$dir/mutants.out/outcomes.json")
        r=$(cat "$dir/exit")
        case "$r" in
            0 | 2 | 3) [ "$rc" -gt 3 ] || [ "$r" -le "$rc" ] || rc=$r ;;
            *) rc=$r ;;
        esac
    done
    jq -s '{total_mutants: (map(.total_mutants // 0) | add), outcomes: (map(.outcomes) | add)}' "${files[@]}" \
        > "$out/mutants.out/outcomes.json"
    vrc=0
    just --justfile {{TOP}}/justfile _mutants-verdict "$out" "$rc" > "$out/verdict.log" 2>&1 || vrc=$?
    cat "$out/verdict.log"
    # The verdict's tier lines, its first block only (a failing verdict says
    # them again): `  pass  crates/x: 12/13 killed (92%), threshold 90%...` or
    # `  pass  crates/x: none judged...`.
    found=$(jq '.total_mutants' "$out/mutants.out/outcomes.json")
    awk '/kill rate by tier:$/ { if (seen++) exit; next } seen && /^ +(pass|FAIL) / { print }' "$out/verdict.log" |
        sed -nE -e 's/^ +(pass|FAIL) +([^:]+): ([0-9]+)\/([0-9]+) killed \(([0-9]+)%\), threshold ([0-9]+)%.*$/\1 \2 \3 \4 \5 \6/p' \
            -e 's/^ +(pass|FAIL) +([^:]+): none judged.*$/\1 \2 0 0 -1 -1/p' |
        jq -R -s --argjson found "$found" --argjson shards "${#files[@]}" --argjson rc "$vrc" '
            split("\n") | map(select(. != "") | split(" ")
                | {prefix: .[1], killed: (.[2] | tonumber), viable: (.[3] | tonumber),
                   percent: (.[4] | tonumber | if . < 0 then null else . end),
                   threshold: (.[5] | tonumber | if . < 0 then null else . end), pass: (.[0] == "pass")})
            | {mutants: $found, shards: $shards, verdict_exit: $rc, tiers: .}' > "$out/scores.json"
    exit "$vrc"

# The whole mechanical close-out: build, lint (which holds lint-os), lint-deps, test,
# lint-proto and proto-breaking, one summary line each (scripts/closeout.sh).
# No mutation: it runs weekly on CI (.github/workflows/nightly.yml, owner
# ruling 2026-12-09); `mutants-batch` is a human's, by hand.
[group('closeout')]
[doc("Close-out gates in one run, no mutation (weekly on CI): closeout [base]")]
[no-exit-message]
closeout base="":
    @{{TOP}}/scripts/closeout.sh '{{base}}'

# The close-out of a slice landing on an integration branch that carries a
# red spec (owner ruling 165): closeout's gates, but the feature runner may
# fail where the base's does, and nowhere else (scripts/closeout-ratchet.sh;
# the verdict is scripts/ratchet-judge.sh). It is also each branch's landing
# gate on the integration branch.
[group('closeout')]
[doc("Close-out on an integration branch with a red spec: closeout-ratchet <base>")]
[no-exit-message]
closeout-ratchet base:
    @STAGED_TARGET_CAP='{{staged_target_cap}}' {{TOP}}/scripts/closeout-ratchet.sh '{{base}}'

# The base's scenario list for the ratchet, cached by its sha
# (scripts/ratchet-base.sh): the feature runner on the base's tip in a
# throwaway worktree.
[group('closeout')]
[doc("The red and green scenarios of a base commit: ratchet-base <base>")]
[no-exit-message]
ratchet-base base:
    @{{TOP}}/scripts/ratchet-base.sh '{{base}}'

# Delete target/ (the only sanctioned `cargo clean`; ltk blocks the raw one).
[group('setup')]
[doc("Delete target/ (what `cargo clean` would)")]
clean-target:
    rm -rf {{TOP}}/target

# Sweep the target/ of the checkout `just` runs in (or the checkouts given) of build
# artifacts no build has used for --days (default 2), by age, with the
# pinned cargo-sweep (scripts/trim-targets.sh): a removed unit goes with its
# fingerprint, so cargo rebuilds it when next wanted. `--dry-run` says what
# it would free and removes nothing.
[group('setup')]
[doc("Sweep this checkout's target/ of artifacts unused for days: trim-targets [--dry-run] [--days <n>] [<checkout>...]")]
[no-exit-message]
[positional-arguments]
trim-targets *args:
    @TRIM_SWEEP_VERSION='{{cargo_sweep_version}}' {{TOP}}/scripts/trim-targets.sh "$@"

# Regenerate the type catalogue and verb lists of docs/cli-output.md (`just lint` fails when they are stale).
[group('check')]
[doc("Regenerate the generated part of docs/cli-output.md")]
[no-exit-message]
cli-output-docs:
    @{{TOP}}/scripts/cli-output-docs.sh generate

# The supervisor's broker (`daemon.broker: on`) is a pinned nats-server beside
# ctxloom (crates/adapters/support/broker-pin/nats-server.pin): fetched into
# target/nats-server/<version>/ once, its archive checked against the pin's
# SHA-256 (scripts/nats-server.sh, its self-test in `just selftest`).
[group('build')]
[doc("Fetch the pinned nats-server into target/nats-server/<version>/, its archive checked against the pin")]
[no-exit-message]
nats-server:
    @{{TOP}}/scripts/nats-server.sh

# The self-tests of this repository's scripts against fixture trees.
[group('check')]
[doc("Self-tests of the scripts: drop-worktree, mutants-batch, mutants-verdict, cherenkov-outcomes, mutants-pr, mutants-inflight, memory cap, closeout, closeout-ratchet, ratchet-base, ltk rules, test-locks check, output budget, tests exit, test-staged, scratch-tree lock, staged deps and arch, machine-wide test lock, exec-mode check, apparent-secret rules, secret-rules pin check, cli-output docs gate, flat-isolation-key check, static-binary check, handoff check, feed-pending check, feed-cited check, keepalive check, applier-skip check, client-boundary ledger, rule 6 feed-port gate, one-writer debt check, projector check, containment check, path deps, unused-deps check, nats-server fetch, install and notices, vendored protos, proto-breaking, mcp-env probe, install shutdown and guard, bare-HOME guard, trim-targets, land-sweep, tree stamp")]
[no-exit-message]
selftest: _arch-lint-ready
    @ARCH_LINT={{arch_lint}} {{TOP}}/scripts/client-boundary-check.selftest.sh
    @ARCH_LINT={{arch_lint}} {{TOP}}/scripts/feed-port-rule.selftest.sh
    @ARCH_LINT={{arch_lint}} {{TOP}}/scripts/station-rule.selftest.sh
    @{{TOP}}/scripts/drop-worktree.selftest.sh
    @{{TOP}}/scripts/mutants-batch.selftest.sh
    @{{TOP}}/scripts/mutants-verdict.selftest.sh
    @{{TOP}}/scripts/cherenkov-outcomes.selftest.sh
    @{{TOP}}/scripts/mutants-pr.selftest.sh
    @{{TOP}}/scripts/mutants-inflight.selftest.sh
    @{{TOP}}/scripts/memory-cap.selftest.sh
    @{{TOP}}/scripts/engine-cap.selftest.sh
    @{{TOP}}/scripts/user-oom-policy.selftest.sh
    @{{TOP}}/scripts/closeout.selftest.sh
    @{{TOP}}/scripts/closeout-ratchet.selftest.sh
    @{{TOP}}/scripts/ratchet-base.selftest.sh
    @{{TOP}}/scripts/ltk-rules-check.sh
    @{{TOP}}/scripts/test-locks-check.selftest.sh
    @{{TOP}}/scripts/output-budget.selftest.sh
    @{{TOP}}/scripts/tests-exit.selftest.sh
    @{{TOP}}/scripts/container-lane-preflight.selftest.sh
    @{{TOP}}/scripts/red-commit-sanity.selftest.sh
    @{{TOP}}/scripts/test-staged.selftest.sh
    @{{TOP}}/scripts/scratch-tree-lock.selftest.sh
    @{{TOP}}/scripts/staged-deny.selftest.sh
    @{{TOP}}/scripts/tests-lock.selftest.sh
    @{{TOP}}/scripts/exec-mode-check.selftest.sh
    @{{TOP}}/scripts/secrets-rules.selftest.sh
    @{{TOP}}/scripts/secret-rules-check.selftest.sh
    @{{TOP}}/scripts/cli-output-docs.selftest.sh
    @{{TOP}}/scripts/flat-isolation-key-check.selftest.sh
    @{{TOP}}/scripts/static-binary-check.selftest.sh
    @{{TOP}}/scripts/handoff-check.selftest.sh
    @{{TOP}}/scripts/feed-pending-check.selftest.sh
    @{{TOP}}/scripts/feed-cited-check.selftest.sh
    @{{TOP}}/scripts/keepalive-check.selftest.sh
    @{{TOP}}/scripts/applier-skip-check.selftest.sh
    @{{TOP}}/scripts/test-doc-check.selftest.sh
    @{{TOP}}/scripts/one-writer-check.selftest.sh
    @{{TOP}}/scripts/projector-check.selftest.sh
    @{{TOP}}/scripts/containment-check.selftest.sh
    @{{TOP}}/scripts/destroy-checks.selftest.sh
    @if [ -e {{TOP}}/.dev ]; then just dev::selftest; fi
    @{{TOP}}/scripts/path-deps-check.selftest.sh
    @UNUSED_DEPS_MACHETE_VERSION='{{cargo_machete_version}}' {{TOP}}/scripts/unused-deps-check.selftest.sh
    @{{TOP}}/scripts/vendor-protos.selftest.sh
    @{{TOP}}/scripts/proto-breaking.selftest.sh
    @{{TOP}}/scripts/lint-proto.selftest.sh
    @{{TOP}}/scripts/commit-msg.selftest.sh
    @{{TOP}}/scripts/release-package.selftest.sh
    @{{TOP}}/scripts/mcp-env-probe.selftest.sh
    @{{TOP}}/scripts/install-shutdown.selftest.sh
    @{{TOP}}/scripts/project-move-once.selftest.sh
    @{{TOP}}/scripts/nats-server.selftest.sh
    @{{TOP}}/scripts/nats-install.selftest.sh
    @{{TOP}}/scripts/nats-notices.selftest.sh
    @{{TOP}}/scripts/taskloom-install.selftest.sh
    @{{TOP}}/scripts/taskloom-for-tests.selftest.sh
    @{{TOP}}/scripts/home-guard.selftest.sh
    @{{TOP}}/scripts/mutation-guard.selftest.sh
    @{{TOP}}/scripts/arch-lint-install.selftest.sh
    @TRIM_SWEEP_VERSION='{{cargo_sweep_version}}' {{TOP}}/scripts/trim-targets.selftest.sh
    @{{TOP}}/scripts/land-sweep.selftest.sh
    @{{TOP}}/scripts/tree-stamp.selftest.sh
    @{{TOP}}/scripts/jobserver.selftest.sh

# The terminal wake's live probe against the installed claude (owner ruling
# 2026-11-18): re-run on each claude bump. Not a gate. One model call (haiku);
# `--no-model` makes none. Credentials: CLAUDE_CODE_OAUTH_TOKEN, else a link to
# your claude login, never copied or printed.
[group('check')]
[doc("Live-probe claude's messaging socket wake: validate-wake-claude [claude] [--no-model]")]
validate-wake-claude *args:
    @{{TOP}}/scripts/with-engine-cap.sh python3 -I {{TOP}}/scripts/validate-wake-claude.py {{args}}

# Run the ctxloom binary (cargo run, quiet) with the given arguments.
[group('dev')]
[doc("Run the ctxloom binary: run [args...]")]
run *args:
    @cargo run -q --manifest-path {{TOP}}/Cargo.toml --bin ctxloom -- {{args}}

# ===== Version (versionator, .versionator.yaml) =====
# VERSION holds the version; the binary's build script stamps it
# (crates/root/bin/ctxloom/build.rs): v<MAJOR.MINOR.PATCH[-pre]> at its
# release tag on a clean tree, else with -<short hash> after it, and on a tree
# with a tracked change also -<YYYYMMDDTHHMMSS UTC> (no -dirty word).
# A change of version also writes the binary's Cargo.toml (versionator's
# `updates:`) and records it in Cargo.lock. No release recipe: a human cuts
# releases.

# Show the version VERSION holds.
[group('version')]
[doc("Show the version VERSION holds")]
show-version:
    @cd {{TOP}} && versionator output version

# Set the version, e.g. `just set-version 0.2.0` or `0.2.0-rc.1`.
[group('version')]
[doc("Set the version: set-version <version>")]
set-version version:
    @cd {{TOP}} && versionator set {{ version }} && just --justfile {{TOP}}/justfile _version-lock

# Bump the patch version (0.0.X).
[group('version')]
[doc("Bump the patch version (0.0.X)")]
bump-patch:
    @cd {{TOP}} && versionator bump patch inc && just --justfile {{TOP}}/justfile _version-lock

# Bump the minor version (0.X.0).
[group('version')]
[doc("Bump the minor version (0.X.0)")]
bump-minor:
    @cd {{TOP}} && versionator bump minor inc && just --justfile {{TOP}}/justfile _version-lock

# Bump the major version (X.0.0).
[group('version')]
[doc("Bump the major version (X.0.0)")]
bump-major:
    @cd {{TOP}} && versionator bump major inc && just --justfile {{TOP}}/justfile _version-lock

# Bump by the conventional commits since the last tag (feat: minor, fix: patch).
[group('version')]
[doc("Bump by the conventional commits since the last tag")]
bump:
    @cd {{TOP}} && versionator bump && just --justfile {{TOP}}/justfile _version-lock

# Cargo.lock records the binary's new version (versionator never touches it).
_version-lock:
    @cargo update --workspace --offline --quiet --manifest-path {{TOP}}/Cargo.toml
