//! The credential token as ctxloom stores and journals it. The token's own
//! behaviour is `bearer-token`'s and tested there; these hold the two forms
//! already written to disk and to events to what they have always been.

use crate::{Token, TokenDigest};

const ZEROS: [u8; 32] = [0; 32];

/// The digest an event holds is the SHA-256 of the token's 32 bytes, checked
/// against the published digest of 32 zero bytes.
#[test]
fn a_token_digests_to_the_sha256_a_journaled_event_holds() {
    let digest = Token::from_bytes(ZEROS).digest();
    let hex: String = digest
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        hex,
        "66687aadf862bd776c8fc18b8e9f8e20089714856ee233b3902a591d0d5f2925"
    );
    assert_eq!(TokenDigest::from_slice(digest.as_bytes()), Some(digest));
}

/// The token file holds 64 lowercase hex digits and reads back to the same
/// token.
#[test]
fn a_token_round_trips_through_the_text_its_file_holds() {
    let token = Token::from_bytes([0xab; 32]);
    let text = token.to_text();
    assert_eq!(*text, "ab".repeat(32));
    assert!(Token::from_text(&text).is_ok_and(|read| read == token));
}
