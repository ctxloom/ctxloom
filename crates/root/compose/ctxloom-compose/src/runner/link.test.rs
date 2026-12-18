//! When an attach to the daemon is made: a run client's with the welcome alone, a hosted
//! runner's once it has its launch context too.

use daemon_proto::runner::{attach_response, LaunchContext, Welcome};

use tonic::service::Interceptor as _;

use super::{
    feed_in_order, first_hello, granted, hello_with_outage, keep_attached, offering, settled,
    withdrawn, Awaiting, Offering, Settled, Unlinked,
};
use crate::runner::machine::{Input, Order};

fn welcome() -> Option<attach_response::Kind> {
    Some(attach_response::Kind::Welcome(Welcome {
        resume_after: 0,
        attach_key: "key".to_string(),
    }))
}

/// A terminal run's client is attached by the welcome: the daemon spawned no runner for the run,
/// so it offers no launch context, and waiting for one never ends.
#[test]
fn test_a_run_client_is_attached_by_the_welcome_alone() {
    let mut key = None;
    let made = settled(welcome(), &mut key, Awaiting::Welcome).unwrap();
    assert_eq!(made, Settled::Made(None));
    assert_eq!(key.as_deref(), Some("key"));
}

/// A hosted child's runner is attached by its launch context, after the welcome that gave it its
/// key; a launch context with no welcome before it is no link.
#[test]
fn test_a_hosted_runner_is_attached_by_its_launch_context_after_the_welcome() {
    let mut key = None;
    assert_eq!(
        settled(welcome(), &mut key, Awaiting::LaunchContext).unwrap(),
        Settled::Waiting
    );
    let context = Some(attach_response::Kind::LaunchContext(
        LaunchContext::default(),
    ));
    assert!(matches!(
        settled(context.clone(), &mut key, Awaiting::LaunchContext).unwrap(),
        Settled::Made(Some(_))
    ));
    assert!(matches!(
        settled(context, &mut None, Awaiting::LaunchContext),
        Err(Unlinked::NoWelcome)
    ));
}

/// A dismissal ends the attach for either kind, and anything else is waited through.
#[test]
fn test_a_dismissal_ends_an_attach_and_other_orders_are_waited_through() {
    let away = Some(attach_response::Kind::Dismiss(
        daemon_proto::runner::Dismiss { why: 3 },
    ));
    assert_eq!(
        settled(away, &mut None, Awaiting::Welcome).unwrap(),
        Settled::Away(3)
    );
    assert_eq!(
        settled(None, &mut None, Awaiting::Welcome).unwrap(),
        Settled::Waiting
    );
}

/// Every call of the runner protocol carries the packages its client offers, in the
/// `ctxloom-api` header the daemon judges (the runner offer: its own family and those it speaks).
#[test]
fn test_each_runner_call_carries_the_offer_in_the_api_header() {
    let offer = daemon_api_contract::runner_offer();
    let mut interceptor = Offering(offer.text().parse().unwrap());
    let request = interceptor.call(tonic::Request::new(())).unwrap();
    assert_eq!(
        request
            .metadata()
            .get(daemon_proto::API_METADATA)
            .and_then(|value| value.to_str().ok()),
        Some(offer.text().as_str())
    );
}

/// A channel offers what it is given, and an offer that is no header text makes none.
#[tokio::test]
async fn test_a_channel_is_made_only_of_an_offer_that_is_header_text() {
    let lazy = || tonic::transport::Endpoint::from_static("http://127.0.0.1:1").connect_lazy();
    assert!(offering(lazy(), &daemon_api_contract::runner_offer()).is_some());
    assert!(offering(
        lazy(),
        &daemon_proto::Packages::of(["bad\npackage".to_string()])
    )
    .is_none());
}

