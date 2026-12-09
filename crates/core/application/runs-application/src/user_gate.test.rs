//! The daemon's gate: the user bearer, and nothing else.

use angzarr_coordinator::{Arrival, BodyKind, Credential, Gate};
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Domain, Payload};
use run_ports::{Bearer, Token};

use crate::gate::url;
use crate::user_gate::{user_allowlist, User, UserGate};

fn bearer() -> Token {
    Token::from_bytes([42; 32])
}

fn presented(text: &str) -> Credential {
    Credential::bearer(text.as_bytes())
}

#[tokio::test]
async fn the_minted_bearer_is_the_user() {
    let gate = UserGate::new(&bearer());
    let principal = gate
        .identify(Arrival::Loopback, Some(&presented(&bearer().to_text())))
        .await
        .expect("the user");
    assert_eq!(*principal.identity(), User);
    assert_eq!(*principal.allowlist(), user_allowlist());
}

// S11: whatever is wrong, the answer is the same bare refusal.
#[tokio::test]
async fn anything_but_the_minted_bearer_is_a_bare_unauthenticated() {
    let gate = UserGate::new(&bearer());
    let other = Token::from_bytes([7; 32]);
    let run = "5f0c7a52-1111-5111-8111-000000000001";
    let cases: Vec<(&str, Option<Credential>)> = vec![
        ("no credential", None),
        ("another bearer", Some(presented(&other.to_text()))),
        (
            "a run's bearer of the same secret",
            Some(presented(Bearer::compose(run, &bearer()).expose())),
        ),
        (
            "upper case",
            Some(presented(&bearer().to_text().to_uppercase())),
        ),
        ("not hex", Some(presented("garbage"))),
        ("empty", Some(presented(""))),
        (
            "another scheme",
            Some(Credential::peer_certificate(
                bearer().to_text().as_bytes().to_vec(),
            )),
        ),
    ];
    for (what, credential) in cases {
        let refused = gate.identify(Arrival::Loopback, credential.as_ref()).await;
        assert!(refused.is_err(), "{what}");
    }
}

// Authenticated means the user: every command and fact the session domain
// handles, on any of its streams.
#[test]
fn the_user_may_send_everything_the_session_domain_handles_to_any_session() {
    let list = user_allowlist();
    let commands = <sessions::SessionAggregate as Domain>::Command::type_urls();
    let facts = <sessions::SessionAggregate as Domain>::Fact::type_urls();
    assert!(commands.len() > 5 && facts.len() > 5);
    for type_url in &commands {
        assert!(
            list.permits_body(BodyKind::Command, type_url).is_ok(),
            "{type_url}"
        );
    }
    for type_url in &facts {
        assert!(
            list.permits_body(BodyKind::Fact, type_url).is_ok(),
            "{type_url}"
        );
    }
    for type_url in [
        url::<sessions::RecordTurnEnded>(),
        url::<sessions::RecordPromptSubmitted>(),
        url::<sessions::BindEngineSession>(),
    ] {
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_ok(),
            "{type_url}"
        );
    }
    for type_url in [
        url::<sessions::SendMessage>(),
        url::<sessions::LaunchChild>(),
    ] {
        assert!(
            list.permits_body(BodyKind::Command, &type_url).is_ok(),
            "{type_url}"
        );
    }
    let gate = UserGate::new(&bearer());
    let any = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([9; 16])),
        edition: None,
    };
    assert!(gate.owns(&User, &any));
}

// U4: the user may stop a run (a hosted one-shot's command, on a signal),
// and send the runs domain nothing else.
#[test]
fn the_user_may_ask_a_run_to_stop_and_nothing_else_of_the_runs_domain() {
    let list = user_allowlist();
    assert!(list
        .permits_body(BodyKind::Command, &url::<runs::RequestStop>())
        .is_ok());
    assert!(list
        .permits_body(BodyKind::Command, &url::<runs::QueueTurn>())
        .is_err());
    assert!(list
        .permits_body(BodyKind::Fact, &url::<runs::RequestStop>())
        .is_err());
}

