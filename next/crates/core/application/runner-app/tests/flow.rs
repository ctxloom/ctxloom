//! The reactors over a run on a real App and a real SQLite file, with a body that the test scripts: that each starts work and
//! returns, that handing over is on record before the agent is given anything, that a second try gives nothing, and that what
//! an agent refuses comes back as a fact and never fails the stream.
//!
//! Each test runs on several threads: the body's own calls block a thread (a condition variable waits for what a thread of the body
//! does) while the work that its calls wait for needs the runtime. On one thread a test passed only when that work was done
//! before the test blocked, and failed under load.
//!
//! Rules: RUN-FEED (a hand-over is recorded and then given, once), RUN-STOP, RUN-LIFE-001.

mod support;

use runner_app::{tried_until_recorded, RunFacts};
use support::{command, names, open, root, text, Rig, LIMIT};
use test_dir::TestDir;
use words::domain::{Ending, Way};
use worker_ports::{MaybeGiven, NotGiven, NotTaken, Process, RunRecord as _, Seen};

fn conversation() -> Seen {
    Seen::AgentStarted {
        conversation: "c1".into(),
        process: Process {
            pid: 7,
            started: "t".into(),
            place: String::new(),
        },
    }
}

async fn ready(rig: &Rig) {
    rig.facts.tell(conversation()).await.expect("recorded");
    rig.quiet().await;
}

/// The run begins, and the agent is started, with what the run was launched with, once.
#[tokio::test(flavor = "multi_thread")]
async fn the_run_that_begins_has_its_agent_started_with_what_it_was_launched_with() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![]).await;
    rig.quiet().await;
    rig.body
        .wait("the start", |b| !b.started.lock().unwrap().is_empty());
    let started = rig.body.started.lock().unwrap().clone();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].role.program, "claude");
    assert_eq!(started[0].guidance, "be kind");
    assert_eq!(started[0].directory, std::path::PathBuf::from("/work"));
    assert_eq!(started[0].resume, None);
}

/// A process that did not begin the run starts nothing in it, whatever the record holds: the agent of a run that was begun by
/// a runner that died is never started by another.
#[tokio::test(flavor = "multi_thread")]
async fn a_process_that_did_not_begin_the_run_starts_nothing() {
    let dir = TestDir::new("runner-app");
    let file = dir.path().join("run.db");
    let first = open(&file, false).await;
    first.begin(vec![]).await;
    first.app.shutdown(LIMIT).await;
    drop(first);
    let second = open(&file, true).await;
    second.quiet().await;
    assert!(second.body.started.lock().unwrap().is_empty());
    assert_eq!(second.names().await, ["RunBegun"]);
}

/// The agent is given a text only after the run recorded that it is handed over, and once.
#[tokio::test(flavor = "multi_thread")]
async fn a_text_is_given_to_the_agent_after_it_is_on_record_as_handed_over_and_once() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    // The body looks at the record the moment it is given the text.
    let app = std::sync::Arc::clone(&rig.app);
    let runtime = tokio::runtime::Handle::current();
    let seen_at_hand_over = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let note = std::sync::Arc::clone(&seen_at_hand_over);
    rig.body.on_hand_over(move |_| {
        *note.lock().unwrap() = names(&runtime.block_on(support::events(&app)));
    });
    rig.begin(vec![text("m1", Way::Wake)]).await;
    ready(&rig).await;
    rig.body
        .wait("the hand-over", |b| !b.handed.lock().unwrap().is_empty());
    assert!(seen_at_hand_over
        .lock()
        .unwrap()
        .contains(&"MessageHandedOver"));
    let handed = rig.body.handed.lock().unwrap().clone();
    assert_eq!(handed.len(), 1);
    assert_eq!(handed[0].message.to_string(), "m1");
    assert_eq!(
        handed[0].text,
        r#"<message id="m1" from="alice" way="wake">words of m1</message>"#
    );
    assert!(!handed[0].retry);
}

/// A message that is posted later is given when its turn comes, and in the way it was handed over.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_posted_to_a_ready_agent_is_given_in_its_way() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![]).await;
    ready(&rig).await;
    rig.client()
        .post_message(root())
        .text(text("m2", Way::Steer))
        .send(command(2), LIMIT)
        .await
        .expect("posted");
    rig.quiet().await;
    rig.body
        .wait("the hand-over", |b| !b.handed.lock().unwrap().is_empty());
    let handed = rig.body.handed.lock().unwrap().clone();
    assert_eq!(handed[0].message.to_string(), "m2");
    assert_eq!(handed[0].way, worker_ports::Way::Steer);
}

