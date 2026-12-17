//! The hook listener end to end: a real loopback TCP port (port 0), the
//! generated `Handle` client with the user bearer in `authorization`, the
//! real kernel (`App` over an in-memory store) behind the user daemon's real
//! gate (the per-run `HookGate` is gone: slice 4 U7, owner ruling s4-Q3). Each test
//! forces the interleaving it concerns: a run ends between two calls, a stop
//! is awaited, a client call is made from a thread while the one that drives
//! the runtime is blocked; none waits for a time.

use std::sync::{Arc, Mutex};

use angzarr_embedded::testing::{MemoryStore, Samples};
use angzarr_embedded::v1::{
    fact_page, CommandBook, Cover, DeliveryOutcome, FactOrigin, FactPage, ReferenceBook, Uuid,
};
use angzarr_embedded::{Any, CommandBookExt, OnRetryable, Registry};
use angzarr_embedded_host::config::Expose;
use angzarr_embedded_host::App;
use angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_client::CommandHandlerCoordinatorServiceClient;
use embedded_edge::EmbeddedEdge;
use run_ports::{Bearer, Edge as _, Token};
use runs_application::{EnqueueRequest, Enqueuer, Observation};
use tonic::transport::Channel;
use tonic::Code;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::{HookListener, ServeError, TlsIdentity};
use local_record::PublicCert;

const LOOPBACK_ANY_PORT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

type TheEdge = EmbeddedEdge<Arc<MemoryStore>>;

const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";
const OTHER_SESSION: &str = "5f0c7a52-2222-5222-8222-000000000002";

/// The user bearer's token the world's daemon minted.
fn user() -> Token {
    Token::from_bytes([76; 32])
}

/// The daemon's listener over `edge` at `addr`, behind the user's gate.
async fn serve_tcp<E: runs_application::Edge + 'static>(
    edge: Arc<E>,
    addr: SocketAddr,
    identity: TlsIdentity,
) -> Result<HookListener, ServeError> {
    HookListener::serve_tcp_gated(
        edge,
        runs_application::UserGate::new(&user()),
        addr,
        (identity, user().digest()),
    )
    .await
}

fn uuid(text: &str) -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::parse_str(text).unwrap().as_bytes())
}

fn cover(domain: &str, root: &Uuid) -> Cover {
    Cover {
        aggregate: domain.to_string(),
        root: Some(root.clone()),
        edition: None,
    }
}

/// A fact as a client sends one, built here and not by the code under test.
fn fact(
    cover: Cover,
    message: &impl angzarr_embedded::markup::DomainMessage,
    id: &str,
) -> ReferenceBook {
    ReferenceBook {
        cover: Some(cover),
        page: Some(FactPage {
            payload: Some(Any::from_msg(&message.to_wire()).unwrap()),
            provenance: Some(fact_page::Provenance::External(FactOrigin {
                external_id: id.to_string(),
                description: String::new(),
            })),
            ..FactPage::default()
        }),
    }
}

/// A COMMAND carrying `message`, of a type that is a fact's: what the
/// allowlist refuses by kind, not by type.
fn command_of_type(
    cover: Cover,
    message: &impl angzarr_embedded::markup::DomainMessage,
) -> CommandBook {
    CommandBook::command(cover, Any::from_msg(&message.to_wire()).unwrap())
}

/// The daemon's identity for the loopback, minted once for the tests that
/// need any one: valid now.
fn identity() -> TlsIdentity {
    static IDENTITY: std::sync::OnceLock<TlsIdentity> = std::sync::OnceLock::new();
    IDENTITY
        .get_or_init(|| {
            local_tls::mint(
                &local_tls::CertNames::dialing(LOOPBACK_ANY_PORT.ip()),
                std::time::SystemTime::now(),
                std::time::Duration::from_secs(3600),
            )
            .unwrap()
        })
        .clone()
}

fn certificate() -> PublicCert {
    identity().public().clone()
}

async fn connect(addr: SocketAddr) -> Channel {
    local_dial::pinned_channel(
        &format!("https://{addr}"),
        &certificate(),
        std::time::Duration::from_secs(5),
        local_record::Keepalive::default(),
    )
    .await
    .unwrap()
}

