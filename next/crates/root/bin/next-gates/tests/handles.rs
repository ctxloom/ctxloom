//! Check 4, second half: a reactor keeps nothing but handles. The fixtures break it and are seen red (each is a source text); the real
//! reactor that runs today must be red by it; the tree is not held to it yet (unit 4 of the reactor without a ledger switches it on).

use std::collections::{BTreeMap, BTreeSet};

use next_gates::handlers::Source;
use next_gates::handles::{listed_findings, parse, state_findings};
use next_gates::tree;

fn one(text: &str) -> Vec<Source> {
    vec![Source {
        path: "hall/src/lib.rs".into(),
        text: text.into(),
    }]
}

fn handles(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

/// A reactor that reaches a body through a port that it holds, and a body with the fields `body`.
fn through_a_port(body: &str) -> String {
    format!(
        "pub struct DefaultFeeder {{ pub body: Arc<dyn Port> }}\n\
         pub trait Port {{ fn give(&self); }}\n\
         pub struct Body {{ {body} }}\n\
         impl Port for Body {{ fn give(&self) {{}} }}\n"
    )
}

fn keys(found: &BTreeMap<String, String>) -> Vec<&str> {
    found.keys().map(String::as_str).collect()
}

#[test]
fn a_body_behind_a_port_with_a_flag_is_red() {
    let found = state_findings(
        "DefaultFeeder",
        &one(&through_a_port("pub busy: AtomicBool")),
        &handles(&[]),
    );
    assert_eq!(keys(&found), ["DefaultFeeder: holds AtomicBool in Body"]);
    assert!(found
        .values()
        .all(|why| why.contains("DefaultFeeder -> Port -> Body")));
}

#[test]
fn a_body_behind_a_port_with_a_last_key_is_red() {
    let found = state_findings(
        "DefaultFeeder",
        &one(&through_a_port("pub last: Mutex<Option<String>>")),
        &handles(&[]),
    );
    assert_eq!(
        keys(&found),
        [
            "DefaultFeeder: holds Mutex in Body",
            "DefaultFeeder: holds String in Body"
        ]
    );
}

#[test]
fn a_body_behind_a_port_with_a_map_is_red() {
    let found = state_findings(
        "DefaultFeeder",
        &one(&through_a_port("pub names: BTreeMap<u8, u8>")),
        &handles(&[]),
    );
    assert_eq!(
        keys(&found),
        [
            "DefaultFeeder: holds BTreeMap in Body",
            "DefaultFeeder: holds u8 in Body"
        ]
    );
}

#[test]
fn a_body_with_only_a_process_and_a_pipe_is_green() {
    let found = state_findings(
        "DefaultFeeder",
        &one(&through_a_port("pub process: Child, pub pipe: ChildStdin")),
        &handles(&["Child", "ChildStdin"]),
    );
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn the_same_process_and_pipe_without_the_list_are_red() {
    let found = state_findings(
        "DefaultFeeder",
        &one(&through_a_port("pub process: Child, pub pipe: ChildStdin")),
        &handles(&[]),
    );
    assert_eq!(found.len(), 2, "{found:#?}");
}

#[test]
fn a_field_of_the_reactor_itself_counts_as_does_a_number_and_a_text() {
    let found = state_findings(
        "DefaultFeeder",
        &one("pub struct DefaultFeeder { pub n: u32, pub name: String }\n"),
        &handles(&[]),
    );
    assert_eq!(
        keys(&found),
        [
            "DefaultFeeder: holds String in DefaultFeeder",
            "DefaultFeeder: holds u32 in DefaultFeeder"
        ]
    );
}

#[test]
fn a_struct_inside_a_struct_inside_a_wrapper_is_looked_through_to_the_end() {
    let text = "pub struct DefaultFeeder { pub a: Option<Arc<Outer>> }\n\
                pub struct Outer(Inner);\n\
                pub struct Inner { pub sink: Box<Deep> }\n\
                pub struct Deep { pub rows: Vec<u8> }\n";
    let found = state_findings("DefaultFeeder", &one(text), &handles(&[]));
    assert_eq!(
        keys(&found),
        [
            "DefaultFeeder: holds Vec in Deep",
            "DefaultFeeder: holds u8 in Deep"
        ]
    );
}

#[test]
fn an_enum_and_an_alias_are_looked_into_and_a_unit_variant_holds_nothing() {
    let text = "pub struct DefaultFeeder { pub a: Phase, pub b: Shared }\n\
                pub enum Phase { Idle, Going(Counter), Over { at: Moment } }\n\
                pub struct Counter(u8);\n\
                pub type Shared = Arc<Mutex<u8>>;\n";
    let found = state_findings("DefaultFeeder", &one(text), &handles(&["Moment"]));
    assert_eq!(
        keys(&found),
        [
            "DefaultFeeder: holds Mutex in DefaultFeeder",
            "DefaultFeeder: holds u8 in Counter",
            "DefaultFeeder: holds u8 in DefaultFeeder"
        ]
    );
}

#[test]
fn a_type_that_loops_does_not_make_the_check_loop() {
    let text = "pub struct DefaultFeeder { pub l: Loop }\npub struct Loop { pub next: Option<Box<Loop>> }\n";
    assert!(state_findings("DefaultFeeder", &one(text), &handles(&[])).is_empty());
}

#[test]
fn a_reactor_that_is_not_found_is_a_finding() {
    let found = state_findings("Nowhere", &one("pub struct Other;\n"), &handles(&[]));
    assert_eq!(keys(&found), ["Nowhere: type not found"]);
}

#[test]
fn the_file_of_handles_is_read_by_its_lines() {
    let list = parse("# a comment\n\nChild | a process\nUnixStream | a socket\nno bar here\n");
    assert_eq!(
        list.iter()
            .map(|h| (h.name.as_str(), h.what.as_str()))
            .collect::<Vec<_>>(),
        [("Child", "a process"), ("UnixStream", "a socket")]
    );
}

#[test]
fn a_type_of_our_own_that_is_listed_is_a_handle_only_if_its_own_fields_are_handles() {
    let text =
        "pub struct Pipe { pub end: ChildStdin }\npub struct Bad { pub seen: BTreeMap<u8, u8> }\n";
    let listed = handles(&["Pipe", "Bad", "ChildStdin"]);
    let found = listed_findings(&one(text), &listed);
    assert_eq!(
        keys(&found),
        ["Bad: holds BTreeMap in Bad", "Bad: holds u8 in Bad"]
    );
}

fn workspace_sources() -> Vec<Source> {
    let fs = tree::fs().expect("fs");
    let crates = tree::crates(fs.as_ref()).expect("crates");
    crates
        .values()
        .flat_map(|dir| tree::sources(fs.as_ref(), dir).expect("sources"))
        .collect()
}

fn real_handles() -> BTreeSet<String> {
    let fs = tree::fs().expect("fs");
    let text = fs
        .read_to_string(&tree::gate_file("handles.txt"))
        .expect("handles.txt");
    parse(&text).into_iter().map(|h| h.name).collect()
}

#[test]
fn the_reactor_that_runs_today_is_red_through_the_body_that_holds_its_ledger() {
    let found = state_findings("DefaultAgentDriver", &workspace_sources(), &real_handles());
    assert!(
        !found.is_empty(),
        "the reactor that holds the agent keeps state"
    );
    assert!(
        found.values().any(|why| why.contains("RunnerBody")),
        "RunnerBody is reached through the port of the body: {found:#?}"
    );
}

#[test]
fn the_types_that_the_real_file_lists_are_handles_through_and_through() {
    let found = listed_findings(&workspace_sources(), &real_handles());
    assert!(found.is_empty(), "{found:#?}");
}
