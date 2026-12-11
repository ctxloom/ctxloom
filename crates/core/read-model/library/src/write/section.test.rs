use tidemark_files::Value;

use super::*;

fn scalar(s: &str) -> Value {
    Value::Str(s.to_string())
}

fn int(n: i64) -> Value {
    Value::Int(n)
}

fn map(entries: &[(&str, Value)]) -> Value {
    Value::Map(
        entries
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect(),
    )
}

fn seq(items: &[&str]) -> Value {
    Value::Seq(items.iter().map(|i| scalar(i)).collect())
}

/// Every mapping, including those inside lists, is sorted by key bytes while list order
/// is kept; scalars and null are unchanged.
#[test]
fn test_sorted_orders_every_mapping_by_bytes_and_keeps_list_order() {
    let value = map(&[
        ("zeta", seq(&["b", "a"])),
        (
            "alpha",
            map(&[("y", scalar("1")), ("B", scalar("2")), ("x", scalar("3"))]),
        ),
    ]);
    assert_eq!(
        sorted(&value),
        map(&[
            (
                "alpha",
                map(&[("B", scalar("2")), ("x", scalar("3")), ("y", scalar("1"))])
            ),
            ("zeta", seq(&["b", "a"])),
        ])
    );
    // A mapping inside a list is sorted too; scalars and null are as they are.
    let nested = Value::Seq(vec![map(&[("b", Value::Null), ("a", scalar("1"))])]);
    assert_eq!(
        sorted(&nested),
        Value::Seq(vec![map(&[("a", scalar("1")), ("b", Value::Null)])])
    );
    assert_eq!(sorted(&scalar("x")), scalar("x"));
}

/// An agent's engine permissions document is the engine's own and is written back in its
/// own order, while everything around it is sorted and every other section is sorted all
/// the way down.
#[test]
fn test_an_agents_section_keeps_each_engine_permissions_document_in_its_order() {
    let rules = map(&[
        ("z", scalar("deny")),
        ("*", scalar("ask")),
        ("a", map(&[("y", int(1)), ("b", int(2))])),
    ]);
    let agents = map(&[
        (
            "zed",
            map(&[
                ("runtime", map(&[("use", scalar("host"))])),
                (
                    "engine",
                    map(&[
                        (
                            "opencode",
                            map(&[("permissions", rules.clone()), ("model", scalar("m"))]),
                        ),
                        ("use", scalar("opencode")),
                    ]),
                ),
            ]),
        ),
        (
            "abe",
            map(&[("engine", map(&[("use", scalar("claude-code"))]))]),
        ),
    ]);
    assert_eq!(
        sorted_section("agents", &agents),
        map(&[
            (
                "abe",
                map(&[("engine", map(&[("use", scalar("claude-code"))]))])
            ),
            (
                "zed",
                map(&[
                    (
                        "engine",
                        map(&[
                            ("use", scalar("opencode")),
                            (
                                "opencode",
                                map(&[("model", scalar("m")), ("permissions", rules.clone())]),
                            ),
                        ]),
                    ),
                    ("runtime", map(&[("use", scalar("host"))])),
                ]),
            ),
        ])
    );
    // Any other section, and a `permissions` key elsewhere, is sorted.
    let other = map(&[(
        "permissions",
        map(&[("z", scalar("1")), ("a", scalar("2"))]),
    )]);
    assert_eq!(sorted_section("companions", &other), sorted(&other));
    let text = set_section("schema_version: 9\n", "agents", &agents).expect("written");
    assert!(
        text.contains("        permissions:\n          z: deny\n          \"*\": ask\n          a:\n            \"y\": 1\n            b: 2\n    runtime:\n      use: host\n"),
        "{text}"
    );
}

/// A fresh document is written with sorted keys in block style.
#[test]
fn test_render_sorted_writes_a_fresh_document_sorted_in_block_style() {
    let doc = map(&[
        ("schema_version", int(8)),
        (
            "engines",
            map(&[("defaults", map(&[("primary", scalar("a"))]))]),
        ),
        (
            "agents",
            map(&[("dev", map(&[("profiles", seq(&["p", "q"]))]))]),
        ),
    ]);
    assert_eq!(
        render_sorted(&doc),
        "agents:\n  dev:\n    profiles:\n      - p\n      - q\nengines:\n  defaults:\n    primary: a\nschema_version: 8\n"
    );
}

/// Setting a section on an empty, comments-only or newline-less file produces a document
/// holding that section, supplying a line break where missing.
#[test]
fn test_a_section_set_on_nothing_is_a_document_of_that_section() {
    let value = map(&[("b", int(2)), ("a", int(1))]);
    assert_eq!(
        set_section("", "agents", &value).unwrap(),
        "agents:\n  a: 1\n  b: 2\n"
    );
    // A file of comments alone has no mapping to put it in; it gets one.
    assert_eq!(
        set_section("# only a comment\n", "agents", &value).unwrap(),
        "# only a comment\nagents:\n  a: 1\n  b: 2\n"
    );
    // No final line break in the file: one is supplied before the new key.
    assert_eq!(
        set_section("schema_version: 8", "agents", &value).unwrap(),
        "schema_version: 8\nagents:\n  a: 1\n  b: 2\n"
    );
}

