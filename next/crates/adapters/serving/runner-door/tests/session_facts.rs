//! What a runner of the new core may say to the daemon through angzarr's `Record`: exactly the facts that `ToDaemon` sends, into its OWN
//! session, and nothing else. Refused: another session's stream, a fact of another type, a command, the key of a run that is over, and
//! the key of a run of the old core.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{Exposure, Reach};
use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_client::CommandHandlerCoordinatorServiceClient;
use angzarr_embedded::markup::pack_message;
use angzarr_embedded::v1::{
    fact_page, CommandBook, CommandPage, Cover, FactOrigin, FactPage, ReferenceBook, Uuid,
};
use angzarr_embedded::{Registry, Spawn, Time};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use bearer_token::Token;
use futures::future::BoxFuture;
use local_dial::pinned_channel;
use local_record::Keepalive;
use runner_door::{angzarr_services, open, RunCaller, RunKeys, SessionGate};
use runner_wire::{DaemonAnswers, Refusal, Who};
use session::domain::{
    OpenSession, OpensAs, RecordRunEnded, RecordRunStarted, RecordRunTakenOver, RecordRunnerGone,
};
use test_dir::TestDir;
use tonic::metadata::MetadataValue;
use tonic::Code;
use words_v2::domain::{Kind, Opening, Setup};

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

fn cover(session: &str) -> Cover {
    Cover {
        aggregate: "session".to_owned(),
        root: Some(Uuid {
            value: worker_rules::session_root(session).to_vec().into(),
        }),
        edition: None,
    }
}

fn worker_cover(worker: &str) -> Cover {
    Cover {
        aggregate: "worker".to_owned(),
        root: Some(Uuid {
            value: worker_rules::worker_root(worker).to_vec().into(),
        }),
        edition: None,
    }
}

fn fact<M: angzarr_embedded::markup::DomainMessage>(
    session: &str,
    id: &str,
    message: M,
) -> ReferenceBook {
    fact_into(cover(session), id, message)
}

fn fact_into<M: angzarr_embedded::markup::DomainMessage>(
    cover: Cover,
    id: &str,
    message: M,
) -> ReferenceBook {
    ReferenceBook {
        cover: Some(cover),
        page: Some(FactPage {
            payload: Some(pack_message(message)),
            provenance: Some(fact_page::Provenance::External(FactOrigin {
                external_id: id.to_owned(),
                description: "a test".to_owned(),
            })),
            ..FactPage::default()
        }),
    }
}

