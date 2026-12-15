//! Hook capture's composition over the real kernel: the in-process sink's
//! mapping of the edge's answers, and a hook's recording to the session its
//! harp names.

use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::testing::{Fault, FaultyStore, MemoryStore};
use angzarr_embedded::v1::{Cover, EventPage, Uuid};
use angzarr_embedded::{Answered, CommandBookExt, Failure, Rejected, StoreError};
use embedded_edge::EmbeddedEdge;
use hook_relay::HookAnswer;
use hook_relay::Recording;
use run_ports::{Arrival, CommandSink, Delivery, Edge, FactSink, Unserved};
use runs_application::observe;
use surface_ports::{HookEvent, ToolCall};

use crate::InProcessCore;
use ctxloom_compose::capture::*;
use run_ports::HeldFacts;

/// The session's resource name, as `CTXLOOM_SESSION` carries it (s3-Q3).
const SESSION: &str = "projects/amber-quiet-heron/sessions/amber-swift-owl";
const HARP: &str = "amber-swift-owl";

type Store = FaultyStore<MemoryStore>;
type TheEdge = EmbeddedEdge<crate::CoreStores<Store>>;

fn session_id() -> Uuid {
    Uuid::from_bytes(
        *sessions::SessionName::parse(SESSION)
            .unwrap()
            .id()
            .as_bytes(),
    )
}

/// The session's stable id, as text.
fn session_uid() -> String {
    sessions::SessionName::parse(SESSION).unwrap().uid()
}

/// The session's first run's stream root.
fn run_id() -> Uuid {
    runs::run_root(&session_uid(), 1)
}

fn run_cover() -> Cover {
    Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(run_id()),
        edition: None,
    }
}

fn session_cover() -> Cover {
    Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(session_id()),
        edition: None,
    }
}

/// A kernel with the session minted.
async fn world() -> (Store, Arc<TheEdge>) {
    let store = Store::default();
    let core = InProcessCore::start(store.clone()).await;
    let edge = core.edge();
    let mint = sessions::MintSession {
        harp: HARP.to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/w".to_string(),
        output_dir: "/o".to_string(),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Session,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    };
    edge.handle(angzarr_embedded::v1::CommandBook::command_of(
        session_cover(),
        &sessions::SessionCommand::from(mint),
    ))
    .await
    .unwrap();
    // The transcript is the run's (ruling "Capture"): its first run, enqueued.
    edge.handle(enqueue_book()).await.unwrap();
    (store, edge)
}

/// The command that enqueues the session's first run.
fn enqueue_book() -> angzarr_embedded::v1::CommandBook {
    angzarr_embedded::v1::CommandBook::command_of(
        run_cover(),
        &runs::RunCommand::from(runs::EnqueueRun {
            face: None,
            session: session_uid(),
            incarnation: 1,
            mode: runs::RunMode::Interactive,
            prompt_given: true,
            engine: "claude-code".to_string(),
            drivable_engines: vec!["claude-code".to_string()],
            credential: runs::CredentialEvidence {
                file_only: false,
                builtin_variables: Vec::new(),
                accepted_variables: Vec::new(),
                accepted_set: false,
            },
            fatal_findings: 0,
            fatal: Vec::new(),
            grant: None,
            untrusted_settings: Vec::new(),
            spec: None,
            session_runtime: String::new(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            location: None,
        }),
    )
}

fn prompt(id: &str) -> HookEvent {
    HookEvent {
        event: "turn_start".to_string(),
        prompt_id: id.to_string(),
        prompt: "echo hi".to_string(),
        ..HookEvent::default()
    }
}

fn book_of(event: &HookEvent) -> angzarr_embedded::v1::ReferenceBook {
    observe(event)[0].book(&session_id(), &run_id())
}

/// The pages of the run's stream: where the engine's observations are told.
async fn pages(edge: &TheEdge) -> Vec<EventPage> {
    edge.events(&run_cover(), 0).await.unwrap()
}

// ------------------------------------------------------------------ EdgeSink

/// The in-process sink applies a fact to the session's stream, and delivering the same fact again
/// answers a duplicate and adds no page.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_in_process_sink_applies_a_fact_and_answers_its_redelivery_duplicate() {
    let (_, edge) = world().await;
    let sink = EdgeSink::on(Arc::clone(&edge), tokio::runtime::Handle::current());
    let before = pages(&edge).await.len();
    let book = book_of(&prompt("p1"));
    // Delivered from inside a runtime, as the launcher would.
    assert_eq!(
        sink.deliver(book.clone(), None, Duration::from_secs(5)),
        Delivery::Applied
    );
    assert_eq!(pages(&edge).await.len(), before + 1);
    assert_eq!(
        sink.deliver(book, None, Duration::from_secs(5)),
        Delivery::Duplicate
    );
    assert_eq!(pages(&edge).await.len(), before + 1);
}

/// A fact addressed to a domain the edge does not serve is refused, not reported as unavailable, so
/// it is not retried.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_domain_the_edge_does_not_serve_is_refused_not_unavailable() {
    let (_, edge) = world().await;
    let sink = EdgeSink::on(edge, tokio::runtime::Handle::current());
    let mut book = book_of(&prompt("p1"));
    book.cover.as_mut().unwrap().aggregate = "nosuch".to_string();
    assert!(matches!(
        sink.deliver(book, None, Duration::from_secs(5)),
        Delivery::Refused { .. }
    ));
}

