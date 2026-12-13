//! A runner's `Record` and `Send`, served over a real listener as a runner
//! dials them, written through the runner gate into a real kernel: the
//! runner speaks ctxloom's messages, never the event store's wire.

use std::sync::Arc;

use angzarr_coordinator::Commands as _;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::Payload;
use daemon_proto::google::protobuf::Any;
use daemon_proto::runner::service::runner_service_client::RunnerServiceClient;
use daemon_proto::runner::service::runner_service_server::RunnerServiceServer;
use daemon_proto::runner::{
    send_response, Accepted, OwnStream, RecordRequest, SendRequest, WriteDelivery,
};
use run_launcher::fakes::{
    enqueued, run_pages, session_cover, session_events, TestEdge, HARP, SESSION,
};
use run_ports::{Bearer, Token, TokenSource};
use runs_application::{
    message_url, ChildEvidence, ChildPlans, EdgeCommands, Fronting, HolderGate, HolderPrincipal,
    HolderRecord, HolderRecords, Identity, MemoryRunRecords, RunFacts, RunPrincipal, RunRecord,
    RunRecords, SiteKind, SitePrincipal,
};
use tonic::transport::{Channel, Server};
use tonic::{Code, Request};

use crate::runner::{ControlEvents, CoordinatedWrites, Registry, RunnerServer};

fn key() -> Token {
    Token::from_bytes([77; 32])
}

fn bootstrap() -> Token {
    Token::from_bytes([42; 32])
}

/// The session's first run, as UUID text.
fn run() -> String {
    uuid::Uuid::from_slice(&runs::run_root(SESSION, 1).value)
        .unwrap()
        .to_string()
}

struct NoPlans;

impl ChildPlans for NoPlans {
    fn plan(&self, _: &RunFacts, _: &sessions::LaunchChild) -> Option<ChildEvidence> {
        None
    }

    fn owner_place(&self, _: &RunFacts) -> Option<runs_application::OwnerPlace> {
        None
    }
}

struct Mints;

impl TokenSource for Mints {
    fn mint(&self) -> Token {
        key()
    }
}

struct Quiet;

impl ControlEvents for Quiet {
    fn alive(&self, _: &str) {}
    fn applied(&self, _: &str, _: &daemon_proto::runner::Applied) {}
    fn flushed(&self, _: &str) {}
}

/// The run's record: its attach key issued, or only its bootstrap token;
/// the facts it may record are a runner's start on its run and a turn's end
/// on its session.
fn records(attach: Option<run_ports::TokenDigest>) -> Arc<MemoryRunRecords> {
    records_with(attach, None)
}

/// The step facts a deliberate widening would list on a run's record: the fixture's own, never what the store derives (it lists none).
fn step_fact_urls() -> [String; 2] {
    [
        message_url::<library_tree::RecordStepDone>(),
        message_url::<library_tree::RecordStepFailed>(),
    ]
}

/// [`records`], the run enqueued with `footprint`.
fn records_with(
    attach: Option<run_ports::TokenDigest>,
    footprint: Option<runs::Footprint>,
) -> Arc<MemoryRunRecords> {
    let records = Arc::new(MemoryRunRecords::default());
    records.launched(
        &run(),
        RunRecord {
            facts: RunFacts {
                identity: Identity {
                    run: runs::run_root(SESSION, 1),
                    session: run_launcher::fakes::uuid(SESSION),
                    incarnation: 1,
                    harp: HARP.to_string(),
                    depth: 0,
                },
                project_id: "calm-otter".to_string(),
            },
            delegation_limit: 3,
            fact_urls: vec![
                message_url::<runs::RecordRunnerStarted>(),
                message_url::<runs::RecordTurnEnded>(),
                message_url::<sessions::BindEngineSession>(),
                message_url::<runs::RecordTurnFed>(),
            ]
            .into_iter()
            .chain(step_fact_urls())
            .collect(),
            bootstrap: bootstrap().digest(),
            attach,
            footprint,
        },
    );
    records
}

/// A daemon serving the runner service over `edge`, its session minted and
/// its run enqueued.
struct World {
    edge: Arc<TestEdge>,
    channel: Channel,
}

impl World {
    async fn new() -> World {
        World::over(records(Some(key().digest()))).await
    }

