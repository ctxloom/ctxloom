//! The command half over the fixtures' kernel, behind the user daemon's gate
//! (the per-run listener's `HookGate` is gone: slice 4 U7, owner ruling
//! s4-Q3): the coordinator's own order (identify, allowlist, reach, owns,
//! serve), the kernel's own dedupe, and how a failure is answered.

use std::sync::Arc;

use angzarr_coordinator::angzarr_coordinator_base::{Code, Refusal};
use angzarr_coordinator::{Commands, Coordinator, Credential, Served};
use angzarr_embedded::v1::{Cover, DeliveryOutcome, Uuid};
use run_ports::{Bearer, Edge, Infrastructure, Token};

use crate::fakes::{command_book, fact_book, KernelEdge, World};
use crate::{EdgeCommands, EdgeFailure, UserGate};

type Hooks = Coordinator<EdgeCommands<KernelEdge>, (), UserGate>;

/// The user bearer's token the fixtures' daemon minted.
fn user_token() -> Token {
    Token::from_bytes([7; 32])
}

fn coordinator(world: &World) -> Hooks {
    Coordinator::new(
        EdgeCommands::new(Arc::clone(&world.edge)),
        (),
        UserGate::new(&user_token()),
    )
}

/// The user bearer, as a hook presents it.
fn mine(_: &World) -> Credential {
    Credential::bearer(Bearer::user(&user_token()).expose().as_bytes())
}

fn session_cover(session: &Uuid) -> Cover {
    Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(session.clone()),
        edition: None,
    }
}

/// The run stream of `session`'s first incarnation: where a hook's facts go.
fn run_cover_of(session: &Uuid) -> Cover {
    let text = uuid::Uuid::from_slice(&session.value).unwrap().to_string();
    Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(&text, 1)),
        edition: None,
    }
}

fn turn_ended(cover: Cover, external_id: &str) -> angzarr_embedded::v1::ReferenceBook {
    fact_book(
        cover,
        runs::RecordTurnEnded {
            prompt_id: "p1".to_string(),
            ..Default::default()
        },
        external_id,
    )
}

async fn pages(world: &World, cover: &Cover) -> usize {
    world.edge.events(cover, 0).await.unwrap().len()
}

/// A hook's capture fact on the caller's own session, sent with the user's bearer, is applied and
/// adds one page to that stream.
#[tokio::test]
async fn a_capture_fact_on_the_callers_session_is_applied_to_the_stream() {
    let world = World::new().await;
    let coordinator = coordinator(&world);
    let cover = world.me.identity.run_cover();
    let before = pages(&world, &cover).await;
    let credential = mine(&world);
    let session = coordinator
        .open(angzarr_coordinator::Arrival::Loopback, Some(&credential))
        .await
        .unwrap();
    let answered = session
        .record(turn_ended(cover.clone(), "hook:turn-end:s:p1"))
        .await
        .unwrap();
    assert_eq!(answered.delivery, DeliveryOutcome::Applied);
    assert_eq!(pages(&world, &cover).await, before + 1);
}

/// A capture fact a hook addressed to its session (it was told no incarnation, so it held the fact
/// for the daemon to place) is recorded on the run of the session's latest incarnation, and nothing
/// is written to the session's own stream.
#[tokio::test]
async fn a_capture_fact_addressed_to_the_session_is_placed_on_its_run() {
    let world = World::new().await;
    let coordinator = coordinator(&world);
    let run = world.me.identity.run_cover();
    let own = session_cover(&world.me.identity.session);
    let (run_before, own_before) = (pages(&world, &run).await, pages(&world, &own).await);
    let credential = mine(&world);
    let session = coordinator
        .open(angzarr_coordinator::Arrival::Loopback, Some(&credential))
        .await
        .unwrap();
    let answered = session
        .record(turn_ended(own.clone(), "hook:turn-end:s:placed"))
        .await
        .unwrap();
    assert_eq!(answered.delivery, DeliveryOutcome::Applied);
    assert_eq!(pages(&world, &run).await, run_before + 1);
    assert_eq!(pages(&world, &own).await, own_before);
}

/// Sending a capture fact with the same origin twice answers DUPLICATE the second time and writes
/// no further page.
#[tokio::test]
async fn the_same_origin_is_a_duplicate_and_writes_no_page() {
    let world = World::new().await;
    let coordinator = coordinator(&world);
    let cover = world.me.identity.run_cover();
    let credential = mine(&world);
    let session = coordinator
        .open(angzarr_coordinator::Arrival::Loopback, Some(&credential))
        .await
        .unwrap();
    session
        .record(turn_ended(cover.clone(), "hook:turn-end:s:p1"))
        .await
        .unwrap();
    let after_first = pages(&world, &cover).await;
    let again = session
        .record(turn_ended(cover.clone(), "hook:turn-end:s:p1"))
        .await
        .unwrap();
    assert_eq!(again.delivery, DeliveryOutcome::Duplicate);
    assert_eq!(pages(&world, &cover).await, after_first);
}