struct Rig {
    _dir: TestDir,
    door: runner_door::RunnersDoor,
    channel: tonic::transport::Channel,
    a: Token,
    /// The key of a run of a worker: `amber-quiet-heron.1.1`.
    c: Token,
    keys: RunKeys,
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn rig() -> Rig {
    let dir = TestDir::new("runner-door-session-facts");
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("daemon.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let mut registry = Registry::new();
    registry
        .with(session::adapters::Session(
            session::default_session::DefaultSession::default(),
        ))
        .expect("the session");
    registry
        .with(worker_v2::adapters::Worker(
            worker_v2::default_worker::DefaultWorker::default(),
        ))
        .expect("the worker");
    let app = Arc::new(
        App::builder(Arc::clone(&store), registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .exposed(Exposure::new([
                ("session", Reach::Loopback),
                ("worker", Reach::Loopback),
            ]))
            .start()
            .await
            .expect("the app"),
    );
    let keys = RunKeys::new();
    let (a, b, c) = (
        Token::from_bytes([1; 32]),
        Token::from_bytes([2; 32]),
        Token::from_bytes([3; 32]),
    );
    keys.admit(
        &c,
        RunCaller {
            worker: "amber-quiet-heron".into(),
            session: "amber-quiet-heron.1".into(),
            run: "amber-quiet-heron.1.1".into(),
        },
    );
    keys.admit(
        &a,
        RunCaller {
            worker: String::new(),
            session: "call-1".into(),
            run: "call-1.1".into(),
        },
    );
    keys.admit(
        &b,
        RunCaller {
            worker: String::new(),
            session: "call-2".into(),
            run: "call-2.1".into(),
        },
    );
    let spawn: Arc<dyn Spawn> = Arc::new(TokioSpawn::current());
    let time: Arc<dyn Time> = Arc::new(TokioTime::new());
    let served = edge(
        ServedApp::new(Arc::clone(&app)),
        reads(Arc::clone(&store), app.exposure().clone(), &app),
        SessionGate(keys.clone()),
        spawn,
        time,
    );
    let door = open(keys.clone(), Arc::new(Silent), SystemTime::now(), |b| {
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
        c,
        keys,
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

fn ended() -> RecordRunEnded {
    RecordRunEnded {
        run: "call-1.1".to_owned(),
        how: words_v2::domain::Ending::Exited,
        code: 0,
        signal: 0,
        goes_on_as: String::new(),
        store_damaged: false,
        unreadable: String::new(),
        problem: String::new(),
        limit_until: angzarr_embedded::Timestamp::UNIX_EPOCH,
        differs: vec![],
        left: false,
        turn_completed: false,
        turn_cut: false,
        when: angzarr_embedded::Timestamp::UNIX_EPOCH,
    }
}

const OWN: &str = "call-1";
const OTHER: &str = "call-2";

async fn end(rig: Rig) {
    rig.door
        .stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fact_that_a_runner_reports_is_taken_into_its_own_session() {
    let rig = rig().await;
    let taken = record(
        &rig,
        Some(&rig.a),
        fact(OWN, "f1", RecordRunStarted::default()),
    )
    .await;
    assert!(taken.is_ok(), "{taken:?}");
    let ended = record(&rig, Some(&rig.a), fact(OWN, "f2", ended())).await;
    assert!(ended.is_ok(), "{ended:?}");
    end(rig).await;
}

/// What a turn answered goes to the worker of the run, the one fact of `ToDaemon` that is not of a session; into another worker it is refused.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_turn_settled_is_taken_into_the_worker_of_the_run_and_into_no_other() {
    use worker_v2::domain::RecordMessagesSettled;
    let rig = rig().await;
    let settled = || RecordMessagesSettled {
        run: "amber-quiet-heron.1.1".into(),
        answered: vec!["m1".into()],
        cut: vec![],
        on_purpose: false,
    };
    let own = record(
        &rig,
        Some(&rig.c),
        fact_into(worker_cover("amber-quiet-heron"), "s1", settled()),
    )
    .await;
    assert!(own.is_ok(), "{own:?}");
    let other = record(
        &rig,
        Some(&rig.c),
        fact_into(worker_cover("brisk-copper-moth"), "s2", settled()),
    )
    .await
    .expect_err("refused");
    assert_eq!(other.code(), Code::PermissionDenied);
    // A one-off request's key has no worker: its own name is no worker's.
    let none = record(
        &rig,
        Some(&rig.a),
        fact_into(worker_cover("amber-quiet-heron"), "s3", settled()),
    )
    .await
    .expect_err("refused");
    assert_eq!(none.code(), Code::PermissionDenied);
    // Nor is a worker that happens to be named as its session: a one-off request has none, whatever the name of the worker that is asked.
    let named_alike = record(
        &rig,
        Some(&rig.a),
        fact_into(
            worker_cover("call-1"),
            "s4",
            RecordMessagesSettled {
                run: "call-1.1".into(),
                ..settled()
            },
        ),
    )
    .await
    .expect_err("refused");
    assert_eq!(named_alike.code(), Code::PermissionDenied);
    end(rig).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fact_into_another_sessions_stream_is_refused() {
    let rig = rig().await;
    let refused = record(
        &rig,
        Some(&rig.a),
        fact(OTHER, "f3", RecordRunStarted::default()),
    )
    .await
    .expect_err("refused");
    assert_eq!(refused.code(), Code::PermissionDenied);
    end(rig).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fact_that_to_daemon_does_not_send_is_refused() {
    let rig = rig().await;
    let refused = record(
        &rig,
        Some(&rig.a),
        fact(OWN, "f4", RecordRunnerGone::default()),
    )
    .await
    .expect_err("refused");
    assert_eq!(refused.code(), Code::PermissionDenied);
    end(rig).await;
}

/// No command goes through: a runner opens no session, though the session is its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_is_refused_though_the_session_is_its_own() {
    let rig = rig().await;
    let book = CommandBook {
        cover: Some(cover(OWN)),
        page: Some(CommandPage {
            payload: Some(pack_message(OpenSession {
                opening: Opening {
                    name: OWN.to_owned(),
                    worker: String::new(),
                    kind: Kind::OneOff,
                    role: String::new(),
                    orchestrator: String::new(),
                    orchestrator_in_container: false,
                    project: String::new(),
                    directory: String::new(),
                    own_directory: false,
                    branch: String::new(),
                },
                setup: Setup {
                    program: String::new(),
                    model: String::new(),
                    effort: String::new(),
                },
                title: String::new(),
                request: String::new(),
                yes: false,
                may_miss: false,
                opens_as: OpensAs::Resting,
                until: angzarr_embedded::Timestamp::UNIX_EPOCH,
                run_goes_on: String::new(),
            })),
            ..CommandPage::default()
        }),
    };
    let mut client = CommandHandlerCoordinatorServiceClient::new(rig.channel.clone());
    let refused = client
        .handle(bearing(book, &rig.a))
        .await
        .expect_err("refused");
    assert_eq!(refused.code(), Code::PermissionDenied);
    end(rig).await;
}

/// The run is over: its key is no key, and what it reports then is refused as a key of nobody.
#[tokio::test(flavor = "multi_thread")]
async fn the_key_of_a_run_that_is_over_reports_nothing() {
    let rig = rig().await;
    rig.keys.revoke("call-1.1");
    let refused = record(&rig, Some(&rig.a), fact(OWN, "f5", ended()))
        .await
        .expect_err("refused");
    assert_eq!(refused.code(), Code::Unauthenticated);
    end(rig).await;
}

/// A key of the old core names a worker and no session: it speaks to no session.
#[tokio::test(flavor = "multi_thread")]
async fn the_key_of_a_run_of_the_old_core_speaks_to_no_session() {
    let rig = rig().await;
    let old = Token::from_bytes([7; 32]);
    rig.keys.admit(
        &old,
        RunCaller {
            worker: "amber-quiet-heron".into(),
            session: String::new(),
            run: "amber-quiet-heron.1".into(),
        },
    );
    let refused = record(
        &rig,
        Some(&old),
        fact(OWN, "f6", RecordRunStarted::default()),
    )
    .await
    .expect_err("refused");
    assert_eq!(refused.code(), Code::Unauthenticated);
    end(rig).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fact_with_no_key_or_a_key_of_nobody_is_refused() {
    let rig = rig().await;
    let book = || fact(OWN, "f7", RecordRunStarted::default());
    let none = record(&rig, None, book()).await.expect_err("refused");
    assert_eq!(none.code(), Code::Unauthenticated);
    let nobody = record(&rig, Some(&Token::from_bytes([9; 32])), book())
        .await
        .expect_err("refused");
    assert_eq!(nobody.code(), Code::Unauthenticated);
    end(rig).await;
}

fn taken_over(run: &str) -> RecordRunTakenOver {
    RecordRunTakenOver {
        run: run.to_owned(),
        conversation: "c2".to_owned(),
        guidance: vec![],
        opening: Opening {
            name: OWN.to_owned(),
            worker: String::new(),
            kind: Kind::OneOff,
            role: String::new(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: String::new(),
            directory: String::new(),
            own_directory: false,
            branch: String::new(),
        },
        setup: Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        },
    }
}

/// A run that goes on after a typed clear tells its own session that it took over; the key of the run is the daemon's, made for that run
/// alone.
#[tokio::test(flavor = "multi_thread")]
async fn the_run_that_took_over_tells_its_own_session_so() {
    let rig = rig().await;
    let told = record(&rig, Some(&rig.a), fact(OWN, "t1", taken_over("call-1.1"))).await;
    assert!(told.is_ok(), "{told:?}");
    end(rig).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_take_over_into_another_sessions_stream_is_refused() {
    let rig = rig().await;
    let refused = record(
        &rig,
        Some(&rig.a),
        fact(OTHER, "t2", taken_over("call-2.1")),
    )
    .await
    .expect_err("refused");
    assert_eq!(refused.code(), Code::PermissionDenied);
    end(rig).await;
}

/// The run before has ended: its key opens nothing, the take-over included. What the new run tells, it tells with its own key.
#[tokio::test(flavor = "multi_thread")]
async fn the_key_of_a_run_that_has_ended_tells_no_take_over() {
    let rig = rig().await;
    rig.keys.end("call-1.1");
    let refused = record(&rig, Some(&rig.a), fact(OWN, "t3", taken_over("call-1.2")))
        .await
        .expect_err("refused");
    assert_eq!(refused.code(), Code::Unauthenticated);
    end(rig).await;
}
