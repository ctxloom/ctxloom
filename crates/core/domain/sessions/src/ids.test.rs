//! What the one id parse accepts, refuses and mints.

use coded_diagnostic::Diagnostic;

use crate::{parse_id, request_id, IdInvalid};

const ID: &str = "0190a4c2-7d1e-7c3a-9b5f-0123456789ab";

fn refused(id: &str) -> IdInvalid {
    IdInvalid { id: id.to_string() }
}

/// A UUID is the id it spells, so the same text is the same stream and the
/// same command every time.
#[test]
fn a_uuid_parses_to_itself_every_time() {
    assert_eq!(parse_id(ID).unwrap().to_string(), ID);
    assert_eq!(request_id(ID).unwrap().to_string(), ID);
    assert_eq!(request_id(ID).unwrap(), request_id(ID).unwrap());
}

/// An empty request id is "none given": each such call mints its own.
#[test]
fn an_empty_request_id_mints_a_fresh_one_each_time() {
    let (one, two) = (request_id("").unwrap(), request_id("").unwrap());
    assert!(!one.is_nil());
    assert_ne!(one, two);
}

/// A malformed id is refused with the text as written; it is not the nil
/// stream's id and not a fresh id (a retry under it would be a new command).
#[test]
fn a_malformed_id_is_refused_as_written_by_both_parses() {
    for text in [
        "r-1",
        "not a uuid",
        "0190a4c2",
        " 0190a4c2-7d1e-7c3a-9b5f-0123456789ab",
    ] {
        assert_eq!(parse_id(text), Err(refused(text)), "{text:?}");
        assert_eq!(request_id(text), Err(refused(text)), "{text:?}");
    }
}

/// The nil UUID sent explicitly is malformed, never a stream and never a key.
#[test]
fn an_explicit_nil_uuid_is_refused() {
    let nil = uuid::Uuid::nil().to_string();
    assert_eq!(parse_id(&nil), Err(refused(&nil)));
    assert_eq!(request_id(&nil), Err(refused(&nil)));
}

/// A stream root is never "none given": an empty one is refused by the
/// stream parse, though a request id may be empty.
#[test]
fn an_empty_stream_id_is_refused() {
    assert_eq!(parse_id(""), Err(refused("")));
}

/// The invalid-id refusal has the stable code `sessions-id-invalid` with the id
/// as its arg.
#[test]
fn the_refusal_has_a_stable_code_and_its_id_as_its_arg() {
    let error = refused("r-1");
    assert_eq!(error.code(), "sessions-id-invalid");
    assert_eq!(error.to_string(), "sessions-id-invalid id=r-1");
}