/// A capture fact addressed to a session the store has no record of is answered "no such session"
/// and never applied, as the daemon's listener answers it, while a live session's fact is applied
/// as ever (s4-Q14, H3 follow-up).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fact_to_a_session_with_no_record_is_no_such_session() {
    let (_, edge) = world().await;
    let sink = EdgeSink::on(edge, tokio::runtime::Handle::current());
    let nobody = Uuid::from_bytes(*uuid::Uuid::from_u128(7).as_bytes());
    let book = observe(&prompt("p1"))[0].book(
        &nobody,
        &runs::run_root(&uuid::Uuid::from_u128(7).to_string(), 1),
    );
    assert_eq!(
        sink.deliver(book, None, Duration::from_secs(5)),
        Delivery::NoSuchSession
    );
    assert_eq!(
        sink.deliver(book_of(&prompt("p1")), None, Duration::from_secs(5)),
        Delivery::Applied,
        "a live session's as ever"
    );
}

/// A fact that loses every optimistic-concurrency race is left unsettled, for its sender to hold
/// and resend: never dead-lettered, never dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fact_that_loses_every_race_is_left_unsettled() {
    let (store, edge) = world().await;
    store.fail(std::iter::repeat_n(
        Fault::Conflict,
        crate::core_link::RACE_RUNS.get() as usize,
    ));
    let sink = EdgeSink::on(edge, tokio::runtime::Handle::current());
    assert!(matches!(
        sink.deliver(book_of(&prompt("p1")), None, Duration::from_secs(5)),
        Delivery::Unavailable { .. }
    ));
}

/// An edge that never answers.
struct Silent;

impl Edge for Silent {
    async fn serve(
        &self,
        _: angzarr_embedded::v1::CommandBook,
        _: Arrival,
    ) -> Result<Answered, Unserved> {
        std::future::pending().await
    }

    async fn handle(
        &self,
        _: angzarr_embedded::v1::CommandBook,
    ) -> Result<Answered, Failure<Rejected>> {
        std::future::pending().await
    }

    async fn record(
        &self,
        _: angzarr_embedded::v1::ReferenceBook,
    ) -> Result<Answered, Failure<Rejected>> {
        std::future::pending().await
    }

    async fn events(&self, _: &Cover, _: u64) -> Result<Vec<EventPage>, StoreError> {
        Ok(Vec::new())
    }

    async fn head(&self, _: &Cover) -> Result<u64, StoreError> {
        Ok(0)
    }
}

/// A sink whose edge never answers gives up at its deadline with a timeout and does not wait for
/// the answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edge_that_never_answers_is_timed_out_at_the_deadline() {
    let sink = EdgeSink::on(Arc::new(Silent), tokio::runtime::Handle::current());
    let started = std::time::Instant::now();
    assert_eq!(
        sink.deliver(book_of(&prompt("p1")), None, Duration::from_millis(100)),
        Delivery::TimedOut
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// An edge that notes the runtime it was served on, then never answers.
struct Noting(std::sync::Mutex<Vec<tokio::runtime::Id>>);

impl Edge for Noting {
    async fn serve(
        &self,
        _: angzarr_embedded::v1::CommandBook,
        _: Arrival,
    ) -> Result<Answered, Unserved> {
        std::future::pending().await
    }

    async fn handle(
        &self,
        _: angzarr_embedded::v1::CommandBook,
    ) -> Result<Answered, Failure<Rejected>> {
        std::future::pending().await
    }

    async fn record(
        &self,
        _: angzarr_embedded::v1::ReferenceBook,
    ) -> Result<Answered, Failure<Rejected>> {
        self.0
            .lock()
            .unwrap()
            .push(tokio::runtime::Handle::current().id());
        std::future::pending().await
    }

    async fn events(&self, _: &Cover, _: u64) -> Result<Vec<EventPage>, StoreError> {
        Ok(Vec::new())
    }

    async fn head(&self, _: &Cover) -> Result<u64, StoreError> {
        Ok(0)
    }
}

/// A sink made `on` a runtime serves every delivery on that runtime, not on one built and dropped
/// per delivery: the edge's store keeps its connections on the runtime that made them, and loses
/// them (angzarr-store-sqlite-connection-lost) when it ends.
#[test]
fn a_sink_on_a_runtime_serves_every_delivery_on_it() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let edge = Arc::new(Noting(std::sync::Mutex::new(Vec::new())));
    let sink = EdgeSink::on(Arc::clone(&edge), runtime.handle().clone());
    for _ in 0..2 {
        assert_eq!(
            sink.deliver(book_of(&prompt("p1")), None, Duration::from_millis(50)),
            Delivery::TimedOut
        );
    }
    assert_eq!(*edge.0.lock().unwrap(), vec![runtime.handle().id(); 2]);
}

/// The sink of a hook process that has no listener answers unavailable, naming the missing
/// listener.
#[test]
fn the_sink_of_a_hook_process_without_a_listener_is_unavailable() {
    assert!(matches!(
        Unreachable.deliver(book_of(&prompt("p1")), None, Duration::from_secs(1)),
        Delivery::Unavailable { detail } if detail.contains("listener")
    ));
}