/// `book`, presenting `authorization` as given (none when `None`).
fn request<B>(book: B, authorization: Option<&str>) -> tonic::Request<B> {
    let mut request = tonic::Request::new(book);
    if let Some(value) = authorization {
        request
            .metadata_mut()
            .insert("authorization", value.parse().unwrap());
    }
    request
}

/// What the world holds: the kernel, two sessions each with a live run, and
/// the user bearer a hook presents.
struct World {
    edge: Arc<TheEdge>,
    run: Uuid,
    session: Uuid,
    other_session: Uuid,
    other_run: Uuid,
    bearer: String,
    /// Where the listener last served.
    addr: Mutex<Option<SocketAddr>>,
}

impl World {
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    async fn new() -> World {
        let mut registry = Registry::new();
        sessions::register_session(&mut registry, sessions::SessionAggregate::default).unwrap();
        runs::register_run(&mut registry, runs::RunAggregate::default).unwrap();
        let exposed = std::collections::BTreeMap::from([
            (sessions::SESSION_DOMAIN.to_string(), Expose::Ip),
            (runs::RUN_DOMAIN.to_string(), Expose::Ip),
        ]);
        let retries = OnRetryable {
            max_retries: 0,
            max_race_runs: std::num::NonZeroU32::new(3).unwrap(),
            backoff: angzarr_embedded::Backoff {
                initial: std::time::Duration::ZERO,
                multiplier: 1.0,
                max: std::time::Duration::ZERO,
                jitter: 0.0,
            },
        };
        let app = App::builder(Arc::new(MemoryStore::default()), registry)
            .exposed(exposed)
            .on_retryable(retries)
            .spawn_on(Arc::new(angzarr_embedded_host::TokioSpawn::current()))
            .start()
            .await
            .unwrap();
        let samples = Mutex::new(Samples::starting_at(1_000));
        let edge = Arc::new(EmbeddedEdge::new(Arc::new(app), move || {
            samples.lock().unwrap().next_sample()
        }));
        let mut parties = Vec::new();
        for (session, harp) in [
            (SESSION, "amber-swift-owl"),
            (OTHER_SESSION, "calm-otter-dawn"),
        ] {
            let mint = sessions::MintSession {
                harp: harp.to_string(),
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
            edge.handle(CommandBook::command_of(
                cover(sessions::SESSION_DOMAIN, &uuid(session)),
                &sessions::SessionCommand::from(mint),
            ))
            .await
            .unwrap();
            let enqueued = Enqueuer::new(Arc::clone(&edge))
                .enqueue(EnqueueRequest {
                    session: session.to_string(),
                    owner: None,
                    harp: String::new(),
                    footprint: Default::default(),
                    open_incarnation: None,
                    incarnation: 1,
                    mode: runs::RunMode::Interactive,
                    evidence: runs_application::Evidence::passing("claude-code"),
                    grant: None,
                    spec: None,
                    location: None,
                })
                .await
                .unwrap();
            parties.push(enqueued);
        }
        let other = parties.pop().unwrap();
        let mine = parties.pop().unwrap();
        let bearer = Bearer::user(&user()).expose().to_string();
        World {
            edge,
            run: mine.run,
            session: uuid(SESSION),
            other_session: uuid(OTHER_SESSION),
            other_run: other.run,
            bearer,
            addr: Mutex::new(None),
        }
    }

    async fn serve(&self) -> HookListener {
        let listener = serve_tcp(Arc::clone(&self.edge), LOOPBACK_ANY_PORT, identity())
            .await
            .expect("the listener starts");
        *self.addr.lock().unwrap() = Some(listener.local_addr());
        listener
    }

    fn addr(&self) -> SocketAddr {
        self.addr.lock().unwrap().expect("served")
    }

    async fn client(&self) -> CommandHandlerCoordinatorServiceClient<Channel> {
        CommandHandlerCoordinatorServiceClient::new(connect(self.addr()).await)
    }

    fn turn_ended(&self, id: &str) -> ReferenceBook {
        Observation::TurnEnded(runs::RecordTurnEnded {
            prompt_id: id.to_string(),
            ..Default::default()
        })
        .book(&self.session, &self.run)
    }

    /// How many pages each stream the tests watch holds.
    async fn pages(&self, domain: &str, root: &Uuid) -> usize {
        self.edge
            .events(&cover(domain, root), 0)
            .await
            .unwrap()
            .len()
    }

    async fn watched(&self) -> [usize; 4] {
        [
            self.pages(sessions::SESSION_DOMAIN, &self.session).await,
            self.pages(sessions::SESSION_DOMAIN, &self.other_session)
                .await,
            self.pages(runs::RUN_DOMAIN, &self.run).await,
            self.pages(runs::RUN_DOMAIN, &self.other_run).await,
        ]
    }
}

/// A capture fact presented with the user's bearer is applied: it adds one page to the run's
/// stream, the TurnEnded event, answers the events it caused, and touches no other watched stream.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_capture_fact_with_the_user_bearer_is_applied_to_the_run_stream() {
    let world = World::new().await;
    let listener = world.serve().await;
    let before = world.watched().await;
    let mut client = world.client().await;
    let answered = client
        .record(request(
            world.turn_ended("p1"),
            Some(&format!("Bearer {}", world.bearer)),
        ))
        .await
        .expect("applied")
        .into_inner();
    assert_eq!(answered.delivery(), DeliveryOutcome::Applied);
    // Read back through the kernel: the run stream holds the new page, and
    // it is the capture fact's event.
    let pages = world
        .edge
        .events(&cover(runs::RUN_DOMAIN, &world.run), 0)
        .await
        .unwrap();
    assert_eq!(pages.len(), before[2] + 1);
    let last = pages.last().unwrap();
    let url = match last.body.as_ref().unwrap() {
        angzarr_embedded::v1::event_page::Body::Event(any) => any.type_url.clone(),
        other => panic!("{other:?}"),
    };
    assert!(url.ends_with("TurnEnded"), "{url}");
    // The answer carries the events the fact caused.
    assert_eq!(answered.events.unwrap().pages.len(), 1);
    let after = world.watched().await;
    assert_eq!(after, [before[0], before[1], before[2] + 1, before[3]]);
    listener.stop().await.unwrap();
}

