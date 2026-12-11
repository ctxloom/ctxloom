//! The YAML and the types Go printed for the fixtures `cfg/v8` and `cfg/layers`
//! (`config show --format text`): see `fixtures/golden/cfg-*-show-text.stdout`.

use super::*;

fn parse(text: &str) -> Value {
    crate::config::fixture::tree(text)
}

/// A typed config prints byte for byte the YAML the Go implementation printed: sorted
/// keys, list dashes indented under their key, two spaces a level.
#[test]
fn test_the_yaml_go_prints() {
    let doc = typed(
        &parse("schema_version: 8\ncompanions:\n  acme: {state: disabled}\n  beta: {state: enabled}\nconfig:\n  statusline: none\nagents:\n  dev:\n    engine: claude-code\n    env: [ALPHA]\n"),
        &[],
        Order::Sorted,
    );
    assert_eq!(
        to_yaml(&doc),
        "agents:\n  dev:\n    engine: claude-code\n    env:\n      - ALPHA\ncompanions:\n  acme:\n    state: disabled\n  beta:\n    state: enabled\nconfig:\n  statusline: none\nschema_version: 8\n"
    );
}

/// The schema decides scalar types: concurrency is an integer, while string keys stay
/// strings even when they look like booleans.
#[test]
fn test_the_schema_decides_which_scalars_are_numbers_and_booleans() {
    let doc = typed(
        &parse(
            "delegation:\n  concurrency: 3\nsync:\n  on_run: none\neditor:\n  command: \"true\"\n",
        ),
        &[],
        Order::Sorted,
    );
    let Typed::Map(entries) = doc else {
        panic!("a map")
    };
    let get = |k: &str| {
        entries
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
            .unwrap()
    };
    assert_eq!(
        get("delegation"),
        Typed::Map(vec![("concurrency".into(), Typed::Int(3))])
    );
    assert_eq!(
        get("sync"),
        Typed::Map(vec![("on_run".into(), Typed::Str("none".into()))])
    );
    assert_eq!(
        get("editor"),
        Typed::Map(vec![("command".into(), Typed::Str("true".into()))])
    );
}

/// A section printed by field order lists keys in the record's declared order, not
/// alphabetically, for agents and engines alike.
#[test]
fn test_a_section_prints_in_the_order_of_its_fields() {
    let doc = parse("agents:\n  dev:\n    env: [ALPHA]\n    driving: oneshot\n    engine:\n      use: claude-code\n      claude-code:\n        permissions:\n          mode: plan\n        model: opus\n    runtime:\n      use: host\n    profiles: [p1]\n");
    let section = typed(&doc, &["agents".to_string()], Order::Fields);
    assert_eq!(
        to_yaml(&section),
        "dev:\n  engine:\n    use: claude-code\n    claude-code:\n      model: opus\n      permissions:\n        mode: plan\n  profiles:\n    - p1\n  runtime:\n    use: host\n  driving: oneshot\n  env:\n    - ALPHA\n"
    );
    let engines = typed(
        &parse("engines:\n  claude-code:\n    env: [A]\n    runtime: host\n    command: claude\n"),
        &["engines".to_string()],
        Order::Fields,
    );
    assert_eq!(
        to_yaml(&engines),
        "claude-code:\n  command: claude\n  runtime: host\n  env:\n    - A\n"
    );
}

/// An empty mapping, such as a section that is not there, prints as `{}`.
#[test]
fn test_an_empty_section_prints_as_braces() {
    assert_eq!(to_yaml(&Typed::Map(vec![])), "{}\n");
}

fn s(text: &str) -> Typed {
    Typed::Str(text.to_string())
}

fn entry(key: &str, value: Typed) -> (String, Typed) {
    (key.to_string(), value)
}

/// The emitter nests maps and lists at every depth two spaces a level, writing empty
/// collections inline.
#[test]
fn test_the_emitter_nests_maps_and_lists_two_spaces_a_level() {
    use Typed::{Bool, Int, Map, Null, Seq};
    assert_eq!(to_yaml(&Seq(vec![])), "[]\n");
    assert_eq!(
        to_yaml(&Seq(vec![s("a"), Int(2), Bool(true), Null])),
        "- a\n- 2\n- true\n- null\n"
    );
    assert_eq!(
        to_yaml(&Seq(vec![Map(vec![
            entry("a", Int(1)),
            entry("b", s("x"))
        ])])),
        "- a: 1\n  b: x\n"
    );
    assert_eq!(
        to_yaml(&Seq(vec![Seq(vec![Int(1), Int(2)]), Seq(vec![s("z")])])),
        "- - 1\n  - 2\n- - z\n"
    );
    assert_eq!(
        to_yaml(&Seq(vec![Map(vec![]), Seq(vec![])])),
        "- {}\n- []\n"
    );
    assert_eq!(
        to_yaml(&Map(vec![
            entry("empty_map", Map(vec![])),
            entry("empty_list", Seq(vec![])),
            entry("list", Seq(vec![s("a"), s("b")])),
            entry("items", Seq(vec![Map(vec![entry("k", Int(1)), entry("l", Int(2))])])),
            entry("nested", Map(vec![entry("deep", Map(vec![entry("x", Bool(false))]))])),
            entry("grid", Seq(vec![Seq(vec![Int(1), Int(2)])])),
            entry("float", Typed::Float(1.5)),
        ])),
        "empty_map: {}\nempty_list: []\nlist:\n  - a\n  - b\nitems:\n  - k: 1\n    l: 2\nnested:\n  deep:\n    x: false\ngrid:\n  - - 1\n    - 2\nfloat: 1.5\n"
    );
    assert_eq!(to_yaml(&s("plain")), "plain\n");
    assert_eq!(to_yaml(&Int(7)), "7\n");
}

