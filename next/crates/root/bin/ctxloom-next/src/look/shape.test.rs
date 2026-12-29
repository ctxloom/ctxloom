use super::*;

fn plum() -> Shown {
    Shown {
        kind: "fragment",
        name: "plum".into(),
        bundle: "ctxloom+local:house".into(),
        reference: "ctxloom+local:house#fragments/plum".into(),
        source: "project",
        file: Some("/p/.ctxloom/content/bundles/v2/house/fragments/plum.md".into()),
        id: "abc".into(),
        tags: vec!["rust".into()],
        runs: None,
        state: None,
        why: None,
    }
}

#[test]
fn an_item_has_every_name_of_the_design_and_those_that_do_not_apply_are_null() {
    let value = plum().json();
    let keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut want = vec![
        "kind",
        "name",
        "bundle",
        "reference",
        "source",
        "file",
        "id",
        "tags",
        "runs",
        "state",
        "why",
    ];
    let mut got = keys.clone();
    want.sort_unstable();
    got.sort_unstable();
    assert_eq!(got, want);
    assert_eq!(value["runs"], Value::Null);
    assert_eq!(value["state"], Value::Null);
    let missing = Shown {
        id: String::new(),
        file: None,
        ..plum()
    };
    assert_eq!(missing.json()["id"], Value::Null);
    assert_eq!(missing.json()["file"], Value::Null);
}

#[test]
fn what_an_author_wrote_cannot_steer_a_terminal_in_a_list_or_in_json() {
    let item = Shown {
        name: "pl\u{1b}[31mum".into(),
        tags: vec!["a\u{7}b".into()],
        runs: Some("run\u{1b}]0;title\u{7}".into()),
        ..plum()
    };
    let text = item.json().to_string();
    let cells = item.cells().join(" ");
    for said in [text.as_str(), cells.as_str()] {
        assert!(
            !said.contains('\u{1b}') && !said.contains("\\u001b") && !said.contains('\u{7}'),
            "{said}"
        );
    }
}

#[test]
fn an_address_is_shown_without_its_login_and_its_query() {
    assert_eq!(
        bare_address("https://user:pw@host.example/mcp/v1?key=SECRET#x"),
        "https://host.example/mcp/v1"
    );
    assert_eq!(bare_address("http://host:8080"), "http://host:8080");
    assert_eq!(bare_address("unix:/run/x?token=1"), "unix:/run/x");
}

#[test]
fn a_command_line_is_the_program_and_its_arguments() {
    let args = vec!["--key".to_owned(), "${secret:env.KEY}".to_owned()];
    assert_eq!(
        runs_of("search", &args, "").as_deref(),
        Some("search --key ${secret:env.KEY}")
    );
    assert_eq!(
        runs_of("", &[], "http://h/x?k=1").as_deref(),
        Some("http://h/x")
    );
    assert_eq!(runs_of("", &[], ""), None);
}

#[test]
fn a_record_names_its_source_in_one_of_four_words() {
    assert_eq!(source_of_record("project"), "project");
    assert_eq!(source_of_record("companion ltk"), "companion");
    assert_eq!(source_of_record("ctxloom+git://h/o/r//bundles/x"), "pulled");
    assert!(SOURCES.contains(&source_of_record("profile")));
}