// ------------------------------------------------------------- HookRecording

fn answer(event: HookEvent) -> HookAnswer {
    HookAnswer {
        event: Some(event),
        ..HookAnswer::default()
    }
}

/// The not-recorded report an [`Unrecorded`] is (a test's expectation).
fn dropped(unrecorded: &hook_relay::Unrecorded) -> &hook_relay::NotRecorded {
    match unrecorded {
        hook_relay::Unrecorded::Dropped(dropped) => dropped,
        other => panic!("not dropped: {other:?}"),
    }
}

fn batch() -> HookEvent {
    HookEvent {
        event: "post_tool_batch".to_string(),
        prompt_id: "p1".to_string(),
        tool_calls: ["a", "b"]
            .iter()
            .map(|id| ToolCall {
                tool: "Bash".to_string(),
                tool_use_id: (*id).to_string(),
                input: "{}".to_string(),
                response: "hi".to_string(),
                ..ToolCall::default()
            })
            .collect(),
        ..HookEvent::default()
    }
}

/// A hook records each of its observations on the session its environment names, and the engine
/// firing the same hook again records each only once; no session directory exists, since a hook's
/// session comes from its run's environment (ruling 87).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hook_records_its_observations_on_the_session_its_harp_names() {
    let (_, edge) = world().await;
    let recording = HookRecording::new(
        EdgeSink::on(Arc::clone(&edge), tokio::runtime::Handle::current()),
        RunIds::from_environment(Some(SESSION), Some("1")),
    );
    let before = pages(&edge).await.len();
    assert!(recording
        .record("PostToolBatch", HARP, &answer(batch()))
        .is_empty());
    assert_eq!(pages(&edge).await.len(), before + 2);
    // The engine fires it again: recorded once.
    assert!(recording
        .record("PostToolBatch", HARP, &answer(batch()))
        .is_empty());
    assert_eq!(pages(&edge).await.len(), before + 2);
}

/// A hook with no listener names each observation it could not record by its key, saying the
/// listener is not running for the first and that the rest were not tried.
#[test]
fn a_hook_with_no_listener_names_each_observation_it_could_not_record() {
    let recording = HookRecording::new(
        Unreachable,
        RunIds::from_environment(Some(SESSION), Some("1")),
    );
    let missed = recording.record("PostToolBatch", HARP, &answer(batch()));
    let what: Vec<&str> = missed.iter().map(|m| dropped(m).what.as_str()).collect();
    assert_eq!(
        what,
        [
            format!("hook:tool:{}:a", session_uid()),
            format!("hook:tool:{}:b", session_uid())
        ]
    );
    assert!(
        dropped(&missed[0]).why.contains("listener is not running"),
        "{missed:?}"
    );
    assert!(dropped(&missed[1]).why.contains("not tried"), "{missed:?}");
}

/// A hook whose run names no session records nothing and says so, naming the harp.
#[test]
fn a_hook_whose_run_names_no_session_records_nothing_and_says_so() {
    let recording = HookRecording::new(Unreachable, RunIds::from_environment(None, None));
    let missed = recording.record("UserPromptSubmit", HARP, &answer(prompt("p1")));
    assert_eq!(missed.len(), 1);
    assert!(dropped(&missed[0]).why.contains(HARP), "{missed:?}");
}

/// A hook answer with no event, or with an event that yields no observation, records nothing and
/// reports nothing missed.
#[test]
fn an_answer_without_an_event_or_an_observable_one_records_nothing() {
    let recording = HookRecording::new(
        Unreachable,
        RunIds::from_environment(Some(SESSION), Some("1")),
    );
    assert!(recording
        .record("Stop", HARP, &HookAnswer::default())
        .is_empty());
    let silent = HookEvent {
        event: "pre_tool".to_string(),
        ..HookEvent::default()
    };
    assert!(recording
        .record("PreToolUse", HARP, &answer(silent))
        .is_empty());
}

const A_BEARER: &str = "r.0a1b2c3d-0000-4000-8000-000000000001.abababababababababababababababababababababababababababababababab"; // gitleaks:allow

fn a_book() -> angzarr_embedded::v1::ReferenceBook {
    angzarr_embedded::v1::ReferenceBook::default()
}

/// A certificate value in the form the run puts in the environment (a DER
/// SEQUENCE, base64); the tests that reach no handshake need no real one.
/// What the sinks under test offer.
fn offer() -> daemon_proto::Packages {
    daemon_proto::Packages::of(["ctxloom.v1"])
}

const A_CERT: &str = "MAMBAgM=";
const ENDPOINT: &str = "https://127.0.0.1:9";

/// The hook's environment makes the listener sink only when endpoint, bearer and certificate are
/// all present and well formed; any missing or malformed part makes an unreachable sink.
#[test]
fn the_hook_environment_makes_the_listener_sink_only_when_it_is_whole() {
    let whole = HookSink::from_environment(Some(ENDPOINT), Some(A_BEARER), Some(A_CERT), offer());
    assert!(matches!(whole, HookSink::Listener(_)));
    let unreachable = |endpoint, bearer, cert| {
        matches!(
            HookSink::from_environment(endpoint, bearer, cert, offer()),
            HookSink::Unreachable(_)
        )
    };
    assert!(unreachable(None, Some(A_BEARER), Some(A_CERT)));
    assert!(unreachable(Some(""), Some(A_BEARER), Some(A_CERT)));
    assert!(unreachable(Some(ENDPOINT), None, Some(A_CERT)));
    assert!(unreachable(Some(ENDPOINT), Some(""), Some(A_CERT)));
    assert!(unreachable(Some(ENDPOINT), Some("no-dot"), Some(A_CERT)));
    assert!(unreachable(
        Some(ENDPOINT),
        Some("run.nothex"),
        Some(A_CERT)
    ));
}

