# The opencode layer: the glibc linux-x64 release tarball on a base (ARG
# BASE_IMAGE), pinned by the sha256 GitHub reports for the asset
# (`gh api repos/anomalyco/opencode/releases/tags/<v> | jq` the asset's digest).
# The tarball holds the single executable `opencode`.
ARG BASE_IMAGE
FROM ${BASE_IMAGE}

ARG OPENCODE_VERSION=1.19.6
ARG OPENCODE_SHA256=47734e08968b30cc22a0bffb6d9feeed76ad4aa743213a12122040392d09a057

RUN curl -fsSL "https://github.com/anomalyco/opencode/releases/download/v${OPENCODE_VERSION}/opencode-linux-x64.tar.gz" \
        -o /tmp/opencode.tgz \
    && echo "${OPENCODE_SHA256}  /tmp/opencode.tgz" | sha256sum -c - \
    && tar -xzf /tmp/opencode.tgz -C /usr/local/bin opencode \
    && rm /tmp/opencode.tgz
