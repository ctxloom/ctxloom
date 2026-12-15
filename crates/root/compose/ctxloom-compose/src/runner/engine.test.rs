//! The outage warning reaches the engine only under a grant the daemon
//! recorded (rule 6).

use std::sync::Mutex;

use agent_feed_port::{
    AgentFeed, ChildMessage, Clearing, FeedError, MessageDelivery, Queued, Queueing, Recorded,
    Unsent,
};
use runner_core::{Cause, Delivery, Message};

use agent_feed_port::Gate;

use super::steer_under_grant;

#[derive(Default)]
struct Recording(Mutex<Vec<(String, MessageDelivery, u64)>>);

impl AgentFeed for Recording {
    fn send(
        &self,
        _: Recorded,
        queueing: &Queueing,
        message: ChildMessage,
        delivery: MessageDelivery,
    ) -> Result<Queued, Unsent> {
        self.0
            .lock()
            .unwrap()
            .push((message.id, delivery, queueing.turn));
        Ok(Queued::Written)
    }

    fn clear(&self, _: Recorded, _: &Clearing) -> Result<Queued, FeedError> {
        Ok(Queued::Written)
    }
}

fn warning() -> Message {
    Message {
        id: "grace-warning:1".to_string(),
        text: "the daemon is gone".to_string(),
        delivery: Delivery::Steer,
    }
}

fn grant() -> Cause {
    Cause {
        stream: "runs/r".to_string(),
        sequence: 3,
    }
}

/// A warning under a grant is steered into the engine once, on the grant's page.
#[test]
fn test_a_warning_under_a_grant_is_steered_to_the_engine() {
    let feed = Recording::default();

    let queued = steer_under_grant(&feed, Gate::OutageWarned, &grant(), &warning());

    assert_eq!(queued, Ok(runner_core::Queued::Written));
    assert_eq!(
        *feed.0.lock().unwrap(),
        vec![("grace-warning:1".to_string(), MessageDelivery::Steer, 3)]
    );
}

/// The withdrawal is steered in the same way, under the page recorded at the re-attach.
#[test]
fn test_a_withdrawal_under_its_page_is_steered_to_the_engine() {
    let feed = Recording::default();
    let withdrawal = Message {
        id: "grace-withdrawn:1".to_string(),
        ..warning()
    };

    let queued = steer_under_grant(&feed, Gate::OutageWithdrawn, &grant(), &withdrawal);

    assert_eq!(queued, Ok(runner_core::Queued::Written));
    assert_eq!(feed.0.lock().unwrap().len(), 1);
}

/// A grant that names no stream proves nothing recorded: nothing reaches the engine.
#[test]
fn test_a_warning_under_a_grant_of_no_stream_reaches_nothing() {
    let feed = Recording::default();
    let unrooted = Cause {
        stream: String::new(),
        sequence: 3,
    };

    assert!(steer_under_grant(&feed, Gate::OutageWarned, &unrooted, &warning()).is_err());
    assert!(feed.0.lock().unwrap().is_empty());
}