    async fn over(records: Arc<MemoryRunRecords>) -> World {
        World::serving(records, None).await
    }

    async fn serving(
        records: Arc<MemoryRunRecords>,
        feed: Option<crate::runner::tests::FeedPorts>,
    ) -> World {
        World::holding(records, feed, None).await
    }

    /// A daemon whose holders are `holders` (a station among them), or the
    /// runs of `records` alone.
    async fn holding(
        records: Arc<MemoryRunRecords>,
        feed: Option<crate::runner::tests::FeedPorts>,
        holders: Option<Arc<dyn HolderRecords>>,
    ) -> World {
        let edge = Arc::new(TestEdge::new());
        enqueued(&edge, SESSION, HARP).await;
        let holders = match holders {
            Some(holders) => HolderGate::new(holders, Arc::new(NoPlans), Arc::new(Mints)),
            None => HolderGate::over_runs(
                records as Arc<dyn RunRecords>,
                Arc::new(NoPlans),
                Arc::new(Mints),
            ),
        };
        let gate = holders.run_gate();
        let server = RunnerServer::new(
            Arc::new(gate.clone()),
            Arc::new(Registry::default()),
            Arc::new(Quiet),
            Arc::new(CoordinatedWrites::new(Arc::clone(&edge), holders)),
        );
        let server = match feed {
            Some((owed, texts)) => server.with_feed(owed, texts),
            None => server,
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(
            Server::builder()
                .add_service(RunnerServiceServer::new(server))
                .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
        );
        let channel = Channel::from_shared(format!("http://{addr}"))
            .unwrap()
            .connect()
            .await
            .unwrap();
        World { edge, channel }
    }

    fn client(&self) -> RunnerServiceClient<Channel> {
        RunnerServiceClient::new(self.channel.clone())
    }

    async fn run_pages(&self) -> usize {
        run_pages(&self.edge, SESSION).await.len()
    }

    async fn session_pages(&self) -> usize {
        session_events(&self.edge, SESSION).await.len()
    }
}

/// `message` as `request` presented with `token`, the run's bearer.
fn presenting<T>(message: T, token: &Token) -> Request<T> {
    let mut request = Request::new(message);
    let bearer = Bearer::compose(&run(), token);
    request.metadata_mut().insert(
        "authorization",
        format!("Bearer {}", bearer.expose()).parse().unwrap(),
    );
    request
}

/// A domain message as the runner protocol carries it.
fn any_of(message: &impl DomainMessage) -> Any {
    let packed = prost_types::Any::from_msg(&message.to_wire()).unwrap();
    Any {
        type_url: packed.type_url,
        value: packed.value,
    }
}

fn started() -> runs::RecordRunnerStarted {
    runs::RecordRunnerStarted {
        runtime: "host".to_string(),
        workspace: String::new(),
        pid: 7,
    }
}

fn record(stream: OwnStream, fact_id: &str, fact: Any) -> RecordRequest {
    RecordRequest {
        stream: stream.into(),
        fact_id: fact_id.to_string(),
        fact: Some(fact),
        tree: String::new(),
    }
}

fn accepted(delivery: WriteDelivery) -> Option<Accepted> {
    Some(Accepted {
        delivery: delivery.into(),
    })
}

/// A fact the runner records on its own run is applied once; recorded again under its key it is a
/// duplicate and nothing more is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fact_on_its_own_run_is_applied_then_a_duplicate() {
    let world = World::new().await;
    let before = world.run_pages().await;
    let fact = || record(OwnStream::Run, "started:1", any_of(&started()));
    let first = world
        .client()
        .record(presenting(fact(), &key()))
        .await
        .expect("recorded")
        .into_inner();
    assert_eq!(first.accepted, accepted(WriteDelivery::Applied));
    assert_eq!(world.run_pages().await, before + 1);
    let again = world
        .client()
        .record(presenting(fact(), &key()))
        .await
        .expect("recorded again")
        .into_inner();
    assert_eq!(again.accepted, accepted(WriteDelivery::Duplicate));
    assert_eq!(world.run_pages().await, before + 1, "nothing more written");
}