/// A command body on the session domain, or a runner-lifecycle fact on the runs domain, is answered
/// as an unknown domain, never reaches the kernel and writes nothing.
#[tokio::test]
async fn what_the_users_allowlist_forbids_is_answered_as_an_unknown_domain_and_writes_nothing() {
    let world = World::new().await;
    let coordinator = coordinator(&world);
    let credential = mine(&world);
    let session = coordinator
        .open(angzarr_coordinator::Arrival::Loopback, Some(&credential))
        .await
        .unwrap();
    let mine_cover = session_cover(&world.me.identity.session);
    let served = world.edge.served();
    let before = pages(&world, &mine_cover).await;
    // The coordinator answers a call its gate denies with its permission-denied refusal, keyed and naming the
    // operation (angzarr decision 14.143), and no longer as the unknown aggregate a hidden one is
    // answered with by the kernel.
    let denied =
        |operation: &'static str| angzarr_coordinator::PermissionDenied { operation }.coded();
    // A command body, of a type a fact could have been.
    let command = session
        .handle(command_book(
            mine_cover.clone(),
            runs::RecordTurnEnded {
                prompt_id: "p".to_string(),
                ..Default::default()
            },
        ))
        .await
        .unwrap_err();
    assert_eq!(command.coded(), denied("handle"));
    // A runner-lifecycle fact the user's processes never report.
    let lifecycle = session
        .record(fact_book(
            world.me.identity.run_cover(),
            runs::RecordRunnerLost {
                unfinished: Vec::new(),
            },
            "runner-lost:forged",
        ))
        .await
        .unwrap_err();
    assert_eq!(lifecycle.coded(), denied("record"));
    assert_eq!(world.edge.served(), served, "nothing reached the kernel");
    assert_eq!(pages(&world, &mine_cover).await, before);
}

/// A bearer other than the user daemon's own is refused as unauthenticated when the coordinator
/// session is opened.
#[tokio::test]
async fn a_bearer_that_is_not_the_users_is_unauthenticated() {
    let world = World::new().await;
    let coordinator = coordinator(&world);
    let other = Credential::bearer(
        Bearer::user(&Token::from_bytes([8; 32]))
            .expose()
            .as_bytes(),
    );
    let refused = coordinator
        .open(angzarr_coordinator::Arrival::Loopback, Some(&other))
        .await
        .err()
        .expect("refused");
    assert_eq!(refused.coded().code, Code::Unauthenticated);
}

/// A fact that loses every write race is answered with the retry-cap-exhausted spec key and an
/// Aborted status, which reads back as a conflict through the infrastructure root: the sender holds
/// the fact and resends it. angzarr no longer dead-letters a client's fact (decision 14.120), so
/// the fact-dead-lettered key is no longer answered.
#[tokio::test]
async fn a_fact_that_loses_every_race_is_answered_with_its_retry_cap_spec_key() {
    let world = World::new().await;
    let coordinator = coordinator(&world);
    let cover = world.me.identity.run_cover();
    let credential = mine(&world);
    let session = coordinator
        .open(angzarr_coordinator::Arrival::Loopback, Some(&credential))
        .await
        .unwrap();
    world.edge.lose_every_race();
    let parked = session
        .record(turn_ended(cover, "hook:turn-end:s:p1"))
        .await
        .unwrap_err();
    let coded = parked.coded();
    assert_eq!(coded.key, "ANGZARR_REASON_RETRY_CAP_EXHAUSTED");
    assert_eq!(coded.code, Code::Aborted);
    assert_eq!(
        Infrastructure::read(coded.code.number(), &[&coded.key]),
        Some(Infrastructure::Conflict),
        "read back through the infrastructure root"
    );
}

/// An unknown aggregate is answered as InvalidArgument with an unknown-aggregate key and the
/// aggregate as an arg, matching the kernel's malformed-book answer (angzarr's pinned revision
/// renamed domain to aggregate: `Cover.aggregate`, `Malformed::UnknownAggregate`).
#[tokio::test]
async fn an_unknown_domain_is_answered_the_way_the_kernel_answers_a_malformed_book() {
    let world = World::new().await;
    let commands = EdgeCommands::new(Arc::clone(&world.edge));
    let coded = commands.unknown_aggregate("nowhere").coded();
    assert_eq!(coded.code, Code::InvalidArgument);
    assert!(coded.key.contains("unknown-aggregate"), "{}", coded.key);
    assert_eq!(coded.code, Infrastructure::Malformed.code());
    assert_eq!(
        coded.args.get("aggregate").map(String::as_str),
        Some("nowhere")
    );
}

