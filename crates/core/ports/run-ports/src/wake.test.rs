//! The terminal wake's line (owner ruling 2026-11-18): one renderer, one
//! parser, so they cannot disagree.

use std::sync::Arc;

use agent_feed_port::{AgentFeed, NoFeed};

use crate::{wake_line, wake_nonce, wake_of, TerminalWake};

const NONCE: &str = "0123456789abcdef";

#[test]
fn a_wake_line_names_its_nonce_and_reads_back_as_it() {
    let line = wake_line(NONCE);
    assert_eq!(line, "ctxloom: wake 0123456789abcdef");
    assert_eq!(wake_nonce(&line), Some(NONCE));
}

// Only the WHOLE prompt is a wake: a human's prompt that quotes one, or a
// line with a nonce of another shape, is not, so the hook never blocks it.
#[test]
fn only_the_whole_line_with_a_nonce_of_its_shape_is_a_wake() {
    let line = wake_line(NONCE);
    assert_eq!(wake_nonce(&format!("why did I get {line}?")), None);
    assert_eq!(wake_nonce(&format!("{line}\nand more")), None);
    assert_eq!(
        wake_nonce(&wake_line("0123456789ABCDEF")),
        None,
        "lowercase hex"
    );
    assert_eq!(wake_nonce(&wake_line("0123456789abcde")), None, "16 digits");
    assert_eq!(wake_nonce(&wake_line("0123456789abcdeg")), None, "hex");
    assert_eq!(
        wake_nonce(&format!("{line}\n")),
        Some(NONCE),
        "a trailing newline"
    );
}

/// An engine that binds a poster when its one variable is exported.
struct Exports(&'static str);

impl TerminalWake for Exports {
    fn bind(&self, exported: &dyn Fn(&str) -> Option<String>) -> Option<Arc<dyn AgentFeed>> {
        exported(self.0).map(|_| Arc::new(NoFeed) as Arc<dyn AgentFeed>)
    }
}

fn exporting(name: &'static str) -> impl Fn(&str) -> Option<String> {
    move |asked| (asked == name).then(|| "x".to_string())
}

#[test]
fn a_wake_is_bound_by_the_engine_whose_session_exported_a_way() {
    let (first, second) = (Exports("FIRST"), Exports("SECOND"));
    let engines: [&dyn TerminalWake; 2] = [&first, &second];
    assert!(wake_of(&engines, &exporting("SECOND")).is_some());
    assert!(wake_of(&engines, &exporting("FIRST")).is_some());
}

#[test]
fn no_wake_is_bound_where_no_engine_exported_a_way() {
    let only = Exports("FIRST");
    let engines: [&dyn TerminalWake; 1] = [&only];
    assert!(wake_of(&engines, &exporting("OTHER")).is_none());
    assert!(wake_of(&[], &exporting("FIRST")).is_none());
}
