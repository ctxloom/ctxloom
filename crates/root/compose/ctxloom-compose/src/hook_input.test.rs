use super::{read_bounded, MAX_HOOK_INPUT_BYTES};
use crate::error::LibError;

#[test]
fn a_payload_within_the_bound_is_read_whole() {
    assert_eq!(
        read_bounded(&b"{\"a\":1}"[..], 16),
        Ok("{\"a\":1}".to_string())
    );
}

#[test]
fn a_payload_of_exactly_the_bound_is_read_whole() {
    let text = "x".repeat(32);
    assert_eq!(read_bounded(text.as_bytes(), 32), Ok(text));
}

#[test]
fn a_payload_one_byte_over_the_bound_is_refused_naming_the_bound() {
    let text = "x".repeat(33);
    assert_eq!(
        read_bounded(text.as_bytes(), 32),
        Err(LibError::HookInputTooLarge { limit: 32 })
    );
}

#[test]
fn a_payload_that_is_not_text_reads_as_empty_as_it_always_did() {
    assert_eq!(read_bounded(&[0xff, 0xfe][..], 16), Ok(String::new()));
}

#[test]
fn the_bound_is_sixteen_mebibytes() {
    assert_eq!(MAX_HOOK_INPUT_BYTES, 16 * 1024 * 1024);
}
