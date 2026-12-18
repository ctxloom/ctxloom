//! The daemon's gate: the user bearer, and nothing else.

use angzarr_coordinator::{Arrival, BodyKind, Credential, Gate};
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::Payload;
use run_ports::{Bearer, Token};

use crate::gate::url;
use crate::user_gate::{allowlist_for, user_allowlist, User, UserGate};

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
    // A removal intent is the purge build's alone (R-purge-plain): the
    // default build's list leaves it out, and its own test says so.
    let list = allowlist_for(true);
    let commands = sessions::SessionCommand::type_urls();
    let facts = sessions::SessionFact::type_urls();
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
        aggregate: sessions::SESSION_DOMAIN.to_string(),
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

/// A run's holder takes the lease as a fact only; the lapse is the daemon's own and the
/// user cannot record it.
#[test]
fn the_user_may_take_a_runs_lease_as_a_fact_and_never_record_its_lapse() {
    let list = user_allowlist();
    let type_url = url::<runs::RecordLeaseTaken>();
    assert!(
        list.permits_body(BodyKind::Fact, &type_url).is_ok(),
        "{type_url}"
    );
    assert!(
        list.permits_body(BodyKind::Command, &type_url).is_err(),
        "{type_url}"
    );
    assert!(list
        .permits_body(BodyKind::Fact, &url::<runs::RecordLeaseLapsed>())
        .is_err());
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
    use angzarr_embedded::v1::{CommandBook, CommandPage};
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
        launch: Some(sessions::AgentLaunch {
            env: vec![sessions::ChildEnvEntry {
                name: "ANTHROPIC_API_KEY".to_string(),
                plain: "sk-secret".to_string(),
                sealed: Vec::new(),
            }],
            ..sessions::AgentLaunch::default()
        }),
    }
    .into();
    CommandBook {
        cover: Some(Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([1; 16])),
            edition: None,
        }),
        page: Some(CommandPage {
            payload: Some(command.to_any()),
            ..CommandPage::default()
        }),
    }
}

