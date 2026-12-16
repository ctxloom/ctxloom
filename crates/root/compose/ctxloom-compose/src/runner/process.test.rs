//! The launch context a runner reads from the daemon's wire: the outage
//! settings are the daemon's, not zero (zero warns and kills the engine on
//! the first ticks of any sever).

use std::collections::BTreeMap;
use std::time::Duration;

use run_ports::{
    ChildPermissions, ChildSpec, EngineSettings, Launch, LaunchKind, Stdio, TurnCommand,
};

use super::context_of;
use crate::daemon::launch_context_wire;

fn wire(outage: runner_core::Outage) -> daemon_proto::runner::LaunchContext {
    let launch = Launch::new(
        LaunchKind::Child,
        "claude-code",
        Stdio::StreamJson,
        TurnCommand::new("/usr/bin/claude"),
    );
    let spec = ChildSpec {
        home: "/work/home".to_string(),
        context_path: "/work/context.md".to_string(),
        env: BTreeMap::new(),
        user_home: None,
        cwd: None,
        model: String::new(),
        effort: String::new(),
        settings: EngineSettings::default(),
        resume: None,
        session_id: None,
        permissions: ChildPermissions::Refuse,
    };
    launch_context_wire(&launch, &spec, outage).expect("it reads")
}

/// The machine's outage settings are the ones the daemon sent.
#[test]
fn test_context_of_carries_the_wire_outage() {
    let sent = runner_core::Outage {
        notice_after: Duration::from_secs(45),
        grace: Duration::from_secs(600),
    };

    let context = context_of(&wire(sent)).expect("it reads");

    assert_eq!(context.outage, sent);
}

/// A daemon that sent none (an older one) means the defaults, never zero.
#[test]
fn test_context_of_without_wire_outage_reads_the_defaults() {
    let mut wire = wire(runner_core::Outage::default());
    wire.outage = None;

    let context = context_of(&wire).expect("it reads");

    assert_eq!(context.outage, runner_core::Outage::default());
    assert!(context.outage.grace > Duration::ZERO);
}