/// The runner's first attach is attach number one, so the daemon keys the grant of its outage
/// warning by it: a runner that counted none would be granted nothing.
#[test]
fn test_the_first_hello_is_attach_number_one() {
    let hello = first_hello("session-1");
    assert_eq!(hello.attach, 1);
    assert_eq!(hello.session, "session-1");
}

/// The daemon's grant of the outage warning is read as the page it cites; no other message is.
#[test]
fn test_only_the_outage_warn_grant_is_read_as_a_grant() {
    let cited = daemon_proto::runner::Cause {
        stream: "runs/r".to_string(),
        sequence: 1,
    };
    let grant = attach_response::Kind::OutageWarnGrant(daemon_proto::runner::OutageWarnGrant {
        cause: Some(cited),
    });
    let read = granted(&grant).expect("a grant");
    assert_eq!((read.stream.as_str(), read.sequence), ("runs/r", 1));
    assert!(granted(&attach_response::Kind::Welcome(Welcome::default())).is_none());
}

/// A hello says what its runner holds of the daemon's absence, so the daemon can tell a warned
/// outage from one that warned nobody.
#[test]
fn test_a_hello_carries_the_runners_outage_state_and_attach() {
    use daemon_proto::runner::runner_state::Outage;
    for (held, expected) in [
        (runner_core::OutageState::Attached, "attached"),
        (runner_core::OutageState::Detached, "detached"),
        (runner_core::OutageState::Grace, "grace"),
    ] {
        let hello = hello_with_outage("s", 4, held);
        assert_eq!(hello.attach, 4);
        let said = match hello.state.and_then(|state| state.outage) {
            Some(Outage::Attached(_)) => "attached",
            Some(Outage::Detached(_)) => "detached",
            Some(Outage::Grace(_)) => "grace",
            None => "none",
        };
        assert_eq!(said, expected);
    }
}

/// The daemon's record that it is back is read as the page it cites; no other message is.
#[test]
fn test_only_the_outage_back_message_is_read_as_a_withdrawal_page() {
    let back = attach_response::Kind::OutageBack(daemon_proto::runner::OutageBack {
        cause: Some(daemon_proto::runner::Cause {
            stream: "runs/r".to_string(),
            sequence: 3,
        }),
    });
    let read = withdrawn(&back).expect("a withdrawal page");
    assert_eq!((read.stream.as_str(), read.sequence), ("runs/r", 3));
    assert!(withdrawn(&attach_response::Kind::Welcome(Welcome::default())).is_none());
}

/// The turns the daemon tells ready are fed one at a time, in the order told: a turn's feed does not
/// start while the turn before it is still being fed, so what a re-attach lists as owed is posted
/// in the feed's sequence order, never in the order the feeds happen to finish.
#[tokio::test]
async fn test_turns_told_ready_are_fed_one_at_a_time_in_the_order_told() {
    use std::sync::{Arc, Mutex};
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let gate = Arc::new(tokio::sync::Notify::new());
    let (ready, turns) = tokio::sync::mpsc::channel(8);
    let feeding = {
        let (log, gate) = (Arc::clone(&log), Arc::clone(&gate));
        tokio::spawn(feed_in_order(
            turns,
            move |turn: daemon_proto::runner::TurnRef| {
                let (log, gate) = (Arc::clone(&log), Arc::clone(&gate));
                async move {
                    log.lock().unwrap().push(format!("start {}", turn.turn));
                    if turn.turn == "1" {
                        gate.notified().await;
                    }
                    log.lock().unwrap().push(format!("end {}", turn.turn));
                }
            },
        ))
    };
    for turn in ["1", "2", "3"] {
        ready
            .send(daemon_proto::runner::TurnRef {
                run: "r".to_string(),
                turn: turn.to_string(),
            })
            .await
            .unwrap();
    }
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        *log.lock().unwrap(),
        ["start 1"],
        "turn 1 is still being fed: nothing after it has started"
    );
    gate.notify_one();
    drop(ready);
    feeding.await.unwrap();
    assert_eq!(
        *log.lock().unwrap(),
        ["start 1", "end 1", "start 2", "end 2", "start 3", "end 3"]
    );
}

