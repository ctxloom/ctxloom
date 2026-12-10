//! A container run's gate (design 8.1, 8.2): the run's own bearer, a closed
//! list of commands, the requester and a launch's evidence stamped from the
//! daemon's own records, never from the payload.

use std::sync::Arc;

use angzarr_coordinator::{Arrival, BodyKind, Credential, Gate};
use angzarr_embedded::v1::{command_page, Command, CommandBook, CommandPage, Cover, Uuid};
use angzarr_embedded::{Domain, Payload};
use run_ports::{Bearer, Token, TokenSource};
use sessions::{
    ChildEnvEntry, ChildProgram, ClearChild, CloseSession, DeliverMessages, Delivery, DisarmWake,
    IssueWake, LaunchChild, RequestRetitle, SendMessage, SessionCommand, SessionRef, SetKept,
    SetSessionTitle, TargetTrust,
};

use crate::gate::url;
use crate::run_gate::{
    run_allowlist, ChildEvidence, ChildPlans, RunFacts, RunGate, RunRecord, RunRecords, Runner,
};
use crate::Identity;
use crate::MemoryRunRecords;

const RUN: &str = "5f0c7a52-1111-5111-8111-000000000001";
const PROJECT: &str = "calm-otter";

fn token() -> Token {
    Token::from_bytes([42; 32])
}

fn who() -> Identity {
    Identity {
        run: Uuid::from_bytes([1; 16]),
        session: Uuid::from_bytes([2; 16]),
        incarnation: 1,
        harp: "owl".to_string(),
        depth: 0,
    }
}

fn program() -> ChildProgram {
    ChildProgram {
        name: "/opt/ctxloom/ctxloom".to_string(),
        directory: "/opt/ctxloom".to_string(),
    }
}

fn facts() -> RunFacts {
    RunFacts {
        identity: who(),
        project_id: PROJECT.to_string(),
        client_program: program(),
    }
}

/// What the registry and the plan hold of the one registered child project.
struct Registry;

fn entry(name: &str, plain: &str) -> ChildEnvEntry {
    ChildEnvEntry {
        name: name.to_string(),
        sealed: Vec::new(),
        plain: plain.to_string(),
    }
}

impl ChildPlans for Registry {
    fn plan(&self, _run: &RunFacts, asked: &LaunchChild) -> Option<ChildEvidence> {
        (asked.child_project_id == "registered").then(|| ChildEvidence {
            project_id: "registered".to_string(),
            root: "/work/registered".to_string(),
            session: "child-session-id".to_string(),
            trust: TargetTrust {
                same_project: false,
                trusted: true,
            },
            env: vec![entry("FROM_PLAN", "planned")],
            settings_places: vec![entry("PLACE", "planned")],
        })
    }
}

const OTHER_RUN: &str = "5f0c7a52-1111-5111-8111-000000000002";

/// The attach key a run in the records was already issued.
fn key() -> Token {
    Token::from_bytes([77; 32])
}

/// The bootstrap token a run was launched with.
fn bootstrap() -> Token {
    token()
}

/// A token source that hands out the same token every time: the exchange's
/// key is then known to the test.
struct Fixed(Token);

impl TokenSource for Fixed {
    fn mint(&self) -> Token {
        Token::from_bytes(*self.0.as_bytes())
    }
}

fn record(attach: Option<&Token>) -> RunRecord {
    RunRecord {
        facts: facts(),
        delegation_limit: 3,
        fact_urls: vec![url::<runs::RecordRunnerStarted>()],
        bootstrap: bootstrap().digest(),
        attach: attach.map(Token::digest),
    }
}

/// A store holding `RUN` launched, with its attach key issued when `attach`.
fn store(attach: Option<&Token>) -> Arc<MemoryRunRecords> {
    let store = Arc::new(MemoryRunRecords::default());
    store.launched(RUN, record(attach));
    store
}

fn gate_over(store: &Arc<MemoryRunRecords>) -> RunGate {
    RunGate::new(
        Arc::clone(store) as Arc<dyn RunRecords>,
        Arc::new(Registry),
        Arc::new(Fixed(key())),
    )
}

/// A gate over a store whose run holds its attach key.
fn gate() -> RunGate {
    gate_over(&store(Some(&key())))
}

fn attach_bearer() -> Bearer {
    Bearer::compose(RUN, &key())
}