/// RUN-FEED-004: what one decision hands over is known to the body, all of it, before any of it is handed over: the agent can end its
/// turn for the first before the events of the others are looked at, and the turn that ends must go on for them.
#[tokio::test(flavor = "multi_thread")]
async fn the_body_knows_of_everything_one_decision_hands_over_before_it_is_handed_the_first() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![
        text("five", Way::Interrupt),
        text("four", Way::Urgent),
        text("three", Way::Steer),
    ])
    .await;
    ready(&rig).await;
    rig.body
        .wait("three hand-overs", |b| b.handed.lock().unwrap().len() >= 3);
    let at = rig.body.decided_at_hand_over.lock().unwrap().clone();
    assert_eq!(
        at[0],
        ["five", "four", "three"],
        "told before the first hand-over: {at:?}"
    );
}

/// The same hand-over offered a second time gives nothing: angzarr offers an event again after a crash or a slow call.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_try_of_a_hand_over_gives_nothing() {
    use run::domain::MessageHandedOver;
    use runner_app::default_feeder::DefaultFeeder;
    use runner_app::domain::{Feeder as _, PolicyContext, ReactorContext, Verdict};
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![text("m1", Way::Wake)]).await;
    ready(&rig).await;
    rig.body
        .wait("the hand-over", |b| !b.handed.lock().unwrap().is_empty());
    let feeder = DefaultFeeder {
        handling: std::sync::Arc::clone(&rig.handling),
    };
    let event = MessageHandedOver {
        message: "m1".into(),
        way: Way::Wake,
        following: Vec::new(),
    };
    let ctx = ReactorContext::new(
        PolicyContext::new(
            angzarr_embedded::v1::EventRef::default(),
            angzarr_embedded::v1::Uuid::from_bytes([1; 16]),
            angzarr_embedded::Timestamp::UNIX_EPOCH,
        ),
        angzarr_embedded::v1::Uuid::from_bytes([2; 16]),
    );
    let verdict = feeder
        .message_handed_over_verdict(&event, &ctx)
        .await
        .expect("a verdict");
    assert!(
        matches!(verdict, Verdict::Skip(_)),
        "the second try is skipped"
    );
    assert_eq!(rig.body.handed.lock().unwrap().len(), 1);
}

/// What the agent refuses is a fact and not a failure: the stream goes on, and the next hand-over is given.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_that_refuses_a_text_does_not_fail_the_stream() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.body
        .answering(Err(NotGiven::NotTaken(NotTaken::new("the agent is busy"))));
    rig.begin(vec![text("m1", Way::Wake)]).await;
    ready(&rig).await;
    rig.body
        .wait("the first try", |b| !b.handed.lock().unwrap().is_empty());
    // The record is told the refusal, from the thread of the body: the start of the agent was told first, the refusal second.
    rig.facts
        .told()
        .wait_for(|n| *n >= 2)
        .await
        .expect("the refusal is told");
    rig.quiet().await;
    rig.client()
        .post_message(root())
        .text(text("m2", Way::Steer))
        .send(command(3), LIMIT)
        .await
        .expect("posted");
    rig.quiet().await;
    rig.body
        .wait("the second text", |b| b.handed.lock().unwrap().len() >= 2);
    assert!(rig.names().await.contains(&"MessageRefused"));
    let ids: Vec<String> = rig
        .body
        .handed
        .lock()
        .unwrap()
        .iter()
        .map(|h| h.message.to_string())
        .collect();
    assert!(ids.contains(&"m2".to_owned()), "{ids:?}");
}

/// A message that the agent did not take is offered again when the agent next takes a prompt, and is then given: the run's second
/// hand-over of the same message is not the second try of the first one.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_was_refused_is_given_again_when_the_run_offers_it_again() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.body
        .answering(Err(NotGiven::NotTaken(NotTaken::new("the agent is busy"))));
    rig.begin(vec![text("m1", Way::Wake)]).await;
    ready(&rig).await;
    rig.body
        .wait("the first try", |b| !b.handed.lock().unwrap().is_empty());
    rig.facts
        .told()
        .wait_for(|n| *n >= 2)
        .await
        .expect("the refusal is told");
    rig.quiet().await;
    // A turn of the agent's own ends: what it refused is offered again.
    rig.facts
        .tell(Seen::TurnEnded {
            messages: vec![],
            how: worker_ports::TurnEnd::Answered,
            text: String::new(),
        })
        .await
        .expect("recorded");
    rig.quiet().await;
    rig.body
        .wait("the second try", |b| b.handed.lock().unwrap().len() >= 2);
    let ids: Vec<String> = rig
        .body
        .handed
        .lock()
        .unwrap()
        .iter()
        .map(|h| h.message.to_string())
        .collect();
    assert_eq!(ids, ["m1", "m1"]);
}

