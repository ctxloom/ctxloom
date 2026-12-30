//! Check 4, a handler holds nothing and reads no stream. The fixtures break it and are seen red (each is a source text); the real tree is
//! held to its exceptions.

mod support;

use std::collections::BTreeMap;

use next_gates::handlers::{findings, trait_of, Source};
use next_gates::model::{linked, Component, ComponentKind, Model};
use next_gates::scan::{blank, calls, impls_of, struct_fields};
use next_gates::tree;

fn run(kind: ComponentKind, name: &str, source: &str) -> BTreeMap<String, String> {
    let model = Model {
        aggregates: Vec::new(),
        components: vec![Component {
            krate: "hall".into(),
            name: name.into(),
            kind,
        }],
    };
    let sources = BTreeMap::from([(
        "hall".to_owned(),
        vec![Source {
            path: "hall/src/lib.rs".into(),
            text: source.into(),
        }],
    )]);
    findings(&model, &sources)
}

fn keys(found: &BTreeMap<String, String>) -> Vec<&str> {
    found.keys().map(String::as_str).collect()
}

#[test]
fn the_trait_of_a_component_is_its_name_in_camel_case_without_its_prefix() {
    assert_eq!(trait_of("reactor-post-to-run"), "PostToRun");
    assert_eq!(trait_of("policy-to-worker"), "ToWorker");
    assert_eq!(trait_of("feeder"), "Feeder");
}

#[test]
fn comments_and_strings_are_blanked_and_what_is_left_is_found() {
    let text = "// impl Fake for Nothing { }\nstruct A<'a> { x: &'a str } /* struct B; */\nconst S: &str = \"events(\";\nimpl Door for A<'_> { fn f(&self) { events(); } }\n";
    let blanked = blank(text);
    assert!(
        !blanked.contains("Fake")
            && !blanked.contains("struct B")
            && !blanked.contains("\"events(")
    );
    assert_eq!(impls_of(&blanked, "Door").len(), 1);
    assert_eq!(impls_of(&blanked, "Door")[0].type_name, "A");
    assert_eq!(
        struct_fields(&blanked, "A").as_deref().map(str::trim),
        Some("x: &'a str")
    );
    assert_eq!(calls(&blanked), ["events"]);
}

