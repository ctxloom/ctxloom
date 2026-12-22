//! The permission asks (step 8 U4): recorded by the daemon with what only
//! it knows, named under the root's project, read back and waited on; and
//! the client's naming of an ask, its answer and its withdrawal.

use std::sync::Arc;

use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::CommandBookExt;
use daemon_proto::v1;
use run_ports::Edge;
use sessions::{MintSession, Origin, SessionName};

use super::*;
use crate::server::tests::{fixture, refused, resolve, Fixture, COMMIT, PROJECT, ROOT};
use crate::{Api, ApiError};

pub(crate) const ROOT_NAME: &str = "projects/calm-quiet-heron/sessions/amber-quiet-heron";
pub(crate) const CHILD_NAME: &str = "projects/calm-quiet-heron/sessions/brisk-copper-moth";

/// The words a test derives an ask's name from: the engine request id `toolu_N`
/// (the last character of the id it is derived from) takes the Nth word, round and round.
struct Words(Vec<&'static str>);

impl AskNames for Words {
    fn derive(&self, request_id: &str) -> String {
        let n = request_id
            .chars()
            .last()
            .and_then(|c| c.to_digit(10))
            .unwrap_or(1) as usize;
        self.0[(n - 1) % self.0.len()].to_string()
    }
}

pub(crate) fn uid(name: &str) -> String {
    SessionName::parse(name).unwrap().uid()
}

/// The project registered, its root session and that session's child
/// minted, the child hosted asking with `timeout`, and the API over them
/// offering `words`: the API and its pending approvals.
pub(crate) async fn asking(
    f: &Fixture,
    timeout: u64,
    words: Vec<&'static str>,
) -> (Api<crate::server::tests::World>, PendingApprovals) {
    asking_with(f, Some(timeout), words).await
}

/// The root session's child minted at the stream `root`.
async fn mint_child(f: &Fixture, root: angzarr_embedded::v1::Uuid) {
    let mint = MintSession {
        harp: "brisk-copper-moth".to_string(),
        project_id: PROJECT.to_string(),
        project_dir: ROOT.to_string(),
        output_dir: format!("{ROOT}/ctxloom/brisk-copper-moth"),
        engine: "claude-code".to_string(),
        origin: Origin::Session,
        started_at: None,
        depth: 1,
        owner: Some(sessions::SessionRef {
            project_id: PROJECT.to_string(),
            session: uid(ROOT_NAME),
        }),
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    };
    let cover = Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(root),
        edition: None,
    };
    f.world
        .handle(sessions::keyed_book(cover, &mint, "mint:child"))
        .await
        .unwrap();
}

/// As [`asking`], its run recorded only when `timeout` is given.
async fn asking_with(
    f: &Fixture,
    timeout: Option<u64>,
    words: Vec<&'static str>,
) -> (Api<crate::server::tests::World>, PendingApprovals) {
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-quiet-heron").await;
    mint_child(f, SessionName::parse(CHILD_NAME).unwrap().root()).await;
    if let Some(timeout) = timeout {
        record_run(f, Some(timeout), "default").await;
    }
    let index = PendingApprovals::default();
    let api = f.restarted().await.approving(Approving {
        index: index.clone(),
        names: Arc::new(Words(words)),
    });
    (api, index)
}

/// The child's run enqueued with a recorded spec (its `approval_timeout`, none
/// recorded when `timeout` is none) and its loadout naming `agent`: what an
/// ask reads.
pub(crate) async fn record_run(f: &Fixture, timeout: Option<u64>, agent: &str) {
    record_run_of(f, &uid(CHILD_NAME), timeout, agent).await;
}

