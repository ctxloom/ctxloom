//! A fact whose `Record` fails is held, in order, and resent under its own key until it is
//! recorded, answered a duplicate, or refused for good. The transport is injected and every
//! pass is driven by the test: nothing waits.

use std::collections::VecDeque;

use daemon_proto::runner::{RecordRequest, RecordResponse};
use tonic::{Code, Status};

use super::{Held, Pass};

/// A request told apart by the fact id it carries.
fn fact(name: &str) -> RecordRequest {
    RecordRequest {
        fact_id: name.to_string(),
        ..RecordRequest::default()
    }
}

/// A transport that answers each call from `answers` in turn (success once they run out) and
/// keeps the sessions it was called with, in order.
struct Fake {
    answers: VecDeque<Result<RecordResponse, Status>>,
    calls: Vec<String>,
}

impl Fake {
    fn answering(answers: Vec<Result<RecordResponse, Status>>) -> Fake {
        Fake {
            answers: answers.into(),
            calls: Vec::new(),
        }
    }

    async fn pass(&mut self, held: &mut Held, said: &mut Vec<String>) -> Pass {
        let calls = &mut self.calls;
        let answers = &mut self.answers;
        held.pass(
            |request| {
                calls.push(request.fact_id);
                let answer = answers
                    .pop_front()
                    .unwrap_or_else(|| Ok(RecordResponse::default()));
                async move { answer }
            },
            |line| said.push(line),
        )
        .await
    }
}

fn unavailable() -> Result<RecordResponse, Status> {
    Err(Status::unavailable("daemon is restarting"))
}

/// A fact that fails N times and then succeeds is recorded once, after the failures, and the
/// pass says it is still held until the one that records it.
#[tokio::test]
async fn test_a_fact_failing_twice_is_recorded_once_after_the_failures() {
    let mut held = Held::default();
    let mut fake = Fake::answering(vec![unavailable(), unavailable()]);
    let mut said = Vec::new();
    held.hold(fact("a"));
    assert_eq!(fake.pass(&mut held, &mut said).await, Pass::Holding);
    assert_eq!(fake.pass(&mut held, &mut said).await, Pass::Holding);
    assert_eq!(fake.pass(&mut held, &mut said).await, Pass::Empty);
    assert_eq!(fake.calls, ["a", "a", "a"]);
    assert_eq!(fake.pass(&mut held, &mut said).await, Pass::Empty);
    assert_eq!(fake.calls.len(), 3, "a recorded fact is not sent again");
}

/// A duplicate answer is the daemon saying it has the fact: a success, not held.
#[tokio::test]
async fn test_a_duplicate_answer_counts_as_recorded() {
    let mut held = Held::default();
    let duplicate = RecordResponse {
        accepted: Some(daemon_proto::runner::Accepted {
            delivery: daemon_proto::runner::WriteDelivery::Duplicate.into(),
        }),
    };
    let mut fake = Fake::answering(vec![Ok(duplicate)]);
    let mut said = Vec::new();
    held.hold(fact("a"));
    assert_eq!(fake.pass(&mut held, &mut said).await, Pass::Empty);
    assert_eq!(fake.calls, ["a"]);
}

/// A refusal that a resend cannot change is said loudly with its code and dropped, and the
/// next fact goes on.
#[tokio::test]
async fn test_a_non_retryable_refusal_is_dropped_and_logged_and_the_next_fact_proceeds() {
    let mut held = Held::default();
    let mut fake = Fake::answering(vec![Err(Status::invalid_argument("not a fact"))]);
    let mut said = Vec::new();
    held.hold(fact("a"));
    held.hold(fact("b"));
    assert_eq!(fake.pass(&mut held, &mut said).await, Pass::Empty);
    assert_eq!(fake.calls, ["a", "b"]);
    assert_eq!(said.len(), 1);
    assert!(
        said[0].contains(&format!("{:?}", Code::InvalidArgument)),
        "the refusal's code is said: {said:?}"
    );
}

/// A later fact never overtakes a held one: while the first fails, the second is not sent.
#[tokio::test]
async fn test_a_later_fact_is_not_sent_before_a_failing_earlier_one() {
    let mut held = Held::default();
    let mut fake = Fake::answering(vec![unavailable()]);
    let mut said = Vec::new();
    held.hold(fact("a"));
    held.hold(fact("b"));
    assert_eq!(fake.pass(&mut held, &mut said).await, Pass::Holding);
    assert_eq!(fake.calls, ["a"], "b waits behind a");
    assert_eq!(fake.pass(&mut held, &mut said).await, Pass::Empty);
    assert_eq!(fake.calls, ["a", "a", "b"]);
}

/// A handler's own failure arrives as `Internal` or `Unknown`: a resend repeats it, so each is
/// dropped loudly rather than held, and the fact after it goes on.
#[tokio::test]
async fn test_a_handler_failure_is_dropped_loudly_not_held() {
    let mut held = Held::default();
    let mut fake = Fake::answering(vec![
        Err(Status::internal("handler error")),
        Err(Status::unknown("handler error")),
    ]);
    let mut said = Vec::new();
    held.hold(fact("a"));
    held.hold(fact("b"));
    held.hold(fact("c"));
    assert_eq!(fake.pass(&mut held, &mut said).await, Pass::Empty);
    assert_eq!(fake.calls, ["a", "b", "c"]);
    assert_eq!(said.len(), 2);
}