/// A fact the runner records for its session (the bind of the engine's conversation) goes on the
/// session's stream and not on the run's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fact_on_its_own_session_lands_on_the_session_stream() {
    let world = World::new().await;
    let (runs_before, before) = (world.run_pages().await, world.session_pages().await);
    let bound = sessions::BindEngineSession {
        native_id: "n-1".to_string(),
        transcript_path: String::new(),
        engine_version: None,
    };
    let answered = world
        .client()
        .record(presenting(
            record(OwnStream::Session, "bind:1", any_of(&bound)),
            &key(),
        ))
        .await
        .expect("recorded")
        .into_inner();
    assert_eq!(answered.accepted, accepted(WriteDelivery::Applied));
    assert_eq!(world.session_pages().await, before + 1);
    assert_eq!(world.run_pages().await, runs_before, "not on the run");
}

/// A fact type the run's record does not list is answered as the kernel answers a domain it does
/// not serve, so a runner learns nothing of what exists, and nothing is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fact_off_the_records_list_is_refused_and_nothing_is_written() {
    let world = World::new().await;
    let before = world.run_pages().await;
    let unserved = angzarr_coordinator_grpc::status_of(
        &EdgeCommands::new(Arc::clone(&world.edge)).unknown_domain(runs::RUN_DOMAIN),
    );
    let refused = world
        .client()
        .record(presenting(
            record(
                OwnStream::Run,
                "lost:1",
                any_of(&runs::RecordRunnerLost {
                    unfinished: Vec::new(),
                }),
            ),
            &key(),
        ))
        .await
        .expect_err("off the list");
    assert_eq!(refused.code(), unserved.code());
    assert_eq!(refused.message(), unserved.message());
    assert_eq!(world.run_pages().await, before, "nothing was written");
}

/// The bootstrap token buys the attach exchange alone: presented on a Record it is UNAUTHENTICATED
/// and writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_bootstrap_token_records_nothing() {
    let world = World::over(records(None)).await;
    let before = world.run_pages().await;
    let refused = world
        .client()
        .record(presenting(
            record(OwnStream::Run, "started:boot", any_of(&started())),
            &bootstrap(),
        ))
        .await
        .expect_err("bootstrap writes nothing");
    assert_eq!(refused.code(), Code::Unauthenticated);
    assert_eq!(world.run_pages().await, before);
}

/// A Record that names none of the runner's own streams is refused as an invalid argument under
/// its own stream-missing code.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_naming_no_stream_is_malformed() {
    let world = World::new().await;
    let refused = world
        .client()
        .record(presenting(
            record(OwnStream::Unspecified, "started:1", any_of(&started())),
            &key(),
        ))
        .await
        .expect_err("no stream");
    assert_eq!(refused.code(), Code::InvalidArgument);
    assert_eq!(refused.message(), "daemon-api-runner-stream-missing");
}

/// A child of the runner's session, minted with it as its owner.
const CHILD: &str = "5f0c7a52-3333-5333-8333-000000000003";

async fn child_minted(edge: &TestEdge) {
    use angzarr_embedded::CommandBookExt as _;
    use run_ports::Edge as _;
    let mint: sessions::SessionCommand = sessions::MintSession {
        harp: "calm-otter-dawn".to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/work/proj".to_string(),
        output_dir: "/out/calm-otter-dawn".to_string(),
        engine: "fake".to_string(),
        origin: sessions::Origin::Agent,
        depth: 1,
        owner: Some(sessions::SessionRef {
            project_id: "calm-otter".to_string(),
            session: SESSION.to_string(),
        }),
        started_at: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    }
    .into();
    edge.handle(angzarr_embedded::v1::CommandBook::command_of(
        session_cover(CHILD),
        &mint,
    ))
    .await
    .expect("the child minted");
}

/// `command` as the runner protocol carries it.
fn command_any(command: &sessions::SessionCommand) -> Any {
    let packed = command.to_any();
    Any {
        type_url: packed.type_url,
        value: packed.value,
    }
}

