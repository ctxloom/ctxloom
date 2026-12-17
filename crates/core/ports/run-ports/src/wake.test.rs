//! The terminal client's claim of a launch.

use std::path::Path;
use std::sync::Arc;

use agent_feed_port::{AgentFeed, NoFeed};

use crate::{feed_of, Launch, LaunchKind, Stdio, TerminalWake, TurnCommand};

/// An engine that claims its own terminal launches, as claude's does.
struct Claims(&'static str);

impl TerminalWake for Claims {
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

/// The engine of a terminal launch claims it: the launch is told where the client posts, and the
/// poster is returned.
#[test]
fn the_engine_of_a_terminal_launch_claims_it_and_marks_it_fed() {
    let (first, second) = (Claims("first"), Claims("second"));
    let engines: [&dyn TerminalWake; 2] = [&first, &second];
    let mut launch = launch_on("second");
    assert!(feed_of(&engines, &mut launch, Path::new("/tmp/r.sock")).is_some());
    assert_eq!(launch.args, vec!["/tmp/r.sock".to_string()]);
}

/// An engine none serves has no feed: its launch is left as it was, so a terminal without a client
/// is a visible gap and not a half-told launch.
#[test]
fn an_engine_with_no_feed_answers_none_and_its_launch_is_untouched() {
    let only = Claims("first");
    let engines: [&dyn TerminalWake; 1] = [&only];
    let mut launch = launch_on("other");
    assert!(feed_of(&engines, &mut launch, Path::new("/tmp/r.sock")).is_none());
    assert!(launch.args.is_empty());
    assert!(feed_of(&[], &mut launch, Path::new("/x")).is_none());
}