/// An endpoint and bearer with no usable certificate are a typed refusal, said as not recorded,
/// that sends nothing and never leaks the bearer: no fallback to plaintext or to the system's
/// roots.
#[test]
fn a_missing_or_garbled_certificate_is_refused_and_nothing_is_sent() {
    for (cert, why) in [
        (None, "not set"),
        (Some(""), "not set"),
        (Some("!!!!"), "not a certificate"),
        (Some("AAAA"), "not a certificate"),
    ] {
        let sink = HookSink::from_environment(Some(&closed_url()), Some(A_BEARER), cert, offer());
        assert!(matches!(sink, HookSink::Refused(_)), "{cert:?}");
        match sink.deliver(a_book(), None, Duration::from_secs(5)) {
            Delivery::Unavailable { detail } => {
                assert!(detail.contains("CTXLOOM_TLS_CERT"), "{detail}");
                assert!(detail.contains(why), "{detail}");
                assert!(!detail.contains(A_BEARER), "{detail}");
            }
            other => panic!("{cert:?}: {other:?}"),
        }
    }
}

/// An http endpoint is refused by the sink whatever else is set, so there is no downgrade from TLS.
#[test]
fn a_plaintext_endpoint_is_refused_not_dialed() {
    let sink = HookSink::from_environment(
        Some("http://127.0.0.1:9"),
        Some(A_BEARER),
        Some(A_CERT),
        offer(),
    );
    match sink.deliver(a_book(), None, Duration::from_secs(5)) {
        Delivery::Unavailable { detail } => assert!(detail.contains("plaintext"), "{detail}"),
        other => panic!("{other:?}"),
    }
}

/// A hook sink built from an environment with nothing set answers unavailable and says the listener
/// is not running.
#[test]
fn an_unreachable_hook_sink_says_the_listener_is_not_running() {
    let sink = HookSink::from_environment(None, None, None, offer());
    match sink.deliver(a_book(), None, Duration::from_secs(1)) {
        Delivery::Unavailable { detail } => assert!(detail.contains("not running"), "{detail}"),
        other => panic!("{other:?}"),
    }
}

/// A listener sink at a port nobody listens on answers unavailable saying it cannot reach the
/// daemon, and never puts the bearer in the message.
#[test]
fn a_listener_hook_sink_at_a_dead_port_is_unavailable_and_keeps_the_bearer_out() {
    let sink =
        HookSink::from_environment(Some(&closed_url()), Some(A_BEARER), Some(A_CERT), offer());
    match sink.deliver(a_book(), None, Duration::from_secs(5)) {
        Delivery::Unavailable { detail } => {
            assert!(detail.contains("cannot reach"), "{detail}");
            assert!(!detail.contains(A_BEARER), "{detail}");
        }
        other => panic!("{other:?}"),
    }
}

/// A hook recording over a dead listener says the daemon is unreachable for the first observation
/// and marks the rest not tried, instead of dialing again for each.
#[test]
fn a_hook_recording_over_a_dead_listener_says_unavailable_once_and_stops_trying() {
    let sink =
        HookSink::from_environment(Some(&closed_url()), Some(A_BEARER), Some(A_CERT), offer());
    let recording = HookRecording::new(sink, RunIds::from_environment(Some(SESSION), Some("1")));
    let missed = recording.record("PostToolBatch", HARP, &answer(batch()));
    assert_eq!(missed.len(), 2);
    assert!(
        dropped(&missed[0]).why.contains("cannot reach"),
        "{missed:?}"
    );
    assert!(dropped(&missed[1]).why.contains("not tried"), "{missed:?}");
}

/// A loopback URL nobody listens on: a port that was bound, then released.
fn closed_url() -> String {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    format!("https://127.0.0.1:{port}")
}

// ------------------------------------------------- RunIds (review finding 6)

/// A hook's session is the run's, as its environment names it, never read from a file in the
/// session's directory, so the same id comes back whatever harp the hook says and a rename does not
/// lose it (ruling 87).
#[test]
fn a_hooks_session_is_the_one_its_environment_names_whatever_the_harp() {
    let ids = RunIds::from_environment(Some(SESSION), Some("1"));
    assert_eq!(ids.session_of(HARP), Some(session_id()));
    assert_eq!(ids.session_of("renamed-since"), Some(session_id()));
}

/// `CTXLOOM_SESSION` carries the session's resource name, and the hook derives the stable UUIDv5
/// the session's stream is rooted on from it, with no second variable and no lookup (s3-Q3).
#[test]
fn a_hooks_session_is_the_uuidv5_of_the_resource_name_its_environment_names() {
    let name = "projects/amber-quiet-heron/sessions/amber-swift-owl";
    let id = sessions::SessionName::parse(name).unwrap().id();
    assert_eq!(
        RunIds::from_environment(Some(name), None).session_of(HARP),
        Some(Uuid::from_bytes(*id.as_bytes()))
    );
}