/// A command a runner sends to a session it owns is decided there and accepted; sent again under
/// its command id it is a duplicate and nothing more is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_to_a_child_it_owns_is_accepted_then_a_duplicate() {
    let world = World::new().await;
    child_minted(&world.edge).await;
    let child_pages = || async { session_events(&world.edge, CHILD).await.len() };
    let before = child_pages().await;
    let title: sessions::SessionCommand = sessions::SetSessionTitle {
        title: "a title".to_string(),
        requester: None,
    }
    .into();
    let send = || SendRequest {
        session: CHILD.to_string(),
        command_id: "5f0c7a52-4444-5444-8444-000000000004".to_string(),
        command: Some(command_any(&title)),
        tree: String::new(),
    };
    let first = world
        .client()
        .send(presenting(send(), &key()))
        .await
        .expect("sent")
        .into_inner();
    assert_eq!(
        first.answer,
        Some(send_response::Answer::Accepted(Accepted {
            delivery: WriteDelivery::Applied.into()
        }))
    );
    assert_eq!(child_pages().await, before + 1);
    let again = world
        .client()
        .send(presenting(send(), &key()))
        .await
        .expect("sent again")
        .into_inner();
    assert_eq!(
        again.answer,
        Some(send_response::Answer::Accepted(Accepted {
            delivery: WriteDelivery::Duplicate.into()
        }))
    );
    assert_eq!(child_pages().await, before + 1, "nothing more written");
}

/// A command the session refuses is answered as an OK response carrying the typed refusal rather
/// than a transport error (here a launch with no target the daemon could derive), and writes
/// nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_its_session_refuses_is_an_ok_answer_carrying_the_refusal() {
    let world = World::new().await;
    let before = world.session_pages().await;
    let launch: sessions::SessionCommand = sessions::LaunchChild::default().into();
    let answered = world
        .client()
        .send(presenting(
            SendRequest {
                session: String::new(),
                command_id: String::new(),
                command: Some(command_any(&launch)),
                tree: String::new(),
            },
            &key(),
        ))
        .await
        .expect("answered, not an error")
        .into_inner();
    let Some(send_response::Answer::Refused(refusal)) = answered.answer else {
        panic!("refused, not {:?}", answered.answer)
    };
    let typed = refusal.refusal.expect("the typed refusal");
    assert!(
        typed
            .type_url
            .ends_with("/ctxloom.sessions.v1.ChildTargetMissing"),
        "{}",
        typed.type_url
    );
    assert_eq!(world.session_pages().await, before, "nothing was written");
}

/// A Send whose session is not UUID text is refused as an invalid argument under its own
/// id-malformed code.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_naming_a_session_that_is_not_a_uuid_is_malformed() {
    let world = World::new().await;
    let title: sessions::SessionCommand = sessions::SetSessionTitle {
        title: "a title".to_string(),
        requester: None,
    }
    .into();
    let refused = world
        .client()
        .send(presenting(
            SendRequest {
                session: "not-a-uuid".to_string(),
                command_id: String::new(),
                command: Some(command_any(&title)),
                tree: String::new(),
            },
            &key(),
        ))
        .await
        .expect_err("malformed");
    assert_eq!(refused.code(), Code::InvalidArgument);
    assert_eq!(refused.message(), "daemon-api-runner-id-malformed");
}

/// A client that answers the same turn twice (it re-attached and was told it again) is recorded
/// fed once: the second `Took` of the sequence is a DUPLICATE and writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_took_for_the_same_sequence_is_a_duplicate() {
    use crate::runner::tests::{turn_due, Owes, Texts};
    use daemon_proto::runner::{turn_request, Open, Queued, Took, TurnRef, TurnRequest};
    use tokio::sync::mpsc;
    use tonic::codegen::tokio_stream::wrappers::ReceiverStream;

    let owes = Arc::new(Owes::default());
    owes.set(&run(), vec![turn_due(3, &["a"])]);
    let world = World::serving(records(Some(key().digest())), Some((owes, Arc::new(Texts)))).await;
    let before = world.run_pages().await;
    let answered = |run: String| async {
        let (up, receiver) = mpsc::channel(4);
        up.send(TurnRequest {
            kind: Some(turn_request::Kind::Open(Open {
                turn: Some(TurnRef {
                    run,
                    turn: "3".to_string(),
                }),
            })),
        })
        .await
        .unwrap();
        let mut down = world
            .client()
            .turn(presenting(ReceiverStream::new(receiver), &key()))
            .await
            .expect("the turn is served")
            .into_inner();
        down.message().await.unwrap().expect("the feed");
        up.send(TurnRequest {
            kind: Some(turn_request::Kind::Took(Took {
                message_id: "a".to_string(),
                queued: Queued::Written.into(),
            })),
        })
        .await
        .unwrap();
        // The stream ends once the fed record is written.
        assert!(down.message().await.unwrap().is_none());
    };
    answered(run()).await;
    assert_eq!(world.run_pages().await, before + 1, "recorded fed once");
    answered(run()).await;
    assert_eq!(
        world.run_pages().await,
        before + 1,
        "the second Took is a duplicate"
    );
}

