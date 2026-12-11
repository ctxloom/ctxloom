//! The OS-entropy token source.

use std::collections::BTreeSet;

use run_ports::TokenSource;

use crate::OsTokenSource;

/// Every minted run token is 256 random bits, never all-zero and never repeated, so one run's
/// token cannot be guessed or collide with another's.
#[test]
fn every_mint_is_a_distinct_nonzero_token() {
    let source = OsTokenSource;
    let mut seen = BTreeSet::new();
    for _ in 0..1000 {
        let token = source.mint();
        assert_ne!(token.as_bytes(), &[0u8; 32]);
        assert!(seen.insert(*token.as_bytes()), "a token repeated");
    }
}

/// A token written as text to its 0600 file reads back as the same token.
#[test]
fn a_minted_token_round_trips_through_its_text() {
    let token = OsTokenSource.mint();
    assert_eq!(run_ports::Token::from_text(&token.to_text()), Ok(token));
}