/// As [`record_run`], of the session `session`.
async fn record_run_of(f: &Fixture, session: &str, timeout: Option<u64>, agent: &str) {
    let session = session.to_string();
    let spec = runs::LaunchSpec {
        approval_timeout_seconds: timeout.map(|t| u32::try_from(t).unwrap()),
        ..Default::default()
    };
    let enqueue = runs::EnqueueRun {
        face: None,
        session: session.clone(),
        incarnation: 1,
        mode: runs::RunMode::Structured,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string()],
        credential: runs::CredentialEvidence::default(),
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: Some(spec),
        session_runtime: String::new(),
        owner: None,
        harp: String::new(),
        open_incarnation: None,
        location: None,
    };
    let run_cover = Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(&session, 1)),
        edition: None,
    };
    f.world
        .handle(angzarr_embedded::v1::CommandBook::command_of(
            run_cover,
            &runs::RunCommand::from(enqueue),
        ))
        .await
        .unwrap();
    let loadout = runs::Loadout {
        agent: agent.to_string(),
        ..Default::default()
    };
    f.world
        .record(runs::loadout_book(&session, 1, 0, loadout))
        .await
        .unwrap();
}

/// The child's first run's id, as an ask names it.
fn run_id() -> String {
    uuid::Uuid::from_slice(&runs::run_root(&uid(CHILD_NAME), 1).value)
        .unwrap()
        .hyphenated()
        .to_string()
}

pub(crate) fn create(request_id: &str) -> v1::CreateApprovalRequest {
    v1::CreateApprovalRequest {
        parent: "projects/calm-quiet-heron".to_string(),
        session: uid(CHILD_NAME),
        engine_request_id: request_id.to_string(),
        tool_name: "Bash".to_string(),
        input_json: r#"{"command":"rm -rf build/"}"#.to_string(),
        request_id: "r".to_string(),
    }
}

pub(crate) async fn caught(f: &Fixture, index: &PendingApprovals) {
    let mut caught = pending_approvals::caught_up(index.clone());
    caught
        .step(&f.world.store, f.world.registry.catalog())
        .await
        .unwrap();
}

/// An ask is recorded with the engine, timeout and tool the daemon knows, named under its root session's project; a retry of the same engine request is the same approval, and it is read back and listed under its root.
#[tokio::test]
async fn an_ask_is_recorded_with_what_the_daemon_knows_and_named_under_its_root_project() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    assert_eq!(
        made.name,
        "projects/calm-quiet-heron/approvals/ask-tidy-wren"
    );
    assert_eq!(made.child, CHILD_NAME);
    assert_eq!(made.root, ROOT_NAME);
    assert_eq!(made.engine, "claude-code");
    assert_eq!(made.tool_name, "Bash");
    assert!(made.input_excerpt.contains("rm -rf build/"));
    assert_eq!(made.state, "waiting");
    assert_eq!(made.timeout_seconds, 300);
    assert_eq!(made.uid, runs::ask_uid(&run_id(), "toolu_1"));
    let ids: Vec<&str> = made.options.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["allow-once", "allow-session", "allow-always", "deny"]);
    let expire = made.expire_time.unwrap().seconds - made.ask_time.unwrap().seconds;
    assert_eq!(expire, 300);
    // A retry of the same request is the approval it made.
    caught(&f, &index).await;
    let again = api.create_approval(create("toolu_1")).await.unwrap();
    assert_eq!(again, made);
    // Read, and listed under its root.
    let got = api
        .get_approval(v1::GetApprovalRequest {
            name: made.name.clone(),
        })
        .await
        .unwrap();
    assert_eq!(got, made);
    let listed = api
        .list_approvals(v1::ListApprovalsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            root: ROOT_NAME.to_string(),
            waiting: true,
            ..v1::ListApprovalsRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(listed.approvals, vec![made.clone()]);
    let elsewhere = api
        .list_approvals(v1::ListApprovalsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            root: CHILD_NAME.to_string(),
            ..v1::ListApprovalsRequest::default()
        })
        .await
        .unwrap();
    assert!(elsewhere.approvals.is_empty());
}