/// A library command a runner sends outside its footprint is refused with the refusal's own stable
/// code and class, so the runner can tell "ask for a grant", "plan again" and "never" apart; the
/// status code is the one an unowned stream already answered, and nothing is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_library_command_outside_the_footprint_is_refused_with_its_code_and_class() {
    use library_tree::{LibraryCommand, ReplaceFile};
    let world = World::new().await;
    let before = world.run_pages().await;
    let replace: LibraryCommand = ReplaceFile {
        name: "users/me/library".to_string(),
        path: "content/a.md".to_string(),
        base_oid: "b".to_string(),
        new_oid: "n".to_string(),
        ..ReplaceFile::default()
    }
    .into();
    let packed = replace.to_any();
    let command = Any {
        type_url: packed.type_url,
        value: packed.value,
    };
    let refused = world
        .client()
        .send(presenting(
            SendRequest {
                session: String::new(),
                command_id: String::new(),
                command: Some(command),
                tree: String::new(),
            },
            &key(),
        ))
        .await
        .expect_err("refused");
    let info = angzarr_coordinator_grpc::error_info(&refused).expect("an ErrorInfo");
    assert_eq!(info.reason, "runs-application-footprint-wrong-stream");
    assert_eq!(
        info.metadata.get("class").map(String::as_str),
        Some("never")
    );
    assert_eq!(world.run_pages().await, before, "nothing was written");
}

const OWN: &str = "projects/calm-otter/checkouts/amber-owl/library";
const HOME: &str = "users/me/library";

fn grant(tree: &str, access: runs::GrantAccess, etag: bool) -> runs::TreeGrant {
    runs::TreeGrant {
        tree: tree.to_string(),
        paths: vec!["content/".to_string()],
        access,
        ops: vec![runs::GrantOp::ReplaceFile],
        etag_required: etag,
        max_changes: 0,
        origin: "default".to_string(),
    }
}

/// Write on the run's own checkout, read on the home library.
fn footprint(etag: bool) -> runs::Footprint {
    runs::Footprint {
        trees: vec![
            grant(OWN, runs::GrantAccess::Write, etag),
            grant(HOME, runs::GrantAccess::Read, false),
        ],
    }
}

fn replace_any(tree: &str, path: &str, base_oid: &str) -> Any {
    let replace: library_tree::LibraryCommand = library_tree::ReplaceFile {
        name: tree.to_string(),
        path: path.to_string(),
        base_oid: base_oid.to_string(),
        new_oid: "n".to_string(),
        evidence: library_tree::Evidence {
            tree_reads: true,
            ..library_tree::Evidence::default()
        },
        ..library_tree::ReplaceFile::default()
    }
    .into();
    let packed = replace.to_any();
    Any {
        type_url: packed.type_url,
        value: packed.value,
    }
}

fn send_to_tree(tree: &str, command: Any) -> SendRequest {
    SendRequest {
        session: String::new(),
        command_id: String::new(),
        command: Some(command),
        tree: tree.to_string(),
    }
}

/// The refusal's reason and class, as the runner reads them.
fn why(status: &tonic::Status) -> (String, String) {
    let info = angzarr_coordinator_grpc::error_info(status).expect("an ErrorInfo");
    (
        info.reason,
        info.metadata.get("class").cloned().unwrap_or_default(),
    )
}

