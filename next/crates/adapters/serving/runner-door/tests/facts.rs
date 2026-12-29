//! What a runner may say to the daemon through angzarr's `Record`, behind the same keys as its questions: exactly the facts that it
//! reports, into its own worker, and nothing else: no command, no other fact, no other worker's stream.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{Exposure, Reach};
use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_client::CommandHandlerCoordinatorServiceClient;
use angzarr_embedded::markup::pack_message;
use angzarr_embedded::v1::{
    fact_page, CommandBook, CommandPage, Cover, FactOrigin, FactPage, ReferenceBook,
    Uuid,
};
use angzarr_embedded::{Registry, Spawn, Time};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use bearer_token::Token;
use futures::future::BoxFuture;
use local_dial::pinned_channel;
use local_record::Keepalive;
use runner_door::{angzarr_services, open, RunCaller, RunGate, RunKeys};
use runner_wire::{DaemonAnswers, Refusal, Who};
use test_dir::TestDir;
use tonic::metadata::MetadataValue;
use tonic::Code;
use worker::domain::{RecordHandedOver, RecordRunnerGone, RecordTurnDone, StopWorker};

/// A daemon that answers no question: these tests are of the facts.
struct Silent;

macro_rules! no {
    ($name:ident, $ask:ty, $answer:ty) => {
        fn $name(&self, _: Who, _: $ask) -> BoxFuture<'_, Result<$answer, Refusal>> {
            unreachable!()
        }
    };
}

impl DaemonAnswers for Silent {
    no!(
        what_to_start,
        runner_wire::wire::WhatToStart,
        runner_wire::ToStart
    );
    no!(
        open_child,
        runner_wire::wire::OpenChild,
        runner_wire::wire::ChildOpened
    );
    no!(
        send_message,
        runner_wire::wire::SendMessage,
        runner_wire::wire::Sent
    );
    no!(
        stop_child,
        runner_wire::wire::StopChild,
        runner_wire::wire::ChildStopped
    );
    no!(
        clear_child,
        runner_wire::wire::ClearChild,
        runner_wire::wire::ChildCleared
    );
    no!(
        close_child,
        runner_wire::wire::CloseChild,
        runner_wire::wire::ChildClosed
    );
    fn list_workers(&self, _: Who) -> BoxFuture<'_, Result<runner_wire::wire::Workers, Refusal>> {
        unreachable!()
    }
}

fn bearing<T>(message: T, token: &Token) -> tonic::Request<T> {
    let mut request = tonic::Request::new(message);
    let mut value: MetadataValue<_> = token.to_authorization().parse().expect("ascii");
    value.set_sensitive(true);
    request.metadata_mut().insert("authorization", value);
    request
}

fn cover(worker: &str) -> Cover {
    Cover {
        aggregate: "worker".to_owned(),
        root: Some(Uuid {
            value: worker_rules::worker_root(worker).to_vec().into(),
        }),
        edition: None,
    }
}

fn fact<M: angzarr_embedded::markup::DomainMessage>(
    worker: &str,
    id: &str,
    message: M,
) -> ReferenceBook {
    ReferenceBook {
        cover: Some(cover(worker)),
        page: Some(FactPage {
            payload: Some(pack_message(message)),
            provenance: Some(fact_page::Provenance::External(FactOrigin {
                external_id: id.to_owned(),
                description: "a test".to_owned(),
                ..FactOrigin::default()
            })),
            ..FactPage::default()
        }),
        ..ReferenceBook::default()
    }
}