/// The ask's name is derived from its request id, so two asks that derive one name are both
/// made: the older keeps the name, the later is listed widened (`-2`), and either is named in
/// full by its request id.
#[tokio::test]
async fn two_asks_deriving_one_name_are_widened_when_listed_and_each_named_by_its_request_id() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let first = api.create_approval(create("toolu_1")).await.unwrap();
    let second = api.create_approval(create("toolu_2")).await.unwrap();
    caught(&f, &index).await;
    assert!(first.name.ends_with("/ask-tidy-wren"), "{}", first.name);
    assert!(second.name.ends_with("/ask-tidy-wren"), "{}", second.name);
    let listed = api
        .list_approvals(v1::ListApprovalsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            waiting: true,
            ..v1::ListApprovalsRequest::default()
        })
        .await
        .unwrap();
    let names: Vec<&str> = listed.approvals.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "projects/calm-quiet-heron/approvals/ask-tidy-wren",
            "projects/calm-quiet-heron/approvals/ask-tidy-wren-2"
        ]
    );
    let by_request_id = api
        .get_approval(v1::GetApprovalRequest {
            name: format!("projects/calm-quiet-heron/approvals/{}", second.uid),
        })
        .await
        .unwrap();
    assert_eq!(by_request_id.uid, second.uid);
    assert_eq!(
        by_request_id.name,
        "projects/calm-quiet-heron/approvals/ask-tidy-wren-2"
    );
}

/// B1: answering the listed `-2` is answered, and read back as the ask
/// answered, not "unknown ask" (the listed name is no longer anyone's once it
/// settles); an answer prepared by the first ask's full id, after the first
/// settled and `-2` took the plain name, grants the first only.
#[tokio::test]
async fn an_answer_is_read_back_by_the_ask_it_was_for_though_the_listed_names_shift() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let first = api.create_approval(create("toolu_1")).await.unwrap();
    let second = api.create_approval(create("toolu_2")).await.unwrap();
    caught(&f, &index).await;
    *f.world.folding.lock().unwrap() = Some(index.clone());
    let project = "projects/calm-quiet-heron/approvals";
    let answered = api
        .answer_approval(answer(&format!("{project}/ask-tidy-wren-2"), "deny", "b-1"))
        .await
        .expect("the answer to the listed -2 is read back");
    assert_eq!(answered.approval.unwrap().uid, second.uid);
    caught(&f, &index).await;
    // The plain name is still the first's; answer the first by its id.
    let by_id = api
        .answer_approval(answer(
            &format!("{project}/{}", first.uid),
            "allow-once",
            "b-2",
        ))
        .await
        .unwrap();
    assert_eq!(by_id.approval.as_ref().unwrap().uid, first.uid);
    assert_eq!(by_id.approval.unwrap().option, "allow-once");
    caught(&f, &index).await;
    let second_now = api
        .get_approval(v1::GetApprovalRequest {
            name: format!("{project}/{}", second.uid),
        })
        .await
        .unwrap();
    assert_eq!(second_now.option, "deny", "the second is the one denied");
}

/// An ask's name is a function of its request id alone.
#[tokio::test]
async fn an_ask_names_itself_from_its_request_id() {
    let f = fixture();
    let (api, _) = asking(&f, 300, vec!["tidy-wren", "pale-moth"]).await;
    let first = api.create_approval(create("toolu_1")).await.unwrap();
    let second = api.create_approval(create("toolu_2")).await.unwrap();
    assert!(first.name.ends_with("/ask-tidy-wren"), "{}", first.name);
    assert!(second.name.ends_with("/ask-pale-moth"), "{}", second.name);
}

