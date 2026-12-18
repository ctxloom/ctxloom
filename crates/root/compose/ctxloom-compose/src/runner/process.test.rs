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
    wire_of(outage, |_| {})
}

fn wire_of(
    outage: runner_core::Outage,
    adjust: impl FnOnce(&mut ChildSpec),
) -> daemon_proto::runner::LaunchContext {
    let launch = Launch::new(
        LaunchKind::Child,
        "claude-code",
        Stdio::StreamJson,
        TurnCommand::new("/usr/bin/claude"),
    );
    let mut spec = ChildSpec {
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
    adjust(&mut spec);
    launch_context_wire(&launch, &spec, outage).expect("it reads")
}

/// The machine's outage settings are the ones the daemon sent.
#[test]
fn test_context_of_carries_the_wire_outage() {
    let sent = runner_core::Outage {
        notice_after: Duration::from_secs(45),
        grace: Duration::from_secs(600),
    };

    let context = context_of(&wire(sent), &engine_claude::Claude::new()).expect("it reads");

    assert_eq!(context.outage, sent);
}

/// A daemon that sent none (an older one) means the defaults, never zero.
#[test]
fn test_context_of_without_wire_outage_reads_the_defaults() {
    let mut wire = wire(runner_core::Outage::default());
    wire.outage = None;

    let context = context_of(&wire, &engine_claude::Claude::new()).expect("it reads");

    assert_eq!(context.outage, runner_core::Outage::default());
    assert!(context.outage.grace > Duration::ZERO);
}

/// An engine that accepts a chosen id is held to it: the id set at the first start, or the one
/// resumed, is the id its report must name (resume wins when both are set, as the command does).
#[test]
fn the_machine_expects_the_session_id_that_was_set_or_resumed() {
    let claude = engine_claude::Claude::new();
    let outage = runner_core::Outage::default();
    let set = wire_of(outage, |spec| spec.session_id = Some("S".to_string()));
    let resumed = wire_of(outage, |spec| spec.resume = Some("R".to_string()));
    let both = wire_of(outage, |spec| {
        spec.resume = Some("R".to_string());
        spec.session_id = Some("S".to_string());
    });

    let expected = |wire| {
        context_of(wire, &claude)
            .expect("it reads")
            .expected_session
    };

    assert_eq!(expected(&set).as_deref(), Some("S"));
    assert_eq!(expected(&resumed).as_deref(), Some("R"));
    assert_eq!(expected(&both).as_deref(), Some("R"));
    assert_eq!(expected(&wire(outage)), None);
}

/// An engine that names its own sessions is held to none: the first id it answers is bound.
#[test]
fn an_engine_that_names_its_own_session_is_held_to_no_id() {
    let outage = runner_core::Outage::default();
    let set = wire_of(outage, |spec| spec.session_id = Some("S".to_string()));
    let context = context_of(&set, &engine_opencode::Opencode::new()).expect("it reads");
    assert_eq!(context.expected_session, None);
}
