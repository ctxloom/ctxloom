//! Compiled only in tests, by `#[path]` from each wire crate that generates
//! the shared value types (sessions-proto, runs-proto, approvals-proto, daemon-proto): it pins a
//! crate's generated enum to `proto/ctxloom/type/v1/type.proto`, the one
//! definition, so the crates' copies cannot drift.

const TYPE_PROTO: &str = include_str!("../../../../../proto/ctxloom/type/v1/type.proto");

/// The `NAME = number;` values of `enum <name> { .. }` in type.proto, in
/// file order; comments, `reserved` lines and blank lines hold none.
pub(crate) fn proto_values(name: &str) -> Vec<(String, i32)> {
    let header = format!("enum {name} {{");
    let body = TYPE_PROTO
        .split_once(&header)
        .unwrap_or_else(|| panic!("type.proto has no `{header}`"))
        .1
        .split_once('}')
        .expect("an enum closes")
        .0;
    body.lines()
        .map(|line| line.split("//").next().unwrap_or_default().trim())
        .filter_map(|line| line.strip_suffix(';'))
        .filter_map(|line| line.split_once(" = "))
        .map(|(value, number)| (value.to_string(), number.parse().expect("a number")))
        .collect()
}

/// `name_of` is the generated enum's `try_from(number)` then `as_str_name`:
/// every value the proto defines is the generated one, and every number it
/// does not define (the reserved 1 and beyond the last) is none.
pub(crate) fn assert_matches_proto(name: &str, name_of: impl Fn(i32) -> Option<&'static str>) {
    let values = proto_values(name);
    assert!(!values.is_empty(), "{name} holds values in type.proto");
    for (value, number) in &values {
        assert_eq!(name_of(*number), Some(value.as_str()), "{name} = {number}");
    }
    let last = values.iter().map(|(_, number)| *number).max().unwrap_or(0);
    for number in (-2..=last + 3).filter(|n| values.iter().all(|(_, defined)| defined != n)) {
        assert_eq!(name_of(number), None, "{name} defines no {number}");
    }
}

/// The `name = number;` fields of `message <name> { .. }` in type.proto.
fn proto_fields(name: &str) -> Vec<(String, u32)> {
    let header = format!("message {name} {{");
    let body = TYPE_PROTO
        .split_once(&header)
        .unwrap_or_else(|| panic!("type.proto has no `{header}`"))
        .1
        .split_once('}')
        .expect("a message closes")
        .0;
    body.lines()
        .map(|line| line.split("//").next().unwrap_or_default().trim())
        .filter_map(|line| line.strip_suffix(';'))
        .filter_map(|line| line.split_once(" = "))
        .map(|(field, number)| {
            let name = field.rsplit(' ').next().unwrap_or_default();
            (name.to_string(), number.parse().expect("a number"))
        })
        .collect()
}

/// A message whose fields are all strings, set to their own name's first
/// letter by the caller and encoded as `encoded`: the bytes are exactly what
/// type.proto's field numbers say, in field order.
pub(crate) fn assert_string_message_matches_proto(name: &str, encoded: &[u8]) {
    let mut expected = Vec::new();
    for (field, number) in proto_fields(name) {
        let letter = field.as_bytes()[0];
        expected.extend([
            u8::try_from(number << 3 | 2).expect("a small number"),
            1,
            letter,
        ]);
    }
    assert_eq!(encoded, expected.as_slice(), "{name}");
}