/// An ask on a run that has ended is refused by the run, with its coded refusal, and records
/// nothing: the asking tool is told at once.
#[tokio::test]
async fn an_ask_on_an_ended_run_is_refused_and_records_nothing() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let run_cover = Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(&uid(CHILD_NAME), 1)),
        edition: None,
    };
    f.world
        .record(runs::fact_book(
            run_cover.clone(),
            &runs::RecordRunExited {
                detail: String::new(),
                code: 0,
                signal: 0,
                diagnosis: Default::default(),
            },
            "exit",
        ))
        .await
        .unwrap();
    let (_, _): (_, runs_proto::v1::RunIsEnded) =
        refused(api.create_approval(create("toolu_1")).await);
    caught(&f, &index).await;
    let listed = api
        .list_approvals(v1::ListApprovalsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            ..v1::ListApprovalsRequest::default()
        })
        .await
        .unwrap();
    assert!(listed.approvals.is_empty());
}

/// An ask whose approval timeout is zero is recorded already expired.
#[tokio::test]
async fn an_ask_with_no_time_is_expired_at_once() {
    let f = fixture();
    let (api, _) = asking(&f, 0, vec!["tidy-wren"]).await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    assert_eq!(made.state, "expired");
    assert_eq!(made.timeout_seconds, 0);
}

/// An ask for a session with no recorded run is refused as not hosted, and one for an unknown session as not found.
#[tokio::test]
async fn an_ask_of_a_session_not_hosted_or_unknown_is_refused() {
    let f = fixture();
    let (api, _) = asking_with(&f, None, vec!["tidy-wren"]).await;
    let (_, hosted): (_, v1::SessionNotHosted) = refused(api.create_approval(create("t")).await);
    assert_eq!(hosted.name, CHILD_NAME);
    let mut nobody = create("t");
    nobody.session = "0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b".to_string();
    let (_, found): (_, v1::SessionNotFound) = refused(api.create_approval(nobody).await);
    assert_eq!(found.name, "0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b");
}

/// A daemon wired with no approvals recorder fails create, get, wait and list instead of answering for nothing.
#[tokio::test]
async fn a_daemon_that_records_no_ask_fails_every_approvals_call() {
    let f = fixture();
    let failed = |r: Result<v1::Approval, ApiError>| matches!(r, Err(ApiError::Failed { .. }));
    assert!(failed(f.api.create_approval(create("t")).await));
    let name = "projects/calm-quiet-heron/approvals/ask-a".to_string();
    assert!(failed(
        f.api
            .get_approval(v1::GetApprovalRequest { name: name.clone() })
            .await
    ));
    assert!(failed(
        f.api.wait_approval(v1::WaitApprovalRequest { name }).await
    ));
    let listed = f
        .api
        .list_approvals(v1::ListApprovalsRequest::default())
        .await;
    assert!(matches!(listed, Err(ApiError::Failed { .. })));
}

/// Get and wait of an ask nobody asked, or a name that is no ask, are refused as unknown by the approvals domain.
#[tokio::test]
async fn an_ask_nobody_asked_is_refused_unknown_by_the_runs_domain() {
    let f = fixture();
    let (api, _) = asking(&f, 300, vec!["tidy-wren"]).await;
    for name in ["projects/calm-quiet-heron/approvals/ask-none", "nonsense"] {
        let (_, unknown): (_, runs_proto::v1::AskUnknown) = refused(
            api.get_approval(v1::GetApprovalRequest {
                name: name.to_string(),
            })
            .await,
        );
        assert!(!unknown.request_id.is_empty());
        let (_, _): (_, runs_proto::v1::AskUnknown) = refused(
            api.wait_approval(v1::WaitApprovalRequest {
                name: name.to_string(),
            })
            .await,
        );
    }
}

/// An ask takes its run, engine and approval timeout from the streams: the
/// run's recorded spec and the mint's engine. The loop remembers nothing of
/// the child.
#[tokio::test]
async fn an_ask_takes_its_run_engine_and_timeout_from_the_record_not_the_loops_memory() {
    let f = fixture();
    let (api, _) = asking_with(&f, None, vec!["tidy-wren"]).await;
    record_run(&f, Some(120), "reviewer").await;
    let made = api.create_approval(create("toolu_9")).await.unwrap();
    assert_eq!(made.timeout_seconds, 120, "the recorded spec's");
    assert_eq!(made.engine, "claude-code", "the recorded mint's");
}