// U5: a frontend reports its terminal session's start and exit (or that it
// never started), as facts of the run; no other runner fact, and none as a
// command.
#[test]
fn the_user_may_report_a_terminal_s_start_and_exit_and_no_other_runner_fact() {
    let list = user_allowlist();
    for type_url in [
        url::<runs::RecordRunnerStarted>(),
        url::<runs::RecordRunExited>(),
        url::<runs::RecordLaunchFailed>(),
    ] {
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_ok(),
            "{type_url}"
        );
        assert!(
            list.permits_body(BodyKind::Command, &type_url).is_err(),
            "{type_url}"
        );
    }
    for type_url in [
        url::<runs::RecordTurnCompleted>(),
        url::<runs::RecordRunnerLost>(),
        url::<runs::RecordLaunchOrphaned>(),
    ] {
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_err(),
            "{type_url}"
        );
    }
}

// P5 (pattern 3 of the messages-only design): a run's holder, a frontend a
// process of the user, takes and releases the lease of its run as
// facts; the daemon's lapse is its own and never sent; a frontend's stop and
// notice are commands. RED: nothing admits them yet.
#[test]
fn the_user_may_take_and_release_a_runs_lease_as_facts_and_never_record_its_lapse() {
    let list = user_allowlist();
    for type_url in [
        url::<runs::RecordLeaseTaken>(),
        url::<runs::RecordLeaseReleased>(),
    ] {
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_ok(),
            "{type_url}"
        );
        assert!(
            list.permits_body(BodyKind::Command, &type_url).is_err(),
            "{type_url}"
        );
    }
    assert!(list
        .permits_body(BodyKind::Fact, &url::<runs::RecordLeaseLapsed>())
        .is_err());
}

// P5: a watcher records its watch of a session as a fact of the session; the
// session domain's facts are the user's already, read from its aggregate.
#[test]
fn the_user_may_record_a_watch_of_a_session_opened_and_closed() {
    let list = user_allowlist();
    for type_url in [
        url::<sessions::RecordWatchOpened>(),
        url::<sessions::RecordWatchClosed>(),
    ] {
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_ok(),
            "{type_url}"
        );
    }
}

// Step 8 U1: the user gives and takes back a project's trust, as commands
// of the trust domain, and as nothing else.
#[test]
fn the_user_may_grant_and_revoke_a_projects_trust_as_commands() {
    let list = user_allowlist();
    for type_url in [url::<trust::GrantTrust>(), url::<trust::RevokeTrust>()] {
        assert!(
            list.permits_body(BodyKind::Command, &type_url).is_ok(),
            "{type_url}"
        );
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_err(),
            "{type_url}"
        );
    }
}

// Step 8 U4: the user answers an ask (a command) and an engine withdraws
// one (a fact); the ask itself and its name's claim are the daemon's own.
#[test]
fn the_user_may_answer_an_ask_and_withdraw_one_and_never_ask_or_claim() {
    let list = user_allowlist();
    let answer = url::<approvals::AnswerApproval>();
    assert!(list.permits_body(BodyKind::Command, &answer).is_ok());
    assert!(list.permits_body(BodyKind::Fact, &answer).is_err());
    let withdrawn = url::<approvals::RecordApprovalWithdrawn>();
    assert!(list.permits_body(BodyKind::Fact, &withdrawn).is_ok());
    assert!(list.permits_body(BodyKind::Command, &withdrawn).is_err());
    for kind in [BodyKind::Command, BodyKind::Fact] {
        for type_url in [
            url::<approvals::RecordApprovalAsked>(),
            url::<approvals::ClaimApprovalName>(),
        ] {
            assert!(list.permits_body(kind, &type_url).is_err(), "{type_url}");
        }
    }
}

// Step 10a U0: the library domain's commands and facts (protos.md §1's
// gate): an observation and a step's outcome as facts, the five operations
// as commands, and none of them the other way round.
#[test]
fn the_user_may_send_the_library_domains_commands_and_facts() {
    let list = user_allowlist();
    let commands = [
        url::<library_tree::ReplaceFile>(),
        url::<library_tree::CreateDirectory>(),
        url::<library_tree::TrashPath>(),
        url::<library_tree::MovePath>(),
        url::<library_tree::RunSequence>(),
    ];
    let facts = [
        url::<library_tree::RecordTreeObserved>(),
        url::<library_tree::RecordStepDone>(),
        url::<library_tree::RecordStepFailed>(),
    ];
    for type_url in commands {
        assert!(
            list.permits_body(BodyKind::Command, &type_url).is_ok(),
            "{type_url}"
        );
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_err(),
            "{type_url}"
        );
    }
    for type_url in facts {
        assert!(
            list.permits_body(BodyKind::Fact, &type_url).is_ok(),
            "{type_url}"
        );
        assert!(
            list.permits_body(BodyKind::Command, &type_url).is_err(),
            "{type_url}"
        );
    }
}

