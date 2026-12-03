//! A container run's gate (design 8.1, 8.2): the run's own bearer, a closed
//! list of commands, the requester and a launch's evidence stamped from the
//! daemon's own records, never from the payload.

use std::sync::Arc;

use angzarr_coordinator::{Arrival, BodyKind, Credential, Gate};
use angzarr_embedded::v1::{command_page, Command, CommandBook, CommandPage, Cover, Uuid};
use angzarr_embedded::{Domain, Payload};
use run_ports::{Bearer, Token};
use sessions::{
    ChildEnvEntry, ChildProgram, ClearChild, CloseSession, DeliverMessages, Delivery, DisarmWake,
    IssueWake, LaunchChild, RequestRetitle, SendMessage, SessionCommand, SessionRef, SetKept,
    SetSessionTitle, TargetTrust,
};

use crate::gate::url;
use crate::run_gate::{run_allowlist, ChildEvidence, ChildPlans, RunFacts, RunGate};
use crate::Identity;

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

fn gate() -> RunGate {
    RunGate::new(&facts(), RUN, &token(), 3, Arc::new(Registry))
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
fn futures_identity(gate: &RunGate) -> <RunGate as Gate>::Identity {
    let text = Bearer::compose(RUN, &token()).expose().to_string();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(gate.identify(Arrival::Loopback, Some(&presented(&text))))
        .expect("admitted")
        .identity()
        .clone()
}

#[tokio::test]
async fn run_gate_admits_its_run_only() {
    let gate = gate();
    let own = Bearer::compose(RUN, &token());
    assert!(gate
        .identify(Arrival::Loopback, Some(&presented(own.expose())))
        .await
        .is_ok());
}

#[tokio::test]
async fn refuses_the_user_bearer_and_another_runs() {
    let gate = gate();
    let other_run = "5f0c7a52-1111-5111-8111-000000000002";
    let cases: Vec<(&str, Option<Credential>)> = vec![
        ("no credential", None),
        (
            "the user bearer: the token alone",
            Some(presented(&token().to_text())),
        ),
        (
            "another run, this run's token",
            Some(presented(Bearer::compose(other_run, &token()).expose())),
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
            Some(presented(
                &Bearer::compose(RUN, &token()).expose().to_uppercase(),
            )),
        ),
        (
            "another scheme",
            Some(Credential::peer_certificate(
                Bearer::compose(RUN, &token()).expose().as_bytes(),
            )),
        ),
    ];
    for (what, credential) in cases {
        let refused = gate.identify(Arrival::Loopback, credential.as_ref()).await;
        assert!(refused.is_err(), "{what}");
    }
}

// The user's gate admits only the user bearer; a run's bearer is not it.
#[tokio::test]
async fn a_runs_bearer_is_not_the_users() {
    let user = crate::UserGate::new(&token());
    let own = Bearer::compose(RUN, &token());
    assert!(user
        .identify(Arrival::Loopback, Some(&presented(own.expose())))
        .await
        .is_err());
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