struct Rig {
    _dir: TestDir,
    door: runner_door::RunnersDoor,
    channel: tonic::transport::Channel,
    a: Token,
    app: Arc<App<Arc<SqliteStore>>>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn rig() -> Rig {
    let dir = TestDir::new("runner-door-facts");
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("daemon.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let mut registry = Registry::new();
    worker::register(&mut registry).expect("the worker");
    let app = Arc::new(
        App::builder(Arc::clone(&store), registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .exposed(Exposure::new([("worker", Reach::Loopback)]))
            .start()
            .await
            .expect("the app"),
    );
    let keys = RunKeys::new();
    let (a, b) = (Token::from_bytes([1; 32]), Token::from_bytes([2; 32]));
    keys.admit(
        &a,
        RunCaller {
            worker: "amber-quiet-heron".into(),
            run: "amber-quiet-heron.1".into(),
        },
    );
    keys.admit(
        &b,
        RunCaller {
            worker: "brisk-copper-moth".into(),
            run: "brisk-copper-moth.1".into(),
        },
    );
    let spawn: Arc<dyn Spawn> = Arc::new(TokioSpawn::current());
    let time: Arc<dyn Time> = Arc::new(TokioTime::new());
    let served = edge(
        ServedApp::new(Arc::clone(&app)),
        reads(Arc::clone(&store), app.exposure().clone(), &app),
        RunGate(keys.clone()),
        spawn,
        time,
    );
    let door = open(keys, Arc::new(Silent), SystemTime::now(), |b| {
        angzarr_services(b, served)
    })
    .await
    .expect("the door opens");
    let channel = pinned_channel(
        &door.endpoint(),
        door.cert(),
        Duration::from_secs(5),
        Keepalive::new(Duration::from_secs(5), Duration::from_secs(5)),
    )
    .await
    .expect("dialed");
    Rig {
        _dir: dir,
        door,
        channel,
        a,
        app,
    }
}

async fn record(
    rig: &Rig,
    token: Option<&Token>,
    book: ReferenceBook,
) -> Result<(), tonic::Status> {
    let mut client = CommandHandlerCoordinatorServiceClient::new(rig.channel.clone())
        .max_encoding_message_size(runner_door::MAX_MESSAGE);
    let request = match token {
        Some(token) => bearing(book, token),
        None => tonic::Request::new(book),
    };
    client.record(request).await.map(|_| ())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fact_that_a_runner_reports_is_taken_into_its_own_worker() {
    let rig = rig().await;
    let fact = fact("amber-quiet-heron", "f1", RecordHandedOver::default());
    let taken = record(&rig, Some(&rig.a), fact).await;
    assert!(taken.is_ok(), "{taken:?}");
    rig.door
        .stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
    let _ = rig.app.shutdown(Duration::ZERO).await;
}

/// A report above gRPC's four mebibytes: the service and the client have the limit set, on both ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_report_above_four_mebibytes_crosses() {
    let rig = rig().await;
    let big = RecordTurnDone {
        run: "amber-quiet-heron.1".into(),
        messages: Vec::new(),
        how: words::domain::TurnEnd::Answered,
        text: "x".repeat(5 * 1024 * 1024),
        turn: 1,
        pieces: 0,
    };
    let taken = record(&rig, Some(&rig.a), fact("amber-quiet-heron", "big", big)).await;
    assert!(taken.is_ok(), "{taken:?}");
    rig.door
        .stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fact_into_another_workers_stream_is_refused() {
    let rig = rig().await;
    let refused = record(
        &rig,
        Some(&rig.a),
        fact("brisk-copper-moth", "f2", RecordHandedOver::default()),
    )
    .await
    .expect_err("refused");
    assert_ne!(refused.code(), Code::Ok);
    assert_ne!(
        refused.code(),
        Code::Unauthenticated,
        "the key is good; the stream is not its own"
    );
    rig.door
        .stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

/// A fact that the daemon alone records (a runner's loss) is no fact of a runner's.
#[tokio::test(flavor = "multi_thread")]
async fn a_fact_that_is_not_one_of_the_listed_is_refused() {
    let rig = rig().await;
    let refused = record(
        &rig,
        Some(&rig.a),
        fact("amber-quiet-heron", "f3", RecordRunnerGone::default()),
    )
    .await
    .expect_err("refused");
    assert_eq!(refused.code(), Code::PermissionDenied);
    rig.door
        .stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

/// No command goes through: a runner stops no worker, though the worker is its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_is_refused_though_the_worker_is_its_own() {
    let rig = rig().await;
    let book = CommandBook {
        cover: Some(cover("amber-quiet-heron")),
        page: Some(CommandPage {
            payload: Some(pack_message(StopWorker {
                caller: worker::domain::Caller {
                    origin: worker::domain::Origin::Person,
                    worker: String::new(),
                },
                stop_by: angzarr_embedded::Timestamp::UNIX_EPOCH,
            })),
            ..CommandPage::default()
        }),
        ..CommandBook::default()
    };
    let mut client = CommandHandlerCoordinatorServiceClient::new(rig.channel.clone());
    let refused = client
        .handle(bearing(book, &rig.a))
        .await
        .expect_err("refused");
    assert_eq!(refused.code(), Code::PermissionDenied);
    rig.door
        .stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fact_with_no_key_or_a_key_of_nobody_is_refused() {
    let rig = rig().await;
    let book = || fact("amber-quiet-heron", "f4", RecordHandedOver::default());
    let none = record(&rig, None, book()).await.expect_err("refused");
    assert_eq!(none.code(), Code::Unauthenticated);
    let nobody = record(&rig, Some(&Token::from_bytes([9; 32])), book())
        .await
        .expect_err("refused");
    assert_eq!(nobody.code(), Code::Unauthenticated);
    rig.door
        .stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}