/// Only the session, run, trust and library domains are reachable, and only on this
/// machine; the approval-names domain is not reached.
#[tokio::test]
async fn only_the_session_run_trust_and_library_domains_are_reached_and_on_this_machine() {
    let world = World::new().await;
    let commands = EdgeCommands::new(Arc::clone(&world.edge));
    use angzarr_coordinator::Reach;
    assert_eq!(commands.reach(sessions::SESSION_DOMAIN), Reach::Loopback);
    // U4: a hosted one-shot's stop is its run's (the gate's allowlist says
    // what reaches it).
    assert_eq!(commands.reach(runs::RUN_DOMAIN), Reach::Loopback);
    // Step 8 U1: the user's trust in a project.
    assert_eq!(commands.reach(trust::TRUST_DOMAIN), Reach::Loopback);
    // Step 8 U4: the user's answer to an ask and an engine's withdrawal go to
    // the run's stream; the ask names' claims are the daemon's own.
    assert_eq!(
        commands.reach(approvals::APPROVAL_NAMES_DOMAIN),
        Reach::None
    );
    // Step 10a U0: the library domain's operations and facts, on the user
    // allowlist.
    assert_eq!(
        commands.reach(library_tree::LIBRARY_DOMAIN),
        Reach::Loopback
    );
}

/// An edge failure built from a coded answer answers that same coded, so a failure keeps its
/// status, key and args.
#[test]
fn an_edge_failure_made_of_a_coded_answers_that_coded() {
    let coded = angzarr_coordinator::angzarr_coordinator_base::Coded::new(
        Code::Unimplemented,
        "k",
        [("a".to_string(), "b".to_string())],
    );
    assert_eq!(EdgeFailure::from(coded.clone()).coded(), coded);
}

/// A domain's typed refusal crossing the coordinator keeps its object: the
/// `Coded` the status is built from carries the packed refusal beside the key
/// and args, so a client reads the refusal's own fields (a delegation limit's
/// real counts), not its type alone.
/// A domain's typed refusal crossing the coordinator keeps its object: a refused command is the OK
/// answer `Refused` carrying the packed refusal the kernel made (angzarr answers a refusal, never a
/// coded failure), so a client reads the refusal's own fields, not its type alone.
#[tokio::test]
async fn a_typed_refusal_crossing_the_coordinator_keeps_its_object() {
    use angzarr_coordinator::angzarr_coordinator_base::Answer;
    use angzarr_embedded::{Failure, Rejected};

    let world = World::new().await;
    let book = command_book(
        Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([9; 16])),
            edition: None,
        },
        runs::NotifyHolder {
            text: "t".to_string(),
        },
    );
    let Err(Failure::Rejected(rejected)): Result<_, Failure<Rejected>> =
        world.edge.handle(book.clone()).await
    else {
        panic!("a command to a run nobody enqueued is refused");
    };
    let commands = EdgeCommands::new(Arc::clone(&world.edge));
    let Ok(Answer::Refused(object)) = commands.handle(book).await else {
        panic!("the coordinator answers the refusal, not a failure");
    };
    assert_eq!(&object, rejected.refusal_object());
    assert!(object.type_url.ends_with("NoRun"), "{}", object.type_url);
}

/// An edge whose SIMPLE requests answer what it is told, recording what it
/// was asked.
struct SyncEdge {
    asked: std::sync::Mutex<Vec<(Vec<String>, run_ports::Arrival)>>,
    answer: Result<run_ports::SyncAnswered, run_ports::Unserved>,
}

impl Edge for SyncEdge {
    async fn serve(
        &self,
        _: angzarr_embedded::v1::CommandBook,
        _: run_ports::Arrival,
    ) -> Result<angzarr_embedded::Answered, run_ports::Unserved> {
        unreachable!("only SIMPLE requests here")
    }

    async fn handle(
        &self,
        _: angzarr_embedded::v1::CommandBook,
    ) -> Result<angzarr_embedded::Answered, angzarr_embedded::Failure<angzarr_embedded::Rejected>>
    {
        unreachable!("only SIMPLE requests here")
    }

    async fn record(
        &self,
        _: angzarr_embedded::v1::ReferenceBook,
    ) -> Result<angzarr_embedded::Answered, angzarr_embedded::Failure<angzarr_embedded::Rejected>>
    {
        unreachable!("only SIMPLE requests here")
    }

