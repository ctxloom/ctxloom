#!/usr/bin/env bash
# Run first by `just install` and `install-windows`: refuse inside a ctxloom
# session. In a session $HOME is the session home, so the install's
# `ctxloom daemon stop` would name the wrong ctxloom home and decline
# `ctxloom-wiring-daemon-other-home`. A session is told by CTXLOOM_SESSION,
# set and non-empty. Nothing is built or installed.
#
#   exit 0:  not in a session, go on;
#   exit 48: a decline (the class of a refusal), said as a FAIL line and a fix.
set -uo pipefail
if [ -n "${CTXLOOM_SESSION:-}" ]; then
    echo "FAIL install: refused inside a ctxloom session (CTXLOOM_SESSION=$CTXLOOM_SESSION): the home here is the session home, not the ctxloom home the install stops the daemon of; nothing was built or installed" >&2
    echo "  fix: run \`just install\` from your own terminal, or prefix it with \`!\` in the agent prompt (\`! just install\`)" >&2
    exit 48
fi