/// A service in front of `S` that counts each request it lets through.
#[derive(Clone)]
struct Counting<S> {
    inner: S,
    seen: Arc<std::sync::atomic::AtomicUsize>,
}

impl<S: tonic::server::NamedService> tonic::server::NamedService for Counting<S> {
    const NAME: &'static str = S::NAME;
}

impl<S> tonic::codegen::Service<tonic::codegen::http::Request<tonic::body::Body>> for Counting<S>
where
    S: tonic::codegen::Service<
        tonic::codegen::http::Request<tonic::body::Body>,
        Response = tonic::codegen::http::Response<tonic::body::Body>,
        Error = std::convert::Infallible,
    >,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;

    fn poll_ready(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: tonic::codegen::http::Request<tonic::body::Body>) -> Self::Future {
        self.seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.call(request)
    }
}

/// What stands in front of the coordinator sees every request to it, so the daemon judges each
/// call's offer there; one call is seen once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_front_stands_before_the_coordinator_and_sees_each_request() {
    let world = World::new().await;
    let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&seen);
    let listener = HookListener::serve_tcp_beside(
        Arc::clone(&world.edge),
        runs_application::UserGate::new(&user()),
        LOOPBACK_ANY_PORT,
        (identity(), crate::DaemonBearers::user(user().digest())),
        move |coordinator| Counting {
            inner: coordinator,
            seen: counted,
        },
        [],
    )
    .await
    .expect("the listener starts");
    *world.addr.lock().unwrap() = Some(listener.local_addr());
    let mut client = world.client().await;
    let bearer = format!("Bearer {}", world.bearer);
    let answered = client
        .record(request(world.turn_ended("p1"), Some(&bearer)))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(answered.delivery(), DeliveryOutcome::Applied);
    assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 1);
    listener.stop().await.unwrap();
}

/// A fact sent again under the same origin id answers Duplicate and writes no page, so a resend
/// never doubles a record.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_same_origin_again_is_a_duplicate_and_writes_no_page() {
    let world = World::new().await;
    let listener = world.serve().await;
    let mut client = world.client().await;
    let bearer = format!("Bearer {}", world.bearer);
    let first = client
        .record(request(world.turn_ended("p1"), Some(&bearer)))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(first.delivery(), DeliveryOutcome::Applied);
    let held = world.watched().await;
    let again = client
        .record(request(world.turn_ended("p1"), Some(&bearer)))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(again.delivery(), DeliveryOutcome::Duplicate);
    assert_eq!(world.watched().await, held, "no page was written");
    listener.stop().await.unwrap();
}