    async fn serve_sync(
        &self,
        _: angzarr_embedded::v1::CommandBook,
        projectors: Vec<String>,
        arrival: run_ports::Arrival,
    ) -> Result<run_ports::SyncAnswered, run_ports::Unserved> {
        self.asked.lock().unwrap().push((projectors, arrival));
        self.answer.clone()
    }

    async fn events(
        &self,
        _: &Cover,
        _: u64,
    ) -> Result<Vec<angzarr_embedded::v1::EventPage>, angzarr_embedded::StoreError> {
        Ok(Vec::new())
    }

    async fn head(&self, _: &Cover) -> Result<u64, angzarr_embedded::StoreError> {
        Ok(0)
    }
}

/// A SIMPLE request goes through the edge's sync serve from this machine with the named projectors,
/// and its answer comes back as Synced with the projections as the kernel gave them.
#[tokio::test]
async fn handle_sync_is_the_edges_serve_sync_answered_as_synced() {
    let projection = angzarr_embedded::v1::Projection {
        projector: "session-index".to_string(),
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(3)),
        ..angzarr_embedded::v1::Projection::default()
    };
    let edge = Arc::new(SyncEdge {
        asked: std::sync::Mutex::new(Vec::new()),
        answer: Ok(run_ports::SyncAnswered {
            answered: angzarr_embedded::Answered::Accepted {
                events: None,
                delivery: DeliveryOutcome::Applied,
            },
            projections: vec![projection.clone()],
        }),
    });
    let commands = EdgeCommands::new(Arc::clone(&edge));
    let angzarr_coordinator::angzarr_coordinator_base::Answer::Accepted(synced) = commands
        .handle_sync(
            command_book(
                session_cover(&Uuid::from_bytes([1; 16])),
                sessions::SetKept { kept: true },
            ),
            vec!["session-index".to_string()],
        )
        .await
        .unwrap()
    else {
        panic!("a SIMPLE request is accepted");
    };
    assert_eq!(synced.answered.delivery, DeliveryOutcome::Applied);
    assert_eq!(synced.projections, [projection]);
    assert_eq!(
        *edge.asked.lock().unwrap(),
        [(
            vec!["session-index".to_string()],
            run_ports::Arrival::Loopback
        )]
    );
}

/// A SIMPLE request to a domain the edge hides is answered as the kernel's unknown domain, as a
/// hidden domain is for a plain handle.
#[tokio::test]
async fn a_simple_request_the_edge_does_not_serve_is_answered_as_an_unknown_aggregate() {
    let edge = Arc::new(SyncEdge {
        asked: std::sync::Mutex::new(Vec::new()),
        answer: Err(run_ports::Unserved::Hidden {
            domain: "runs".to_string(),
        }),
    });
    let commands = EdgeCommands::new(edge);
    let hidden = commands.unknown_aggregate("runs").coded();
    let failure = commands
        .handle_sync(
            command_book(
                session_cover(&Uuid::from_bytes([1; 16])),
                sessions::SetKept { kept: true },
            ),
            vec!["session-index".to_string()],
        )
        .await
        .unwrap_err();
    assert_eq!(failure.coded(), hidden);
}

/// A capture fact addressed to a session with no record is answered with the distinct no-such-
/// session status and key and writes nothing, while one on a live session still applies.
#[tokio::test]
async fn a_capture_fact_to_a_session_with_no_record_is_answered_no_such_session() {
    let world = World::new().await;
    let bearer = Token::from_bytes([42; 32]);
    let coordinator = Coordinator::new(
        EdgeCommands::new(Arc::clone(&world.edge)),
        (),
        crate::UserGate::new(&bearer),
    );
    let credential = Credential::bearer(bearer.to_text().as_bytes());
    let session = coordinator
        .open(angzarr_coordinator::Arrival::Loopback, Some(&credential))
        .await
        .unwrap();
    let nobody = crate::fakes::uuid("5f0c7a52-3333-5333-8333-000000000003");
    let refused = session
        .record(turn_ended(run_cover_of(&nobody), "hook:turn-end:n:p1"))
        .await
        .unwrap_err();
    let coded = refused.coded();
    assert_eq!(coded.key, run_ports::NO_SUCH_SESSION);
    assert_eq!(coded.code, Code::NotFound, "the typed answer's own status");
    assert_eq!(
        Infrastructure::read(coded.code.number(), &[&coded.key]),
        Some(Infrastructure::SessionUnknown),
        "answered through the infrastructure root"
    );
    assert_eq!(pages(&world, &run_cover_of(&nobody)).await, 0);
    let mine = world.me.identity.run_cover();
    let answered = session
        .record(turn_ended(mine, "hook:turn-end:s:p1"))
        .await
        .unwrap();
    assert_eq!(answered.delivery, DeliveryOutcome::Applied);
}