/// The attaches `keep_attached` was given, served in turn: what each was told, and the machine's
/// inputs, in order.
fn inputs_of(machine: &std::sync::mpsc::Receiver<Input>) -> Vec<String> {
    machine
        .try_iter()
        .map(|input| match input {
            Input::Restored => "restored".to_string(),
            Input::Severed => "severed".to_string(),
            Input::Control {
                order: Order::Stop(_),
                ..
            } => "stop".to_string(),
            _ => "other".to_string(),
        })
        .collect()
}

/// A daemon that dies is the runner's outage, not its end: the runner serves its first attach
/// until the stream breaks, redials (no daemon answering, then one that does, counting its
/// attaches from two), tells its machine it is restored once, and serves the attach it made,
/// under the same machine. Time is the test's: the redial waits are the paused clock's.
#[tokio::test(start_paused = true)]
async fn test_a_runner_redials_a_dead_daemon_until_one_answers_and_is_restored_once() {
    use std::sync::{Arc, Mutex};
    let (machine, inputs) = std::sync::mpsc::channel();
    let served: Arc<Mutex<Vec<u32>>> = Arc::default();
    let dialed: Arc<Mutex<Vec<u64>>> = Arc::default();
    let (served_by, dialed_by) = (Arc::clone(&served), Arc::clone(&dialed));
    let serving = {
        let machine = machine.clone();
        move |attach: u32| {
            served_by.lock().unwrap().push(attach);
            let machine = machine.clone();
            async move {
                // A stream that ends sends the machine the loss of the link, as `orders` does;
                // the last one is the machine's end, so nothing is redialed after it.
                let _ = machine.send(Input::Severed);
                if attach == 4 {
                    std::future::pending::<()>().await;
                }
            }
        }
    };
    let dial = move |attach: u64| {
        dialed_by.lock().unwrap().push(attach);
        async move {
            match attach {
                2 => Err(Unlinked::Unreached("no daemon serves".to_string())),
                _ => Ok(attach as u32 + 1),
            }
        }
    };
    let keeping = tokio::spawn(keep_attached(
        1_u32,
        dial,
        serving,
        daemon_api_client::Backoff::new(
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(4),
        ),
        machine,
    ));
    // The paused clock moves on only when everything waits: the redial waits are its to spend.
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    keeping.abort();
    assert_eq!(*dialed.lock().unwrap(), [2, 3], "tried until one answered");
    assert_eq!(
        *served.lock().unwrap(),
        [1, 4],
        "each attach it made was served"
    );
    assert_eq!(
        inputs_of(&inputs),
        ["severed", "restored", "severed"],
        "told restored once, for the attach that was made"
    );
}

/// A runner told by the daemon it redials that its run ended while no daemon served is sent away
/// at its attach: its engine is stopped (the machine is told to), and it dials no more.
#[tokio::test(start_paused = true)]
async fn test_a_runner_whose_run_ended_while_no_daemon_served_stops_its_engine_and_redials_no_more()
{
    use std::sync::{Arc, Mutex};
    let (machine, inputs) = std::sync::mpsc::channel();
    let dialed: Arc<Mutex<u32>> = Arc::default();
    let dialed_by = Arc::clone(&dialed);
    let dial = move |_: u64| {
        *dialed_by.lock().unwrap() += 1;
        async move { Err::<u32, _>(Unlinked::Dismissed(3)) }
    };
    keep_attached(
        1_u32,
        dial,
        |_| async {},
        daemon_api_client::Backoff::new(
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(4),
        ),
        machine,
    )
    .await;
    assert_eq!(*dialed.lock().unwrap(), 1, "sent away: dialed no more");
    assert_eq!(inputs_of(&inputs), ["stop"]);
}