/// Setting a section re-encodes only that section's lines, so the rest of the file, its
/// comments and its order survive.
#[test]
fn test_a_section_set_replaces_only_its_own_lines() {
    let text = "# my config\nschema_version: 8\nzzz: kept # not modelled\nengines:\n  configs:\n    zeta:\n      type: mock\n    alpha:\n      type: mock\n# trailing\nauth: token\n";
    let value = map(&[(
        "configs",
        map(&[
            (
                "zeta",
                map(&[("type", scalar("mock")), ("model", scalar("z"))]),
            ),
            ("alpha", map(&[("type", scalar("mock"))])),
        ]),
    )]);
    assert_eq!(
        set_section(text, "engines", &value).unwrap(),
        "# my config\nschema_version: 8\nzzz: kept # not modelled\nengines:\n  configs:\n    alpha:\n      type: mock\n    zeta:\n      model: z\n      type: mock\n# trailing\nauth: token\n"
    );
}

/// A section the file does not have is appended at the end, after its existing content.
#[test]
fn test_a_section_set_appends_a_new_key_at_the_end() {
    let text = "schema_version: 8\n# note\nengines:\n  defaults:\n    primary: a\n";
    assert_eq!(
        set_section(text, "companions", &seq(&["acme"])).unwrap(),
        "schema_version: 8\n# note\nengines:\n  defaults:\n    primary: a\ncompanions:\n  - acme\n"
    );
    assert_eq!(
        set_section(text, "default_agent", &scalar("dev")).unwrap(),
        "schema_version: 8\n# note\nengines:\n  defaults:\n    primary: a\ndefault_agent: dev\n"
    );
}

/// Setting a section to the value it already holds leaves the file byte for byte
/// unchanged, comments included.
#[test]
fn test_setting_what_is_there_changes_no_byte() {
    let text = "# c\nschema_version: 8\nagents:\n  dev: # mine\n    engine: x\n";
    let value = map(&[("dev", map(&[("engine", scalar("x"))]))]);
    assert_eq!(set_section(text, "agents", &value).unwrap(), text);
}

/// A value that needs quoting is quoted so it reads back exactly as written.
#[test]
fn test_a_value_that_needs_quotes_is_quoted() {
    let value = map(&[("note", scalar("a: b # c")), ("list", seq(&["x y", "7"]))]);
    let out = set_section("", "agents", &value).unwrap();
    assert_eq!(section(&out, "agents").unwrap(), Some(sorted(&value)));
}

/// A file that does not parse is refused with a syntax error on both set and remove,
/// never rewritten.
#[test]
fn test_a_corrupt_file_is_refused_not_healed() {
    for corrupt in [
        "engines: [unclosed\n",
        "::: not: [valid yaml\n\tbroken",
        "a: 1\n\tb: tab\n",
    ] {
        let err = set_section(corrupt, "agents", &scalar("x")).unwrap_err();
        assert!(
            matches!(err, ConfigError::Syntax { .. }),
            "{corrupt:?}: {err:?}"
        );
        let err = remove_section(corrupt, "agents").unwrap_err();
        assert!(
            matches!(err, ConfigError::Syntax { .. }),
            "{corrupt:?}: {err:?}"
        );
    }
}

/// A file whose root is a list or a scalar is refused as not a mapping on both set and
/// remove.
#[test]
fn test_a_root_that_is_not_a_mapping_is_refused() {
    for text in ["- a\n- b\n", "just a scalar\n"] {
        assert_eq!(
            set_section(text, "agents", &scalar("x")).unwrap_err(),
            ConfigError::NotAMapping,
            "{text:?}"
        );
        assert_eq!(
            remove_section(text, "agents").unwrap_err(),
            ConfigError::NotAMapping,
            "{text:?}"
        );
    }
}

/// Removing a section takes only its lines, and removing one that is absent leaves the
/// text unchanged.
#[test]
fn test_removing_a_section_takes_its_lines_and_leaves_the_rest() {
    let text =
        "# c\nschema_version: 8\n# about agents\nagents:\n  dev:\n    engine: x\nauth: token\n";
    assert_eq!(
        remove_section(text, "agents").unwrap(),
        "# c\nschema_version: 8\n# about agents\nauth: token\n"
    );
    // Not there: unchanged, byte for byte.
    assert_eq!(remove_section(text, "companions").unwrap(), text);
    assert_eq!(remove_section("", "companions").unwrap(), "");
    assert_eq!(
        remove_section("# only\n", "companions").unwrap(),
        "# only\n"
    );
}

/// A section is read where it sits; an absent section is none, and unparseable or
/// non-mapping files are refused.
#[test]
fn test_a_section_is_read_where_it_is() {
    let text = "# c\nagents:\n  dev:\n    engine: x\nauth: token\n";
    assert_eq!(
        section(text, "agents").unwrap(),
        Some(map(&[("dev", map(&[("engine", scalar("x"))]))]))
    );
    assert_eq!(section(text, "auth").unwrap(), Some(scalar("token")));
    assert_eq!(section(text, "companions").unwrap(), None);
    assert_eq!(section("", "agents").unwrap(), None);
    assert!(matches!(
        section("a: [b\n", "a"),
        Err(ConfigError::Syntax { .. })
    ));
    assert_eq!(section("- a\n", "a").unwrap_err(), ConfigError::NotAMapping);
}

/// A file with no keys gets the current schema version stamp, while one that already has
/// keys is left alone.
#[test]
fn test_a_file_with_no_key_is_stamped_and_one_with_keys_is_left() {
    assert_eq!(stamped("").unwrap(), "schema_version: 11\n");
    assert_eq!(stamped("# only\n").unwrap(), "# only\nschema_version: 11\n");
    let held = "schema_version: 7\nagents: {}\n";
    assert_eq!(stamped(held).unwrap(), held);
    assert_eq!(stamped("auth: token\n").unwrap(), "auth: token\n");
    assert!(stamped("a: [b\n").is_err());
}
