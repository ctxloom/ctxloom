//! A hook's one call reaches its daemon trusting the discovery file first
//! (the lean hook RPC), and probes only once that daemon is unreachable.

use std::sync::Arc;
use std::time::{Duration, Instant};

use daemon_ports::Daemons;

use crate::hook_library::HookDaemons;
use crate::hook_messages::{deliveries_asked, printed_waits};

// Its first reach is the discovery file's daemon, unprobed; a second (the
// first answered unreachable) probes, and a daemon that is not live, with
// none to be started, is not reached.
#[test]
fn test_a_hooks_first_reach_trusts_the_discovery_file_and_a_second_probes() {
    let world = crate::fixtures::World::new("hook-trusting");
    let wiring = world.wiring();
    let home = wiring.home().display().to_string();
    crate::daemon::publish_for_test(
        &wiring,
        &run_ports::Discovery {
            stamp: "v0.1.0-abc1234".to_string(),
            pid: 7,
            endpoint: "https://127.0.0.1:1".to_string(),
            cert: run_ports::PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
            bearer: run_ports::Token::from_bytes([7; 32]),
            home,
        },
    );
    let daemons = HookDaemons::trusting(
        Arc::clone(wiring.env()),
        "v1.2.3-abc",
        Instant::now() + Duration::from_secs(2),
        false,
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        assert!(daemons.reach().await.is_ok(), "trusted, unprobed");
        assert!(daemons.reach().await.is_err(), "probed: not live");
    });
}

// Owner ruling 2026-12-05, R4: a hook whose session holds a printed delivery
// for want of a daemon asks for no messages (the daemon's record is behind,
// so it would offer what was printed again); another session's, or another
// kind of held record, does not stop it.
#[test]
fn a_printed_delivery_held_stops_a_hook_asking_for_messages() {
    let world = crate::fixtures::World::new("hook-printed-held");
    let wiring = world.wiring();
    let spool = fact_spool::Spool::at_home(wiring.fs(), wiring.home());
    let me = sessions::SessionName::parse("projects/p/sessions/brisk-copper-moth").unwrap();
    let other = sessions::SessionName::parse("projects/p/sessions/calm-quiet-heron").unwrap();
    assert!(!printed_waits(&spool, &me), "nothing held");
    let command = |session: &sessions::SessionName, key: String| run_ports::HeldCommand {
        offer: None,
        stamp: "v0.2.0-abcdef0".to_string(),
        session: session.to_string(),
        key,
        held_at: None,
        body: run_ports::HeldBody::Request {
            type_url: "type.googleapis.com/x".to_string(),
            value: Vec::new(),
        },
    };
    run_ports::HeldFacts::hold_command(
        &spool,
        &me.id(),
        command(&me, format!("retitle:{}:c1", me.uid())),
    )
    .unwrap();
    assert!(!printed_waits(&spool, &me), "another kind of record");
    run_ports::HeldFacts::hold_command(
        &spool,
        &me.id(),
        command(&me, format!("deliver:{}::m1", me.uid())),
    )
    .unwrap();
    assert!(printed_waits(&spool, &me));
    assert!(!printed_waits(&spool, &other), "another session's hold");
    assert_eq!(deliveries_asked(true, &["inform"]), &[] as &[&str]);
    assert_eq!(deliveries_asked(false, &["inform"]), &["inform"]);
}