/// A message that perhaps reached the agent is recorded as such and not given again as new.
#[tokio::test(flavor = "multi_thread")]
async fn a_text_that_may_have_been_given_is_recorded_so_and_not_given_again() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.body.answering(Err(NotGiven::MaybeGiven(MaybeGiven::new(
        "the write began and failed",
    ))));
    rig.begin(vec![text("m1", Way::Wake)]).await;
    ready(&rig).await;
    rig.body
        .wait("the try", |b| !b.handed.lock().unwrap().is_empty());
    rig.facts.told().wait_for(|n| *n >= 2).await.expect("told");
    rig.quiet().await;
    assert!(rig.names().await.contains(&"MessageMaybeGiven"));
    assert_eq!(rig.body.handed.lock().unwrap().len(), 1);
}

/// A stop ends the agent once, and the run records it as a stop whatever the program did.
// A runtime of several threads: the test waits on a condition variable (`wait`) while the body, on a thread of its own, tells the exit
// back through this runtime. On one thread the wait blocks the very thread that the telling needs, whenever the body is late.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_the_agent_once_and_the_run_is_over_as_stopped() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![]).await;
    ready(&rig).await;
    let facts = std::sync::Arc::clone(&rig.facts);
    let runtime = tokio::runtime::Handle::current();
    rig.body.on_stop(move || {
        // The body tells the exit it saw, from its own thread, as the real one does.
        let _ = runtime.block_on(facts.tell(Seen::AgentExited {
            code: None,
            signal: Some(15),
            detail: String::new(),
        }));
    });
    rig.client()
        .stop_run(root())
        .send(command(9), LIMIT)
        .await
        .expect("stopped");
    rig.quiet().await;
    rig.body.wait("the stop", |b| {
        b.stops.load(std::sync::atomic::Ordering::SeqCst) == 1
    });
    rig.quiet().await;
    let events = rig.recorded().await;
    let over = events.iter().find_map(|e| match e {
        run::domain::RunEvent::RunOver(o) => Some(o.clone()),
        _ => None,
    });
    assert_eq!(over.expect("over").ending, Ending::Stopped);
    // Asking again records nothing and ends nothing.
    rig.client()
        .stop_run(root())
        .send(command(10), LIMIT)
        .await
        .expect("stopped again");
    rig.quiet().await;
    assert_eq!(rig.body.stops.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// A closed terminal hangs up the runner and its agent alike (review 6, the race): once the hang-up is seen, an exit that comes is
/// the stop's, also when the exit is told before the stop is recorded.
#[tokio::test(flavor = "multi_thread")]
async fn an_exit_told_after_the_hang_up_was_seen_is_a_stop_even_before_the_stop_is_recorded() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![]).await;
    ready(&rig).await;
    rig.facts.hung_up();
    rig.facts
        .tell(Seen::AgentExited {
            code: None,
            signal: Some(1),
            detail: "hung up".into(),
        })
        .await
        .expect("recorded");
    let events = rig.recorded().await;
    let over = events.iter().find_map(|e| match e {
        run::domain::RunEvent::RunOver(o) => Some(o.clone()),
        _ => None,
    });
    assert_eq!(over.expect("over").ending, Ending::Stopped);
}

/// The other order: an exit that was seen and told before the hang-up is the agent's own, and stands. The stop that follows finds
/// the run over and records nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_exit_seen_before_the_hang_up_stands_and_the_stop_after_it_records_nothing() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![]).await;
    ready(&rig).await;
    rig.facts
        .tell(Seen::AgentExited {
            code: Some(3),
            signal: None,
            detail: String::new(),
        })
        .await
        .expect("recorded");
    rig.facts.hung_up();
    rig.client()
        .stop_run(root())
        .send(command(11), LIMIT)
        .await
        .expect("stopped");
    let events = rig.recorded().await;
    let overs: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            run::domain::RunEvent::RunOver(o) => Some(o.ending),
            _ => None,
        })
        .collect();
    assert_eq!(overs, [Ending::Exited]);
    assert!(!rig.names().await.contains(&"StopAsked"));
}