fn limit_of(book: &angzarr_embedded::v1::CommandBook) -> u32 {
    let Some(command) = book.page.as_ref() else {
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

fn launch_of(book: &angzarr_embedded::v1::CommandBook) -> sessions::AgentLaunch {
    let command = book.page.as_ref().expect("a command");
    match sessions::SessionCommand::from_any(command.payload.as_ref().unwrap()).unwrap() {
        sessions::SessionCommand::LaunchChild(launch) => launch.launch.expect("a launch"),
        other => panic!("not a launch: {other:?}"),
    }
}

/// What seals a launch: each value to `sealed:<value>`.
struct Sealed;

impl crate::LaunchSealing for Sealed {
    fn sealed(&self, asked: &sessions::LaunchChild) -> Option<sessions::AgentLaunch> {
        let mut launch = asked.launch.clone()?;
        for entry in &mut launch.env {
            entry.sealed = format!("sealed:{}", entry.plain).into_bytes();
            entry.plain.clear();
        }
        Some(launch)
    }
}

/// The daemon seals the one call: the launch the owner receives is the
/// sealing's, with no value plain, whatever the client sent.
#[test]
fn the_user_gate_seals_the_launch_before_the_owner_sees_it() {
    let gate = UserGate::new(&bearer()).with_sealing(std::sync::Arc::new(Sealed));
    let launch = launch_of(&gate.stamp(&User, launch_book(1)));
    assert_eq!(launch.env[0].sealed, b"sealed:sk-secret");
    assert!(launch.env[0].plain.is_empty());
}

/// A gate with no sealing never lets a value sent in the clear reach the
/// owner's stream.
#[test]
fn a_user_gate_with_no_sealing_drops_a_value_sent_in_the_clear() {
    let gate = UserGate::new(&bearer());
    assert!(launch_of(&gate.stamp(&User, launch_book(1))).env.is_empty());
}

/// A book that is not a launch passes the user's gate unchanged.
#[test]
fn the_user_gate_leaves_every_other_command_as_sent() {
    let gate = UserGate::new(&bearer());
    let mut book = launch_book(1);
    book.page.as_mut().unwrap().payload = None;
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
    let Some(command) = book.page.as_ref() else {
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
        let Some(command) = book.page.as_mut() else {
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

// R-purge-plain: the default build can record no removal intent. A removal's
// `PurgeStreams` step is one no default-build code would ever resume, so the
// gate does not let a client record the intent that names it.

/// A removal intent as a client sends it: the command, as a book.
fn removal_book() -> angzarr_embedded::v1::CommandBook {
    use angzarr_embedded::v1::{CommandBook, CommandPage};
    let command: sessions::SessionCommand = sessions::RemoveSession {
        harp: "amber-swift-owl".to_string(),
        even_if_live: false,
        evidence: sessions::RemovalEvidence::default(),
    }
    .into();
    CommandBook {
        cover: Some(Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([1; 16])),
            edition: None,
        }),
        page: Some(CommandPage {
            payload: Some(command.to_any()),
            ..CommandPage::default()
        }),
    }
}

/// The default build's user gate refuses a client that sends `RemoveSession`, as a command, and
/// `RecordRemovalStepDone`, as a fact.
#[test]
fn the_default_builds_user_may_record_no_removal_intent() {
    let list = allowlist_for(false);
    assert!(
        list.permits(&removal_book()).is_err(),
        "RemoveSession is refused"
    );
    assert!(list
        .permits_body(BodyKind::Command, &url::<sessions::RemoveSession>())
        .is_err());
    assert!(list
        .permits_body(BodyKind::Fact, &url::<sessions::RecordRemovalStepDone>())
        .is_err());
}

/// Everything else of the session domain stays on the default build's list: the removal pair is
/// the only difference between the two builds.
#[test]
fn the_default_builds_list_is_the_purge_builds_less_the_removal_pair() {
    let plain = allowlist_for(false);
    let purge = allowlist_for(true);
    let removal = [
        (BodyKind::Command, url::<sessions::RemoveSession>()),
        (BodyKind::Fact, url::<sessions::RecordRemovalStepDone>()),
    ];
    let commands = sessions::SessionCommand::type_urls()
        .into_iter()
        .map(|url| (BodyKind::Command, url));
    let facts = sessions::SessionFact::type_urls()
        .into_iter()
        .map(|url| (BodyKind::Fact, url));
    for (kind, type_url) in commands.chain(facts) {
        let is_removal = removal.contains(&(kind, type_url.clone()));
        assert!(
            purge.permits_body(kind, &type_url).is_ok(),
            "{type_url} on the purge build"
        );
        assert_eq!(
            plain.permits_body(kind, &type_url).is_ok(),
            !is_removal,
            "{type_url} on the default build"
        );
    }
}

/// The purge build's user may record a removal intent: the destroy verbs need it.
#[test]
fn the_purge_builds_user_may_record_a_removal_intent() {
    let list = allowlist_for(true);
    assert!(list.permits(&removal_book()).is_ok());
    assert!(list
        .permits_body(BodyKind::Fact, &url::<sessions::RecordRemovalStepDone>())
        .is_ok());
}

/// The list a build's gate carries is its flavour's: this crate's `purge` feature, which the
/// daemon's `purge` feature turns on, is what tells the two apart.
#[test]
fn the_builds_user_list_is_its_flavours() {
    assert_eq!(
        user_allowlist(),
        allowlist_for(crate::user_gate::DESTRUCTIVE)
    );
}

/// The same book with a type no allowlist carries, as the plain destroy check sends it beside the
/// removal: a build that treats `RemoveSession` as unlisted answers both alike.
fn unlisted_book() -> angzarr_embedded::v1::CommandBook {
    let mut book = removal_book();
    if let Some(command) = book.page.as_mut() {
        command.payload = Some(angzarr_embedded::Any {
            type_url: "/ctxloom.sessions.v1.NoSuchCommand".to_string(),
            value: Vec::new().into(),
        });
    }
    book
}

/// The same book with a type the plain list DOES carry (`SetSessionTitle`), as the check sends it
/// beside the others: past the gate it reaches the decider, which refuses a session that does
/// not exist in its own words. It is the control that shows the check can tell the gate's
/// refusal from the decider's.
fn listed_book() -> angzarr_embedded::v1::CommandBook {
    let mut book = removal_book();
    if let Some(command) = book.page.as_mut() {
        command.payload = Some(angzarr_embedded::Any {
            type_url: url::<sessions::SetSessionTitle>(),
            value: Vec::new().into(),
        });
    }
    book
}

fn hex_of(book: &angzarr_embedded::v1::CommandBook) -> String {
    use prost::Message;
    book.encode_to_vec()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The frames `scripts/plain-destroy-check.sh` sends to the plain daemon are these books, so the
/// check's comparison is the gate's answer to `RemoveSession` against its answer to an unlisted
/// command, and not an answer to a malformed message.
#[test]
fn the_plain_destroy_checks_frames_are_these_books() {
    let script = include_str!("../../../../../scripts/plain-destroy-check.sh");
    for (name, book) in [
        ("removal_book_hex", removal_book()),
        ("unlisted_book_hex", unlisted_book()),
        ("listed_book_hex", listed_book()),
    ] {
        let hex = hex_of(&book);
        assert!(
            script.contains(&format!("{name}={hex}\n")),
            "the script's {name} is not this book's encoding: {hex}"
        );
    }
    assert!(
        allowlist_for(false).permits(&unlisted_book()).is_err(),
        "an unlisted command is refused by the gate"
    );
    assert!(
        allowlist_for(false).permits(&listed_book()).is_ok(),
        "the control passes the plain gate, to be judged by the decider"
    );
}