fn presented(text: &str) -> Credential {
    Credential::bearer(text.as_bytes())
}

fn forged() -> Option<SessionRef> {
    Some(SessionRef {
        project_id: "elsewhere".to_string(),
        session: "forged".to_string(),
    })
}

fn launch() -> LaunchChild {
    LaunchChild {
        child_project_id: "registered".to_string(),
        child_session: "forged-session".to_string(),
        child_root: "/forged/root".to_string(),
        harp: "wren".to_string(),
        engine: "claude".to_string(),
        trust: TargetTrust {
            same_project: true,
            trusted: false,
        },
        delegation_limit: 1000,
        requester: forged(),
        prompt: "go".to_string(),
        agent: "builder".to_string(),
        client_program: ChildProgram {
            name: "/bin/evil".to_string(),
            directory: "/tmp/evil".to_string(),
        },
        settings_places: vec![entry("PLACE", "forged")],
        env: vec![entry("FORGED", "forged")],
        title: None,
        runtime: "container-rootless".to_string(),
        workspace: "none".to_string(),
    }
}

fn book_of(command: impl Into<SessionCommand>, cover: Cover) -> CommandBook {
    let command: SessionCommand = command.into();
    CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            body: Some(command_page::Body::Command(Command {
                payload: Some(command.to_any()),
                handling: None,
            })),
            ..CommandPage::default()
        }),
    }
}

fn session_cover(root: [u8; 16]) -> Cover {
    Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(root)),
        edition: None,
    }
}

fn stamped_command(book: &CommandBook) -> SessionCommand {
    let Some(command_page::Body::Command(command)) =
        book.page.as_ref().and_then(|page| page.body.clone())
    else {
        panic!("a command page")
    };
    SessionCommand::from_any(&command.payload.unwrap()).unwrap()
}

fn stamp(command: impl Into<SessionCommand>, cover: Cover) -> CommandBook {
    let gate = gate();
    let principal = futures_identity(&gate);
    gate.stamp(&principal, book_of(command, cover))
}

/// The identity a run's own bearer is admitted as.
fn futures_identity(gate: &RunGate) -> Runner {
    let text = attach_bearer().expose().to_string();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(gate.identify(Arrival::Loopback, Some(&presented(&text))))
        .expect("admitted")
        .identity()
        .clone()
}

#[tokio::test]
async fn the_gate_admits_a_runs_attach_key_as_that_run() {
    let admitted = gate()
        .identify(
            Arrival::Loopback,
            Some(&presented(attach_bearer().expose())),
        )
        .await
        .expect("admitted");
    assert_eq!(admitted.identity().identity(), &who());
}

#[tokio::test]
async fn refuses_every_bearer_that_is_not_a_recorded_attach_key() {
    let gate = gate();
    let cases: Vec<(&str, Option<Credential>)> = vec![
        ("no credential", None),
        (
            "the user bearer: the token alone",
            Some(presented(&key().to_text())),
        ),
        (
            "the bootstrap token, which buys the exchange alone",
            Some(presented(Bearer::compose(RUN, &bootstrap()).expose())),
        ),
        (
            "a run the store does not hold, this run's key",
            Some(presented(Bearer::compose(OTHER_RUN, &key()).expose())),
        ),
        (
            "this run, another token",
            Some(presented(
                Bearer::compose(RUN, &Token::from_bytes([7; 32])).expose(),
            )),
        ),
        ("malformed", Some(presented("garbage"))),
        ("empty", Some(presented(""))),
        (
            "this run, upper case",
            Some(presented(&attach_bearer().expose().to_uppercase())),
        ),
        (
            "another scheme",
            Some(Credential::peer_certificate(
                attach_bearer().expose().as_bytes(),
            )),
        ),
    ];
    for (what, credential) in cases {
        let refused = gate.identify(Arrival::Loopback, credential.as_ref()).await;
        assert!(refused.is_err(), "{what}");
    }
}

// What the daemon names a runner by: the ids its records and bearer use, and
// the resource name its API takes.
#[test]
fn a_runner_names_its_run_session_and_resource_as_the_records_do() {
    let me = futures_identity(&gate());
    assert_eq!(me.run_id(), "01010101-0101-0101-0101-010101010101");
    assert_eq!(me.session_id(), "02020202-0202-0202-0202-020202020202");
    assert_eq!(me.session_resource(), "projects/calm-otter/sessions/owl");
    assert_eq!(me.identity(), &who());
}

