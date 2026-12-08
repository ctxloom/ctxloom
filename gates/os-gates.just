# The OS gates, as a justfile fragment consumers copy (to gates/os-gates.just,
# or beside their justfile) and import:
#
#     import 'gates/os-gates.just'
#
# The importing justfile defines, as gates/gates.just's parameters are:
#
#   TOP               the repository's top level (`git rev-parse --show-toplevel`);
#   windows_packages  the cargo arguments naming what `check-windows` compiles,
#                     e.g. "-p adapter-a -p adapter-b" (or "--workspace");
#   clippy_template   where the consumer's checkout of
#                     templates/clippy-disallowed.toml is, e.g.
#                     "../rust-support/templates/clippy-disallowed.toml".
#
# and has scripts/os-cfg-check.sh, scripts/os-cfg-allow.txt (its own
# crate list) and
# scripts/clippy-sync-check.sh from this repository's scripts/ (copied; the
# copies are independent). The self-tests (scripts/*.selftest.sh) stay here.

# OS-specific code is a layer: a cfg naming an OS or `cfg!(`, a platform-only
# API (`std::os::`, `split_paths`), or a dependency declared for one platform
# (a `[target.` manifest table). It is allowed only in the platform-adapter
# crates scripts/os-cfg-allow.txt lists, one crate per entry with its reason
# (`<crate dir> | <why>`), each under an adapters/ ring behind a port and
# chosen by a cargo feature. Everywhere else, tests included, it fails.
[no-exit-message]
lint-os:
    @{{TOP}}/scripts/os-cfg-check.sh

# This workspace's clippy.toml still holds every entry of the canonical OS and
# filesystem list (templates/clippy-disallowed.toml in rust-support): run it
# after a change to either. It may disallow more, never less.
[no-exit-message]
lint-clippy-sync:
    @{{TOP}}/scripts/clippy-sync-check.sh {{TOP}}/clippy.toml {{clippy_template}}

# The crates that use the platform seams, with the seams' Windows
# implementors, compiled for a Windows target but not run: the quick check a
# Linux host can make before CI's Windows runner builds and tests the whole
# workspace natively. Needs the x86_64-pc-windows-gnu target (`rustup target
# add`); no linker, since nothing is linked. Crates with C dependencies need a
# mingw C compiler, so name only the ones without in `windows_packages`.
[no-exit-message]
check-windows:
    #!/usr/bin/env bash
    set -euo pipefail
    terse=(-q --message-format=short)
    [ "${VERBOSE:-}" = 1 ] && terse=()
    exec just --justfile {{TOP}}/justfile _run check-windows platform cargo \
        cargo check "${terse[@]}" --manifest-path {{TOP}}/Cargo.toml --target x86_64-pc-windows-gnu \
        {{windows_packages}} --all-targets

# The self-tests of the gate-kit's scripts against fixture trees (this
# repository's; a consumer copies the scripts, not these).
[no-exit-message]
selftest-gate-kit:
    @{{TOP}}/scripts/os-cfg-check.selftest.sh
    @{{TOP}}/scripts/clippy-sync-check.selftest.sh
    @{{TOP}}/scripts/clippy-disallowed.selftest.sh
    @{{TOP}}/scripts/exec-mode-check.selftest.sh
