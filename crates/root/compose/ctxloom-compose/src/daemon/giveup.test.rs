use prost::Message;

use super::*;

fn gave_up() -> GiveUp {
    GiveUp {
        stamp: "v0.7.0-abc1234-20261207T101500".to_string(),
        at_unix_seconds: 1_796_638_500,
        why: "5 crashes with no 10 minutes of healthy service between, the last: exit 32"
            .to_string(),
    }
}

#[test]
fn a_record_decodes_to_what_was_encoded() {
    assert_eq!(GiveUp::decode(&gave_up().encode()), Some(gave_up()));
}

#[test]
fn bytes_that_are_no_record_decode_to_none() {
    assert_eq!(GiveUp::decode(b""), None);
    assert_eq!(GiveUp::decode(b"not a message at all"), None);
}

#[test]
fn a_record_of_a_format_this_build_does_not_read_decodes_to_none() {
    let newer = Wire {
        format: GIVE_UP_FORMAT + 1,
        stamp: "v9".to_string(),
        at_unix_seconds: 1,
        why: "later".to_string(),
    }
    .encode_to_vec();
    assert_eq!(GiveUp::decode(&newer), None);
    let unstamped = Wire {
        format: 0,
        stamp: "v9".to_string(),
        at_unix_seconds: 1,
        why: "older".to_string(),
    }
    .encode_to_vec();
    assert_eq!(GiveUp::decode(&unstamped), None);
}

#[test]
fn a_record_that_names_no_build_decodes_to_none() {
    let nameless = GiveUp {
        stamp: String::new(),
        ..gave_up()
    };
    assert_eq!(GiveUp::decode(&nameless.encode()), None);
}

#[test]
fn the_time_is_read_as_rfc_3339_utc() {
    assert_eq!(gave_up().at_text(), "2026-12-07T10:15:00Z");
    let beyond = GiveUp {
        at_unix_seconds: i64::MAX,
        ..gave_up()
    };
    assert_eq!(beyond.at_text(), i64::MAX.to_string());
}
