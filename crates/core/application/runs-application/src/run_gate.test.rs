//! A container run's gate (design 8.1, 8.2): the run's own bearer, a closed
//! list of commands, the requester and a launch's evidence stamped from the
//! daemon's own records, never from the payload.

use std::sync::Arc;

use angzarr_coordinator::{Arrival, BodyKind, Credential, Gate};
use angzarr_embedded::v1::{CommandBook, CommandPage, Cover, Uuid};
use angzarr_embedded::Payload;
use run_ports::{Bearer, Token, TokenSource};
use sessions::{
    ClearChild, CloseSession, Delivery, LaunchChild, RepurposeChild, RequestRetitle, SendMessage,
    SessionCommand, SessionRef, SetKept, SetSessionTitle, TargetTrust,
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

fn facts() -> RunFacts {
    RunFacts {
        identity: who(),
        project_id: PROJECT.to_string(),
    }
}

/// What the registry and the plan hold of the one registered child project.
struct Registry;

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
            output_dir: "/work/registered/ctxloom/child-harp".to_string(),
        })
    }

    /// The runner's own session sits in the project `owned`, its outputs in
    /// `/own/ctxloom/runner`.
    fn owner_place(&self, _run: &RunFacts) -> Option<crate::OwnerPlace> {
        Some(crate::OwnerPlace {
            output_dir: "/own/ctxloom/runner".to_string(),
            project_id: "owned".to_string(),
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
        footprint: None,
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
        harp: String::new(),
        output_dir: String::new(),
        child_session: "forged-session".to_string(),
        child_root: "/forged/root".to_string(),
        trust: TargetTrust {
            same_project: true,
            trusted: false,
        },
        delegation_limit: 1000,
        requester: forged(),
        runtime: "container-rootless".to_string(),
        workspace: "none".to_string(),
        launch: Some(sessions::AgentLaunch::default()),
    }
}

fn book_of(command: impl Into<SessionCommand>, cover: Cover) -> CommandBook {
    let command: SessionCommand = command.into();
    CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            payload: Some(command.to_any()),
            ..CommandPage::default()
        }),
    }
}

fn session_cover(root: [u8; 16]) -> Cover {
    Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(root)),
        edition: None,
    }
}

