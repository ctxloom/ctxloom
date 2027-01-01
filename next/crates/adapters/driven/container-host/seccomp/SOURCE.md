# Docker's default list of system calls

`default.json` is `seccomp/default.json` of https://github.com/moby/profiles at commit `9ee3204f0d0cfa19ca2c6a7b0fcf5a2b353954ae`
(10 November 2026, "seccomp: restrict riscv_hwprobe to riscv64"), unchanged, byte for byte. `LICENSE` is the Apache License 2.0 that the
repository carries at the same commit (it has no NOTICE file).

SHA-256 of `default.json`: `3320527d4568265ac97a077609b1bfd4cfd0d789eeb9239b7e094b1526675406`

ctxloom names it at the creation of every container of its own (`src/seccomp.rs`), podman's and docker's alike, so that the runtime's own
configuration cannot choose another list. To take a newer one: fetch the file at the new commit, put it here, and change the commit and the
checksum in this file and in `src/seccomp.rs`; a test holds the two together.
