//! A reference to the caller's variable is rewritten into the engine's own spelling of it, and any
//! value the engine could not read as that is left exactly as it was written.

use super::{native_names, native_references};

/// Claude Code's spelling: `${NAME}` and `${NAME:-default}`.
fn claude(name: &str, default: Option<&str>) -> Option<String> {
    Some(match default {
        Some(default) => format!("${{{name}:-{default}}}"),
        None => format!("${{{name}}}"),
    })
}

/// opencode's spelling: `{env:NAME}`, with no default.
fn opencode(name: &str, default: Option<&str>) -> Option<String> {
    default.is_none().then(|| format!("{{env:{name}}}"))
}

/// A value that is no reference is the same bytes back, `$` and `$$` included: only a value with a reference is read as a template.
#[test]
fn test_a_value_with_no_reference_is_left_as_written() {
    for plain in [
        "",
        "plain",
        "cost $5",
        "a$$b",
        "ends with $",
        "$",
        "${secret:x}",
        "${env:",
    ] {
        assert_eq!(native_references(plain, &claude), plain, "{plain:?}");
    }
}

/// A reference becomes the engine's own spelling, whatever literal text surrounds it.
#[test]
fn test_a_reference_is_spelled_as_the_engine_spells_it() {
    assert_eq!(native_references("${env:TOKEN}", &claude), "${TOKEN}");
    assert_eq!(
        native_references("Bearer ${env:TOKEN}", &claude),
        "Bearer ${TOKEN}"
    );
    assert_eq!(native_references("${env:TOKEN}", &opencode), "{env:TOKEN}");
    assert_eq!(
        native_references("https://h/x?k=${env:A}&j=${env:B}", &opencode),
        "https://h/x?k={env:A}&j={env:B}"
    );
}

/// A default goes to the engine's spelling, and one that cannot say it leaves the whole value as written.
#[test]
fn test_a_default_is_spelled_or_the_value_is_left_as_written() {
    assert_eq!(
        native_references("${env:HOST:-localhost}", &claude),
        "${HOST:-localhost}"
    );
    assert_eq!(
        native_references("${env:HOST:-localhost}", &opencode),
        "${env:HOST:-localhost}"
    );
    assert_eq!(
        native_references("x ${env:A} y ${env:HOST:-d} z", &opencode),
        "x ${env:A} y ${env:HOST:-d} z",
        "one reference the engine cannot spell leaves every one as written"
    );
}

/// A reference of another source (`dotenv`, `file`, `ctxloom`) is not the engine's to read: the whole value is left as written.
#[test]
fn test_a_reference_of_another_source_leaves_the_value_as_written() {
    for other in ["${dotenv:X}", "a ${env:Y} ${file:/p/s}", "${ctxloom:run}"] {
        assert_eq!(native_references(other, &claude), other, "{other}");
    }
}

/// A `$$` beside a reference is the template's escaped `$`, so it is one `$` in what the engine reads.
#[test]
fn test_an_escaped_dollar_beside_a_reference_is_one_dollar() {
    assert_eq!(native_references("a$$b${env:X}", &claude), "a$b${X}");
}

/// The caller variables a value reads, once each in order, whatever the engine can spell of them.
#[test]
fn test_the_names_a_value_reads_are_listed_once_in_order() {
    assert_eq!(native_names("${env:B} ${env:A:-x} ${env:B}"), ["B", "A"]);
    assert!(native_names("plain").is_empty());
    assert!(native_names("${dotenv:A}").is_empty());
    assert!(native_names("${env:").is_empty());
}
