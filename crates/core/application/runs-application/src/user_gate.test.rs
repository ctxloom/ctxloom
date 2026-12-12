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

/// The bearer the daemon minted identifies the user and carries the user's allowlist.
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

/// Every wrong credential (none, another bearer, a run's bearer of the same secret, upper case, not
/// hex, empty, another scheme) gets the same bare refusal.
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

/// An authenticated user may send every command and fact the session domain handles, to any session
/// stream.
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
        url::<runs::RecordTurnEnded>(),
        url::<runs::RecordPromptSubmitted>(),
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

/// The user may send a run a stop command and nothing else of the runs domain, neither another
/// command nor the stop as a fact.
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

/// A frontend may report its terminal's start, exit and failed launch as run facts, never as
/// commands, and no other runner fact.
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

/// A run's holder takes and releases the lease as facts only; the lapse is the daemon's own and the
/// user cannot record it.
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

/// A watcher may record a session watch opening and closing as facts of the session.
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

/// The user may grant and revoke a project's trust as trust-domain commands and not as facts.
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

/// The user may answer an approval (command) and an engine may withdraw one (fact); recording an
/// ask or claiming its name is the daemon's own and refused either way.
#[test]
fn the_user_may_answer_an_ask_and_withdraw_one_and_never_ask_or_claim() {
    let list = user_allowlist();
    let answer = url::<runs::AnswerRunAsk>();
    assert!(list.permits_body(BodyKind::Command, &answer).is_ok());
    assert!(list.permits_body(BodyKind::Fact, &answer).is_err());
    let withdrawn = url::<runs::RecordRunAskWithdrawn>();
    assert!(list.permits_body(BodyKind::Fact, &withdrawn).is_ok());
    assert!(list.permits_body(BodyKind::Command, &withdrawn).is_err());
    for kind in [BodyKind::Command, BodyKind::Fact] {
        for type_url in [
            url::<runs::RecordRunAsked>(),
            url::<approvals::ClaimApprovalName>(),
        ] {
            assert!(list.permits_body(kind, &type_url).is_err(), "{type_url}");
        }
    }
}

/// The library domain's five operations are allowed as commands and its observation and step
/// outcomes as facts, and none the other way round.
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

/// The gate's Debug output never shows the bearer, since it keeps only the digest.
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
        harp: String::new(),
        output_dir: String::new(),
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

/// A launch's delegation limit is the gate's own evidence, never the client's: whatever the launch
/// said, it leaves with the default or the configured limit.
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

/// A book that is not a launch passes the user's gate unchanged.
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

/// The limit stamped on a launch is the owner's recorded grant (zero means every launch is refused
/// downstream), and the gate's default when none is recorded.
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

/// Outputs scripted per owner: the folder the gate reads for a launch.
struct Outputs(Option<&'static str>);

impl crate::ChildOutputs for Outputs {
    fn output_dir(&self, _owner: &Uuid, launch: &sessions::LaunchChild) -> Option<String> {
        self.0.map(|root| format!("{root}/{}", launch.harp))
    }
}

fn output_of(book: &angzarr_embedded::v1::CommandBook) -> String {
    use angzarr_embedded::v1::command_page;
    let Some(command_page::Body::Command(command)) =
        book.page.as_ref().and_then(|page| page.body.as_ref())
    else {
        panic!("a command");
    };
    match sessions::SessionCommand::from_any(command.payload.as_ref().unwrap()).unwrap() {
        sessions::SessionCommand::LaunchChild(launch) => launch.output_dir,
        other => panic!("not a launch: {other:?}"),
    }
}

/// With a port to read from, the user gate stamps the outputs folder of a launch whatever the
/// client said, and none when the port cannot read one; with no port it leaves the launch's.
#[test]
fn the_user_gate_stamps_the_outputs_folder_of_a_launch() {
    let mut book = launch_book(1);
    let forged = |book: &mut angzarr_embedded::v1::CommandBook| {
        use angzarr_embedded::v1::command_page;
        let Some(command_page::Body::Command(command)) =
            book.page.as_mut().and_then(|page| page.body.as_mut())
        else {
            panic!("a command");
        };
        let Ok(sessions::SessionCommand::LaunchChild(mut launch)) =
            sessions::SessionCommand::from_any(command.payload.as_ref().unwrap())
        else {
            panic!("a launch");
        };
        launch.harp = "kid".to_string();
        launch.output_dir = "/forged".to_string();
        command.payload = Some(sessions::SessionCommand::from(launch).to_any());
    };
    forged(&mut book);
    let with = |root| UserGate::new(&bearer()).with_outputs(std::sync::Arc::new(Outputs(root)));
    assert_eq!(
        output_of(&with(Some("/out")).stamp(&User, book.clone())),
        "/out/kid"
    );
    assert_eq!(output_of(&with(None).stamp(&User, book.clone())), "");
    assert_eq!(
        output_of(&UserGate::new(&bearer()).stamp(&User, book)),
        "/forged"
    );
}

/// The user may narrow the predefined home write set by recording the settings fact, and may record no other settings fact (the daemon's own scan writes those in process) nor answer a grant ask with any command but the one that answers asks.
#[test]
fn the_user_may_narrow_the_home_write_set_and_nothing_else_of_the_settings() {
    let list = user_allowlist();
    let narrow = url::<user_settings::RecordHomeWriteNarrowed>();
    assert!(list.permits_body(BodyKind::Fact, &narrow).is_ok());
    assert!(list.permits_body(BodyKind::Command, &narrow).is_err());
    let observed = url::<user_settings::RecordSettingsObserved>();
    assert!(list.permits_body(BodyKind::Fact, &observed).is_err());
    let extended = url::<runs::GrantExtended>();
    assert!(list.permits_body(BodyKind::Fact, &extended).is_err());
    assert!(list
        .permits_body(BodyKind::Command, &url::<runs::AnswerRunAsk>())
        .is_ok());
}