/// An environment with no session, an empty one or one that is not a session resource name yields
/// no session id.
#[test]
fn an_environment_that_names_no_usable_session_is_none() {
    for held in [
        None,
        Some(""),
        Some("not-a-name"),
        Some("projects/x/sessions/"),
    ] {
        assert_eq!(
            RunIds::from_environment(held, None).session_of(HARP),
            None,
            "{held:?}"
        );
    }
}

/// The daemon's listener over `edge`: the user's gate for `bearer`, on a
/// loopback port, with a fresh certificate; and the discovery it would
/// write.
async fn a_daemon(
    edge: &Arc<TheEdge>,
    bearer: &run_ports::Token,
) -> (hook_listener::HookListener, run_ports::Discovery) {
    let identity = local_tls::mint(
        &local_tls::CertNames::dialing(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
        std::time::SystemTime::now(),
        std::time::Duration::from_secs(3_600),
    )
    .unwrap();
    let listener = hook_listener::HookListener::serve_tcp_gated(
        Arc::clone(edge),
        runs_application::UserGate::new(bearer),
        "127.0.0.1:0".parse().unwrap(),
        (identity.clone(), bearer.digest()),
    )
    .await
    .unwrap();
    let discovery = run_ports::Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 1,
        endpoint: format!("https://127.0.0.1:{}", listener.local_addr().port()),
        cert: identity.public().clone(),
        bearer: bearer.clone(),
        home: "/home/u".to_string(),
    };
    (listener, discovery)
}

/// At the daemon a hook presents the user bearer its discovery file names (the run's own bearer is
/// not asked for), and a discovery whose bearer the daemon did not mint is refused and delivers
/// nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hook_presents_the_user_bearer_its_discovery_names_to_the_daemon() {
    let (_store, edge) = world().await;
    let minted = run_ports::Token::from_bytes([5; 32]);
    let (listener, discovery) = a_daemon(&edge, &minted).await;
    let before = pages(&edge).await.len();
    let stale = run_ports::Discovery {
        bearer: run_ports::Token::from_bytes([6; 32]),
        ..discovery.clone()
    };
    let deliver = |discovery: run_ports::Discovery, id: &'static str| {
        tokio::task::spawn_blocking(move || {
            daemon_sink(discovery, offer()).deliver(
                book_of(&prompt(id)),
                None,
                Duration::from_secs(10),
            )
        })
    };
    assert_eq!(deliver(discovery, "p1").await.unwrap(), Delivery::Applied);
    assert_eq!(pages(&edge).await.len(), before + 1);
    assert!(matches!(
        deliver(stale, "p2").await.unwrap(),
        Delivery::Refused { .. }
    ));
    assert_eq!(pages(&edge).await.len(), before + 1, "nothing more");
    listener.stop().await.unwrap();
}

/// A held command is delivered to the daemon its discovery names by the same user bearer: the same
/// key again is a duplicate, and a bearer the daemon did not mint leaves it held rather than set
/// aside, since a later discovery read may fix the credential.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_command_is_delivered_to_the_daemon_its_discovery_names() {
    let (_store, edge) = world().await;
    let minted = run_ports::Token::from_bytes([5; 32]);
    let (listener, discovery) = a_daemon(&edge, &minted).await;
    let stale = run_ports::Discovery {
        bearer: run_ports::Token::from_bytes([6; 32]),
        ..discovery.clone()
    };
    let command = run_ports::HeldCommand::of_book(
        OWN,
        "projects/amber-quiet-heron/sessions/brisk-copper-moth",
        "cmd:1",
        &angzarr_embedded::v1::CommandBook::command_of(
            angzarr_embedded::v1::Cover {
                aggregate: trust::TRUST_DOMAIN.to_string(),
                root: Some(angzarr_embedded::v1::Uuid::from_bytes([9; 16])),
                edition: None,
            },
            &trust::TrustCommand::from(trust::GrantTrust {
                name: "p".to_string(),
                project_id: "id".to_string(),
                etag: "e".to_string(),
                current_etag: "e".to_string(),
                actor: trust::Actor {
                    user: "u".to_string(),
                },
            }),
        )
        .with_id(angzarr_embedded::v1::Uuid::from_bytes([7; 16])),
        None,
    );
    let deliver = |discovery: run_ports::Discovery| {
        let command = command.clone();
        tokio::task::spawn_blocking(move || {
            daemon_sink(discovery, offer()).deliver_command(&command, Duration::from_secs(10))
        })
    };
    assert_eq!(deliver(discovery.clone()).await.unwrap(), Delivery::Applied);
    assert_eq!(deliver(discovery).await.unwrap(), Delivery::Duplicate);
    assert!(matches!(
        deliver(stale).await.unwrap(),
        Delivery::Unavailable { .. }
    ));
    listener.stop().await.unwrap();
}

// ------------------------------------------- HoldingRecording (s4-Q14, H2)

/// The hook's own stamp, and an older and a newer daemon's.
const OWN: &str = "v0.2.0-aaaaaaa";
const OLDER: &str = "v0.1.0-bbbbbbb";

