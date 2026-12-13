//! The terminal wake's line (owner ruling 2026-11-18): one renderer, one
//! parser, so they cannot disagree.

use std::path::Path;
use std::sync::Arc;

use agent_feed_port::{AgentFeed, NoFeed};

use crate::{
    feed_of, wake_line, wake_nonce, wake_of, Launch, LaunchKind, Stdio, TerminalWake, TurnCommand,
    RUN_CLIENT_VARIABLE,
};

const NONCE: &str = "0123456789abcdef";

/// A wake line names its nonce and reads back as that nonce, one renderer and
/// one parser so they cannot disagree (owner ruling 2026-11-18).
#[test]
fn a_wake_line_names_its_nonce_and_reads_back_as_it() {
    let line = wake_line(NONCE);
    assert_eq!(line, "ctxloom: wake 0123456789abcdef");
    assert_eq!(wake_nonce(&line), Some(NONCE));
}

/// Only a whole prompt that is a wake line is a wake; a human's prompt quoting
/// one, or a nonce of another shape, is not, so the hook never blocks it.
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

/// A wake is bound by whichever engine's session exported its variable.
#[test]
fn a_wake_is_bound_by_the_engine_whose_session_exported_a_way() {
    let (first, second) = (Exports("FIRST"), Exports("SECOND"));
    let engines: [&dyn TerminalWake; 2] = [&first, &second];
    assert!(wake_of(&engines, &exporting("SECOND")).is_some());
    assert!(wake_of(&engines, &exporting("FIRST")).is_some());
}

/// No wake is bound where no engine exported a way, or there are no engines.
#[test]
fn no_wake_is_bound_where_no_engine_exported_a_way() {
    let only = Exports("FIRST");
    let engines: [&dyn TerminalWake; 1] = [&only];
    assert!(wake_of(&engines, &exporting("OTHER")).is_none());
    assert!(wake_of(&[], &exporting("FIRST")).is_none());
}

/// An engine that claims its own terminal launches, as claude's does.
struct Claims(&'static str);

impl TerminalWake for Claims {
    fn bind(&self, _: &dyn Fn(&str) -> Option<String>) -> Option<Arc<dyn AgentFeed>> {
        None
    }

    fn prepare(&self, launch: &mut Launch, rendezvous: &Path) -> Option<Arc<dyn AgentFeed>> {
        (launch.engine == self.0).then(|| {
            launch.args.push(rendezvous.display().to_string());
            Arc::new(NoFeed) as Arc<dyn AgentFeed>
        })
    }
}

fn launch_on(engine: &str) -> Launch {
    Launch::new(
        LaunchKind::Terminal,
        engine,
        Stdio::Inherit,
        TurnCommand::new("engine"),
    )
}

/// The engine of a terminal launch claims it: the launch is told where the client posts and marked
/// as fed by a run client, and the poster is returned.
#[test]
fn the_engine_of_a_terminal_launch_claims_it_and_marks_it_fed() {
    let (first, second) = (Claims("first"), Claims("second"));
    let engines: [&dyn TerminalWake; 2] = [&first, &second];
    let mut launch = launch_on("second");
    assert!(feed_of(&engines, &mut launch, Path::new("/tmp/r.sock")).is_some());
    assert_eq!(launch.args, vec!["/tmp/r.sock".to_string()]);
    assert_eq!(
        launch.env.get(RUN_CLIENT_VARIABLE).map(String::as_str),
        Some("1")
    );
}

/// An engine none serves, and an engine that implements only `bind`, has no feed: its launch is
/// left as it was, so a terminal without a client is a visible gap and not a half-told launch.
#[test]
fn an_engine_with_no_feed_answers_none_and_its_launch_is_untouched() {
    let (only, bind_only) = (Claims("first"), Exports("X"));
    let engines: [&dyn TerminalWake; 2] = [&only, &bind_only];
    let mut launch = launch_on("other");
    assert!(feed_of(&engines, &mut launch, Path::new("/tmp/r.sock")).is_none());
    assert!(launch.args.is_empty());
    assert!(!launch.env.contains_key(RUN_CLIENT_VARIABLE));
    assert!(feed_of(&[], &mut launch, Path::new("/x")).is_none());
}
