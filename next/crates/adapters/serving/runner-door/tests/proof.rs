//! The way proved before anything is built on it: angzarr's gate and local-serve's gate on one door, a key that names a run. A key of a
//! run is admitted, its question is answered as that run's worker, and the record it reads is its worker's alone; the key of nobody, no
//! key, and a request that names another worker are refused.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{Exposure, Reach};
use angzarr_embedded::angzarr_proto_transport_distributed::v1::event_query_service_client::EventQueryServiceClient;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::Query;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Registry, Spawn, Time};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use bearer_token::Token;
use futures::future::BoxFuture;
use local_dial::pinned_channel;
use local_record::Keepalive;
use runner_door::{angzarr_services, open, RunCaller, RunGate, RunKeys};
use runner_wire::wire::runner_door_client::RunnerDoorClient;
use runner_wire::wire::{request::Ask, ListWorkers, Request, WorkerInfo, Workers};
use runner_wire::{DaemonAnswers, Refusal, Who};
use test_dir::TestDir;
use tonic::metadata::MetadataValue;
use tonic::transport::Channel;
use tonic::Code;

/// The daemon, as far as this test goes: it answers a list of workers by naming who asked.
struct Names;

impl DaemonAnswers for Names {
    fn what_to_start(
        &self,
        _: Who,
        _: runner_wire::wire::WhatToStart,
    ) -> BoxFuture<'_, Result<runner_wire::ToStart, Refusal>> {
        Box::pin(async { Err(Refusal::Unavailable { why: String::new() }) })
    }
    fn open_child(
        &self,
        _: Who,
        _: runner_wire::wire::OpenChild,
    ) -> BoxFuture<'_, Result<runner_wire::wire::ChildOpened, Refusal>> {
        unreachable!()
    }
    fn send_message(
        &self,
        _: Who,
        _: runner_wire::wire::SendMessage,
    ) -> BoxFuture<'_, Result<runner_wire::wire::Sent, Refusal>> {
        unreachable!()
    }
    fn stop_child(
        &self,
        _: Who,
        _: runner_wire::wire::StopChild,
    ) -> BoxFuture<'_, Result<runner_wire::wire::ChildStopped, Refusal>> {
        unreachable!()
    }
    fn clear_child(
        &self,
        _: Who,
        _: runner_wire::wire::ClearChild,
    ) -> BoxFuture<'_, Result<runner_wire::wire::ChildCleared, Refusal>> {
        unreachable!()
    }
    fn close_child(
        &self,
        _: Who,
        _: runner_wire::wire::CloseChild,
    ) -> BoxFuture<'_, Result<runner_wire::wire::ChildClosed, Refusal>> {
        unreachable!()
    }
    fn list_workers(&self, who: Who) -> BoxFuture<'_, Result<Workers, Refusal>> {
        Box::pin(async move {
            Ok(Workers {
                workers: vec![WorkerInfo {
                    name: who.worker,
                    ..WorkerInfo::default()
                }],
            })
        })
    }
}

fn token(n: u8) -> Token {
    Token::from_bytes([n; 32])
}

fn bearing<T>(message: T, token: &Token) -> tonic::Request<T> {
    let mut request = tonic::Request::new(message);
    let mut value: MetadataValue<_> = token.to_authorization().parse().expect("ascii");
    value.set_sensitive(true);
    request.metadata_mut().insert("authorization", value);
    request
}

async fn ask_list(
    channel: &Channel,
    token: Option<&Token>,
    worker: &str,
) -> Result<Workers, tonic::Status> {
    let message = Request {
        protocol: runner_wire::spoken(),
        worker: worker.to_owned(),
        call: String::new(),
        ask: Some(Ask::ListWorkers(ListWorkers {})),
    };
    let request = match token {
        Some(token) => bearing(message, token),
        None => tonic::Request::new(message),
    };
    let answer = RunnerDoorClient::new(channel.clone())
        .ask(request)
        .await?
        .into_inner();
    match runner_wire::outcome_of(answer).expect("an outcome") {
        runner_wire::wire::answer::Outcome::Workers(w) => Ok(w),
        other => panic!("{other:?}"),
    }
}

