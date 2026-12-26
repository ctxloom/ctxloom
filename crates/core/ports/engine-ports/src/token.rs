//! The credential token and its digest (D29), `bearer-token`'s: one
//! implementation for every local transport. Only the digest is ever
//! journaled. What stays here is where tokens come from.

pub use bearer_token::{Token, TokenDigest};

/// Where tokens come from: the OS entropy in the `credentials` adapter, a
/// counter in a test.
pub trait TokenSource: Send + Sync {
    fn mint(&self) -> Token;
}

#[cfg(test)]
#[path = "token.test.rs"]
mod tests;
