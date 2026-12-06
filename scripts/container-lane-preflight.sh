#!/usr/bin/env bash
# The container lane's preflight: a reachable ROOTLESS podman, or a failure.
# The lane's tests skip without CTXLOOM_LANE=container, so a machine with no
# podman must not reach them and read green: `just test-container` runs this
# first, and a lane that cannot run is a failed lane. Docker and rootful
# podman are refused, as ctxloom's launcher refuses them (NOT_ROOTLESS).
# Self-test: scripts/container-lane-preflight.selftest.sh.
set -uo pipefail
command -v podman >/dev/null 2>&1 || { echo "FAIL container lane: podman is not installed" >&2; exit 1; }
rootless=$(podman info --format '{{.Host.Security.Rootless}}' 2>/dev/null) \
    || { echo "FAIL container lane: podman is not reachable (podman info failed)" >&2; exit 1; }
[ "$rootless" = true ] || { echo "FAIL container lane: podman is not rootless" >&2; exit 1; }
echo "ok   rootless podman reachable"