/// The daemon a test's hook reaches: none, or one of `stamp` over the
/// in-process edge; the waits it was asked for, and what it runs inside its
/// first delivery (another hook of the session, forcing their race).
struct Reaching {
    daemon: Option<(String, Arc<TheEdge>)>,
    runtime: Option<tokio::runtime::Handle>,
    waits: std::sync::Mutex<Vec<Duration>>,
    during: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Reaching {
    fn none() -> Reaching {
        Reaching {
            daemon: None,
            runtime: None,
            waits: std::sync::Mutex::new(Vec::new()),
            during: std::sync::Mutex::new(None),
        }
    }

    fn daemon(stamp: &str, edge: &Arc<TheEdge>) -> Reaching {
        Reaching {
            daemon: Some((stamp.to_string(), Arc::clone(edge))),
            runtime: Some(tokio::runtime::Handle::current()),
            ..Reaching::none()
        }
    }
}

/// The in-process sink, running `during` inside its first delivery.
struct Racing {
    sink: EdgeSink<TheEdge>,
    during: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl FactSink for Racing {
    fn deliver(
        &self,
        book: angzarr_embedded::v1::ReferenceBook,
        offer: Option<&daemon_proto::Packages>,
        within: Duration,
    ) -> Delivery {
        let during = self.during.lock().unwrap().take();
        if let Some(during) = during {
            during();
        }
        self.sink.deliver(book, offer, within)
    }
}

impl CommandSink for Racing {
    fn deliver_command(&self, _: &run_ports::HeldCommand, _: Duration) -> Delivery {
        panic!("this test holds no command")
    }
}

impl HookReach for Reaching {
    type Sink = Racing;