/// The run's withdrawal of the ask `made`, as its event.
fn withdrawn(made: &v1::Approval, reason: &str) -> runs::RunEvent {
    let (_, request_id) = runs::parse_ask_uid(&made.uid).unwrap();
    runs::RunEvent::RunAskSettled(runs::RunAskSettled {
        request_id: request_id.to_string(),
        outcome: runs::RunAskSettledOutcome::Withdrawn(runs::AskWithdrawn {
            reason: reason.to_string(),
        }),
    })
}

/// A settling of the ask `made`, as its run stream's next page.
async fn settling(
    f: &Fixture,
    made: &v1::Approval,
    event: runs::RunEvent,
) -> angzarr_embedded::v1::EventBook {
    use angzarr_embedded::Payload;
    let (root, _) = runs::parse_ask_uid(&made.uid).unwrap();
    let cover = Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(*root.as_bytes())),
        edition: None,
    };
    let next = f
        .world
        .events(&cover, 0)
        .await
        .unwrap()
        .last()
        .map_or(0, |page| {
            page.sequence.as_ref().map_or(0, |at| at.sequence) + 1
        });
    angzarr_embedded::v1::EventBook {
        cover: Some(cover),
        pages: vec![angzarr_embedded::v1::EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
            body: Some(angzarr_embedded::v1::event_page::Body::Event(
                event.to_any(),
            )),
            meta: None,
        }],
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next + 1)),
        snapshot: None,
    }
}

/// A wait on an ask stays pending, with no thread, while the ask waits and resolves when a fold settles it.
#[tokio::test]
async fn a_wait_is_answered_once_its_ask_is_settled_and_not_before() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    caught(&f, &index).await;
    let settled = settling(&f, &made, withdrawn(&made, "r")).await;
    let later = index.clone();
    // The wait is pending while the ask waits, on a runtime of one thread,
    // and a fold that settles it resolves it.
    let waiting = api.wait_approval(v1::WaitApprovalRequest {
        name: made.name.clone(),
    });
    let settle = async {
        use angzarr_embedded::ProjectorHandler as _;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        later
            .dispatch(&angzarr_embedded::angzarr_router::cpb::ProjectRequest {
                resequenced: false,
                events: Some(settled),
            })
            .await
            .unwrap();
    };
    let (got, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(waiting, settle)
    })
    .await
    .expect("the settling fold resolves the wait");
    let got = got.unwrap();
    assert_eq!(got.state, "withdrawn");
}

/// Every approvals call is still served while the daemon drains, since the user's answer must still get through.
#[tokio::test]
async fn every_approvals_call_is_served_while_the_daemon_drains() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    crate::Hosting::drain(&*f.hosting, None);
    let calls: &dyn crate::Calls = &api;
    let made = calls.create_approval(create("toolu_1")).await.unwrap();
    caught(&f, &index).await;
    calls
        .get_approval(v1::GetApprovalRequest {
            name: made.name.clone(),
        })
        .await
        .unwrap();
    calls
        .list_approvals(v1::ListApprovalsRequest::default())
        .await
        .unwrap();
    let withdrawn = settling(&f, &made, withdrawn(&made, "")).await;
    {
        use angzarr_embedded::ProjectorHandler as _;
        index
            .dispatch(&angzarr_embedded::angzarr_router::cpb::ProjectRequest {
                resequenced: false,
                events: Some(withdrawn),
            })
            .await
            .unwrap();
    }
    calls
        .wait_approval(v1::WaitApprovalRequest {
            name: made.name.clone(),
        })
        .await
        .unwrap();
}

