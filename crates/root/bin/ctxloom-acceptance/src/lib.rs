//! The acceptance tests of the `ctxloom` binary, run as a separate process
//! (`src/main.test.rs`, which names every test module). The crate holds no
//! product code: the binary is built by nextest's setup script
//! (`scripts/nextest-build-binaries.sh`) or, without it, once per test process.
//! `features/` and `fixtures/` are its data.

#[cfg(test)]
#[path = "main.test.rs"]
mod tests;