/// A command to a tree is refused by what the footprint says, and the runner is told which of the three it is: ask for the grant, plan again, or never.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_library_command_to_a_tree_says_ask_replan_or_never() {
    let world = World::over(records_with(Some(key().digest()), Some(footprint(true)))).await;
    let before = world.run_pages().await;
    let send = |tree: &str, command: Any| {
        let mut client = world.client();
        let request = presenting(send_to_tree(tree, command), &key());
        async move { client.send(request).await.expect_err("refused") }
    };
    assert_eq!(
        why(&send(OWN, replace_any(OWN, "elsewhere/a.md", "b")).await),
        (
            "runs-application-footprint-path-outside".to_string(),
            "ask".to_string()
        ),
    );
    assert_eq!(
        why(&send(HOME, replace_any(HOME, "content/a.md", "b")).await),
        (
            "runs-application-footprint-no-grant".to_string(),
            "ask".to_string()
        ),
    );
    assert_eq!(
        why(&send(OWN, replace_any(OWN, "content/a.md", "")).await),
        (
            "runs-application-footprint-base-oid-required".to_string(),
            "replan".to_string()
        ),
    );
    assert_eq!(
        why(&send(OWN, replace_any(OWN, "../escape", "b")).await),
        (
            "runs-application-footprint-path-not-normal".to_string(),
            "never".to_string()
        ),
    );
    assert_eq!(world.run_pages().await, before, "nothing was written");
}

/// A command addressed to a session and a tree at once, and a fact for a tree with none named, are malformed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_naming_two_streams_or_no_tree_is_malformed() {
    let world = World::over(records_with(Some(key().digest()), Some(footprint(false)))).await;
    let both = SendRequest {
        session: CHILD.to_string(),
        ..send_to_tree(OWN, replace_any(OWN, "content/a.md", "b"))
    };
    let refused = world
        .client()
        .send(presenting(both, &key()))
        .await
        .expect_err("two streams");
    assert_eq!(refused.code(), Code::InvalidArgument);
    let none = RecordRequest {
        stream: OwnStream::Tree.into(),
        fact_id: "k".to_string(),
        fact: Some(any_of(&started())),
        tree: String::new(),
    };
    let refused = world
        .client()
        .record(presenting(none, &key()))
        .await
        .expect_err("no tree");
    assert_eq!(refused.message(), "daemon-api-runner-stream-missing");
}

/// A library fact on a tree the footprint only reads, or does not name, is refused with its code and class, and on the run's own writable tree it passes the gate.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_library_fact_off_the_footprint_says_ask() {
    let world = World::over(records_with(Some(key().digest()), Some(footprint(false)))).await;
    let step_done = || any_of(&library_tree::RecordStepDone::default());
    let record_on = |tree: &str| RecordRequest {
        stream: OwnStream::Tree.into(),
        fact_id: "done:1".to_string(),
        fact: Some(step_done()),
        tree: tree.to_string(),
    };
    for tree in [HOME, "projects/other/checkouts/x/library"] {
        let refused = world
            .client()
            .record(presenting(record_on(tree), &key()))
            .await
            .expect_err("refused");
        assert_eq!(
            why(&refused),
            (
                "runs-application-footprint-no-grant".to_string(),
                "ask".to_string()
            ),
            "{tree}"
        );
    }
    // The run's own tree: the gate lets it through to the kernel, which
    // answers as it does (it holds no such intent), never as a denial.
    let own = world
        .client()
        .record(presenting(record_on(OWN), &key()))
        .await;
    if let Err(status) = own {
        assert!(
            !why(&status).0.starts_with("runs-application-footprint"),
            "{status:?}"
        );
    }
}

const SITE: &str = "host-1";

/// The runs of `runs`, fronted by `fronted`, and one site's station holding `key()` at epoch 2.
struct WithStation {
    runs: Arc<MemoryRunRecords>,
    fronted: Option<Fronting>,
}

impl HolderRecords for WithStation {
    fn record<'a>(
        &'a self,
        holder: &'a run_ports::HolderId,
    ) -> angzarr_coordinator::angzarr_ports::BoxFuture<'a, Option<HolderRecord>> {
        Box::pin(async move {
            match holder.kind {
                run_ports::HolderKind::Run => {
                    let record = self.runs.get(&holder.root)?;
                    Some(HolderRecord {
                        principal: HolderPrincipal::Run(RunPrincipal {
                            facts: record.facts,
                            delegation_limit: record.delegation_limit,
                            footprint: record.footprint,
                            fronted_by: self.fronted.clone(),
                            live: true,
                        }),
                        urls: record.fact_urls,
                        bootstrap: record.bootstrap,
                        attach: record.attach,
                    })
                }
                run_ports::HolderKind::Site => (holder.root == SITE).then(|| HolderRecord {
                    principal: HolderPrincipal::Site(SitePrincipal {
                        site: SITE.to_string(),
                        kind: SiteKind::Host,
                        epoch: 2,
                        trees: Vec::new(),
                    }),
                    urls: Vec::new(),
                    bootstrap: bootstrap().digest(),
                    attach: Some(key().digest()),
                }),
            }
        })
    }

    fn issue<'a>(
        &'a self,
        _: &'a run_ports::HolderId,
        _: run_ports::TokenDigest,
    ) -> angzarr_coordinator::angzarr_ports::BoxFuture<'a, runs_application::Issued> {
        Box::pin(async { runs_application::Issued::Already })
    }
}

