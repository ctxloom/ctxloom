#!/usr/bin/env bash
# Sourced, never run: where taskloom comes from under a local pin, for the
# scripts that build the taskloom ctxloom links (taskloom-install.sh for `just
# install`, taskloom-for-tests.sh for the test run). The caller defines
# `fail MESSAGE...`, which exits.

# Whether Cargo.lock holds taskloom's project-registry with no source: a
# local pin patched it to a path.
local_pinned() {
    local top=$1
    # Every [[...]] block ends the one before it ([[patch.unused]] among
    # them); only a [[package]] block is judged.
    awk 'function judge(){if(pkg&&n=="project-registry"&&!src)f=1}
         /^\[\[/{judge();pkg=($0=="[[package]]");n="";src=0;next}
         /^name = /{n=$3;gsub(/"/,"",n)} /^source = /{src=1}
         END{judge();exit !f}' "$top/Cargo.lock"
}

# The root of the checkout the local pin patches taskloom to, as cargo itself
# resolves it. Run in a subshell: its caller exits on its failure.
pin_root() {
    local top=$1 manifest
    # From TOP: cargo reads its config (the local pins among it) from the
    # directory it runs in, not the manifest's.
    manifest=$(cd "$top" && cargo metadata --offline --format-version 1 --manifest-path "$top/Cargo.toml" 2> /dev/null |
        jq -r '.packages[] | select(.name == "project-registry") | .manifest_path' | head -1)
    [ -n "$manifest" ] || fail "$top/Cargo.lock holds taskloom's project-registry by path, and cargo metadata does not say where"
    git -C "$(dirname "$manifest")" rev-parse --show-toplevel 2> /dev/null ||
        fail "the local pin's project-registry ($manifest) is in no git checkout"
}
