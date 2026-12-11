#!/usr/bin/env bash
# The licence notices of the nats-server ctxloom ships beside itself
# (Apache-2.0 section 4: a copy of the licence, and the notices of what the
# static binary links). The upstream archive holds LICENSE and README.md and
# no NOTICE file, so the notices are the Go modules the binary links, their
# licence texts, and the statement that the bytes are upstream's, unmodified.
#
#   generate BINARY OUT     Write OUT from `go version -m BINARY` and each
#                           module's own LICENSE (needs go and the network;
#                           run when the pin moves, in the commit that moves it).
#   check TOP               The checked-in notices were generated from the
#                           pinned binary: their recorded version and binary
#                           SHA-256 are the pin's, and the LICENSE beside them
#                           is the one they record. Fails otherwise (`just lint`).
set -euo pipefail
work=
trap '[ -z "$work" ] || { chmod -R u+w "$work" 2> /dev/null; rm -rf "$work"; }' EXIT
fail() { echo "FAIL nats-notices: $*" >&2; exit 1; }
sum() { if command -v sha256sum > /dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
dir_of() { echo "$1/crates/root/compose/ctxloom-compose"; }

generate() {
    local binary=$1 out=$2 top version sha lic mods
    top=$(cd "$(dirname "$0")/.." && pwd)
    version=$(sed -n 's/^version=//p' "$(dir_of "$top")/nats-server.pin")
    sha=$(sum "$binary")
    lic=$(dir_of "$top")/nats-server.LICENSE
    [ -f "$lic" ] || fail "no $lic: copy the archive's LICENSE there first"
    work=$(mktemp -d)
    mods=$(go version -m "$binary" | awk -F'\t' '$2 == "dep" { print $3 "@" $4 }')
    {
        echo "nats-server-version: $version"
        echo "nats-server-binary-sha256-linux-amd64: $sha"
        echo "license-sha256: $(sum "$lic")"
        echo
        echo "ctxloom ships the nats-server of the NATS project ($version, Apache-2.0) as an"
        echo "unmodified upstream binary beside its own, installed as nats-server with"
        echo "nats-server.LICENSE (the licence, as the upstream archive carries it) and this"
        echo "file. The upstream archive carries no NOTICE file. The binary links statically"
        echo "the Go modules below; their licences follow."
        for mod in $mods; do
            echo
            echo "================================================================"
            echo "$mod"
            echo "================================================================"
            local src
            src=$(GOPATH="$work" GOFLAGS=-modcacherw go mod download -json "$mod" 2> /dev/null |
                sed -n 's/.*"Dir": *"\(.*\)",*/\1/p')
            [ -n "$src" ] || fail "$mod could not be downloaded"
            local file
            file=$(find "$src" -maxdepth 1 -type f \( -iname 'LICENSE*' -o -iname 'COPYING*' \) | sort | head -n 1)
            [ -n "$file" ] || fail "$mod has no licence file"
            cat "$file"
        done
    } > "$out"
    echo "ok   nats-notices generated ($out)"
}

check() {
    local top=$1 d version sha notices lic
    d=$(dir_of "$top")
    notices=$d/nats-server.NOTICES
    lic=$d/nats-server.LICENSE
    [ -f "$notices" ] || fail "no $notices: run scripts/nats-notices.sh generate"
    [ -f "$lic" ] || fail "no $lic: copy the archive's LICENSE there"
    version=$(sed -n 's/^version=//p' "$d/nats-server.pin")
    sha=$(sed -n 's/^binary-sha256-linux-amd64=//p' "$d/nats-server.pin")
    [ "$(sed -n 's/^nats-server-version: //p' "$notices")" = "$version" ] ||
        fail "the notices were generated for $(sed -n 's/^nats-server-version: //p' "$notices"), the pin says $version: run scripts/nats-notices.sh generate"
    [ "$(sed -n 's/^nats-server-binary-sha256-linux-amd64: //p' "$notices")" = "$sha" ] ||
        fail "the notices were generated from another binary than the pin's linux-amd64 one: run scripts/nats-notices.sh generate"
    [ "$(sed -n 's/^license-sha256: //p' "$notices")" = "$(sum "$lic")" ] ||
        fail "nats-server.LICENSE is not the one the notices record: run scripts/nats-notices.sh generate"
    echo "ok   nats-notices ($version)"
}

case "${1:-}" in
    generate) [ $# = 3 ] || fail "usage: nats-notices.sh generate BINARY OUT"; generate "$2" "$3" ;;
    check) [ $# = 2 ] || fail "usage: nats-notices.sh check TOP"; check "$2" ;;
    *) fail "usage: nats-notices.sh generate BINARY OUT | check TOP" ;;
esac
