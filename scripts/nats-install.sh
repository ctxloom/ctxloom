#!/usr/bin/env bash
# `just install`'s nats-server: the supervisor's broker (`daemon.broker: on`)
# runs the nats-server BESIDE the ctxloom executable, at the version
# crates/root/compose/ctxloom-compose/nats-server.pin names, so it installs with
# ctxloom, as taskloom does (scripts/taskloom-install.sh).
#
#   stage TOP STAGE DEST
#       Nothing when DEST already says the pinned version (`ok   unchanged`).
#       Else the pin is fetched and checked (scripts/nats-server.sh) and
#       copied into STAGE, before the daemon is stopped, so the stop is not
#       held for a download. The licence and notices (checked in beside the
#       pin) are staged with it; a binary of the right version with either
#       missing or stale beside it is not unchanged.
#   place STAGE DEST
#       In the stop window, before the new daemon starts: STAGE's nats-server
#       renamed over DEST (`ok   installed`), with DEST.LICENSE and DEST.NOTICES;
#       nothing when none was staged.
#
# DEST is the installed nats-server file, beside the installed ctxloom.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
fail() { echo "FAIL nats-server install: $*" >&2; exit 1; }

pin_dir() { echo "$1/crates/root/compose/ctxloom-compose"; }
pin() { sed -n 's/^version=//p' "$(pin_dir "$1")/nats-server.pin"; }

# Whether the nats-server at $1 says the version $2.
says() { [ -x "$1" ] && "$1" --version 2>/dev/null | grep -Fq -- " $2"; }

stage() {
    local top=$1 stage=$2 dest=$3 version fetched
    version=$(pin "$top")
    [ -n "$version" ] || fail "the pin names no version"
    # Apache-2.0 section 4: the licence and the notices go beside the binary.
    if says "$dest" "$version" &&
        cmp -s "$(pin_dir "$top")/nats-server.LICENSE" "$dest.LICENSE" &&
        cmp -s "$(pin_dir "$top")/nats-server.NOTICES" "$dest.NOTICES"; then
        echo "ok   unchanged nats-server $version ($dest)"
        return 0
    fi
    "$top/scripts/nats-server.sh" > "$stage.log" 2>&1 ||
        fail "the pinned nats-server could not be fetched (its log: $stage.log)"
    fetched=$top/target/nats-server/$version/nats-server
    rm -rf "$stage"
    mkdir -p "$stage"
    install -m 0755 "$fetched" "$stage/nats-server"
    install -m 0644 "$(pin_dir "$top")/nats-server.LICENSE" "$stage/nats-server.LICENSE"
    install -m 0644 "$(pin_dir "$top")/nats-server.NOTICES" "$stage/nats-server.NOTICES"
    says "$stage/nats-server" "$version" ||
        fail "the nats-server fetched does not say $version: $("$stage/nats-server" --version 2>&1 | head -1)"
    echo "ok   staged nats-server $version ($stage/nats-server)"
}

place() {
    local stage=$1 dest=$2
    [ -e "$stage/nats-server" ] || return 0
    install -m 0755 "$stage/nats-server" "$dest.new"
    mv -f "$dest.new" "$dest"
    for notice in LICENSE NOTICES; do
        install -m 0644 "$stage/nats-server.$notice" "$dest.$notice.new"
        mv -f "$dest.$notice.new" "$dest.$notice"
    done
    rm -f "$stage/nats-server" "$stage/nats-server.LICENSE" "$stage/nats-server.NOTICES"
    echo "ok   installed nats-server ($dest)"
}

case "${1:-}" in
    stage) shift; [ $# = 3 ] || fail "usage: nats-install.sh stage TOP STAGE DEST"; stage "$@" ;;
    place) shift; [ $# = 2 ] || fail "usage: nats-install.sh place STAGE DEST"; place "$@" ;;
    *) fail "usage: nats-install.sh stage TOP STAGE DEST | place STAGE DEST" ;;
esac