/// A station's request: its own bearer, and the run it acts for in the metadata, when it names one.
fn as_station<T>(message: T, acting_for: Option<&str>) -> Request<T> {
    let mut request = Request::new(message);
    let bearer = Bearer::compose_for(&run_ports::HolderId::site(SITE), &key());
    request.metadata_mut().insert(
        "authorization",
        format!("Bearer {}", bearer.expose()).parse().unwrap(),
    );
    if let Some(run) = acting_for {
        request
            .metadata_mut()
            .insert(runs_application::ACTING_FOR_METADATA, run.parse().unwrap());
    }
    request
}

async fn station_world(fronted: Option<Fronting>) -> World {
    let runs = records_with(Some(key().digest()), Some(footprint(false)));
    let holders: Arc<dyn HolderRecords> = Arc::new(WithStation {
        runs: Arc::clone(&runs),
        fronted,
    });
    World::holding(runs, None, Some(holders)).await
}

fn fronted_here() -> Option<Fronting> {
    Some(Fronting {
        site: SITE.to_string(),
        epoch: 2,
    })
}

/// A station that names the run it fronts writes as that run, inside its footprint alone: what the run could not write is refused with the same code, and what it could passes the gate.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_station_acting_for_its_run_writes_inside_that_runs_footprint_alone() {
    let world = station_world(fronted_here()).await;
    let refused = world
        .client()
        .send(as_station(
            send_to_tree(OWN, replace_any(OWN, "elsewhere/a.md", "b")),
            Some(&run()),
        ))
        .await
        .expect_err("outside the path set");
    assert_eq!(
        why(&refused),
        (
            "runs-application-footprint-path-outside".to_string(),
            "ask".to_string()
        )
    );
    let inside = world
        .client()
        .send(as_station(
            send_to_tree(OWN, replace_any(OWN, "content/a.md", "b")),
            Some(&run()),
        ))
        .await;
    if let Err(status) = inside {
        assert!(
            !why(&status).0.starts_with("runs-application-footprint"),
            "{status:?}"
        );
    }
}

/// A station that names no run, or a run it does not front, is unauthenticated, and a run that names another is too: nothing is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_station_is_unauthenticated_unless_it_acts_for_a_run_it_fronts() {
    let write = || send_to_tree(OWN, replace_any(OWN, "content/a.md", "b"));
    let world = station_world(fronted_here()).await;
    let before = world.run_pages().await;
    let alone = world
        .client()
        .send(as_station(write(), None))
        .await
        .expect_err("names no run");
    assert_eq!(alone.code(), Code::Unauthenticated);
    let by_run = world
        .client()
        .send({
            let mut request = presenting(write(), &key());
            request.metadata_mut().insert(
                runs_application::ACTING_FOR_METADATA,
                run().parse().unwrap(),
            );
            request
        })
        .await
        .expect_err("a run does not act for a run");
    assert_eq!(by_run.code(), Code::Unauthenticated);
    let elsewhere = station_world(Some(Fronting {
        site: "host-2".to_string(),
        epoch: 2,
    }))
    .await;
    let not_ours = elsewhere
        .client()
        .send(as_station(write(), Some(&run())))
        .await
        .expect_err("not fronted here");
    assert_eq!(not_ours.code(), Code::Unauthenticated);
    assert_eq!(world.run_pages().await, before);
}

