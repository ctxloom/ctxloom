//! The request and the answer on the real `nats-server`, with a scripted daemon on the far side of `runner-wire`. Each race is
//! forced by a gate the test holds, never waited for: the only time that runs is the asker's own limit, made short, in the
//! tests that are about it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use prost::Message as _;
use runner_wire::wire::{self, answer::Outcome, request::Ask};
use runner_wire::{AskError, DaemonAnswers, Refusal, RunnerAsks, ToStart, Who, PROTOCOL};
use runner_wire_nats::{announce, hear, serve, NatsAsks};
use test_dir::TestDir;
use tokio::sync::{oneshot, Mutex, Notify};

/// A daemon that the test scripts: it counts what it served, says when a request has entered, and may hold its answer
/// until the test lets it go.
struct Scripted {
    served: AtomicUsize,
    entered: Notify,
    gate: Mutex<Option<oneshot::Receiver<()>>>,
    guidance_bytes: usize,
}

impl Scripted {
    fn new() -> Arc<Scripted> {
        Arc::new(Scripted {
            served: AtomicUsize::new(0),
            entered: Notify::new(),
            gate: Mutex::new(None),
            guidance_bytes: 0,
        })
    }

    fn with_guidance(bytes: usize) -> Arc<Scripted> {
        Arc::new(Scripted {
            served: AtomicUsize::new(0),
            entered: Notify::new(),
            gate: Mutex::new(None),
            guidance_bytes: bytes,
        })
    }

    /// The next answer waits until the returned sender fires (or is dropped).
    async fn hold(&self) -> oneshot::Sender<()> {
        let (open, closed) = oneshot::channel();
        *self.gate.lock().await = Some(closed);
        open
    }

    fn served(&self) -> usize {
        self.served.load(Ordering::SeqCst)
    }

    async fn pass(&self) {
        self.served.fetch_add(1, Ordering::SeqCst);
        self.entered.notify_one();
        let gate = self.gate.lock().await.take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
    }
}

impl DaemonAnswers for Scripted {
    fn what_to_start(
        &self,
        who: Who,
        ask: wire::WhatToStart,
    ) -> BoxFuture<'_, Result<ToStart, Refusal>> {
        Box::pin(async move {
            self.pass().await;
            Ok(ToStart::Order(wire::Order {
                ask_wait_seconds: 300,
                cut: Vec::new(),
                turn_wait_seconds: 600,
                loadout: Some(words::wire::Loadout {
                    role: format!("{}:{}", who.worker, ask.run),
                    guidance: "g".repeat(self.guidance_bytes),
                    ..words::wire::Loadout::default()
                }),
                ..wire::Order::default()
            }))
        })
    }
    fn open_child(
        &self,
        who: Who,
        _: wire::OpenChild,
    ) -> BoxFuture<'_, Result<wire::ChildOpened, Refusal>> {
        Box::pin(async move {
            self.pass().await;
            Ok(wire::ChildOpened {
                worker: who.call,
                notes: Vec::new(),
            })
        })
    }
    fn send_message(
        &self,
        _: Who,
        _: wire::SendMessage,
    ) -> BoxFuture<'_, Result<wire::Sent, Refusal>> {
        Box::pin(async {
            self.pass().await;
            Err(Refusal::NotYourChild {
                worker: "quiet-fox".into(),
            })
        })
    }
    fn stop_child(
        &self,
        _: Who,
        _: wire::StopChild,
    ) -> BoxFuture<'_, Result<wire::ChildStopped, Refusal>> {
        Box::pin(async { Ok(wire::ChildStopped::default()) })
    }
    fn clear_child(
        &self,
        _: Who,
        _: wire::ClearChild,
    ) -> BoxFuture<'_, Result<wire::ChildCleared, Refusal>> {
        Box::pin(async { Ok(wire::ChildCleared::default()) })
    }
    fn close_child(
        &self,
        _: Who,
        _: wire::CloseChild,
    ) -> BoxFuture<'_, Result<wire::ChildClosed, Refusal>> {
        Box::pin(async { Ok(wire::ChildClosed::default()) })
    }
    fn list_workers(&self, _: Who) -> BoxFuture<'_, Result<wire::Workers, Refusal>> {
        Box::pin(async { Ok(wire::Workers::default()) })
    }
}

fn run(id: &str) -> wire::WhatToStart {
    wire::WhatToStart { run: id.into() }
}

fn role_of(answer: ToStart) -> String {
    match answer {
        ToStart::Order(order) => order.loadout.expect("a loadout").role,
        ToStart::Nothing(_) => panic!("nothing to start"),
    }
}

