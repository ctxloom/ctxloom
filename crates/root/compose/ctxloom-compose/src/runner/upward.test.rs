//! What the runner sends up while the daemon cannot take its facts: a failed `Record` holds its
//! fact and those after it, orders' answers still go up, and once the engine has ended the
//! held facts get a bounded number of resends. The transport is injected and the clock is
//! tokio's paused one, so nothing waits.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

use angzarr_embedded::v1::Uuid;
use daemon_api_client::Backoff;
use daemon_proto::runner::{attach_request, RecordRequest, RecordResponse};
use runner_core::{Applied, Fact};
use runs_application::Identity;
use tokio::sync::mpsc;
use tonic::Status;

use super::{carry, RESENDS_AFTER_END};
use crate::runner::machine::Upward;

type Answer = Result<RecordResponse, Status>;

fn uuid(text: &str) -> Uuid {
    Uuid {
        value: uuid::Uuid::parse_str(text)
            .unwrap()
            .as_bytes()
            .to_vec()
            .into(),
    }
}

fn who() -> Identity {
    Identity {
        run: uuid("0b6c2f1e-6b0d-5a43-9e0f-2d1f4c3b2a10"),
        session: uuid("7f3e9d2c-1a4b-4c5d-8e6f-0a1b2c3d4e5f"),
        incarnation: 1,
        harp: "brisk-copper-moth".to_string(),
        depth: 1,
    }
}

fn bound(native_id: &str) -> Fact {
    Fact::EngineSessionBound {
        native_id: native_id.to_string(),
    }
}

/// The key `native_id`'s bind is recorded under.
fn key_of(native_id: &str) -> String {
    let written = runner_core::written(&bound(native_id), None);
    crate::runner::record_of(&written[0], &who()).fact_id
}

/// A daemon that answers the calls it is made from `answers` in turn, then every one with
/// `after`, and keeps the keys it was called with.
struct Daemon {
    answers: RefCell<VecDeque<Answer>>,
    after: fn() -> Answer,
    calls: RefCell<Vec<String>>,
}

impl Daemon {
    fn new(answers: Vec<Answer>, after: fn() -> Answer) -> Daemon {
        Daemon {
            answers: RefCell::new(answers.into()),
            after,
            calls: RefCell::new(Vec::new()),
        }
    }

    fn record(&self, request: RecordRequest) -> std::future::Ready<Answer> {
        self.calls.borrow_mut().push(request.fact_id);
        let answer = self
            .answers
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(self.after);
        std::future::ready(answer)
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

fn ok() -> Answer {
    Ok(RecordResponse::default())
}

fn down() -> Answer {
    Err(Status::unavailable("daemon is restarting"))
}

fn backoff() -> Backoff {
    Backoff::new(Duration::from_millis(1), Duration::from_millis(4))
}

fn said_into(said: &RefCell<Vec<String>>) -> impl Fn(String) + '_ {
    |line| said.borrow_mut().push(line)
}

/// While a fact is held, an answer to an order still goes up, and a fact that arrives is not
/// sent before the held one; once the daemon takes them they are recorded in the order they
/// happened.
#[tokio::test(start_paused = true)]
async fn test_a_held_fact_does_not_stop_answers_and_keeps_later_facts_behind_it() {
    let (to_up, from_machine) = mpsc::unbounded_channel();
    let (control, mut answers) = mpsc::channel::<daemon_proto::runner::AttachRequest>(8);
    let daemon = Daemon::new(vec![down(), down()], ok);
    let said = RefCell::new(Vec::new());
    to_up.send(Upward::Fact(bound("a"))).unwrap();
    to_up.send(Upward::Fact(bound("b"))).unwrap();
    to_up
        .send(Upward::Applied {
            number: 7,
            applied: Applied::Done,
        })
        .unwrap();
    let driver = async {
        let applied = answers.recv().await.unwrap();
        assert!(matches!(
            applied.kind,
            Some(attach_request::Kind::Applied(ref a)) if a.number == 7
        ));
        assert_eq!(
            daemon.calls(),
            [key_of("a"), key_of("a")],
            "b waits behind a while a is held, and the answer went up meanwhile"
        );
        tokio::time::sleep(Duration::from_secs(3600)).await;
        assert_eq!(
            daemon.calls(),
            [key_of("a"), key_of("a"), key_of("a"), key_of("b")],
            "a is recorded after the failures, then b"
        );
        to_up.send(Upward::Ended).unwrap();
    };
    let who = who();
    tokio::join!(
        carry(
            |r| daemon.record(r),
            backoff(),
            (&who, None),
            control,
            from_machine,
            said_into(&said)
        ),
        driver
    );
    assert!(
        said.borrow().is_empty(),
        "nothing was lost: {:?}",
        said.borrow()
    );
}

/// A daemon that never takes the held fact gets the bounded resends after the engine ends, and
/// then the loss is said with how many facts it covers.
#[tokio::test(start_paused = true)]
async fn test_held_facts_get_a_bounded_number_of_resends_after_the_engine_ends() {
    let (to_up, from_machine) = mpsc::unbounded_channel();
    let (control, _answers) = mpsc::channel(8);
    let daemon = Daemon::new(vec![], down);
    let said = RefCell::new(Vec::new());
    to_up.send(Upward::Fact(bound("a"))).unwrap();
    to_up.send(Upward::Ended).unwrap();
    let who = who();
    carry(
        |r| daemon.record(r),
        backoff(),
        (&who, None),
        control,
        from_machine,
        said_into(&said),
    )
    .await;
    assert_eq!(
        daemon.calls().len(),
        1 + RESENDS_AFTER_END as usize,
        "the send when it arrived, then the bounded resends"
    );
    let said = said.borrow();
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with("1 facts not recorded"), "{said:?}");
}

/// A daemon that comes back within the resends after the engine ends records the held fact,
/// and nothing is said lost.
#[tokio::test(start_paused = true)]
async fn test_a_fact_held_when_the_engine_ends_is_recorded_when_the_daemon_returns() {
    let (to_up, from_machine) = mpsc::unbounded_channel();
    let (control, _answers) = mpsc::channel(8);
    let daemon = Daemon::new(vec![down(), down(), down()], ok);
    let said = RefCell::new(Vec::new());
    to_up.send(Upward::Fact(bound("a"))).unwrap();
    to_up.send(Upward::Ended).unwrap();
    let who = who();
    carry(
        |r| daemon.record(r),
        backoff(),
        (&who, None),
        control,
        from_machine,
        said_into(&said),
    )
    .await;
    assert_eq!(daemon.calls(), vec![key_of("a"); 4]);
    assert!(said.borrow().is_empty(), "{:?}", said.borrow());
}
