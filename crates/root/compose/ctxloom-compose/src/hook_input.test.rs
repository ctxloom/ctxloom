use super::read_bounded;
use crate::error::LibError;

/// A hook payload smaller than the bound is read in full.
#[test]
fn a_payload_within_the_bound_is_read_whole() {
    assert_eq!(
        read_bounded(&b"{\"a\":1}"[..], 16),
        Ok("{\"a\":1}".to_string())
    );
}

/// A payload of exactly the bound is still accepted; the limit is inclusive.
#[test]
fn a_payload_of_exactly_the_bound_is_read_whole() {
    let text = "x".repeat(32);
    assert_eq!(read_bounded(text.as_bytes(), 32), Ok(text));
}

/// A payload one byte over the bound is refused with an error naming the limit, so a runaway hook cannot exhaust memory.
#[test]
fn a_payload_one_byte_over_the_bound_is_refused_naming_the_bound() {
    let text = "x".repeat(33);
    assert_eq!(
        read_bounded(text.as_bytes(), 32),
        Err(LibError::HookInputTooLarge { limit: 32 })
    );
}

/// Bytes that are not valid UTF-8 read as an empty payload, as before the bound existed.
#[test]
fn a_payload_that_is_not_text_reads_as_empty_as_it_always_did() {
    assert_eq!(read_bounded(&[0xff, 0xfe][..], 16), Ok(String::new()));
}