/// A write that the record refuses once (a full disk for a moment, a timeout) is tried again until it is recorded: an idle agent
/// that is not given a message because one write failed would wait for ever, since no next report comes. A run that is over ends
/// the trying.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_that_is_refused_is_tried_until_it_is_recorded_or_the_run_is_over() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let tries = AtomicUsize::new(0);
    tried_until_recorded(
        || {
            let n = tries.fetch_add(1, Ordering::SeqCst);
            async move {
                if n < 2 {
                    Err(worker_ports::RecordError::new("the disk is full"))
                } else {
                    Ok(())
                }
            }
        },
        || false,
        std::time::Duration::from_millis(1),
    )
    .await;
    assert_eq!(
        tries.load(Ordering::SeqCst),
        3,
        "refused twice, then recorded"
    );

    let (tries, over) = (AtomicUsize::new(0), AtomicBool::new(false));
    tried_until_recorded(
        || {
            tries.fetch_add(1, Ordering::SeqCst);
            over.store(true, Ordering::SeqCst);
            async { Err(worker_ports::RecordError::new("the store is gone")) }
        },
        || over.load(Ordering::SeqCst),
        std::time::Duration::from_millis(1),
    )
    .await;
    assert_eq!(
        tries.load(Ordering::SeqCst),
        1,
        "no more tries once the run is over"
    );
}

/// The end that the record refused is told again under the same id, and records once.
#[tokio::test(flavor = "multi_thread")]
async fn an_end_told_twice_is_recorded_once() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![]).await;
    ready(&rig).await;
    let exit = || Seen::AgentExited {
        code: Some(0),
        signal: None,
        detail: String::new(),
    };
    rig.facts.tell(exit()).await.expect("recorded");
    rig.facts.tell(exit()).await.expect("recorded again");
    let overs = rig
        .names()
        .await
        .into_iter()
        .filter(|n| *n == "RunOver")
        .count();
    assert_eq!(overs, 1);
    let _ = std::marker::PhantomData::<RunFacts>;
}

/// A program that waits out its limit stays in its run: the limit is recorded once for each time, and nothing ends.
#[tokio::test]
async fn a_limit_that_is_waited_out_is_recorded_and_ends_nothing() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![]).await;
    ready(&rig).await;
    let limit = |at: u64| Seen::LimitReached {
        until: Some(worker_ports::At::from_unix(std::time::Duration::from_secs(
            at,
        ))),
        waits_by_itself: true,
    };
    rig.facts.tell(limit(900)).await.expect("recorded");
    rig.facts.tell(limit(900)).await.expect("told twice");
    rig.quiet().await;
    let names = rig.names().await;
    assert_eq!(names.iter().filter(|n| **n == "LimitWaiting").count(), 1);
    assert!(!names.contains(&"RunOver"), "{names:?}");
}

/// A limit that the program does not wait out is told twice (the stream's notice names the time, the turn's end none): the end
/// of the run carries the time that was named, in the words that the worker reads it by.
#[tokio::test]
async fn a_limit_told_twice_ends_the_run_with_the_time_that_was_named() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![]).await;
    ready(&rig).await;
    let told = |until: Option<u64>| Seen::LimitReached {
        until: until.map(|at| worker_ports::At::from_unix(std::time::Duration::from_secs(at))),
        waits_by_itself: false,
    };
    rig.facts.tell(told(Some(900))).await.expect("noted");
    rig.facts.tell(told(None)).await.expect("noted again");
    rig.facts
        .tell(Seen::AgentExited {
            code: Some(0),
            signal: None,
            detail: "input ended".into(),
        })
        .await
        .expect("recorded");
    rig.quiet().await;
    let over = rig
        .recorded()
        .await
        .into_iter()
        .find_map(|e| match e {
            run::domain::RunEvent::RunOver(o) => Some(o),
            _ => None,
        })
        .expect("the run is over");
    assert_eq!(over.ending, Ending::Limit);
    assert!(
        over.detail.starts_with("limit-until:900 "),
        "{}",
        over.detail
    );
}

fn retried(id: &str) -> words::domain::Text {
    words::domain::Text {
        retry: true,
        ..text(id, Way::Wake)
    }
}