async fn read_events(
    channel: &Channel,
    token: &Token,
    worker: &str,
) -> Result<usize, tonic::Status> {
    let query = Query {
        cover: Some(Cover {
            aggregate: "worker".to_owned(),
            root: Some(Uuid {
                value: worker_rules::worker_root(worker).to_vec().into(),
            }),
            edition: None,
        }),
        selection: None,
    };
    let mut stream = EventQueryServiceClient::new(channel.clone())
        .get_events(bearing(query, token))
        .await?
        .into_inner();
    let mut books = 0;
    while stream.message().await?.is_some() {
        books += 1;
    }
    Ok(books)
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
#[tokio::test(flavor = "multi_thread")]
async fn one_door_one_key_that_names_a_run_answers_its_question_and_the_gates_refuse_the_rest() {
    let dir = TestDir::new("runner-door-proof");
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
    let (a, b) = (token(1), token(2));
    keys.admit(
        &a,
        RunCaller {
            session: String::new(),
            worker: "amber-quiet-heron".into(),
            run: "amber-quiet-heron.1".into(),
        },
    );
    keys.admit(
        &b,
        RunCaller {
            session: String::new(),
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
    let door = open(keys.clone(), Arc::new(Names), SystemTime::now(), |b| {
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

    // ctxloom's own service: the question is answered as the worker the key names.
    let answered = ask_list(&channel, Some(&a), "amber-quiet-heron")
        .await
        .expect("answered");
    assert_eq!(answered.workers[0].name, "amber-quiet-heron");
    // A request that names another worker than its key's is refused, with nothing said.
    let wrong = ask_list(&channel, Some(&a), "brisk-copper-moth")
        .await
        .expect_err("refused");
    assert_eq!(wrong.code(), Code::PermissionDenied);
    // The key of nobody, and no key at all: the one bare refusal of local-serve's gate.
    let nobody = ask_list(&channel, Some(&token(9)), "amber-quiet-heron")
        .await
        .expect_err("refused");
    assert_eq!(nobody.code(), Code::Unauthenticated);
    let none = ask_list(&channel, None, "amber-quiet-heron")
        .await
        .expect_err("refused");
    assert_eq!(none.code(), Code::Unauthenticated);

    // angzarr's service behind angzarr's gate, on the same door and the same key: the run reads its own worker's record and no other's.
    read_events(&channel, &a, "amber-quiet-heron")
        .await
        .expect("its own worker's record");
    let foreign = read_events(&channel, &a, "brisk-copper-moth").await;
    assert!(
        foreign.is_err(),
        "another worker's record was read: {foreign:?}"
    );
    let nobody = read_events(&channel, &token(9), "amber-quiet-heron")
        .await
        .expect_err("refused");
    assert_eq!(nobody.code(), Code::Unauthenticated);

    // A key that ends with its run opens nothing at the next call.
    keys.revoke("amber-quiet-heron.1");
    let revoked = ask_list(&channel, Some(&a), "amber-quiet-heron")
        .await
        .expect_err("refused");
    assert_eq!(revoked.code(), Code::Unauthenticated);
    let still_b = ask_list(&channel, Some(&b), "brisk-copper-moth")
        .await
        .expect("b is not a");
    assert_eq!(still_b.workers[0].name, "brisk-copper-moth");

    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
    let _ = app.shutdown(Duration::ZERO).await;
}

/// A key opens the questions of its run, not those of an older run of its worker: the run that a request names is the key's.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_that_names_another_run_than_the_keys_is_refused() {
    let dir = TestDir::new("runner-door-run");
    let keys = RunKeys::new();
    let a = token(1);
    keys.admit(
        &a,
        RunCaller {
            session: String::new(),
            worker: "amber-quiet-heron".into(),
            run: "amber-quiet-heron.2".into(),
        },
    );
    let door = open(keys, Arc::new(Names), SystemTime::now(), |b| b)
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
    let ask = |ask: Ask| {
        let request = bearing(
            Request {
                protocol: runner_wire::spoken(),
                worker: "amber-quiet-heron".into(),
                call: String::new(),
                ask: Some(ask),
            },
            &a,
        );
        let mut client = RunnerDoorClient::new(channel.clone());
        async move { client.ask(request).await }
    };
    let older = "amber-quiet-heron.1".to_owned();
    let own = "amber-quiet-heron.2".to_owned();
    for (what, refused) in [
        (
            Ask::WhatToStart(runner_wire::wire::WhatToStart { run: older.clone() }),
            true,
        ),
        (
            Ask::Text(runner_wire::wire::Text {
                run: older.clone(),
                ..Default::default()
            }),
            true,
        ),
        (
            Ask::RecordDamaged(runner_wire::wire::RecordDamaged {
                run: older.clone(),
                ..Default::default()
            }),
            true,
        ),
        (
            Ask::RunEndedUnrecorded(runner_wire::wire::RunEndedUnrecorded {
                run: older.clone(),
                ..Default::default()
            }),
            true,
        ),
        (
            Ask::WhatToStart(runner_wire::wire::WhatToStart { run: own.clone() }),
            false,
        ),
    ] {
        let answer = ask(what).await;
        match (refused, answer) {
            (true, Err(status)) => assert_eq!(status.code(), Code::PermissionDenied),
            (false, Ok(_)) => {}
            (expected, got) => panic!("refused: {expected}, answer: {got:?}"),
        }
    }
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
    drop(dir);
}