fn stamped_command(book: &CommandBook) -> SessionCommand {
    let Some(command) = book.page.clone() else {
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

/// A run's own attach bearer is admitted as that run's identity.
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

/// Every credential other than a recorded attach key (none, the user's, the bootstrap token, an
/// unknown run, a wrong token, malformed, empty, upper case, another scheme) is refused.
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

/// A runner names its run, session and API resource with the same ids its records and bearer use.
#[test]
fn a_runner_names_its_run_session_and_resource_as_the_records_do() {
    let me = futures_identity(&gate());
    assert_eq!(me.run_id(), "01010101-0101-0101-0101-010101010101");
    assert_eq!(me.session_id(), "02020202-0202-0202-0202-020202020202");
    assert_eq!(me.session_resource(), "projects/calm-otter/sessions/owl");
    assert_eq!(me.identity(), &who());
}

/// The run gate's Debug text names the gate and shows none of the keys it admits.
#[test]
fn a_gates_debug_text_names_no_credential() {
    let shown = format!("{:?}", gate());
    assert!(shown.starts_with("RunGate"));
    assert!(!shown.contains(&*key().to_text()));
}

/// The user's gate refuses a run's bearer, so a run cannot pass as the user.
#[tokio::test]
async fn a_runs_bearer_is_not_the_users() {
    let user = crate::UserGate::new(&token());
    let own = attach_bearer();
    assert!(user
        .identify(Arrival::Loopback, Some(&presented(own.expose())))
        .await
        .is_err());
}

/// One gate over many runs admits each key only as the run its bearer names, so one run's key never
/// opens another run's stream.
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

/// A fact on the runner's own run or session stream passes the stamp unchanged; one addressed at
/// another session's stream is left unowned so the coordinator refuses it, not redirected.
#[test]
fn a_fact_for_another_sessions_stream_is_refused_and_an_own_one_is_left_alone() {
    let gate = gate();
    let me = futures_identity(&gate);
    let fact = |cover: Cover| angzarr_embedded::v1::ReferenceBook {
        cover: Some(cover),
        page: Some(angzarr_embedded::v1::FactPage {
            payload: Some(angzarr_embedded::Any {
                type_url: url::<runs::RecordRunnerStarted>(),
                value: Vec::new().into(),
            }),
            ..Default::default()
        }),
    };
    for own in [who().run_cover(), who().session_cover()] {
        let sent = fact(own);
        assert_eq!(gate.stamp_fact(&me, sent.clone()), sent);
    }
    let foreign = gate.stamp_fact(&me, fact(session_cover([9; 16])));
    let cover = foreign.cover.expect("still addressed at its domain");
    assert_eq!(cover.aggregate, sessions::SESSION_DOMAIN);
    assert!(!gate.owns(&me, &cover), "the re-check refuses it");
    let elsewhere = fact(Cover {
        aggregate: "not-a-domain-of-the-runner".to_string(),
        root: Some(Uuid::from_bytes([9; 16])),
        edition: None,
    });
    assert_eq!(gate.stamp_fact(&me, elsewhere.clone()), elsewhere);
}

/// The allowlist is built from the run's record: a fact type the record lists is permitted, one it
/// does not is refused, and the command table stays.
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

/// A run record with no fact types yields an allowlist that permits no fact.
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

/// The bootstrap token admits nothing before the exchange, buys exactly one exchange for the attach
/// key, is refused on a second, and the attach key it returned is admitted.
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

/// Checking the bootstrap token as a stream does leaves it unspent and issues no key; once the
/// exchange has run, the check refuses too.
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

/// The in-memory run records issue an attach key once and answer Already afterwards, also for a run
/// they do not hold, matching the store contract.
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

/// Two concurrent exchanges of one bootstrap token issue one key and refuse the other.
#[tokio::test]
async fn two_exchanges_of_one_bootstrap_token_issue_one_key() {
    let store = store(None);
    let gate = gate_over(&store);
    let boot = presented(Bearer::compose(RUN, &bootstrap()).expose());
    let (first, second) = tokio::join!(gate.exchange(&boot), gate.exchange(&boot));
    assert_eq!(first.is_ok() as u8 + second.is_ok() as u8, 1);
}

/// An exchange refuses a wrong token, another run's bootstrap, the user bearer and another
/// credential scheme, and issues no key.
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

/// The attach key lives on the run's record, so a fresh gate over the same store still admits it
/// and still refuses the spent bootstrap token.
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

/// A run may send only the table's session commands; wakes, keep-alive, close, stop, trust and
/// approvals are refused, and any command added to the session domain is refused until the table
/// names it.
#[test]
fn a_run_may_send_the_coordinator_commands_of_the_table_and_no_other() {
    let list = run_allowlist();
    let admitted = [
        url::<LaunchChild>(),
        url::<ClearChild>(),
        url::<RepurposeChild>(),
        url::<SendMessage>(),
        url::<SetSessionTitle>(),
        url::<RequestRetitle>(),
    ];
    for type_url in &admitted {
        assert!(
            list.permits_body(BodyKind::Command, type_url).is_ok(),
            "{type_url}"
        );
    }
    // The run's own keep-alive is not on the table (design 8.1,
    // settled); neither is anything the user alone may send.
    let refused = [
        url::<SetKept>(),
        url::<CloseSession>(),
        url::<runs::RequestStop>(),
        url::<trust::GrantTrust>(),
        url::<trust::RevokeTrust>(),
        url::<runs::AnswerRunAsk>(),
    ];
    for type_url in &refused {
        assert!(
            list.permits_body(BodyKind::Command, type_url).is_err(),
            "{type_url}"
        );
    }
    // Every command of the session domain is either admitted or refused here:
    // a command added to the domain is refused until the table names it.
    let all = sessions::SessionCommand::type_urls();
    for type_url in all {
        let allowed = list.permits_body(BodyKind::Command, &type_url).is_ok();
        assert_eq!(allowed, admitted.contains(&type_url), "{type_url}");
    }
}

/// A run's allowlist permits no session-domain fact at all.
#[test]
fn a_run_may_send_no_fact() {
    let list = run_allowlist();
    let facts = sessions::SessionFact::type_urls();
    assert!(!facts.is_empty());
    for type_url in facts {
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_err(),
            "{type_url}"
        );
    }
}

/// A run owns its own run and session streams and any session stream (the aggregate's owner rule
/// judges it), but not another run's stream.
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
        aggregate: runs::RUN_DOMAIN.to_string(),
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
        SessionCommand::RepurposeChild(c) => c.requester.clone(),
        SessionCommand::LaunchChild(c) => c.requester.clone(),
        SessionCommand::SetSessionTitle(c) => c.requester.clone(),
        SessionCommand::RequestRetitle(c) => c.requester.clone(),
        other => panic!("not a guarded command: {other:?}"),
    }
}