/// A missing, wrong, run-shaped, malformed or other-scheme credential is UNAUTHENTICATED and writes
/// nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_credential_that_does_not_identify_is_unauthenticated_and_writes_nothing() {
    let world = World::new().await;
    let listener = world.serve().await;
    let mut client = world.client().await;
    let held = world.watched().await;
    let secret = world.bearer.clone();
    let wrong = format!("Bearer {}", "ee".repeat(32));
    let a_runs = format!("Bearer 00000000-0000-4000-8000-000000000000.{secret}");
    let cases: [(&str, Option<String>); 5] = [
        ("no authorization", None),
        ("a wrong secret", Some(wrong)),
        ("a run's bearer of the user's secret", Some(a_runs)),
        ("not a bearer text", Some("Bearer garbage".to_string())),
        ("another scheme", Some("Basic dXNlcjpwYXNz".to_string())),
    ];
    for (what, authorization) in cases {
        let status = client
            .record(request(world.turn_ended("p1"), authorization.as_deref()))
            .await
            .expect_err(what);
        assert_eq!(status.code(), Code::Unauthenticated, "{what}");
    }
    assert_eq!(world.watched().await, held, "nothing was written");
    listener.stop().await.unwrap();
}

/// A refusal of the gate after identify is answered permission-denied, and nothing is written.
///
/// The gate no longer answers it as the kernel answers a domain that is not there: angzarr 14.143
/// has the coordinator's own gate answer permission-denied, and the Captain ruled the old property
/// (a probe learns nothing of which streams, types or domains exist) dropped. A domain that is not
/// there is still answered by the kernel, not by the gate.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_gate_forbids_is_answered_permission_denied_and_writes_nothing() {
    let world = World::new().await;
    let listener = world.serve().await;
    let mut client = world.client().await;
    let bearer = format!("Bearer {}", world.bearer);
    let held = world.watched().await;
    let mine = cover(sessions::SESSION_DOMAIN, &world.session);
    let nowhere = Cover {
        aggregate: "nowhere".to_string(),
        root: Some(world.session.clone()),
        edition: None,
    };
    let unknown = client
        .record(request(
            fact(
                nowhere,
                &runs::RecordTurnEnded {
                    prompt_id: "p".to_string(),
                    ..Default::default()
                },
                "x",
            ),
            Some(&bearer),
        ))
        .await
        .expect_err("a domain that is not there");
    assert_ne!(unknown.code(), Code::Unauthenticated);
    let forbidden: Vec<(&str, run_ports::Book)> = vec![
        (
            "a runner-lifecycle fact the user's processes never report",
            run_ports::Book::Fact(fact(
                cover(runs::RUN_DOMAIN, &world.run),
                &runs::RecordRunnerLost {
                    unfinished: Vec::new(),
                },
                "runner-lost:forged",
            )),
        ),
        (
            "a command body of a capture type",
            run_ports::Book::Command(command_of_type(
                mine.clone(),
                &runs::RecordTurnEnded {
                    prompt_id: "p".to_string(),
                    ..Default::default()
                },
            )),
        ),
    ];
    for (what, book) in forbidden {
        let status = match book {
            run_ports::Book::Fact(book) => {
                client.record(request(book, Some(&bearer))).await.map(drop)
            }
            run_ports::Book::Command(book) => {
                client.handle(request(book, Some(&bearer))).await.map(drop)
            }
        }
        .expect_err(what);
        assert_eq!(status.code(), Code::PermissionDenied, "{what}");
    }
    assert_eq!(world.watched().await, held, "nothing was written");
    listener.stop().await.unwrap();
}

fn world_fact(session: &Uuid, run: &Uuid, id: &str) -> ReferenceBook {
    Observation::TurnEnded(runs::RecordTurnEnded {
        prompt_id: id.to_string(),
        ..Default::default()
    })
    .book(session, run)
}

