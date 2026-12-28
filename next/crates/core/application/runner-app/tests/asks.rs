//! The permission asks of a run on a real App and a real SQLite file: the call that waits is told how the run ended the ask, the
//! time of the ask is the process's own and a test clock moves it, and the run decides which comes first.
//!
//! Rules: RUN-ASK-001, RUN-ASK-002.

mod support;

use std::sync::Arc;
use std::time::Duration;

use run::domain::AskEnd;
use runner_app::{Desk, Settled, Unasked};
use support::{names, open, root, text, Rig, ASK_WAIT, BACKSTOP};
use test_dir::TestDir;
use worker_ports::{Process, RunRecord as _, Seen};

const OPTIONS: [&str; 2] = ["allow-once", "deny"];

fn options() -> Vec<String> {
    OPTIONS.iter().map(|o| (*o).to_owned()).collect()
}

/// A run that began, whose agent works on a turn.
async fn working(dir: &TestDir) -> Rig {
    let rig = open(&dir.path().join("run.db"), true).await;
    rig.begin(vec![text("m1", words::domain::Way::Wake)]).await;
    rig.facts
        .tell(Seen::AgentStarted {
            conversation: "c1".into(),
            process: Process {
                pid: 7,
                started: "t".into(),
                place: String::new(),
            },
        })
        .await
        .expect("recorded");
    rig.facts
        .tell(Seen::TurnStarted {
            messages: vec!["m1".into()],
        })
        .await
        .expect("recorded");
    rig.quiet().await;
    rig
}

/// The ask of the call `call`, waiting in a task of its own.
fn asking(desk: &Arc<Desk>, call: &str) -> tokio::task::JoinHandle<Result<Settled, Unasked>> {
    let (desk, call) = (Arc::clone(desk), call.to_owned());
    tokio::spawn(async move {
        desk.ask(
            &call,
            "Bash",
            br#"{"command":"rm -rf build/"}"#.to_vec(),
            options(),
        )
        .await
    })
}