/// A library fact recorded under its key and sent again is a DUPLICATE and writes nothing more; one with no key is refused, as a run's own are.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tree_fact_sent_twice_is_a_duplicate_and_one_with_no_key_is_refused() {
    let world = World::over(records_with(Some(key().digest()), Some(footprint(false)))).await;
    const INTENT: &str = "5f0c7a52-aaaa-5aaa-8aaa-000000000001";
    let mut intent = send_to_tree(OWN, replace_any(OWN, "content/a.md", ""));
    intent.command_id = INTENT.to_string();
    let sent = world
        .client()
        .send(presenting(intent, &key()))
        .await
        .expect("the intent is sent");
    let answer = sent.into_inner().answer;
    assert!(
        matches!(answer, Some(send_response::Answer::Accepted(_))),
        "{answer:?}"
    );
    let done = || RecordRequest {
        stream: OwnStream::Tree.into(),
        fact_id: "done:1".to_string(),
        fact: Some(any_of(&library_tree::RecordStepDone {
            request_id: INTENT.to_string(),
            step: 0,
            observed: Vec::new(),
            commit: String::new(),
            revision_failed: String::new(),
        })),
        tree: OWN.to_string(),
    };
    let first = world
        .client()
        .record(presenting(done(), &key()))
        .await
        .expect("recorded")
        .into_inner();
    assert_eq!(first.accepted, accepted(WriteDelivery::Applied));
    let again = world
        .client()
        .record(presenting(done(), &key()))
        .await
        .expect("recorded again")
        .into_inner();
    assert_eq!(again.accepted, accepted(WriteDelivery::Duplicate));
    let keyless = RecordRequest {
        fact_id: String::new(),
        ..done()
    };
    let refused = world
        .client()
        .record(presenting(keyless, &key()))
        .await
        .expect_err("a fact needs its key");
    assert_ne!(refused.code(), Code::Ok);
}

/// A run that holds a write grant on a tree is refused, at the gate and on the wire, each of the four messages that would bind it to an intent: the step's record, its failure, the tree's observation and the abandon of an intent. The run's record here is its fixture's with the step facts taken out, as the store's records of a write-granted run list none; each is answered as the kernel answers a domain it does not serve, so a runner learns nothing of what exists; nothing is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_is_refused_the_step_facts_the_observation_and_the_abandon_on_the_wire() {
    let records = records_with(Some(key().digest()), Some(footprint(false)));
    let mut record = records.get(&run()).expect("the run's record");
    record
        .fact_urls
        .retain(|url| !step_fact_urls().contains(url));
    records.launched(&run(), record);
    let world = World::over(records).await;
    let before = world.run_pages().await;
    let unserved = angzarr_coordinator_grpc::status_of(
        &EdgeCommands::new(Arc::clone(&world.edge)).unknown_domain(library_tree::LIBRARY_DOMAIN),
    );
    let fact = |fact: Any| RecordRequest {
        stream: OwnStream::Tree.into(),
        fact_id: "k".to_string(),
        fact: Some(fact),
        tree: OWN.to_string(),
    };
    let observed = library_tree::RecordTreeObserved {
        name: OWN.to_string(),
        kind: library_tree::TreeKind::Checkout,
        base_cause: String::new(),
        head_before: String::new(),
        head_after: String::new(),
        tree_after: String::new(),
        changes: Vec::new(),
        dirty_after: Vec::new(),
        baseline: false,
    };
    for refused in [
        fact(any_of(&library_tree::RecordStepDone::default())),
        fact(any_of(&library_tree::RecordStepFailed::default())),
        fact(any_of(&observed)),
    ] {
        let status = world
            .client()
            .record(presenting(refused, &key()))
            .await
            .expect_err("refused");
        assert_eq!(status.code(), unserved.code());
        assert_eq!(status.message(), unserved.message());
    }
    let abandon: library_tree::LibraryCommand = library_tree::AbandonIntent {
        name: OWN.to_string(),
        request_id: "5f0c7a52-aaaa-5aaa-8aaa-000000000001".to_string(),
        by_cause: "c".to_string(),
        writer: "w".to_string(),
    }
    .into();
    let packed = abandon.to_any();
    let status = world
        .client()
        .send(presenting(
            send_to_tree(
                OWN,
                Any {
                    type_url: packed.type_url,
                    value: packed.value,
                },
            ),
            &key(),
        ))
        .await
        .expect_err("refused");
    assert_eq!(status.code(), unserved.code());
    assert_eq!(status.message(), unserved.message());
    assert_eq!(world.run_pages().await, before, "nothing was written");
}