/// Whatever requester a command names, forged or absent, the stamp replaces it with the run's own.
#[test]
fn stamp_forces_the_requester() {
    let me = who().requester(PROJECT);
    let commands: Vec<SessionCommand> = vec![
        ClearChild {
            clear_id: "c".to_string(),
            requester: forged(),
        }
        .into(),
        RepurposeChild {
            clear_id: "c".to_string(),
            title: "t".to_string(),
            message_id: "m".to_string(),
            text: "x".to_string(),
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
            sender_turn: None,
            notice_of: None,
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

fn launched(book: &CommandBook) -> LaunchChild {
    match stamped_command(book) {
        SessionCommand::LaunchChild(launch) => launch,
        other => panic!("not a launch: {other:?}"),
    }
}

/// An agent's launch into the runner's OWN project is placed beside the runner's session, from
/// its recorded location, whatever the plan's config says; one into another project keeps the plan's.
#[test]
fn stamp_places_a_same_project_child_beside_its_owner_and_a_cross_project_child_by_its_plan() {
    struct Same;
    impl ChildPlans for Same {
        fn plan(&self, run: &RunFacts, asked: &LaunchChild) -> Option<ChildEvidence> {
            let mut found = Registry.plan(run, asked)?;
            found.project_id = "owned".to_string();
            Some(found)
        }
        fn owner_place(&self, run: &RunFacts) -> Option<crate::OwnerPlace> {
            Registry.owner_place(run)
        }
    }
    let gate = RunGate::new(
        Arc::clone(&store(Some(&key()))) as Arc<dyn RunRecords>,
        Arc::new(Same),
        Arc::new(Fixed(key())),
    );
    let principal = futures_identity(&gate);
    let asked = LaunchChild {
        harp: "kid".to_string(),
        child_project_id: "registered".to_string(),
        ..launch()
    };
    let book = gate.stamp(&principal, book_of(asked.clone(), who().session_cover()));
    assert_eq!(launched(&book).output_dir, "/own/ctxloom/kid");
    let escaping = LaunchChild {
        harp: "..".to_string(),
        ..asked.clone()
    };
    let book = gate.stamp(&principal, book_of(escaping, who().session_cover()));
    assert_eq!(
        launched(&book).output_dir,
        "",
        "an escaping harp is placed nowhere"
    );
    let across = stamp(asked, who().session_cover());
    assert_eq!(
        launched(&across).output_dir,
        "/work/registered/ctxloom/child-harp"
    );
}

/// A runner's launch never records a value sent in the clear: the gate seals
/// nothing for a runner, so the environment it sent is dropped.
#[test]
fn a_runs_launch_drops_an_environment_value_sent_in_the_clear() {
    let asked = LaunchChild {
        launch: Some(sessions::AgentLaunch {
            env: vec![sessions::ChildEnvEntry {
                name: "ANTHROPIC_API_KEY".to_string(),
                plain: "sk-secret".to_string(),
                sealed: Vec::new(),
            }],
            ..sessions::AgentLaunch::default()
        }),
        ..launch()
    };
    let book = stamp(asked, who().session_cover());
    assert!(launched(&book).launch.expect("a launch").env.is_empty());
}

/// A launch payload names only which registered project; the child root, session, trust and
/// delegation limit are overwritten with the daemon's own evidence.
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
}

/// A launch's outputs folder is the plan's, never the payload's: whatever the client put there is
/// replaced, and a project that is not registered leaves with none.
#[test]
fn stamp_overwrites_the_outputs_folder_with_the_plans() {
    let mut asked = launch();
    asked.output_dir = "/forged/outputs".to_string();
    let stamped = launched(&stamp(asked.clone(), who().session_cover()));
    assert_eq!(stamped.output_dir, "/work/registered/ctxloom/child-harp");
    asked.child_project_id = "not-registered".to_string();
    let refused = launched(&stamp(asked, who().session_cover()));
    assert_eq!(refused.output_dir, "");
}

/// A launch is stamped with the delegation limit held by the sending run's own record, whatever the
/// payload says.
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

/// The runtime and workspace a launch payload chooses survive the stamp.
#[test]
fn stamp_keeps_the_selectors_the_payload_names() {
    let stamped = launched(&stamp(launch(), who().session_cover()));
    assert_eq!(stamped.runtime, "container-rootless");
    assert_eq!(stamped.workspace, "none");
}

/// A launch naming a project nothing registers is stamped with an empty target and no trust, so the
/// aggregate refuses it as a missing child target.
#[test]
fn a_forged_unregistered_project_is_refused_empty() {
    let mut forged = launch();
    forged.child_project_id = "not-registered".to_string();
    let stamped = launched(&stamp(forged, who().session_cover()));
    assert_eq!(stamped.child_project_id, "");
    assert_eq!(stamped.child_root, "");
    assert_eq!(stamped.child_session, "");
    assert_eq!(stamped.trust, TargetTrust::default());
}

/// A command that is not a session command passes through the stamp unchanged, since the allowlist
/// refuses what it must beforehand.
#[test]
fn a_book_that_is_not_a_session_command_is_unchanged() {
    let gate = gate();
    let me = futures_identity(&gate);
    let book = CommandBook {
        cover: Some(who().run_cover()),
        page: Some(CommandPage {
            payload: Some(angzarr_embedded::Any {
                type_url: "type.googleapis.com/not.a.Command".to_string(),
                value: vec![1, 2, 3].into(),
            }),
            ..CommandPage::default()
        }),
    };
    assert_eq!(gate.stamp(&me, book.clone()), book);
}