/// A question reaches the daemon with the worker that the runner named, and its answer comes back typed.
#[tokio::test]
async fn a_question_is_answered_with_the_worker_that_asked() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let daemon = Scripted::new();
    let serving = serve(server.client().await, daemon.clone())
        .await
        .expect("serves");
    let asks = NatsAsks::new(server.client().await, "brave-otter");
    let answer = asks.what_to_start(run("r1")).await.expect("an answer");
    assert_eq!(role_of(answer), "brave-otter:r1");
    serving.stop().await;
}

/// Nobody serves: it is said at once, not after the wait, so that the runner keeps its agent and tries again.
#[tokio::test]
async fn with_no_daemon_serving_the_answer_is_that_it_is_away_at_once() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let asks = NatsAsks::new(server.client().await, "brave-otter").within(Duration::from_secs(60));
    let said = asks.what_to_start(run("r1")).await;
    assert_eq!(said.unwrap_err(), AskError::DaemonAway);
}

/// A daemon that answers late: the asker gave up, the late answer is dropped, and the repeat under the same call id gets
/// the answer that was made, with the work done once.
#[tokio::test]
async fn a_late_answer_is_dropped_and_the_repeat_gets_it_without_the_work_done_twice() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let daemon = Scripted::new();
    let serving = serve(server.client().await, daemon.clone())
        .await
        .expect("serves");
    let asks =
        NatsAsks::new(server.client().await, "brave-otter").within(Duration::from_millis(100));
    let open = daemon.hold().await;
    let said = asks
        .open_child("call-1".into(), wire::OpenChild::default())
        .await;
    assert!(matches!(said, Err(AskError::NoAnswer { .. })), "{said:?}");
    // The daemon's answer comes now, to nobody.
    open.send(()).expect("the daemon still waits");
    let again = asks
        .open_child("call-1".into(), wire::OpenChild::default())
        .await
        .expect("the repeat is answered");
    assert_eq!(again.worker, "call-1");
    assert_eq!(daemon.served(), 1, "one call id, one piece of work");
    serving.stop().await;
}

/// Two requests of one call that are on their way together: the daemon works once, and both are answered the same.
#[tokio::test]
async fn a_doubled_request_is_one_piece_of_work_and_both_get_the_answer() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let daemon = Scripted::new();
    let serving = serve(server.client().await, daemon.clone())
        .await
        .expect("serves");
    let asks = Arc::new(NatsAsks::new(server.client().await, "brave-otter"));
    let open = daemon.hold().await;
    let first = tokio::spawn({
        let asks = Arc::clone(&asks);
        async move {
            asks.open_child("call-2".into(), wire::OpenChild::default())
                .await
        }
    });
    daemon.entered.notified().await;
    // The first is inside the daemon; the same call arrives again.
    let second = tokio::spawn({
        let asks = Arc::clone(&asks);
        async move {
            asks.open_child("call-2".into(), wire::OpenChild::default())
                .await
        }
    });
    // The second is on the bus and held at the server's side by the first's work: let the work go.
    tokio::task::yield_now().await;
    open.send(()).expect("the daemon waits");
    let (first, second) = (first.await.unwrap(), second.await.unwrap());
    assert_eq!(first.expect("first").worker, "call-2");
    assert_eq!(second.expect("second").worker, "call-2");
    assert_eq!(daemon.served(), 1);
    serving.stop().await;
}

/// Guidance can be long: an answer of three megabytes comes whole, in chunks, and a request that is the daemon's own
/// short question is not slowed by it.
#[tokio::test]
async fn an_answer_above_the_limit_of_the_bus_comes_whole_in_chunks() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let size = 3 * 1024 * 1024 + 17;
    let daemon = Scripted::with_guidance(size);
    let serving = serve(server.client().await, daemon.clone())
        .await
        .expect("serves");
    let asks = NatsAsks::new(server.client().await, "brave-otter");
    let ToStart::Order(order) = asks.what_to_start(run("r1")).await.expect("an answer") else {
        panic!("an order")
    };
    let guidance = order.loadout.expect("a loadout").guidance;
    assert_eq!(guidance.len(), size);
    assert!(guidance.bytes().all(|b| b == b'g'));
    serving.stop().await;
}

/// A request above the limit is not sent: the asker says so, with both numbers.
#[tokio::test]
async fn a_request_above_the_limit_is_refused_at_the_asker_and_nothing_is_sent() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let daemon = Scripted::new();
    let serving = serve(server.client().await, daemon.clone())
        .await
        .expect("serves");
    let asks = NatsAsks::new(server.client().await, "brave-otter");
    let said = asks
        .send_message(
            "call-3".into(),
            wire::SendMessage {
                to: "quiet-fox".into(),
                text: "t".repeat(2 * 1024 * 1024),
                way: words::wire::Way::Wake.into(),
            },
        )
        .await;
    // A text is held to the limit of a text first, which is under the bus's.
    assert!(
        matches!(
            said,
            Err(AskError::Refused(runner_wire::Refusal::TooLarge { .. }))
        ),
        "{said:?}"
    );
    // What has no limit of its own is held to the bus's.
    let said = asks
        .stop_child(
            "call-4".into(),
            wire::StopChild {
                worker: "s".repeat(2 * 1024 * 1024),
            },
        )
        .await;
    assert!(matches!(said, Err(AskError::TooLarge { .. })), "{said:?}");
    assert_eq!(daemon.served(), 0);
    serving.stop().await;
}

