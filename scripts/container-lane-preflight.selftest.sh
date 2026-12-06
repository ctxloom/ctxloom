#!/usr/bin/env bash
# The container lane's preflight (scripts/container-lane-preflight.sh): it
# FAILS, never skips, when no rootless podman is reachable, checked against a
# stand-in `podman` on a PATH of its own.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
script=${PREFLIGHT:-$here/container-lane-preflight.sh}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL container-lane-preflight.selftest: $*" >&2; exit 1; }

bin=$tmp/bin
mkdir -p "$bin"
# The preflight's own tools (bash, env) without any podman.
for tool in bash env; do ln -s "$(command -v "$tool")" "$bin/$tool"; done

stub() { # stub <exit of info> <what --format prints>
    cat > "$bin/podman" <<S
#!/usr/bin/env bash
[ "\$1" = info ] || exit 64
[ $1 -eq 0 ] || { echo "cannot connect" >&2; exit $1; }
echo "$2"
S
    chmod +x "$bin/podman"
}

expect() { # expect <want rc> <label> <message fragment>
    local want=$1 label=$2 text=${3:-} out rc=0
    out=$(env -i PATH="$bin" "$bin/bash" "$script" 2>&1) || rc=$?
    [ "$rc" -eq "$want" ] || fail "$label: exit $rc, wanted $want: $out"
    case "$out" in *"$text"*) ;; *) fail "$label: output lacks '$text': $out" ;; esac
}

expect 1 "no podman at all" "podman is not installed"
stub 125 true
expect 1 "podman that cannot reach its engine" "podman is not reachable"
stub 0 false
expect 1 "a rootful podman" "not rootless"
stub 0 true
expect 0 "a rootless podman" "rootless podman reachable"
echo "ok   container-lane-preflight.selftest"
