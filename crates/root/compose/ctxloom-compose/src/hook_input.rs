//! A hook's payload, read from standard input within a bound.

use std::io::Read;

use crate::error::LibError;

/// The most bytes of a hook's payload that are read. An engine's payload
/// carries a tool's result, which for a large file runs to megabytes; this is
/// far above any such payload and far below what a process that is fed
/// without end would hold in memory.
pub const MAX_HOOK_INPUT_BYTES: u64 = 16 * 1024 * 1024;

/// What `input` holds as text, read to its end so an engine that reports a
/// failed hook when stdin closes early is not made to. A payload that is not
/// UTF-8 reads as empty. One longer than `limit` is refused
/// ([`LibError::HookInputTooLarge`]) after `limit` and one more byte are read:
/// the rest is never read.
pub fn read_bounded(input: impl Read, limit: u64) -> Result<String, LibError> {
    let mut bytes = Vec::new();
    let _ = input.take(limit.saturating_add(1)).read_to_end(&mut bytes);
    if bytes.len() as u64 > limit {
        return Err(LibError::HookInputTooLarge { limit });
    }
    Ok(String::from_utf8(bytes).unwrap_or_default())
}

#[cfg(test)]
#[path = "hook_input.test.rs"]
mod tests;