/// A stream's pages form a book whose next sequence follows the last page, and is zero for no pages.
#[test]
fn a_streams_pages_are_a_book_whose_next_follows_the_last() {
    let cover = Cover {
        aggregate: "runs".to_string(),
        root: None,
        edition: None,
    };
    let page = |sequence| angzarr_embedded::v1::EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        ..angzarr_embedded::v1::EventPage::default()
    };
    assert_eq!(
        book_of(&cover, vec![page(0), page(1), page(2)]).next_sequence,
        Some(angzarr_embedded::v1::Sequence::at(3))
    );
    assert_eq!(
        book_of(&cover, vec![page(0)]).next_sequence,
        Some(angzarr_embedded::v1::Sequence::at(1))
    );
    assert_eq!(
        book_of(&cover, Vec::new()).next_sequence,
        Some(angzarr_embedded::v1::Sequence::at(0))
    );
}

pub(crate) fn answer(name: &str, option: &str, id: &str) -> v1::AnswerApprovalRequest {
    v1::AnswerApprovalRequest {
        name: name.to_string(),
        option: option.to_string(),
        message: String::new(),
        request_id: id.to_string(),
        caller: Some(v1::Caller::default()),
    }
}

/// The daemon owns the key and the root: the client names the ask and the
/// option; the same id sent again is one answer.
#[tokio::test]
async fn an_answer_names_the_ask_and_its_option_and_sent_again_is_one_answer() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    caught(&f, &index).await;
    let first = api
        .answer_approval(answer(&made.name, "allow-once", "a-1"))
        .await
        .unwrap();
    assert_eq!(first.applied, Some(true));
    assert_eq!(first.approval.unwrap().name, made.name);
    let again = api
        .answer_approval(answer(&made.name, "allow-once", "a-1"))
        .await
        .unwrap();
    assert_eq!(again.applied, Some(false));
    caught(&f, &index).await;
    let settled = api
        .get_approval(v1::GetApprovalRequest {
            name: made.name.clone(),
        })
        .await
        .unwrap();
    assert_eq!(
        (settled.state.as_str(), settled.option.as_str()),
        ("answered", "allow-once")
    );
}

/// An answer sent with no request id is given one and applies.
#[tokio::test]
async fn an_answer_with_no_id_is_given_one() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    caught(&f, &index).await;
    let answered = api
        .answer_approval(answer(&made.name, "deny", ""))
        .await
        .unwrap();
    assert_eq!(answered.applied, Some(true));
}

/// The approvals domain refuses a settled ask and an option it did not offer,
/// each with what it says, as the daemon has it.
#[tokio::test]
async fn an_answer_to_a_settled_ask_or_an_option_not_offered_is_refused_by_the_domain() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    caught(&f, &index).await;
    let (_, offered): (_, runs_proto::v1::AskOptionNotOffered) = refused(
        api.answer_approval(answer(&made.name, "allow-forever", "a-1"))
            .await,
    );
    assert_eq!(offered.option, "allow-forever");
    assert_eq!(
        offered.offered,
        "allow-once, allow-session, allow-always, deny"
    );
    api.answer_approval(answer(&made.name, "deny", "a-2"))
        .await
        .unwrap();
    caught(&f, &index).await;
    let (_, settled): (_, runs_proto::v1::AskIsSettled) = refused(
        api.answer_approval(answer(&made.name, "allow-once", "a-3"))
            .await,
    );
    assert_eq!(settled.how, "answered (deny)");
}

/// An answer to an ask nobody asked is refused as unknown.
#[tokio::test]
async fn an_answer_to_an_ask_nobody_asked_is_refused_unknown() {
    let f = fixture();
    let (api, _) = asking(&f, 300, vec!["tidy-wren"]).await;
    let (_, unknown): (_, runs_proto::v1::AskUnknown) = refused(
        api.answer_approval(answer(
            "projects/calm-quiet-heron/approvals/ask-none",
            "deny",
            "a",
        ))
        .await,
    );
    assert!(!unknown.request_id.is_empty());
}