/// The listener answers a hook's fact while the thread that drives the run is blocked waiting for
/// its engine; one that depended on that thread would never answer and the test would hang.
#[test]
fn the_listener_serves_while_the_thread_that_drives_the_run_is_blocked() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (delivery, pages) = runtime.block_on(async {
        let world = World::new().await;
        let listener = world.serve().await;
        let addr = world.addr();
        let book = world.turn_ended("p1");
        let bearer = format!("Bearer {}", world.bearer);
        let hook = std::thread::spawn(move || {
            let client_runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            client_runtime.block_on(async {
                let mut client = CommandHandlerCoordinatorServiceClient::new(connect(addr).await);
                client
                    .record(request(book, Some(&bearer)))
                    .await
                    .unwrap()
                    .into_inner()
                    .delivery()
            })
        });
        // The engine's wait: this thread does nothing else until the hook is done.
        let delivery = hook.join().unwrap();
        let pages = world.pages(sessions::SESSION_DOMAIN, &world.session).await;
        listener.stop().await.unwrap();
        (delivery, pages)
    });
    assert_eq!(delivery, DeliveryOutcome::Applied);
    assert!(pages >= 2, "the mint and the fact");
}

// ---- TCP (owner rulings 2026-11-09, items 31-33) ----

async fn tcp_client(addr: SocketAddr) -> CommandHandlerCoordinatorServiceClient<Channel> {
    CommandHandlerCoordinatorServiceClient::new(connect(addr).await)
}

/// The listener serves over loopback TCP on the port it was given in place of port 0, and a capture
/// fact sent to it adds one page to the run's stream.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_capture_fact_over_tcp_is_applied_to_the_run_stream() {
    let world = World::new().await;
    let listener = serve_tcp(Arc::clone(&world.edge), LOOPBACK_ANY_PORT, identity())
        .await
        .expect("serves");
    let addr = listener.local_addr();
    assert!(addr.ip().is_loopback());
    assert_ne!(addr.port(), 0, "port 0 is replaced by the port given");
    let before = world.watched().await;
    let answered = CommandHandlerCoordinatorServiceClient::new(connect(addr).await)
        .record(request(
            world.turn_ended("p1"),
            Some(&format!("Bearer {}", world.bearer)),
        ))
        .await
        .expect("applied")
        .into_inner();
    assert_eq!(answered.delivery(), DeliveryOutcome::Applied);
    let after = world.watched().await;
    assert_eq!(after, [before[0], before[1], before[2] + 1, before[3]]);
    listener.stop().await.unwrap();
}

/// Two listeners asking for port 0 are given two different ports.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_listeners_on_port_zero_get_two_ports() {
    let world = World::new().await;
    let a = serve_tcp(Arc::clone(&world.edge), LOOPBACK_ANY_PORT, identity())
        .await
        .unwrap();
    let b = serve_tcp(Arc::clone(&world.edge), LOOPBACK_ANY_PORT, identity())
        .await
        .unwrap();
    assert_ne!(a.local_addr().port(), b.local_addr().port());
    a.stop().await.unwrap();
    b.stop().await.unwrap();
}

/// A request over the size limit is refused as out of range before it is decoded, and writes
/// nothing (owner additions, item 3).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_over_the_size_limit_is_refused_and_writes_nothing() {
    let world = World::new().await;
    let listener = serve_tcp(Arc::clone(&world.edge), LOOPBACK_ANY_PORT, identity())
        .await
        .unwrap();
    let held = world.watched().await;
    let huge = fact(
        cover(sessions::SESSION_DOMAIN, &world.session),
        &runs::RecordAssistantText {
            prompt_id: "p".to_string(),
            turn_id: "t".to_string(),
            message_id: "m".to_string(),
            index: 0,
            is_final: false,
            text: "x".repeat(crate::MAX_REQUEST_BYTES + 1024),
            ..Default::default()
        },
        "big",
    );
    let status = tcp_client(listener.local_addr())
        .await
        .record(request(huge, Some(&format!("Bearer {}", world.bearer))))
        .await
        .expect_err("over the limit");
    assert_eq!(
        status.code(),
        Code::OutOfRange,
        "tonic answers an over-limit message as out of range"
    );
    assert_eq!(world.watched().await, held);
    listener.stop().await.unwrap();
}