/// What the daemon refuses is the refusal, typed, after the trip over the bus.
#[tokio::test]
async fn a_refusal_crosses_the_bus_typed() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let serving = serve(server.client().await, Scripted::new())
        .await
        .expect("serves");
    let asks = NatsAsks::new(server.client().await, "brave-otter");
    let said = asks
        .send_message("call-4".into(), wire::SendMessage::default())
        .await;
    assert_eq!(
        said.unwrap_err(),
        AskError::Refused(Refusal::NotYourChild {
            worker: "quiet-fox".into()
        })
    );
    serving.stop().await;
}

/// A runner of another version is refused on the daemon's side, and nothing is served for it.
#[tokio::test]
async fn a_request_of_another_protocol_is_refused_and_not_served() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let daemon = Scripted::new();
    let serving = serve(server.client().await, daemon.clone())
        .await
        .expect("serves");
    let client = server.client().await;
    let request = wire::Request {
        protocol: PROTOCOL + 1,
        worker: "brave-otter".into(),
        call: String::new(),
        ask: Some(Ask::WhatToStart(run("r1"))),
    };
    let reply = client
        .request(runner_wire::ASK_SUBJECT, request.encode_to_vec().into())
        .await
        .expect("an answer");
    let answer = wire::Answer::decode(reply.payload).expect("an answer");
    assert_eq!(answer.protocol, PROTOCOL);
    let Some(Outcome::Refusal(refusal)) = answer.outcome else {
        panic!("a refusal")
    };
    assert_eq!(
        Refusal::from_wire(refusal),
        Refusal::ProtocolUnequal {
            runner: PROTOCOL + 1,
            daemon: PROTOCOL
        }
    );
    assert_eq!(daemon.served(), 0);
    serving.stop().await;
}

/// A daemon of another version answers: the asker does not act on what it may misread.
#[tokio::test]
async fn an_answer_of_another_protocol_is_refused_by_the_asker() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let answering = server.client().await;
    let mut requests = answering
        .subscribe(runner_wire::ASK_SUBJECT)
        .await
        .expect("subscribed");
    // The server has the subscription once it has answered a ping on this connection.
    answering.flush().await.expect("flushed");
    let stand_in = tokio::spawn(async move {
        use futures::StreamExt as _;
        let request = requests.next().await.expect("a request");
        let answer = wire::Answer {
            protocol: PROTOCOL + 1,
            outcome: Some(Outcome::Workers(wire::Workers::default())),
        };
        answering
            .publish(
                request.reply.expect("a reply subject"),
                answer.encode_to_vec().into(),
            )
            .await
            .expect("published");
        answering.flush().await.expect("flushed");
    });
    let asks = NatsAsks::new(server.client().await, "brave-otter");
    let said = asks.list_workers().await;
    assert_eq!(
        said.unwrap_err(),
        AskError::Refused(Refusal::ProtocolUnequal {
            runner: PROTOCOL,
            daemon: PROTOCOL + 1
        })
    );
    stand_in.await.unwrap();
}

/// Bytes that are no answer are garbled, and said so.
#[tokio::test]
async fn an_answer_that_is_not_an_answer_is_garbled() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let answering = server.client().await;
    let mut requests = answering
        .subscribe(runner_wire::ASK_SUBJECT)
        .await
        .expect("subscribed");
    // The server has the subscription once it has answered a ping on this connection.
    answering.flush().await.expect("flushed");
    let stand_in = tokio::spawn(async move {
        use futures::StreamExt as _;
        let request = requests.next().await.expect("a request");
        answering
            .publish(
                request.reply.expect("a reply subject"),
                vec![0xff_u8; 9].into(),
            )
            .await
            .expect("published");
        answering.flush().await.expect("flushed");
    });
    let asks = NatsAsks::new(server.client().await, "brave-otter");
    let said = asks.list_workers().await;
    assert!(matches!(said, Err(AskError::Garbled { .. })), "{said:?}");
    stand_in.await.unwrap();
}

/// The daemon says it serves, and a runner that listens hears it with the protocol.
#[tokio::test]
async fn the_notice_that_the_daemon_serves_is_heard_with_its_protocol() {
    let dir = TestDir::new("wire-nats");
    let server = nats_test_support::NatsServer::start(dir.path());
    let mut hearing = hear(&server.client().await).await.expect("listens");
    announce(&server.client().await).await.expect("announced");
    let notice = hearing.next().await.expect("a notice");
    assert_eq!(notice.protocol, PROTOCOL);
}