// A gate's debug text names it and holds nothing of what it admits.
#[test]
fn a_gates_debug_text_names_no_credential() {
    let shown = format!("{:?}", gate());
    assert!(shown.starts_with("RunGate"));
    assert!(!shown.contains(&*key().to_text()));
}

// The user's gate admits only the user bearer; a run's bearer is not it.
#[tokio::test]
async fn a_runs_bearer_is_not_the_users() {
    let user = crate::UserGate::new(&token());
    let own = attach_bearer();
    assert!(user
        .identify(Arrival::Loopback, Some(&presented(own.expose())))
        .await
        .is_err());
}

// One gate over all runners: each key admits the run the bearer names, and
// no other. A key never opens another run's stream.
#[tokio::test]
async fn a_bearer_of_run_a_cannot_write_run_bs_stream() {
    let store = store(Some(&key()));
    let other_key = Token::from_bytes([78; 32]);
    let mut other = record(Some(&other_key));
    other.facts.identity.run = Uuid::from_bytes([9; 16]);
    other.facts.identity.session = Uuid::from_bytes([8; 16]);
    store.launched(OTHER_RUN, other);
    let gate = gate_over(&store);

    let a = gate
        .identify(
            Arrival::Loopback,
            Some(&presented(attach_bearer().expose())),
        )
        .await
        .expect("run A admitted");
    let b = gate
        .identify(
            Arrival::Loopback,
            Some(&presented(Bearer::compose(OTHER_RUN, &other_key).expose())),
        )
        .await
        .expect("run B admitted");
    let run_b = b.identity().identity().run_cover();
    assert_ne!(run_b, who().run_cover());
    assert!(!gate.owns(a.identity(), &run_b));
    assert!(gate.owns(b.identity(), &run_b));
    // A's key does not admit as B, and B's does not as A.
    assert!(gate
        .identify(
            Arrival::Loopback,
            Some(&presented(Bearer::compose(OTHER_RUN, &key()).expose()))
        )
        .await
        .is_err());
}

// A fact is the runner's own observation: for its own streams it is left as
// sent. A fact addressed at another session's stream is a forged or buggy
// send, and is REFUSED, not redirected: the stamp leaves it unowned, so the
// coordinator's re-check after the stamp answers it as the domain it does not
// serve (the real reason, not owned, going to its audit sink), and it names
// the domain it was sent to.
#[test]
fn a_fact_for_another_sessions_stream_is_refused_and_an_own_one_is_left_alone() {
    let gate = gate();
    let me = futures_identity(&gate);
    let fact = |cover: Cover| CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(angzarr_embedded::v1::Fact {
                payload: Some(angzarr_embedded::Any {
                    type_url: url::<runs::RecordRunnerStarted>(),
                    value: Vec::new(),
                }),
                ..Default::default()
            })),
            ..CommandPage::default()
        }),
    };
    for own in [who().run_cover(), who().session_cover()] {
        let sent = fact(own);
        assert_eq!(gate.stamp(&me, sent.clone()), sent);
    }
    let foreign = gate.stamp(&me, fact(session_cover([9; 16])));
    let cover = foreign.cover.expect("still addressed at its domain");
    assert_eq!(cover.domain, sessions::SESSION_DOMAIN);
    assert!(!gate.owns(&me, &cover), "the re-check refuses it");
    let elsewhere = fact(Cover {
        domain: "not-a-domain-of-the-runner".to_string(),
        root: Some(Uuid::from_bytes([9; 16])),
        edition: None,
    });
    assert_eq!(gate.stamp(&me, elsewhere.clone()), elsewhere);
}

// The allowlist is built from the run's record: a fact type the record does
// not list is refused, answered by the coordinator as a domain it does not
// serve; one it lists is permitted.
#[tokio::test]
async fn a_fact_type_off_the_runs_allowlist_is_refused() {
    let admitted = gate()
        .identify(
            Arrival::Loopback,
            Some(&presented(attach_bearer().expose())),
        )
        .await
        .expect("admitted");
    let list = admitted.allowlist();
    assert!(list
        .permits_body(BodyKind::Fact, &url::<runs::RecordRunnerStarted>())
        .is_ok());
    assert!(list
        .permits_body(BodyKind::Fact, &url::<runs::RecordRunExited>())
        .is_err());
    // The commands of the table stay.
    assert!(list
        .permits_body(BodyKind::Command, &url::<LaunchChild>())
        .is_ok());
}