/// An authentication failure's status shows neither the real token, its digest, nor the one
/// attempted, so a refusal leaks nothing to a prober.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_authentication_failure_says_nothing_of_the_token_or_its_digest() {
    let world = World::new().await;
    let listener = serve_tcp(Arc::clone(&world.edge), LOOPBACK_ANY_PORT, identity())
        .await
        .unwrap();
    let secret = world.bearer.clone();
    let digest: String = Token::from_text(&secret)
        .unwrap()
        .digest()
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let attempted = "ee".repeat(32);
    let status = tcp_client(listener.local_addr())
        .await
        .record(request(
            world.turn_ended("p1"),
            Some(&format!("Bearer {attempted}")),
        ))
        .await
        .expect_err("unauthenticated");
    assert_eq!(status.code(), Code::Unauthenticated);
    let shown = format!("{status:?}");
    for hidden in [&secret, &digest, &"ee".repeat(32)] {
        assert!(!shown.contains(hidden.as_str()), "{shown}");
    }
    listener.stop().await.unwrap();
}

/// A capture fact whose encoded request is exactly `size` bytes: the text is
/// padded, then the message id, until the encoded length lands on it.
fn fact_of_encoded_size(world: &World, size: usize) -> ReferenceBook {
    use prost::Message as _;
    let build = |text: usize, id: usize| {
        fact(
            cover(runs::RUN_DOMAIN, &world.run),
            &runs::RecordAssistantText {
                prompt_id: "p".to_string(),
                turn_id: "t".to_string(),
                message_id: "m".repeat(id.max(1)),
                index: 0,
                is_final: false,
                text: "x".repeat(text),
                ..Default::default()
            },
            "sized",
        )
    };
    for id in 1..64 {
        for text in (size - 4096..size).rev() {
            let book = build(text, id);
            if book.encoded_len() == size {
                return book;
            }
        }
    }
    panic!("no fact encodes to exactly {size} bytes");
}

/// The request limit is exactly 1 MiB: a request of that size is admitted, one byte more is refused
/// undecoded.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_request_limit_is_exactly_one_mebibyte() {
    assert_eq!(crate::MAX_REQUEST_BYTES, 1_048_576);
    let world = World::new().await;
    let listener = serve_tcp(Arc::clone(&world.edge), LOOPBACK_ANY_PORT, identity())
        .await
        .unwrap();
    let bearer = format!("Bearer {}", world.bearer);
    let mut client = tcp_client(listener.local_addr()).await;
    let at_limit = fact_of_encoded_size(&world, crate::MAX_REQUEST_BYTES);
    let answered = client
        .record(request(at_limit, Some(&bearer)))
        .await
        .expect("a request of exactly the limit is admitted")
        .into_inner();
    assert_eq!(answered.delivery(), DeliveryOutcome::Applied);
    let over = fact_of_encoded_size(&world, crate::MAX_REQUEST_BYTES + 1);
    let status = client
        .record(request(over, Some(&bearer)))
        .await
        .expect_err("one byte over is refused");
    assert_eq!(status.code(), Code::OutOfRange);
    listener.stop().await.unwrap();
}

/// The daemon's listener has one principal, the user: the user's bearer is admitted for any
/// session's facts, while a run's composite bearer, the user's secret in another form, a bearer it
/// did not mint and garbage are each a bare UNAUTHENTICATED that says nothing of why and writes
/// nothing (S11).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemons_listener_admits_the_user_bearer_alone() {
    let world = World::new().await;
    let user = Token::from_bytes([77; 32]);
    let gate = runs_application::UserGate::new(&user);
    let listener = HookListener::serve_tcp_gated(
        Arc::clone(&world.edge),
        gate,
        LOOPBACK_ANY_PORT,
        (identity(), user.digest()),
    )
    .await
    .expect("serves");
    let mut client = tcp_client(listener.local_addr()).await;
    let theirs = user.to_authorization().to_string();
    let mine = client
        .record(request(world.turn_ended("p1"), Some(&theirs)))
        .await
        .expect("the user's fact is applied")
        .into_inner();
    assert_eq!(mine.delivery(), DeliveryOutcome::Applied);
    let elsewhere = client
        .record(request(
            world_fact(&world.other_session, &world.other_run, "p2"),
            Some(&theirs),
        ))
        .await
        .expect("any session's stream is the user's")
        .into_inner();
    assert_eq!(elsewhere.delivery(), DeliveryOutcome::Applied);
    let held = world.watched().await;
    let mut said = Vec::new();
    let run = uuid::Uuid::from_slice(&world.run.value)
        .unwrap()
        .to_string();
    for authorization in [
        format!("Bearer {}", Bearer::compose(&run, &user).expose()),
        format!("Bearer {}", world.bearer),
        Token::from_bytes([78; 32]).to_authorization().to_string(),
        "Bearer garbage".to_string(),
    ] {
        let status = client
            .record(request(world.turn_ended("p3"), Some(&authorization)))
            .await
            .expect_err("refused");
        assert_eq!(status.code(), Code::Unauthenticated);
        assert!(!status.message().contains(&*user.to_text()));
        said.push(status.message().to_string());
    }
    assert!(said.windows(2).all(|w| w[0] == w[1]), "{said:?}");
    assert_eq!(world.watched().await, held, "nothing was written");
    listener.stop().await.unwrap();
}

