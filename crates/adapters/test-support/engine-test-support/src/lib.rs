//! Test code the engine adapters share, so no engine reaches into another's
//! sources. A dev-dependency only (`arch-rules.toml`, role
//! `adapters/test-support`); the code is in `*.test.rs`, which mutation runs
//! do not mutate, since a test is what judges a mutant.

#[path = "spawning.test.rs"]
mod spawning;

pub use spawning::Spawning;