// The gate keeps the digest alone: nothing it renders is the bearer.
#[test]
fn the_gate_shows_no_bearer() {
    let shown = format!("{:?}", UserGate::new(&bearer()));
    assert!(!shown.contains(&*bearer().to_text()), "{shown}");
    assert!(shown.starts_with("UserGate"), "{shown}");
}

fn launch_book(limit: u32) -> angzarr_embedded::v1::CommandBook {
    use angzarr_embedded::v1::{command_page, Command, CommandBook, CommandPage};
    let command: sessions::SessionCommand = sessions::LaunchChild {
        child_project_id: "calm-otter".to_string(),
        child_session: "child".to_string(),
        child_root: "/work".to_string(),
        trust: sessions::TargetTrust::default(),
        delegation_limit: limit,
        requester: None,
        runtime: String::new(),
        workspace: String::new(),
    }
    .into();
    CommandBook {
        cover: Some(Cover {
            domain: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([1; 16])),
            edition: None,
        }),
        page: Some(CommandPage {
            body: Some(command_page::Body::Command(Command {
                payload: Some(command.to_any()),
                handling: None,
            })),
            ..CommandPage::default()
        }),
    }
}

fn limit_of(book: &angzarr_embedded::v1::CommandBook) -> u32 {
    use angzarr_embedded::v1::command_page;
    let Some(command_page::Body::Command(command)) =
        book.page.as_ref().and_then(|page| page.body.as_ref())
    else {
        panic!("a command");
    };
    match sessions::SessionCommand::from_any(command.payload.as_ref().unwrap()).unwrap() {
        sessions::SessionCommand::LaunchChild(launch) => launch.delegation_limit,
        other => panic!("not a launch: {other:?}"),
    }
}

// R9 (a3): the delegation limit is the gate's evidence, never the client's:
// whatever the launch said, it leaves the gate with the gate's own.
#[test]
fn the_user_gate_stamps_the_delegation_limit_of_a_launch() {
    let gate = UserGate::new(&bearer());
    assert_eq!(
        limit_of(&gate.stamp(&User, launch_book(1_000))),
        sessions::DEFAULT_DELEGATION_LIMIT
    );
    assert_eq!(limit_of(&gate.stamp(&User, launch_book(0))), 16);
    let tight = UserGate::new(&bearer()).with_delegation_limit(2);
    assert_eq!(limit_of(&tight.stamp(&User, launch_book(1_000))), 2);
}

// Any command but a launch passes the user's gate as it was sent.
#[test]
fn the_user_gate_leaves_every_other_command_as_sent() {
    let gate = UserGate::new(&bearer());
    let mut book = launch_book(1);
    book.page.as_mut().unwrap().body = None;
    assert_eq!(gate.stamp(&User, book.clone()), book);
}

/// What the daemon holds of each session's recorded grant, scripted.
struct Granted(Option<u32>);

impl crate::DelegationLimits for Granted {
    fn limit_of(&self, _session: &Uuid) -> Option<u32> {
        self.0
    }
}

// R9: the limit stamped on a launch is the OWNER's recorded grant: a session
// granted none (limit 0) has every launch of its stamped 0, which its
// aggregate refuses; one with no grant recorded gets the gate's default.
#[test]
fn the_user_gate_stamps_the_owners_recorded_grant() {
    let granted = |limit| UserGate::new(&bearer()).with_limits(std::sync::Arc::new(Granted(limit)));
    assert_eq!(
        limit_of(&granted(Some(0)).stamp(&User, launch_book(1_000))),
        0
    );
    assert_eq!(
        limit_of(&granted(Some(3)).stamp(&User, launch_book(1_000))),
        3
    );
    assert_eq!(
        limit_of(&granted(None).stamp(&User, launch_book(1_000))),
        sessions::DEFAULT_DELEGATION_LIMIT,
        "no grant recorded: the gate's default"
    );
}