/// Until the run has recorded `event` `times` times: the record is what is waited for, never the clock.
async fn recorded(rig: &Rig, event: &str, times: usize) {
    tokio::time::timeout(BACKSTOP, async {
        loop {
            rig.quiet().await;
            let all = support::events(&rig.app).await;
            if names(&all).iter().filter(|n| **n == event).count() >= times {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the run never recorded {event}"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_waits_and_the_answer_reaches_the_call_that_waits() {
    let dir = TestDir::new("runner-app-asks");
    let rig = working(&dir).await;
    let waiting = asking(&rig.desk, "c1");
    recorded(&rig, "PermissionAsked", 1).await;
    assert!(!waiting.is_finished(), "nothing was answered yet");
    let answered = rig
        .client()
        .answer_permission(root())
        .call("c1")
        .option("allow-once")
        .send(support::command(2), support::LIMIT)
        .await
        .expect("answered");
    assert!(answered.accepted().is_some());
    let settled = tokio::time::timeout(BACKSTOP, waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        settled,
        Ok(Settled {
            how: AskEnd::Answered,
            option: "allow-once".into()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_call_again_is_the_same_ask_and_gets_the_same_answer() {
    let dir = TestDir::new("runner-app-asks");
    let rig = working(&dir).await;
    let first = asking(&rig.desk, "c1");
    recorded(&rig, "PermissionAsked", 1).await;
    let again = asking(&rig.desk, "c1");
    rig.quiet().await;
    rig.client()
        .answer_permission(root())
        .call("c1")
        .option("deny")
        .send(support::command(2), support::LIMIT)
        .await
        .expect("answered");
    let both = [first, again];
    for waiting in both {
        let settled = tokio::time::timeout(BACKSTOP, waiting)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(settled.map(|s| s.option), Ok("deny".to_owned()));
    }
    let all = names(&support::events(&rig.app).await);
    assert_eq!(all.iter().filter(|n| **n == "PermissionAsked").count(), 1);
    assert_eq!(all.iter().filter(|n| **n == "PermissionEnded").count(), 1);
    // And once it has ended, the same call asked again hears the same end at once.
    let late = asking(&rig.desk, "c1");
    let settled = tokio::time::timeout(BACKSTOP, late).await.unwrap().unwrap();
    assert_eq!(settled.map(|s| s.option), Ok("deny".to_owned()));
}

/// RUN-ASK-002: declined when its time is over, and not before; the time is the process's own, with no daemon in it.
#[tokio::test(flavor = "multi_thread")]
async fn an_ask_is_declined_when_its_time_is_over_and_not_before() {
    let dir = TestDir::new("runner-app-asks");
    let rig = working(&dir).await;
    let waiting = asking(&rig.desk, "c1");
    recorded(&rig, "PermissionAsked", 1).await;
    rig.clock.pass(ASK_WAIT - Duration::from_secs(1));
    rig.quiet().await;
    tokio::task::yield_now().await;
    assert!(
        !waiting.is_finished(),
        "just before its time, nothing is told"
    );
    assert_eq!(
        names(&support::events(&rig.app).await)
            .iter()
            .filter(|n| **n == "PermissionEnded")
            .count(),
        0
    );
    rig.clock.pass(Duration::from_secs(1));
    let settled = tokio::time::timeout(BACKSTOP, waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(settled.map(|s| s.how), Ok(AskEnd::Declined));
    // A yes that comes too late allows nothing: the run refuses it.
    let late = rig
        .client()
        .answer_permission(root())
        .call("c1")
        .option("allow-once")
        .send(support::command(2), support::LIMIT)
        .await
        .expect("the kernel answers");
    assert!(
        late.accepted().is_none(),
        "refused: the ask ended as declined"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_came_first_stands_when_the_time_is_over() {
    let dir = TestDir::new("runner-app-asks");
    let rig = working(&dir).await;
    let waiting = asking(&rig.desk, "c1");
    recorded(&rig, "PermissionAsked", 1).await;
    rig.client()
        .answer_permission(root())
        .call("c1")
        .option("allow-once")
        .send(support::command(2), support::LIMIT)
        .await
        .expect("answered");
    let settled = tokio::time::timeout(BACKSTOP, waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(settled.map(|s| s.how), Ok(AskEnd::Answered));
    rig.clock.pass(ASK_WAIT);
    rig.quiet().await;
    let all = names(&support::events(&rig.app).await);
    assert_eq!(all.iter().filter(|n| **n == "PermissionEnded").count(), 1);
}

/// RUN-ASK-001: the ask is closed with its turn, and the call that waited is told so.
#[tokio::test(flavor = "multi_thread")]
async fn an_ask_is_closed_with_its_turn() {
    let dir = TestDir::new("runner-app-asks");
    let rig = working(&dir).await;
    let waiting = asking(&rig.desk, "c1");
    recorded(&rig, "PermissionAsked", 1).await;
    rig.facts
        .tell(Seen::TurnEnded {
            messages: vec!["m1".into()],
            how: worker_ports::TurnEnd::Cut,
            text: String::new(),
        })
        .await
        .expect("recorded");
    let settled = tokio::time::timeout(BACKSTOP, waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(settled.map(|s| s.how), Ok(AskEnd::Closed));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_is_over_holds_no_ask() {
    let dir = TestDir::new("runner-app-asks");
    let rig = working(&dir).await;
    rig.facts
        .tell(Seen::AgentExited {
            code: Some(0),
            signal: None,
            detail: String::new(),
        })
        .await
        .expect("recorded");
    let settled = asking(&rig.desk, "c9").await.unwrap();
    assert_eq!(settled, Err(Unasked::RunOver));
}

/// The record cannot be written when the time is over: the call that waits is told that nobody answered all the same.
#[tokio::test(flavor = "multi_thread")]
async fn an_ask_is_declined_in_time_though_the_record_cannot_be_written() {
    let dir = TestDir::new("runner-app-asks");
    let rig = working(&dir).await;
    let waiting = asking(&rig.desk, "c1");
    recorded(&rig, "PermissionAsked", 1).await;
    // The run's record is gone: nothing can be written to it now.
    rig.app.shutdown(Duration::ZERO).await;
    rig.clock.pass(ASK_WAIT);
    let settled = tokio::time::timeout(BACKSTOP, waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(settled.map(|s| s.how), Ok(AskEnd::Declined));
}