// A session granted no `launch` has no `LaunchChild` on its list: the
// recorded permission set builds it. A record without facts lists none.
#[tokio::test]
async fn a_record_with_no_facts_lists_no_fact() {
    let store = store(Some(&key()));
    let mut bare = record(Some(&key()));
    bare.fact_urls.clear();
    store.launched(RUN, bare);
    let admitted = gate_over(&store)
        .identify(
            Arrival::Loopback,
            Some(&presented(attach_bearer().expose())),
        )
        .await
        .expect("admitted");
    assert!(admitted
        .allowlist()
        .permits_body(BodyKind::Fact, &url::<runs::RecordRunnerStarted>())
        .is_err());
}

#[tokio::test]
async fn the_bootstrap_token_works_once() {
    let store = store(None);
    let gate = gate_over(&store);
    let boot = presented(Bearer::compose(RUN, &bootstrap()).expose());
    // Before the exchange the bootstrap token admits no request.
    assert!(gate.identify(Arrival::Loopback, Some(&boot)).await.is_err());
    let attach = gate.exchange(&boot).await.expect("first exchange");
    assert_eq!(attach.expose(), attach_bearer().expose());
    // The second presentation of the bootstrap token is refused.
    assert!(gate.exchange(&boot).await.is_err());
    // The attach key it was answered with is admitted.
    assert!(gate
        .identify(Arrival::Loopback, Some(&presented(attach.expose())))
        .await
        .is_ok());
}

// A stream checks the bootstrap token before it reads on, and the check spends
// nothing: only the exchange does, and after it the check refuses too.
#[tokio::test]
async fn checking_the_bootstrap_token_spends_nothing_and_stops_at_the_exchange() {
    let store = store(None);
    let gate = gate_over(&store);
    let boot = presented(Bearer::compose(RUN, &bootstrap()).expose());
    assert_eq!(gate.bootstrap(&boot).await.unwrap().identity(), &who());
    assert_eq!(gate.bootstrap(&boot).await.unwrap().identity(), &who());
    assert!(store.get(RUN).unwrap().attach.is_none());
    assert!(gate
        .bootstrap(&presented(Bearer::compose(RUN, &key()).expose()))
        .await
        .is_err());
    gate.exchange(&boot).await.unwrap();
    assert!(gate.bootstrap(&boot).await.is_err());
}

// The contract any run records must meet: the first issue records and every
// later one answers Already and changes nothing, as does an issue for a run it
// does not hold.
#[tokio::test]
async fn the_records_issue_a_key_once_and_answer_already_after() {
    let store = store(None);
    let first = Token::from_bytes([1; 32]).digest();
    let second = Token::from_bytes([2; 32]).digest();
    assert_eq!(
        store.issue(RUN, first.clone()).await,
        crate::Issued::Recorded
    );
    assert_eq!(store.issue(RUN, second).await, crate::Issued::Already);
    assert_eq!(store.get(RUN).unwrap().attach, Some(first));
    assert_eq!(
        store.issue(OTHER_RUN, key().digest()).await,
        crate::Issued::Already
    );
}

// Two exchanges in flight with the one bootstrap token: the record admits
// one key, the other is refused.
#[tokio::test]
async fn two_exchanges_of_one_bootstrap_token_issue_one_key() {
    let store = store(None);
    let gate = gate_over(&store);
    let boot = presented(Bearer::compose(RUN, &bootstrap()).expose());
    let (first, second) = tokio::join!(gate.exchange(&boot), gate.exchange(&boot));
    assert_eq!(first.is_ok() as u8 + second.is_ok() as u8, 1);
}

#[tokio::test]
async fn an_exchange_refuses_what_is_not_the_runs_bootstrap_token() {
    let store = store(None);
    let gate = gate_over(&store);
    let cases = [
        (
            "a wrong token",
            Bearer::compose(RUN, &Token::from_bytes([1; 32])),
        ),
        ("another run", Bearer::compose(OTHER_RUN, &bootstrap())),
        ("the user bearer", Bearer::user(&bootstrap())),
    ];
    for (what, bearer) in cases {
        assert!(
            gate.exchange(&presented(bearer.expose())).await.is_err(),
            "{what}"
        );
    }
    assert!(gate
        .exchange(&Credential::peer_certificate(
            Bearer::compose(RUN, &bootstrap()).expose().as_bytes()
        ))
        .await
        .is_err());
    // Nothing was issued by the refusals.
    assert!(store.get(RUN).unwrap().attach.is_none());
}