/// The agent holds the cut turn's messages and goes on with it: it is started to go on, given nothing for them, and given what is
/// new when that turn has ended, once.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_that_goes_on_with_a_cut_turn_is_not_given_what_it_holds() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin_taking(
        vec![retried("m1"), retried("m2"), text("m3", Way::Wake)],
        &["m1", "m2"],
        false,
    )
    .await;
    rig.quiet().await;
    rig.body
        .wait("the start", |b| !b.started.lock().unwrap().is_empty());
    let order = rig.body.started.lock().unwrap()[0].clone();
    assert_eq!(
        order
            .continues
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["m1", "m2"]
    );
    assert_eq!(
        order.resume.as_ref().map(ToString::to_string).as_deref(),
        Some("c0")
    );
    ready(&rig).await;
    assert!(
        rig.body.handed.lock().unwrap().is_empty(),
        "nothing is given while the turn that goes on runs: {:?}",
        rig.body.handed.lock().unwrap()
    );
    // The turn that went on has ended: now the new message goes, and only it.
    rig.facts
        .tell(Seen::TurnEnded {
            messages: vec!["m1".into(), "m2".into()],
            how: worker_ports::TurnEnd::Answered,
            text: "done".into(),
        })
        .await
        .expect("recorded");
    rig.quiet().await;
    rig.body
        .wait("the hand-over", |b| !b.handed.lock().unwrap().is_empty());
    let handed = rig.body.handed.lock().unwrap().clone();
    assert_eq!(
        handed
            .iter()
            .map(|h| h.message.to_string())
            .collect::<Vec<_>>(),
        ["m3"]
    );
}

/// The conversation shows the cut turn over: the messages it holds are answered, the agent is started to go on with nothing, and
/// what is new is given as soon as it is up.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_whose_cut_turn_is_over_is_given_only_what_is_new() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin_taking(vec![retried("m1"), text("m2", Way::Wake)], &["m1"], true)
        .await;
    rig.quiet().await;
    rig.body
        .wait("the start", |b| !b.started.lock().unwrap().is_empty());
    ready(&rig).await;
    rig.body
        .wait("the hand-over", |b| !b.handed.lock().unwrap().is_empty());
    let handed = rig.body.handed.lock().unwrap().clone();
    assert_eq!(
        handed
            .iter()
            .map(|h| h.message.to_string())
            .collect::<Vec<_>>(),
        ["m2"]
    );
    assert!(!handed[0].retry);
}

/// The store serves the daemon's commands before the run is begun. A stop that was recorded first is not lost and starts nothing: the
/// run that is begun after it starts no agent, and is over as stopped.
#[tokio::test]
async fn a_stop_recorded_before_the_begin_starts_no_agent_and_ends_the_run_as_stopped() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.client()
        .stop_run(root())
        .send(command(9), LIMIT)
        .await
        .expect("recorded");
    rig.quiet().await;
    rig.begin(vec![text("m1", Way::Wake)]).await;
    rig.quiet().await;
    assert!(
        rig.body.started.lock().unwrap().is_empty(),
        "an agent was started for a run that was stopped"
    );
    assert_eq!(
        rig.body.stops.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "there was no agent to end"
    );
    let events = rig.recorded().await;
    assert_eq!(names(&events), ["StopAsked", "RunBegun", "RunOver"]);
    let over = events.iter().find_map(|e| match e {
        run::domain::RunEvent::RunOver(o) => Some(o.clone()),
        _ => None,
    });
    assert_eq!(over.expect("over").ending, Ending::Stopped);
}

/// A message that is posted before the run is begun is kept (its text is the feeder's), and the agent that is started is given it
/// once, though the order of the begin holds it too.
#[tokio::test]
async fn a_message_posted_before_the_begin_is_given_to_the_agent_once() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.client()
        .post_message(root())
        .text(text("m1", Way::Wake))
        .send(command(8), LIMIT)
        .await
        .expect("recorded");
    rig.quiet().await;
    rig.begin(vec![text("m1", Way::Wake)]).await;
    rig.quiet().await;
    rig.body
        .wait("the start", |b| !b.started.lock().unwrap().is_empty());
    ready(&rig).await;
    rig.body
        .wait("the hand-over", |b| !b.handed.lock().unwrap().is_empty());
    rig.quiet().await;
    let handed = rig.body.handed.lock().unwrap().clone();
    assert_eq!(handed.len(), 1, "{handed:?}");
}

/// A stop that acts first: the agent is ended whether or not the stop could be recorded, and its exit is the stop's. Nothing that was
/// recorded is left to tell the worker by another way.
#[tokio::test(flavor = "multi_thread")]
async fn an_exit_after_a_stop_was_acted_on_is_a_stop_though_it_was_never_recorded() {
    let dir = TestDir::new("runner-app");
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![]).await;
    ready(&rig).await;
    rig.facts.stop_asked();
    rig.facts
        .tell(Seen::AgentExited {
            code: None,
            signal: Some(15),
            detail: "ended".into(),
        })
        .await
        .expect("recorded");
    let over = rig.recorded().await.into_iter().find_map(|e| match e {
        run::domain::RunEvent::RunOver(o) => Some(o),
        _ => None,
    });
    assert_eq!(over.expect("over").ending, Ending::Stopped);
    assert_eq!(rig.facts.unrecorded_end(), None, "it was recorded");
}
