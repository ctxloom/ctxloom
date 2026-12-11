//! The well-known types' proto3 JSON.

use std::collections::BTreeMap;

use crate::google::protobuf::{value::Kind, Any, FieldMask, ListValue, Struct, Timestamp, Value};

fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("serializes")
}

/// A timestamp prints as RFC 3339 in UTC with a fraction of 0, 3, 6 or 9 digits, as proto3 JSON requires.
#[test]
fn test_a_timestamp_is_rfc3339_in_utc_with_a_fraction_of_0_3_6_or_9_digits() {
    let at = |nanos| Timestamp {
        seconds: 1_784_309_252,
        nanos,
    };
    assert_eq!(json(&at(0)), r#""2026-07-17T17:27:32Z""#);
    assert_eq!(json(&at(481_000_000)), r#""2026-07-17T17:27:32.481Z""#);
    assert_eq!(json(&at(481_200_000)), r#""2026-07-17T17:27:32.481200Z""#);
    assert_eq!(
        json(&at(481_200_007)),
        r#""2026-07-17T17:27:32.481200007Z""#
    );
}

/// A timestamp reads back what it wrote, reads a time with an offset as UTC, and refuses text that is not a time.
#[test]
fn test_a_timestamp_reads_back_what_it_wrote_and_an_offset_as_utc() {
    let at = Timestamp {
        seconds: 1_784_309_252,
        nanos: 481_000_000,
    };
    let read: Timestamp = serde_json::from_str(&json(&at)).expect("reads");
    assert_eq!(read, at);
    let offset: Timestamp = serde_json::from_str(r#""2026-07-17T19:27:32+02:00""#).expect("reads");
    assert_eq!(offset.seconds, 1_784_309_252);
    assert!(serde_json::from_str::<Timestamp>(r#""yesterday""#).is_err());
}

/// Our timestamp converts to and from the prost-types timestamp without loss.
#[test]
fn test_a_timestamp_converts_to_and_from_prost_types() {
    let ours = Timestamp {
        seconds: 7,
        nanos: 9,
    };
    let theirs: prost_types::Timestamp = ours.into();
    assert_eq!((theirs.seconds, theirs.nanos), (7, 9));
    assert_eq!(Timestamp::from(theirs), ours);
}

/// A field mask prints as its paths in camelCase joined by commas and reads back, an empty string being no paths.
#[test]
fn test_a_field_mask_is_its_camel_case_paths_joined() {
    let mask = FieldMask {
        paths: vec!["session_home".to_string(), "env".to_string()],
    };
    assert_eq!(json(&mask), r#""sessionHome,env""#);
    let read: FieldMask = serde_json::from_str(r#""sessionHome,env""#).expect("reads");
    assert_eq!(read, mask);
    let empty: FieldMask = serde_json::from_str(r#""""#).expect("reads");
    assert!(empty.paths.is_empty());
}

fn number(n: f64) -> Value {
    Value {
        kind: Some(Kind::NumberValue(n)),
    }
}

/// A struct prints as the JSON object itself with its keys in order, reads back the same, and refuses text that is not an object or list.
#[test]
fn test_a_struct_is_the_object_itself_its_keys_in_order() {
    let mut fields = BTreeMap::new();
    fields.insert(
        "defaultMode".to_string(),
        Value {
            kind: Some(Kind::StringValue("acceptEdits".to_string())),
        },
    );
    fields.insert(
        "allow".to_string(),
        Value {
            kind: Some(Kind::ListValue(ListValue {
                values: vec![
                    Value {
                        kind: Some(Kind::BoolValue(true)),
                    },
                    number(1.0),
                    number(1.5),
                    Value { kind: None },
                ],
            })),
        },
    );
    let document = Struct { fields };
    assert_eq!(
        json(&document),
        r#"{"allow":[true,1,1.5,null],"defaultMode":"acceptEdits"}"#
    );
    let read: Struct = serde_json::from_str(&json(&document)).expect("reads");
    assert_eq!(json(&read), json(&document));
    assert!(serde_json::from_str::<Struct>("[1]").is_err());
    assert!(serde_json::from_str::<ListValue>("{}").is_err());
}

/// A number JSON cannot hold, NaN or an infinity, prints as its word, while ordinary numbers print as numbers.
#[test]
fn test_a_number_no_double_holds_as_json_is_its_word() {
    assert_eq!(json(&number(f64::NAN)), r#""NaN""#);
    assert_eq!(json(&number(f64::INFINITY)), r#""Infinity""#);
    assert_eq!(json(&number(f64::NEG_INFINITY)), r#""-Infinity""#);
    assert_eq!(json(&number(-3.0)), "-3");
    assert_eq!(json(&number(1e300)), "1e+300");
}

/// A free-form document is a `Value`: any JSON value reads in and is written back as it was, with numbers read under serde_json's arbitrary precision as the binary builds it.
#[test]
fn test_a_value_reads_back_any_json_value_it_wrote() {
    for written in [
        r#"{"allow":["Bash",2,1.5],"mode":"plan","none":null,"on":true}"#,
        r#"["Bash",{"deny":"WebFetch"},-3]"#,
        r#""plan""#,
        "7",
        "1.5",
        "false",
        "null",
    ] {
        let read: Value = serde_json::from_str(written).expect("reads");
        assert_eq!(json(&read), written);
    }
}

/// Under arbitrary precision serde_json hands a number to the visitor as a one-entry map of its digits; a `Value` reads that as a number, while an object that merely resembles it stays an object.
#[test]
fn test_a_value_reads_serde_jsons_arbitrary_precision_number_map_as_a_number() {
    use serde::Deserialize;
    let from_json = |document: serde_json::Value| Value::deserialize(document).expect("reads");
    assert_eq!(from_json(serde_json::json!(7)), number(7.0));
    assert_eq!(from_json(serde_json::json!(-2.5)), number(-2.5));
    let huge: Value = serde_json::from_str("12345678901234567890").expect("reads");
    assert_eq!(huge, number(12_345_678_901_234_567_890.0));
    let object: Value = serde_json::from_str(r#"{"n":1}"#).expect("reads");
    assert!(matches!(object.kind, Some(Kind::StructValue(_))));
}

/// A timestamp outside year 1 to 9999 or with nanos out of range is an error rather than a wrong date, as proto3 requires, and the first and last valid instants serialize.
#[test]
fn test_a_timestamp_outside_the_proto3_range_does_not_serialize() {
    let refused = |seconds, nanos| serde_json::to_string(&Timestamp { seconds, nanos }).is_err();
    assert!(refused(i64::MAX, 0), "seconds beyond any calendar");
    assert!(refused(i64::MIN, 0), "seconds before any calendar");
    assert!(refused(253_402_300_800, 0), "year 10000");
    assert!(refused(-62_135_596_801, 0), "the second before year 1");
    assert!(refused(1_784_309_252, -1), "negative nanos");
    assert!(
        refused(1_784_309_252, 1_000_000_000),
        "nanos of a whole second"
    );
    assert!(!refused(253_402_300_799, 999_999_999), "the last instant");
    assert!(!refused(-62_135_596_800, 0), "the first instant");
}

/// An `Any` keeps its type url and bytes through JSON.
#[test]
fn test_an_any_round_trips_its_type_url_and_bytes_through_json() {
    let any = Any {
        type_url: "type.googleapis.com/ctxloom.v1.SendMessageRequest".to_string(),
        value: vec![0, 1, 2, 250, 255],
    };
    let text = json(&any);
    let read: Any = serde_json::from_str(&text).expect("reads");
    assert_eq!(read, any, "{text}");
}

/// An `Any` prints as an object of its `@type` and its bytes in base64.
#[test]
fn test_an_any_is_an_object_of_its_type_url_and_its_bytes_in_base64() {
    let any = Any {
        type_url: "type.googleapis.com/a.B".to_string(),
        value: vec![1, 2, 3],
    };
    assert_eq!(
        json(&any),
        r#"{"@type":"type.googleapis.com/a.B","value":"AQID"}"#
    );
}

/// An `Any` with no bytes leaves `value` out of its JSON and reads back empty.
#[test]
fn test_an_any_with_no_bytes_leaves_value_out_and_reads_back_empty() {
    let any = Any {
        type_url: "type.googleapis.com/a.B".to_string(),
        value: Vec::new(),
    };
    assert_eq!(json(&any), r#"{"@type":"type.googleapis.com/a.B"}"#);
    let read: Any = serde_json::from_str(&json(&any)).expect("reads");
    assert_eq!(read, any);
}

/// An `Any` with no type url, bad base64 or a non-object form is refused.
#[test]
fn test_an_any_without_a_type_url_or_with_bad_base64_is_refused() {
    assert!(serde_json::from_str::<Any>(r#"{"value":"AQID"}"#).is_err());
    assert!(serde_json::from_str::<Any>(r#"{"@type":"t","value":"!!"}"#).is_err());
    assert!(serde_json::from_str::<Any>(r#""text""#).is_err());
}