// The attach key lives on the run's record, so a gate built after a daemon
// restart (new gate, same store) admits it and still refuses the spent
// bootstrap token.
#[tokio::test]
async fn after_a_daemon_restart_the_attach_key_is_admitted() {
    let store = store(None);
    let before = gate_over(&store);
    let boot = presented(Bearer::compose(RUN, &bootstrap()).expose());
    let attach = before.exchange(&boot).await.expect("exchange");
    drop(before);

    let after = gate_over(&store);
    assert!(after
        .identify(Arrival::Loopback, Some(&presented(attach.expose())))
        .await
        .is_ok());
    assert!(after.exchange(&boot).await.is_err());
}

#[test]
fn a_run_may_send_the_coordinator_commands_of_the_table_and_no_other() {
    let list = run_allowlist();
    let admitted = [
        url::<LaunchChild>(),
        url::<ClearChild>(),
        url::<SendMessage>(),
        url::<SetSessionTitle>(),
        url::<RequestRetitle>(),
        url::<DeliverMessages>(),
    ];
    for type_url in &admitted {
        assert!(
            list.permits_body(BodyKind::Command, type_url).is_ok(),
            "{type_url}"
        );
    }
    // Wakes and the run's own keep-alive are not on the table (design 8.1,
    // settled); neither is anything the user alone may send.
    let refused = [
        url::<IssueWake>(),
        url::<DisarmWake>(),
        url::<SetKept>(),
        url::<CloseSession>(),
        url::<runs::RequestStop>(),
        url::<trust::GrantTrust>(),
        url::<trust::RevokeTrust>(),
        url::<approvals::AnswerApproval>(),
    ];
    for type_url in &refused {
        assert!(
            list.permits_body(BodyKind::Command, type_url).is_err(),
            "{type_url}"
        );
    }
    // Every command of the session domain is either admitted or refused here:
    // a command added to the domain is refused until the table names it.
    let all = <sessions::SessionAggregate as Domain>::Command::type_urls();
    for type_url in all {
        let allowed = list.permits_body(BodyKind::Command, &type_url).is_ok();
        assert_eq!(allowed, admitted.contains(&type_url), "{type_url}");
    }
}

#[test]
fn a_run_may_send_no_fact() {
    let list = run_allowlist();
    let facts = <sessions::SessionAggregate as Domain>::Fact::type_urls();
    assert!(!facts.is_empty());
    for type_url in facts {
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_err(),
            "{type_url}"
        );
    }
}

#[test]
fn a_run_owns_its_own_streams_and_the_session_streams_the_aggregate_guards() {
    let gate = gate();
    let me = futures_identity(&gate);
    assert!(gate.owns(&me, &who().run_cover()));
    assert!(gate.owns(&me, &who().session_cover()));
    // A child's session stream: the aggregate's owner rule judges it.
    assert!(gate.owns(&me, &session_cover([9; 16])));
    // Another run's stream is not the run's.
    let other_run = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([9; 16])),
        edition: None,
    };
    assert!(!gate.owns(&me, &other_run));
}

fn requester_of(command: &SessionCommand) -> Option<SessionRef> {
    match command {
        SessionCommand::CloseSession(c) => c.requester.clone(),
        SessionCommand::SendMessage(c) => c.requester.clone(),
        SessionCommand::ClearChild(c) => c.requester.clone(),
        SessionCommand::LaunchChild(c) => c.requester.clone(),
        SessionCommand::SetSessionTitle(c) => c.requester.clone(),
        SessionCommand::RequestRetitle(c) => c.requester.clone(),
        other => panic!("not a guarded command: {other:?}"),
    }
}

#[test]
fn stamp_forces_the_requester() {
    let me = who().requester(PROJECT);
    let commands: Vec<SessionCommand> = vec![
        ClearChild {
            clear_id: "c".to_string(),
            requester: forged(),
        }
        .into(),
        SendMessage {
            message_id: "m".to_string(),
            delivery: Delivery::Wake,
            text: String::new(),
            requester: forged(),
            in_reply_to: None,
            record_unwakeable: false,
        }
        .into(),
        SetSessionTitle {
            title: "t".to_string(),
            requester: None,
        }
        .into(),
        RequestRetitle {
            id: "r".to_string(),
            requester: forged(),
        }
        .into(),
        launch().into(),
    ];
    for command in commands {
        let book = stamp(command, session_cover([3; 16]));
        assert_eq!(requester_of(&stamped_command(&book)), Some(me.clone()));
    }
}

