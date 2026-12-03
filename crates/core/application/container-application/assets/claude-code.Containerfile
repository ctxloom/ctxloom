# The claude-code layer: Anthropic's native claude CLI on a base (ARG
# BASE_IMAGE). The binary is pinned by the sha256 in the release's manifest.json,
# which Anthropic signs with its release key (fingerprint
# 31DD DE24 DDFA B679 F42D 7BD2 BAA9 29FF 1A7E CACE); bumping the pin repeats
# that gpg check on the new manifest and takes platforms.linux-x64.checksum.
# DISABLE_UPDATES=1 keeps the pin from drifting and blocks `claude update`.
ARG BASE_IMAGE
FROM ${BASE_IMAGE}

ARG CLAUDE_VERSION=2.1.334
ARG CLAUDE_SHA256=38f89b5acce0c658cd0145adb53b27bcd26fa046f068d858f2df98c9f0467b05

RUN curl -fsSL "https://downloads.claude.ai/claude-code-releases/${CLAUDE_VERSION}/linux-x64/claude" \
        -o /usr/local/bin/claude \
    && echo "${CLAUDE_SHA256}  /usr/local/bin/claude" | sha256sum -c - \
    && chmod 0755 /usr/local/bin/claude

ENV DISABLE_UPDATES=1