/// A string that YAML would read back as another type, or that needs syntax characters,
/// is double-quoted; ordinary text stays plain.
#[test]
fn test_a_string_is_quoted_when_it_would_read_back_as_something_else() {
    for text in [
        "", "null", "Null", "NULL", "~", "true", "True", "TRUE", "false", "False", "FALSE", "y",
        "Y", "yes", "Yes", "YES", "n", "N", "no", "No", "NO", "on", "off", "On", "ON", "Off",
        "OFF", "12", "-3", "1.5", "1e3", "0x1f", "0o7", "-0x1", "+.inf", ".NaN", "-.INF", " a",
        "a ", "a\nb", "a\tb", "a\rb", "k: v", "a #b", "a:", "-", "- a", "?", "? a", ":", ": a",
        ",a", "[a", "]a", "{a", "}a", "#a", "&a", "*a", "!a", "|a", ">a", "'a", "\"a", "%a", "@a",
        "`a",
    ] {
        assert!(
            quote_if_needed(text).starts_with('"'),
            "{text:?} is quoted, got {}",
            quote_if_needed(text)
        );
    }
    for text in [
        "abc", "a-b", "a b", "-a", "?a", ":a", "a:b", "a#b", "x.y", "Ona",
    ] {
        assert_eq!(quote_if_needed(text), text, "{text:?} stays plain");
    }
}

/// Quoting escapes the characters a double-quoted scalar cannot hold, so the text reads
/// back unchanged.
#[test]
fn test_quoting_escapes_quotes_backslashes_newlines_and_tabs() {
    assert_eq!(quote_if_needed("\"q"), "\"\\\"q\"");
    assert_eq!(quote_if_needed("[\\"), "\"[\\\\\"");
    assert_eq!(quote_if_needed("a\nb"), "\"a\\nb\"");
    assert_eq!(quote_if_needed("a\tb"), "\"a\\tb\"");
    assert_eq!(quote_if_needed(""), "\"\"");
}

/// A schema-typed key is never coerced by its look, while a free-form map reads booleans,
/// integers and words as what they appear to be.
#[test]
fn test_scalars_are_typed_by_the_schema_or_by_what_they_look_like() {
    let doc = typed(
        &parse("sync:\n  on_run: \"true\"\ndelegation:\n  concurrency: lots\nagents:\n  dev:\n    engine:\n      claude-code:\n        permissions:\n          t: true\n          f: false\n          n: 7\n          w: word\n"),
        &[],
        Order::Sorted,
    );
    let Typed::Map(top) = doc else {
        panic!("a map")
    };
    let at = |entries: &[(String, Typed)], k: &str| -> Typed {
        entries.iter().find(|(key, _)| key == k).expect(k).1.clone()
    };
    let Typed::Map(sync) = at(&top, "sync") else {
        panic!()
    };
    assert_eq!(
        at(&sync, "on_run"),
        s("true"),
        "a string key is never a boolean"
    );
    let Typed::Map(delegation) = at(&top, "delegation") else {
        panic!()
    };
    assert_eq!(at(&delegation, "concurrency"), s("lots"));
    let dig = |from: Typed, key: &str| -> Typed {
        let Typed::Map(entries) = from else { panic!() };
        at(&entries, key)
    };
    let Typed::Map(options) = dig(
        dig(dig(dig(at(&top, "agents"), "dev"), "engine"), "claude-code"),
        "permissions",
    ) else {
        panic!()
    };
    assert_eq!(at(&options, "t"), Typed::Bool(true));
    assert_eq!(at(&options, "f"), Typed::Bool(false));
    assert_eq!(at(&options, "n"), Typed::Int(7));
    assert_eq!(at(&options, "w"), s("word"));
    let on = typed(&parse("sync:\n  on_run: missing\n"), &[], Order::Sorted);
    assert_eq!(
        on,
        Typed::Map(vec![entry(
            "sync",
            Typed::Map(vec![entry("on_run", s("missing"))])
        )])
    );
}
