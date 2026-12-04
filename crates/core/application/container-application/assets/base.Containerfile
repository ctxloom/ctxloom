# Default agent-image BASE: the shared stage-1 of every locally-built agent
# image. The per-engine layers (claude-code.Containerfile and
# opencode.Containerfile) install the engine CLI onto this via ARG BASE_IMAGE,
# so the base is the ONE place the common environment lives (DRY), and the one
# thing a user replaces to bring their own: set isolation.base to devcontainer
# (`ctxloom container scaffold` seeds one from this file) or to an image ref,
# and the same engine layers build on top of it instead.
#
# debian:trixie-slim, pinned by its INDEX digest (so the pin holds on every
# architecture), is the default: Debian with apt, the engine layers' install
# contract, and a glibc, which the engines' native binaries need. No Node
# runtime: both engine CLIs ship as native binaries. A user base must keep that
# contract: Debian-family with apt and glibc (the in-image build gates fail
# fast when it doesn't). The apt packages below are unpinned, an accepted
# residual: they are latest at build time.
#
# The tool layer is the coding-agent baseline the engines expect at RUN time:
# git (repo operations, worktree-in-container), ripgrep (claude's Grep tool —
# the CLI no longer vendors its own), curl + ca-certificates (fetches, the
# opencode installer), unzip (installer archives), jq (ubiquitous in hook scripts),
# strace (the acceptance harness's read-observation probe wraps the engine exec
# in it; inert under the default seccomp profile, which denies ptrace).
FROM docker.io/library/debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

# Default TERM so interactive agent runs get color/ANSI. The runtime starts
# processes with a bare environment, leaving TERM=dumb, which makes every CLI
# (git, ripgrep, the engine itself) strip color and cursor control. A sane
# 256-color default restores it; the isolation runtime can still override TERM
# per run when the host terminal reports something richer or poorer.
ENV TERM=xterm-256color \
    COLORTERM=truecolor

# Accepted residual: these apt packages are unpinned (latest at build time);
# hash-pinning them needs a dated snapshot mirror or vendored .debs.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        git ripgrep curl ca-certificates unzip jq strace \
    && rm -rf /var/lib/apt/lists/*
