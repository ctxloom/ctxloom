//! Check 4, second half: a reactor keeps nothing but handles. The fixtures break it and are seen red (each is a source text); the tree is held
//! to it, with the exceptions that its file names.

use std::collections::{BTreeMap, BTreeSet};

mod support;

use next_gates::handlers::Source;
use next_gates::handles::{
    listed_findings, listed_findings_with, parse, state_findings, state_findings_with,
};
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

/// The names that the real file lists: the handles, and apart from them the types whose values are given once. What is a port or a type of
/// the standard library (`port:`, `std:`) is named by its word, and no type of ours of that name is looked into: they come last.
fn real_lists() -> (BTreeSet<String>, BTreeSet<String>) {
    let fs = tree::fs().expect("fs");
    let text = fs
        .read_to_string(&tree::gate_file("handles.txt"))
        .expect("handles.txt");
    let (fixed, handles): (Vec<_>, Vec<_>) = parse(&text).into_iter().partition(|h| h.is_fixed());
    (
        handles.into_iter().map(|h| h.name).collect(),
        fixed.into_iter().map(|h| h.name).collect(),
    )
}

/// The listed names of which a type of ours is looked into: not the ports and not the types of the standard library.
fn own_names() -> BTreeSet<String> {
    let fs = tree::fs().expect("fs");
    let text = fs
        .read_to_string(&tree::gate_file("handles.txt"))
        .expect("handles.txt");
    parse(&text)
        .into_iter()
        .filter(|h| !h.what.starts_with("port:") && !h.what.starts_with("std:"))
        .map(|h| h.name)
        .collect()
}

#[test]
fn a_type_that_is_fixed_holds_values_given_once_and_the_reactor_that_holds_it_is_green() {
    let text = "pub struct DefaultFeeder { pub setting: Setting }\n\
                pub struct Setting { pub worker: WorkerName, pub grace: Duration, pub door: String, pub n: u32 }\n\
                pub struct WorkerName(String);\n";
    let fixed = handles(&["Setting"]);
    assert!(state_findings_with("DefaultFeeder", &one(text), &handles(&[]), &fixed).is_empty());
    // Not listed as fixed, the same fields are a number, a text and an id that the reactor keeps.
    let found = state_findings("DefaultFeeder", &one(text), &handles(&[]));
    assert!(!found.is_empty(), "{found:#?}");
}

#[test]
fn a_fixed_type_that_can_change_is_red_also_through_a_type_of_our_own() {
    let text = "pub struct DefaultFeeder { pub setting: Setting }\n\
                pub struct Setting { pub name: String, pub inner: Inner }\n\
                pub struct Inner { pub last: Mutex<u8>, pub n: AtomicU64 }\n";
    let fixed = handles(&["Setting"]);
    let found = state_findings_with("DefaultFeeder", &one(text), &handles(&[]), &fixed);
    assert_eq!(
        keys(&found),
        [
            "DefaultFeeder: holds AtomicU64 in Inner",
            "DefaultFeeder: holds Mutex in Inner"
        ]
    );
    // The same is said of the listed type itself.
    let listed = listed_findings_with(&one(text), &handles(&[]), &fixed, &fixed);
    assert_eq!(
        keys(&listed),
        [
            "Setting: holds AtomicU64 in Inner",
            "Setting: holds Mutex in Inner"
        ]
    );
}

#[test]
fn a_type_first_met_inside_a_fixed_type_is_looked_at_again_outside_it() {
    // `Id` is a value inside `Setting`; the reactor also holds one of its own outside it, and that is a number that it keeps.
    let text = "pub struct DefaultFeeder { pub setting: Setting, pub last: Id }\n\
                pub struct Setting { pub who: Id }\n\
                pub struct Id(u32);\n";
    let fixed = handles(&["Setting"]);
    let found = state_findings_with("DefaultFeeder", &one(text), &handles(&[]), &fixed);
    assert_eq!(keys(&found), ["DefaultFeeder: holds u32 in Id"]);
    // Met outside first, inside after: the same.
    let text = text.replace(
        "pub setting: Setting, pub last: Id",
        "pub last: Id, pub setting: Setting",
    );
    let found = state_findings_with("DefaultFeeder", &one(&text), &handles(&[]), &fixed);
    assert_eq!(keys(&found), ["DefaultFeeder: holds u32 in Id"]);
}

#[test]
fn a_static_that_can_change_in_the_crate_of_the_reactor_is_red_and_a_constant_is_not() {
    let text = "pub struct DefaultFeeder { pub child: Child }\n\
                static LAST: Mutex<Option<String>> = Mutex::new(None);\n\
                static mut COUNT: u32 = 0;\n\
                static NAME: &str = \"name\";\n\
                static TABLE: [u8; 2] = [1, 2];\n\
                fn f(x: &'static str) {}\n";
    let found = state_findings("DefaultFeeder", &one(text), &handles(&["Child"]));
    assert_eq!(
        keys(&found),
        [
            "DefaultFeeder: holds static COUNT in hall",
            "DefaultFeeder: holds static LAST in hall"
        ]
    );
    // Another crate's statics are not the reactor's.
    let other = vec![
        Source {
            path: "hall/src/lib.rs".into(),
            text: "pub struct DefaultFeeder { pub child: Child }\n".into(),
        },
        Source {
            path: "elsewhere/src/lib.rs".into(),
            text: text.into(),
        },
    ];
    assert!(state_findings("DefaultFeeder", &other, &handles(&["Child"])).is_empty());
}

#[test]
fn a_line_that_begins_with_fixed_names_a_type_of_values_and_no_handle() {
    let list = parse("Setting | fixed: given once\nChild | a process\n");
    assert_eq!(
        list.iter().map(|h| h.is_fixed()).collect::<Vec<_>>(),
        [true, false]
    );
}

/// The exceptions that the tree has are those of the guidance, which unit 4b of `reactor-without-ledger` takes out of the reactor, and
/// nothing else.
fn real_findings() -> BTreeMap<String, String> {
    let (handles, fixed) = real_lists();
    state_findings_with("DefaultAgentDriver", &workspace_sources(), &handles, &fixed)
}

#[test]
fn the_reactor_that_holds_the_agent_keeps_nothing_but_handles_and_what_stays_is_named_with_its_reason(
) {
    support::hold("handles", &real_findings());
}

#[test]
fn the_types_that_the_real_file_lists_are_handles_through_and_through() {
    let (handles, fixed) = real_lists();
    let found = listed_findings_with(&workspace_sources(), &handles, &fixed, &own_names());
    assert!(found.is_empty(), "{found:#?}");
}

/// Writes next/gates/handles.exceptions afresh for a person to read.
#[test]
#[ignore = "writes next/gates/handles.exceptions"]
fn write_the_exceptions() {
    support::write("handles", &real_findings());
}