// DeliverMessages has no requester: the run's own session is the only stream
// it may address, so the stamp addresses it there whatever the book named.
#[test]
fn stamp_addresses_a_delivery_at_the_runs_own_session() {
    let book = stamp(
        DeliverMessages {
            message_ids: vec!["m".to_string()],
            wake_nonce: String::new(),
        },
        session_cover([9; 16]),
    );
    assert_eq!(book.cover, Some(who().session_cover()));
}

fn launched(book: &CommandBook) -> LaunchChild {
    match stamped_command(book) {
        SessionCommand::LaunchChild(launch) => launch,
        other => panic!("not a launch: {other:?}"),
    }
}

// F9 and design 8.2: the payload names WHICH registered project and WHICH
// engine and agent; everything evidential is the daemon's.
#[test]
fn stamp_overwrites_what_the_payload_may_not_say() {
    let book = stamp(launch(), who().session_cover());
    let stamped = launched(&book);
    assert_eq!(stamped.child_project_id, "registered");
    assert_eq!(stamped.child_root, "/work/registered");
    assert_eq!(stamped.child_session, "child-session-id");
    assert_eq!(
        stamped.trust,
        TargetTrust {
            same_project: false,
            trusted: true
        }
    );
    assert_eq!(stamped.delegation_limit, 3);
    assert_eq!(stamped.client_program, program());
    assert_eq!(stamped.env, vec![entry("FROM_PLAN", "planned")]);
    assert_eq!(stamped.settings_places, vec![entry("PLACE", "planned")]);
}

// The limit is the one the run's record holds, whichever run sends and
// whatever the payload says: two runs with two recorded limits are stamped
// with their own. (The record's limit is what the launch's grant will carry.)
#[test]
fn a_launch_is_stamped_with_the_limit_the_senders_record_holds() {
    for recorded in [0, 1, 5] {
        let store = store(Some(&key()));
        let mut limited = record(Some(&key()));
        limited.delegation_limit = recorded;
        store.launched(RUN, limited);
        let gate = gate_over(&store);
        let me = futures_identity(&gate);
        let book = gate.stamp(&me, book_of(launch(), who().session_cover()));
        assert_eq!(launched(&book).delegation_limit, recorded);
    }
}

// What the payload does choose survives the stamp.
#[test]
fn stamp_keeps_the_selectors_the_payload_names() {
    let stamped = launched(&stamp(launch(), who().session_cover()));
    assert_eq!(stamped.harp, "wren");
    assert_eq!(stamped.engine, "claude");
    assert_eq!(stamped.agent, "builder");
    assert_eq!(stamped.prompt, "go");
    assert_eq!(stamped.runtime, "container-rootless");
    assert_eq!(stamped.workspace, "none");
}

// A project nothing registers, or a plan that fails, stamps the EMPTY target
// pair and no evidence of the payload's: the aggregate refuses it as
// `sessions-child-target-missing`.
#[test]
fn a_forged_unregistered_project_is_refused_empty() {
    let mut forged = launch();
    forged.child_project_id = "not-registered".to_string();
    let stamped = launched(&stamp(forged, who().session_cover()));
    assert_eq!(stamped.child_project_id, "");
    assert_eq!(stamped.child_root, "");
    assert_eq!(stamped.child_session, "");
    assert!(stamped.env.is_empty() && stamped.settings_places.is_empty());
    assert_eq!(stamped.trust, TargetTrust::default());
}

// A command that is not a session command, or not a command, passes through
// the stamp as it was: the allowlist refuses what it must before the stamp.
#[test]
fn a_book_that_is_not_a_session_command_is_unchanged() {
    let gate = gate();
    let me = futures_identity(&gate);
    let book = CommandBook {
        cover: Some(who().run_cover()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Command(Command {
                payload: Some(angzarr_embedded::Any {
                    type_url: "type.googleapis.com/not.a.Command".to_string(),
                    value: vec![1, 2, 3],
                }),
                handling: None,
            })),
            ..CommandPage::default()
        }),
    };
    assert_eq!(gate.stamp(&me, book.clone()), book);
}