/// The standard health probe is the one call answered with no token, since liveness is asked by a
/// client that has none yet; a command with no token is still refused and nothing it carried is
/// applied.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bare_health_probe_is_serving_and_a_bare_command_is_unauthenticated() {
    let world = World::new().await;
    let listener = serve_tcp(Arc::clone(&world.edge), LOOPBACK_ANY_PORT, identity())
        .await
        .expect("serves");
    let channel = connect(listener.local_addr()).await;
    let probed = tonic_health::pb::health_client::HealthClient::new(channel)
        .check(tonic_health::pb::HealthCheckRequest {
            service: String::new(),
        })
        .await
        .expect("a bare probe is answered")
        .into_inner();
    assert_eq!(
        probed.status(),
        tonic_health::pb::health_check_response::ServingStatus::Serving
    );
    let before = world.watched().await;
    let refused = tcp_client(listener.local_addr())
        .await
        .record(request(world.turn_ended("p1"), None))
        .await
        .expect_err("no token, no command");
    assert_eq!(refused.code(), Code::Unauthenticated);
    assert_eq!(world.watched().await, before, "nothing was written");
    listener.stop().await.unwrap();
}

// ---- runners on the daemon's one listener (design 14) ---------------------

mod runners {
    use daemon_api_grpc::{ControlEvents, CoordinatedWrites, Registry, RunnerServer};
    use daemon_proto::runner::service::runner_service_client::RunnerServiceClient;
    use daemon_proto::runner::service::runner_service_server::RunnerServiceServer;
    use daemon_proto::runner::{
        attach_request, attach_response, AttachRequest, Hello, OwnStream, RecordRequest,
        WriteDelivery,
    };
    use runs_application::{
        ChildEvidence, ChildPlans, HolderGate, MemoryRunRecords, RunFacts, RunRecord, RunRecords,
    };

    use super::*;

    struct NoPlans;

    impl ChildPlans for NoPlans {
        fn plan(&self, _: &RunFacts, _: &sessions::LaunchChild) -> Option<ChildEvidence> {
            None
        }

        fn owner_place(&self, _: &RunFacts) -> Option<runs_application::OwnerPlace> {
            None
        }
    }

    fn key() -> Token {
        Token::from_bytes([11; 32])
    }

    fn boot() -> Token {
        Token::from_bytes([1; 32])
    }

    struct Mints;

    impl run_ports::TokenSource for Mints {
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

    fn text(id: &Uuid) -> String {
        uuid::Uuid::from_slice(&id.value).unwrap().to_string()
    }

    fn with_bearer<T>(message: T, bearer: &str) -> tonic::Request<T> {
        let mut request = tonic::Request::new(message);
        request
            .metadata_mut()
            .insert("authorization", format!("Bearer {bearer}").parse().unwrap());
        request
    }