#[test]
fn a_policy_with_no_field_holds_to_the_check() {
    let found = run(
        ComponentKind::Policy,
        "policy-to-hall",
        "pub struct DefaultToHall;\nimpl ToHall for DefaultToHall { fn f(&self) {} }\n",
    );
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_policy_with_a_field_is_not_size_0() {
    let found = run(
        ComponentKind::Policy,
        "policy-to-hall",
        "pub struct DefaultToHall { pub n: u8 }\nimpl ToHall for DefaultToHall {}\n",
    );
    assert_eq!(keys(&found), ["hall: policy DefaultToHall: size is not 0"]);
}

#[test]
fn a_reactor_that_holds_a_channel_a_lock_or_a_shared_table_is_a_finding() {
    let source = "pub struct DefaultFeeder { tx: std::sync::mpsc::Sender<u8>, lock: Mutex<u8>, shared: Arc<Table>, rows: BTreeMap<u8, u8> }\nimpl Feeder for DefaultFeeder {}\n";
    let found = run(ComponentKind::Reactor, "reactor-feeder", source);
    assert_eq!(
        keys(&found),
        [
            "hall: reactor DefaultFeeder: holds Arc",
            "hall: reactor DefaultFeeder: holds BTreeMap",
            "hall: reactor DefaultFeeder: holds Mutex",
            "hall: reactor DefaultFeeder: holds Sender",
            "hall: reactor DefaultFeeder: holds mpsc",
        ]
    );
}

#[test]
fn a_handler_that_folds_a_stream_is_a_finding() {
    let source = "pub struct DefaultCloser;\nimpl Closer for DefaultCloser { async fn go(&self) { let f = WorkerFacts::of(&events(&shop).await); let g = shop.facts(1); } }\n";
    let found = run(ComponentKind::Reactor, "reactor-closer", source);
    assert_eq!(
        keys(&found),
        [
            "hall: reactor DefaultCloser: reads a stream with WorkerFacts::of",
            "hall: reactor DefaultCloser: reads a stream with events",
            "hall: reactor DefaultCloser: reads a stream with facts",
        ]
    );
}

#[test]
fn a_function_of_that_name_that_is_only_declared_is_no_call() {
    let source =
        "pub struct DefaultCloser;\nasync fn events() {}\nimpl Closer for DefaultCloser {}\n";
    assert!(run(ComponentKind::Reactor, "reactor-closer", source).is_empty());
}

#[test]
fn a_handler_that_is_not_found_is_a_finding() {
    let found = run(
        ComponentKind::Policy,
        "policy-to-hall",
        "pub struct Other;\n",
    );
    assert_eq!(
        keys(&found),
        ["hall: policy policy-to-hall: handler not found"]
    );
}

fn real() -> BTreeMap<String, String> {
    let fs = tree::fs().expect("fs");
    let crates = tree::crates(fs.as_ref()).expect("crates");
    let mut sources = BTreeMap::new();
    for (name, dir) in &crates {
        sources.insert(
            name.clone(),
            tree::sources(fs.as_ref(), dir).expect("sources"),
        );
    }
    findings(&linked().expect("descriptors"), &sources)
}

#[test]
fn the_tree_holds_to_its_exceptions() {
    support::hold("handlers", &real());
}

/// Writes next/gates/handlers.exceptions afresh for a person to read.
#[test]
#[ignore = "writes next/gates/handlers.exceptions"]
fn write_the_exceptions() {
    support::write("handlers", &real());
}

#[test]
fn a_handler_that_holds_a_lock_in_a_wrapper_of_the_crates_own_is_found_through_it() {
    let found = run(
        ComponentKind::Reactor,
        "reactor-feed-hall",
        "pub struct Hold(Arc<Mutex<Vec<String>>>);\npub struct DefaultFeedHall { pub keeps: Hold }\nimpl FeedHall for DefaultFeedHall {}\n",
    );
    assert_eq!(
        keys(&found),
        ["hall: reactor DefaultFeedHall: holds through Hold"]
    );
}

#[test]
fn a_wrapper_that_is_an_alias_is_looked_through_and_one_that_holds_nothing_is_not_a_finding() {
    let found = run(
        ComponentKind::Reactor,
        "reactor-feed-hall",
        "pub type Keeps = std::sync::Arc<std::cell::OnceCell<u8>>;\npub struct Plain { pub n: u8 }\npub struct DefaultFeedHall { pub keeps: Keeps, pub plain: Plain }\nimpl FeedHall for DefaultFeedHall {}\n",
    );
    assert_eq!(
        keys(&found),
        ["hall: reactor DefaultFeedHall: holds through Keeps"]
    );
}

#[test]
fn a_wrapper_that_holds_itself_does_not_make_the_check_loop() {
    let found = run(
        ComponentKind::Reactor,
        "reactor-feed-hall",
        "pub struct Loop { pub next: Option<Box<Loop>> }\npub struct DefaultFeedHall { pub l: Loop }\nimpl FeedHall for DefaultFeedHall {}\n",
    );
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn what_stands_inside_a_held_type_is_not_looked_into_for_the_holder_is_found_already() {
    let found = run(
        ComponentKind::Reactor,
        "reactor-feed-hall",
        "pub struct Inner { pub m: Mutex<u8> }\npub struct DefaultFeedHall { pub keeps: Arc<Inner> }\nimpl FeedHall for DefaultFeedHall {}\n",
    );
    assert_eq!(keys(&found), ["hall: reactor DefaultFeedHall: holds Arc"]);
}