/// viewless-porridge: `WaitApproval` is awaited on the edge's own task (the
/// wait lasts as long as the user takes), so its reads of the approval index
/// take the lock on the blocking side, never on the async worker.
#[tokio::test(flavor = "multi_thread")]
async fn a_wait_on_an_approval_reads_the_index_on_the_blocking_side() {
    let f = fixture();
    let (api, _) = asking(&f, 300, vec!["tidy-wren"]).await;
    let api = Arc::new(api);
    let waiting = tokio::spawn(async move {
        api.wait_approval(v1::WaitApprovalRequest {
            name: "projects/calm-quiet-heron/approvals/ask-none".to_string(),
        })
        .await
    });
    let answered = waiting.await.expect("the read took no lock on a worker");
    assert!(answered.is_err(), "an ask nobody asked is unknown");
}

/// What the watch of the project's waiting asks is opened with.
fn watch_of_project() -> v1::WatchApprovalsRequest {
    v1::WatchApprovalsRequest {
        parent: "projects/calm-quiet-heron".to_string(),
        waiting: true,
        ..v1::WatchApprovalsRequest::default()
    }
}

/// Whether `future` is ready on one poll, with nothing to wake it: an idle
/// watch is pending without any timer to bring it back.
fn ready_now<F: std::future::Future>(future: std::pin::Pin<&mut F>) -> Option<F::Output> {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match future.poll(&mut cx) {
        std::task::Poll::Ready(value) => Some(value),
        std::task::Poll::Pending => None,
    }
}

/// A watch of a project's waiting asks opens with the current list and then stays pending, with no timer, until the asks change.
#[tokio::test]
async fn a_watch_of_asks_opens_with_the_list_and_is_idle_until_the_asks_change() {
    let f = fixture();
    let (api, _) = asking(&f, 300, vec!["tidy-wren"]).await;
    let mut tail = api.watch_approvals(watch_of_project()).await.unwrap();
    let opening = tail.next_change().await;
    assert!(opening.approvals.is_empty(), "nothing asked yet");
    let mut next = std::pin::pin!(tail.next_change());
    assert!(
        ready_now(next.as_mut()).is_none(),
        "an idle watch has nothing to say and no timer to say it by"
    );
}

/// A new ask reaches the watch when its event folds, not when it is recorded and not by polling.
#[tokio::test]
async fn a_new_ask_reaches_the_watch_when_it_folds_with_no_poll() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let mut tail = api.watch_approvals(watch_of_project()).await.unwrap();
    tail.next_change().await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    {
        let mut next = std::pin::pin!(tail.next_change());
        assert!(
            ready_now(next.as_mut()).is_none(),
            "an ask recorded but not yet folded is not yet listed"
        );
    }
    caught(&f, &index).await;
    let told = tail.next_change().await;
    assert_eq!(told.approvals, vec![made]);
}

/// A fold that leaves the watched listing unchanged is not told to the watcher again.
#[tokio::test]
async fn a_fold_that_leaves_the_listing_as_it_was_is_not_told_again() {
    let f = fixture();
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let mut tail = api.watch_approvals(watch_of_project()).await.unwrap();
    tail.next_change().await;
    api.create_approval(create("toolu_1")).await.unwrap();
    caught(&f, &index).await;
    tail.next_change().await;
    // Folding what is already folded moves nothing the watch lists.
    caught(&f, &index).await;
    let mut next = std::pin::pin!(tail.next_change());
    assert!(ready_now(next.as_mut()).is_none());
}

/// A daemon wired with no approvals recorder refuses a watch of asks.
#[tokio::test]
async fn a_watch_of_asks_is_refused_by_a_daemon_that_records_none() {
    let f = fixture();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    let refused = f.api.watch_approvals(watch_of_project()).await;
    assert!(matches!(refused, Err(ApiError::Failed { .. })));
}