    /// The daemon's listener as it serves runners: the coordinator behind the
    /// user's gate, the runner service beside it, the transport admitting the
    /// user's bearer and the runners the gate judges.
    async fn serve_with_runners(world: &World) -> HookListener {
        let records = Arc::new(MemoryRunRecords::default());
        records.launched(
            &text(&world.run),
            RunRecord {
                facts: RunFacts {
                    identity: runs_application::Identity {
                        run: world.run.clone(),
                        session: world.session.clone(),
                        incarnation: 1,
                        harp: "amber-swift-owl".to_string(),
                        depth: 0,
                    },
                    project_id: "calm-otter".to_string(),
                },
                delegation_limit: 0,
                fact_urls: vec![runs_application::message_url::<runs::RecordRunnerStarted>()],
                bootstrap: boot().digest(),
                attach: None,
                footprint: None,
            },
        );
        let holders = HolderGate::over_runs(
            records as Arc<dyn RunRecords>,
            Arc::new(NoPlans),
            Arc::new(Mints),
        );
        let gate = holders.run_gate();
        let runner = RunnerServer::new(
            Arc::new(gate.clone()),
            Arc::new(Registry::default()),
            Arc::new(Quiet),
            Arc::new(CoordinatedWrites::new(Arc::clone(&world.edge), holders)),
        );
        let listener = HookListener::serve_tcp_beside(
            Arc::clone(&world.edge),
            runs_application::UserGate::new(&user()),
            LOOPBACK_ANY_PORT,
            (
                identity(),
                crate::DaemonBearers::user(user().digest()).with_runners(Arc::new(gate)),
            ),
            |served| served,
            [crate::Beside::new(RunnerServiceServer::new(runner))],
        )
        .await
        .expect("the listener starts");
        *world.addr.lock().unwrap() = Some(listener.local_addr());
        listener
    }

    /// A runner dials the daemon's one listener, attaches with its bootstrap token, is answered its
    /// attach key and records a fact with it; the same key reaches nothing of the user's, since the
    /// coordinator's Handle refuses it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_runner_attaches_and_records_over_the_listener_and_nothing_else() {
        let world = World::new().await;
        let listener = serve_with_runners(&world).await;
        let channel = connect(world.addr()).await;
        let run = text(&world.run);
        let (up, receiver) = tokio::sync::mpsc::channel(4);
        up.send(AttachRequest {
            kind: Some(attach_request::Kind::Hello(Hello {
                session: text(&world.session),
                ..Hello::default()
            })),
        })
        .await
        .unwrap();
        let boot_bearer = Bearer::compose(&run, &boot()).expose().to_string();
        let mut down = RunnerServiceClient::new(channel.clone())
            .attach(with_bearer(
                tokio_stream::wrappers::ReceiverStream::new(receiver),
                &boot_bearer,
            ))
            .await
            .expect("the bootstrap token attaches")
            .into_inner();
        let Some(attach_response::Kind::Welcome(welcome)) =
            down.message().await.unwrap().unwrap().kind
        else {
            panic!("a welcome")
        };
        let before = world.pages(runs::RUN_DOMAIN, &world.run).await;
        let started = runs::RecordRunnerStarted {
            runtime: "host".to_string(),
            workspace: String::new(),
            pid: 7,
        };
        let packed =
            Any::from_msg(&angzarr_embedded::markup::DomainMessage::to_wire(&started)).unwrap();
        let recorded = RunnerServiceClient::new(channel.clone())
            .record(with_bearer(
                RecordRequest {
                    stream: OwnStream::Run.into(),
                    fact_id: "started:listener".to_string(),
                    fact: Some(daemon_proto::google::protobuf::Any {
                        type_url: packed.type_url,
                        value: packed.value.to_vec(),
                    }),
                    tree: String::new(),
                },
                &welcome.attach_key,
            ))
            .await
            .expect("the attach key records")
            .into_inner();
        assert_eq!(
            recorded.accepted.map(|a| a.delivery()),
            Some(WriteDelivery::Applied)
        );
        assert_eq!(world.pages(runs::RUN_DOMAIN, &world.run).await, before + 1);
        let refused = CommandHandlerCoordinatorServiceClient::new(channel)
            .record(request(
                world.turn_ended("runner"),
                Some(&format!("Bearer {}", welcome.attach_key)),
            ))
            .await
            .expect_err("a runner's key is not the user's");
        assert_eq!(refused.code(), Code::Unauthenticated);
        drop(up);
        listener.stop().await.unwrap();
    }

    /// The user's bearer is not a runner's: the runner service refuses it as UNAUTHENTICATED.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_users_bearer_records_nothing_as_a_runner() {
        let world = World::new().await;
        let listener = serve_with_runners(&world).await;
        let refused = RunnerServiceClient::new(connect(world.addr()).await)
            .record(with_bearer(
                RecordRequest {
                    stream: OwnStream::Run.into(),
                    fact_id: "started:user".to_string(),
                    fact: None,
                    tree: String::new(),
                },
                &world.bearer,
            ))
            .await
            .expect_err("the user is no runner");
        assert_eq!(refused.code(), Code::Unauthenticated);
        listener.stop().await.unwrap();
    }
}
