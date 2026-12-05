#!/usr/bin/env bash
# The vendored protos under proto/third_party (owner rulings S36/S37/S57, D6,
# D23): two upstreams, each a manifest of `<sha256>  <path>` lines whose first
# line pins ONE commit of its repository:
#
#   google/SHA256SUMS  googleapis, the paths at its root (LICENSE too)
#   io/SHA256SUMS      angzarr-project, the paths below its proto/ (its
#                      LICENSE-* at its root): io/angzarr/v1/options.proto,
#                      which every ctxloom proto imports
#
#   vendor-protos.sh check   the files on disk match the manifests (no
#                            network), nothing is vendored that a manifest
#                            does not name, and the angzarr-project commit is
#                            the one Cargo.lock pins; `just lint-api` runs it
#                            first, and `just selftest` holds the tree to it
#   vendor-protos.sh fetch   fetch each file of each manifest at its pinned
#                            commit, refuse one whose digest is not the
#                            manifest's, then write them all
#
# A manifest is the one place its commit and digests are spelled. To move a
# pin: change the commit and the digests together, by hand, after reading what
# changed upstream; `fetch` never rewrites a manifest. angzarr-build reads the
# vendored io/angzarr/v1/options.proto (every build.rs names this root, AngzarrProtos::Vendored)
# as the one options.proto of Rust proto generation, as buf and the linter do;
# the Rust types of angzarr's messages are angzarr-proto's, from the
# angzarr-project package Cargo.lock pins, so the vendored file is held to
# the same commit.
#
# Exit 0 ok, 1 a mismatch or a failed fetch, 2 usage.
set -euo pipefail

top=$(cd "$(dirname "$0")/.." && pwd)
# The include root: a vendored file's path below it is its import path.
dir="$top/proto/third_party"
sources=(google io)

repo_of() { case $1 in google) echo googleapis/googleapis ;; io) echo angzarr-io/angzarr-project ;; esac; }

# The path upstream of manifest path $2 of source $1.
upstream_of() {
    case $1 in
        google) if [ "$2" = google/LICENSE ]; then echo LICENSE; else echo "$2"; fi ;;
        io) case $2 in io/LICENSE-*) echo "${2#io/}" ;; *) echo "proto/$2" ;; esac ;;
    esac
}

manifest_of() { echo "$dir/$1/SHA256SUMS"; }

# The commit a source's manifest pins.
commit_of() {
    local commit
    commit=$(sed -n '1s/^# [a-z-]* commit \([0-9a-f]\{40\}\)$/\1/p' "$(manifest_of "$1")")
    if [ -z "$commit" ]; then
        echo "FAIL vendor-protos: $(manifest_of "$1")'s first line is not '# <repository> commit <40 hex>'" >&2
        exit 1
    fi
    echo "$commit"
}

# Each `<sha256>  <path>` line of a source's manifest.
entries() { grep -E '^[0-9a-f]{64}  [A-Za-z0-9_./-]+$' "$(manifest_of "$1")"; }

# Source $1's files under the include root $2 are its manifest's, no more.
check_source() {
    local source=$1 root=$2 bad=0 sum path got rel file
    while read -r sum path; do
        if [ ! -f "$root/$path" ]; then
            echo "missing: $path"
            bad=1
            continue
        fi
        got=$(sha256sum "$root/$path" | cut -d' ' -f1)
        if [ "$got" != "$sum" ]; then
            echo "digest differs: $path (manifest $sum, file $got)"
            bad=1
        fi
    done < <(entries "$source")
    while IFS= read -r file; do
        rel=${file#"$root"/}
        if ! entries "$source" | cut -d' ' -f3 | grep -qxF "$rel"; then
            echo "not in the manifest: $rel"
            bad=1
        fi
    done < <(find "$root/$source" -type f ! -name SHA256SUMS | sort)
    return "$bad"
}

case "${1:-}" in
    check)
        summary=
        for source in "${sources[@]}"; do
            commit=$(commit_of "$source")
            if ! out=$(check_source "$source" "$dir"); then
                echo "FAIL vendor-protos: the vendored files are not the manifest's ($(repo_of "$source") $commit)" >&2
                printf '%s\n' "$out" >&2
                exit 1
            fi
            summary="$summary${summary:+, }$(entries "$source" | wc -l) files at $(repo_of "$source") ${commit:0:10}"
        done
        locked=$(sed -n '/^name = "angzarr-project"$/,/^$/s/^source = ".*#\([0-9a-f]\{40\}\)"$/\1/p' "$top/Cargo.lock")
        if [ "$locked" != "$(commit_of io)" ]; then
            echo "FAIL vendor-protos: $(manifest_of io) pins angzarr-project $(commit_of io), Cargo.lock pins ${locked:-nothing}" >&2
            exit 1
        fi
        echo "ok   vendor-protos ($summary)"
        ;;
    fetch)
        stage=$(mktemp -d "${TMPDIR:-/tmp}/vendor-protos.XXXXXX")
        trap 'rm -rf "$stage"' EXIT
        for source in "${sources[@]}"; do
            commit=$(commit_of "$source")
            while read -r _ path; do
                mkdir -p "$stage/$(dirname "$path")"
                curl -fsSL --proto '=https' --tlsv1.2 -o "$stage/$path" \
                    "https://raw.githubusercontent.com/$(repo_of "$source")/$commit/$(upstream_of "$source" "$path")"
            done < <(entries "$source")
            if ! out=$(check_source "$source" "$stage"); then
                echo "FAIL vendor-protos: $(repo_of "$source") $commit does not match the manifest; nothing written" >&2
                printf '%s\n' "$out" >&2
                exit 1
            fi
        done
        for source in "${sources[@]}"; do
            while read -r _ path; do
                mkdir -p "$dir/$(dirname "$path")"
                cp "$stage/$path" "$dir/$path"
            done < <(entries "$source")
        done
        echo "ok   vendor-protos fetched"
        ;;
    *)
        echo "usage: vendor-protos.sh check|fetch" >&2
        exit 2
        ;;
esac