    fn reach(&self, wait: Duration) -> Option<(String, Racing)> {
        self.waits.lock().unwrap().push(wait);
        let (stamp, edge) = self.daemon.as_ref()?;
        let runtime = self.runtime.clone()?;
        Some((
            stamp.clone(),
            Racing {
                sink: EdgeSink::on(Arc::clone(edge), runtime),
                during: std::sync::Mutex::new(self.during.lock().unwrap().take()),
            },
        ))
    }
}

/// A home's holds on a temporary file system.
fn spool() -> fact_spool::Spool {
    let fs = Arc::new(file_system::Rooted::temp().unwrap());
    let home = std::path::PathBuf::from(os::host().flavor().from_top("/home/a"));
    fact_spool::Spool::at_home(fs, &home)
}

fn holding(
    reach: Reaching,
    held: &fact_spool::Spool,
) -> HoldingRecording<Reaching, fact_spool::Spool, RunIds> {
    HoldingRecording::new(
        reach,
        held.clone(),
        RunIds::from_environment(Some(SESSION), Some("1")),
        OWN,
        SESSION,
        offer(),
        std::time::Instant::now(),
    )
}

fn root() -> uuid::Uuid {
    uuid::Uuid::from_slice(&session_id().value).unwrap()
}

/// What the session's hold holds, by external id, in order.
fn held_ids(held: &fact_spool::Spool) -> Vec<String> {
    let batch = held.take(&root()).unwrap().expect("no other taker");
    batch
        .entries()
        .iter()
        .map(|entry| match entry {
            run_ports::HeldEntry::Fact(fact) => fact.external_id.clone(),
            run_ports::HeldEntry::Gap(gap) => format!("gap:{}", gap.external_id),
            run_ports::HeldEntry::Command(command) => format!("cmd:{}", command.key),
        })
        .collect()
}

fn external_ids(event: &HookEvent) -> Vec<String> {
    observe(event)
        .iter()
        .map(|o| o.external_id(&session_id()))
        .collect()
}

/// The outbox signals one flush of the session's hold said of `delivered`,
/// the capture facts it sent, as the session's stream records them: "draining"
/// after the first (said once a record settled), keyed by it, and "flushed"
/// last, keyed by the last.
fn signalled(delivered: Vec<String>) -> Vec<String> {
    let root = root().hyphenated().to_string();
    vec![
        format!("outbox-draining:{root}:{}", delivered[0]),
        format!("outbox-flushed:{root}:{}", delivered[delivered.len() - 1]),
    ]
}

/// The external ids of the facts the session's stream recorded (the bind and
/// the outbox signals), in order.
async fn signals(edge: &TheEdge) -> Vec<String> {
    external_ids_of(edge.events(&session_cover(), 0).await.unwrap())
}

/// The external ids of the facts the run's stream recorded (what the engine's
/// hooks observed), in order.
async fn recorded(edge: &TheEdge) -> Vec<String> {
    external_ids_of(pages(edge).await)
}

fn external_ids_of(pages: Vec<EventPage>) -> Vec<String> {
    pages
        .iter()
        .filter_map(|page| match page.meta.as_ref()?.causation.as_ref()? {
            angzarr_embedded::v1::event_meta::Causation::Fact(fact) => {
                match fact.provenance.as_ref()? {
                    angzarr_embedded::v1::fact_cause::Provenance::External(origin) => {
                        Some(origin.external_id.clone())
                    }
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

/// A SessionStart's bind of the engine's conversation reaches the daemon as every capture fact
/// does, and the session is bound to it, none written in the hook's own process (owner 2026-11-15,
/// H-Q9).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_starts_bind_is_delivered_to_the_daemon_and_binds_the_session() {
    let (_, edge) = world().await;
    let start = HookEvent {
        event: "session_start".to_string(),
        native_session: "native-9".to_string(),
        transcript: "/t/native-9.jsonl".to_string(),
        source: "startup".to_string(),
        ..HookEvent::default()
    };
    let said = holding(Reaching::daemon(OWN, &edge), &spool()).record(
        "SessionStart",
        HARP,
        &answer(start),
    );
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(
        signals(&edge).await,
        [format!("bind:{}:native-9", session_uid())]
    );
    assert!(recorded(&edge).await.is_empty(), "a bind is the session's");
}

/// A hook whose daemon is older than it holds its facts, delivers nothing, and says each is held,
/// naming both versions (H-Q1).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hook_newer_than_its_daemon_holds_its_facts_and_says_so() {
    let (_, edge) = world().await;
    let held = spool();
    let before = pages(&edge).await.len();
    let said = holding(Reaching::daemon(OLDER, &edge), &held).record(
        "PostToolBatch",
        HARP,
        &answer(batch()),
    );
    assert_eq!(pages(&edge).await.len(), before, "nothing delivered");
    assert_eq!(held_ids(&held), external_ids(&batch()));
    assert_eq!(said.len(), 2);
    for unrecorded in &said {
        let hook_relay::Unrecorded::Held { harp, why, .. } = unrecorded else {
            panic!("held: {unrecorded:?}")
        };
        assert_eq!(harp, HARP);
        assert!(why.contains(OLDER) && why.contains(OWN), "{why}");
    }
}

/// A hook that reaches no daemon (none serves, none could be started) holds its fact and says why,
/// having asked for at most a client's spawn wait (H-Q2).
#[test]
fn a_hook_that_reaches_no_daemon_holds_and_says_why() {
    let held = spool();
    let recording = holding(Reaching::none(), &held);
    let said = recording.record("UserPromptSubmit", HARP, &answer(prompt("p1")));
    assert_eq!(held_ids(&held), external_ids(&prompt("p1")));
    let [hook_relay::Unrecorded::Held { why, .. }] = said.as_slice() else {
        panic!("one held: {said:?}")
    };
    assert!(
        why.contains("no ctxloom daemon could be reached or started within 10s"),
        "{why}"
    );
    let waits = recording.reach.waits.lock().unwrap().clone();
    assert_eq!(waits.len(), 1);
    assert!(
        waits[0] <= ctxloom_compose::daemon::SPAWN_WAIT,
        "a spawn waits at most a client's wait: {waits:?}"
    );
}

/// The spawn wait is what the hook's bound leaves after a delivery margin: ten seconds, or the
/// engine's own budget where shorter (MessageDisplay's five), and none when the bound is no longer
/// than the margin.
#[test]
fn a_hooks_spawn_wait_is_what_its_bound_leaves() {
    assert_eq!(
        hook_bound("UserPromptSubmit"),
        ctxloom_compose::daemon::HOOK_BOUND
    );
    assert_eq!(hook_bound("MessageDisplay"), Duration::from_secs(5));
    let start = std::time::Instant::now();
    let wait = spawn_wait(&Deadline(start + hook_bound("UserPromptSubmit")));
    assert!(
        wait <= ctxloom_compose::daemon::SPAWN_WAIT && wait > Duration::from_secs(7),
        "{wait:?}"
    );
    assert_eq!(
        spawn_wait(&Deadline(start + ctxloom_compose::daemon::DELIVERY_MARGIN)),
        Duration::ZERO
    );
}

/// An up-to-date hook delivers its session's hold first, in held order, then its own fact, and the
/// hold is gone (H-Q5 revised).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_up_to_date_hook_delivers_what_its_session_holds_then_its_own() {
    let (_, edge) = world().await;
    let held = spool();
    holding(Reaching::daemon(OLDER, &edge), &held).record(
        "UserPromptSubmit",
        HARP,
        &answer(prompt("p1")),
    );
    let before = recorded(&edge).await;
    let said = holding(Reaching::daemon(OWN, &edge), &held).record(
        "PostToolBatch",
        HARP,
        &answer(batch()),
    );
    assert!(said.is_empty(), "{said:?}");
    let now = recorded(&edge).await;
    assert_eq!(
        now[before.len()..].to_vec(),
        [external_ids(&prompt("p1")), external_ids(&batch())].concat()
    );
    assert_eq!(
        signals(&edge).await,
        signalled(external_ids(&prompt("p1"))),
        "the flush of the hold said it"
    );
    assert!(held.is_empty(&root()).unwrap(), "nothing is held");
}

/// Two hooks of one session at once, over the real hold and its lock: the second, firing inside the
/// first's delivery, cannot take the hold so it holds behind, and the first delivers it before its
/// own, each fact once in held order.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_hooks_of_one_session_at_once_record_each_fact_once_in_held_order() {
    let (_, edge) = world().await;
    let held = spool();
    let (first_edge, first_held) = (Arc::clone(&edge), held.clone());
    tokio::task::spawn_blocking(move || {
        holding(Reaching::daemon(OLDER, &first_edge), &first_held).record(
            "UserPromptSubmit",
            HARP,
            &answer(prompt("p1")),
        )
    })
    .await
    .unwrap();
    let before = recorded(&edge).await;
    let (second_said, told) = std::sync::mpsc::channel();
    let reach = Reaching::daemon(OWN, &edge);
    {
        let (edge, held) = (Arc::clone(&edge), held.clone());
        *reach.during.lock().unwrap() = Some(Box::new(move || {
            let said = holding(Reaching::daemon(OWN, &edge), &held).record(
                "UserPromptSubmit",
                HARP,
                &answer(prompt("p2")),
            );
            second_said.send(said).unwrap();
        }));
    }
    let first_held = held.clone();
    let first = tokio::task::spawn_blocking(move || {
        holding(reach, &first_held).record("PostToolBatch", HARP, &answer(batch()))
    })
    .await
    .unwrap();
    let second = told.recv().unwrap();
    assert!(
        matches!(
            second.as_slice(),
            [hook_relay::Unrecorded::HeldBehind { .. }]
        ),
        "{second:?}"
    );
    assert!(first.is_empty(), "{first:?}");
    let now = recorded(&edge).await;
    assert_eq!(
        now[before.len()..].to_vec(),
        [
            external_ids(&prompt("p1")),
            external_ids(&prompt("p2")),
            external_ids(&batch())
        ]
        .concat()
    );
    // Two takes of one flush: each says its own "draining", after its first
    // record settled; the one "flushed" closes the flush, keyed by the last
    // key it went through.
    assert_eq!(
        signals(&edge).await,
        [
            signalled(external_ids(&prompt("p1")))[..1].to_vec(),
            signalled(external_ids(&prompt("p2")))
        ]
        .concat()
    );
    assert!(held.is_empty(&root()).unwrap());
}

// ----------------------------- the fold is fresh (owner, H3's condition)

type SqliteEdge =
    EmbeddedEdge<crate::CoreStores<angzarr_embedded::angzarr_store_sqlite::SqliteStore>>;

/// The daemon's listener over `edge` (any core), as [`a_daemon`] serves one.
async fn listening<E: Edge + 'static>(
    edge: &Arc<E>,
    bearer: &run_ports::Token,
) -> (hook_listener::HookListener, run_ports::Discovery) {
    let identity = local_tls::mint(
        &local_tls::CertNames::dialing(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
        std::time::SystemTime::now(),
        std::time::Duration::from_secs(3_600),
    )
    .unwrap();
    let listener = hook_listener::HookListener::serve_tcp_gated(
        Arc::clone(edge),
        runs_application::UserGate::new(bearer),
        "127.0.0.1:0".parse().unwrap(),
        (identity.clone(), bearer.digest()),
    )
    .await
    .unwrap();
    let discovery = run_ports::Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 1,
        endpoint: format!("https://127.0.0.1:{}", listener.local_addr().port()),
        cert: identity.public().clone(),
        bearer: bearer.clone(),
        home: "/home/u".to_string(),
    };
    (listener, discovery)
}

/// The mint of the session `SESSION` names, as a command book.
fn mint_book() -> angzarr_embedded::v1::CommandBook {
    let mint = sessions::MintSession {
        harp: HARP.to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/w".to_string(),
        output_dir: "/o".to_string(),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Session,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    };
    angzarr_embedded::v1::CommandBook::command_of(
        session_cover(),
        &sessions::SessionCommand::from(mint),
    )
}

/// A fact is decided on its aggregate's stream folded fresh from the store, so a session another
/// process minted just after the listener answered "no such session" is applied on the very next
/// delivery and not refused from a cached fold (owner's condition for H3).
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_another_process_minted_a_moment_ago_is_seen_by_the_listener() {
    let fs = Arc::new(file_system::Rooted::temp().unwrap());
    let open = || async {
        ctxloom_store_sqlite::Stores::new(fs.clone(), "/home/u")
            .open()
            .await
            .unwrap()
    };
    let daemon = InProcessCore::start(open().await).await;
    let other = InProcessCore::start(open().await).await;
    let edge: Arc<SqliteEdge> = daemon.edge();
    let bearer = run_ports::Token::from_bytes([5; 32]);
    let (listener, discovery) = listening(&edge, &bearer).await;
    let deliver = |id: &'static str| {
        let discovery = discovery.clone();
        tokio::task::spawn_blocking(move || {
            daemon_sink(discovery, offer()).deliver(
                book_of(&prompt(id)),
                None,
                Duration::from_secs(10),
            )
        })
    };
    assert_eq!(deliver("p0").await.unwrap(), Delivery::NoSuchSession);
    other.edge().handle(mint_book()).await.unwrap();
    other.edge().handle(enqueue_book()).await.unwrap();
    assert_eq!(
        deliver("p1").await.unwrap(),
        Delivery::Applied,
        "the mint the other handle committed is in the fold"
    );
    let recorded = edge.events(&run_cover(), 0).await.unwrap();
    assert!(
        recorded.iter().any(|page| matches!(
            page.meta.as_ref().and_then(|m| m.causation.as_ref()),
            Some(angzarr_embedded::v1::event_meta::Causation::Fact(fact))
                if matches!(
                    fact.provenance.as_ref(),
                    Some(angzarr_embedded::v1::fact_cause::Provenance::External(o))
                        if o.external_id.ends_with(":p1")
                )
        )),
        "the prompt is recorded on the daemon's store"
    );
    listener.stop().await.unwrap();
}
