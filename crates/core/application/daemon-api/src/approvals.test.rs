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

/// The ask names a test offers, in order.
struct Words(Vec<&'static str>);

impl AskNames for Words {
    fn fresh(&self) -> Vec<String> {
        self.0.iter().map(|w| w.to_string()).collect()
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
        domain: sessions::SESSION_DOMAIN.to_string(),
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
    record_run_of(
        f,
        &uid(CHILD_NAME),
        SessionName::parse(CHILD_NAME).unwrap().root(),
        timeout,
        agent,
    )
    .await;
}

/// As [`record_run`], of the session `session` (its stream `root`).
async fn record_run_of(
    f: &Fixture,
    session: &str,
    root: angzarr_embedded::v1::Uuid,
    timeout: Option<u64>,
    agent: &str,
) {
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
    };
    let run_cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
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
    let loadout = sessions::RecordLoadout {
        loadout: sessions::SessionLoadout {
            agent: agent.to_string(),
            ..Default::default()
        },
        incarnation: 1,
        covered: Vec::new(),
    };
    let session_cover = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(root),
        edition: None,
    };
    f.world
        .handle(sessions::fact_book(
            session_cover,
            &loadout,
            &sessions::loadout_key(&session, 1),
        ))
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
    let f = fixture(vec!["calm-quiet-heron"]);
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
    assert_eq!(
        made.uid,
        approvals::ask_root(&uid(CHILD_NAME), &run_id(), "toolu_1")
            .unwrap()
            .hyphenated()
            .to_string()
    );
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

/// An ask skips names other asks already hold and fails when no free name is left.
#[tokio::test]
async fn a_name_another_ask_holds_is_passed_over_and_none_free_fails() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let (api, _) = asking(&f, 300, vec!["tidy-wren", "pale-moth"]).await;
    let first = api.create_approval(create("toolu_1")).await.unwrap();
    let second = api.create_approval(create("toolu_2")).await.unwrap();
    assert!(first.name.ends_with("/ask-tidy-wren"), "{}", first.name);
    assert!(second.name.ends_with("/ask-pale-moth"), "{}", second.name);
    let none = api.create_approval(create("toolu_3")).await;
    assert!(matches!(none, Err(ApiError::Failed { .. })), "{none:?}");
}

/// An ask whose approval timeout is zero is recorded already expired.
#[tokio::test]
async fn an_ask_with_no_time_is_expired_at_once() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let (api, _) = asking(&f, 0, vec!["tidy-wren"]).await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    assert_eq!(made.state, "expired");
    assert_eq!(made.timeout_seconds, 0);
}

/// An ask for a session with no recorded run is refused as not hosted, and one for an unknown session as not found.
#[tokio::test]
async fn an_ask_of_a_session_not_hosted_or_unknown_is_refused() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let (api, _) = asking_with(&f, None, vec!["tidy-wren"]).await;
    let (_, hosted): (_, v1::SessionNotHosted) = refused(api.create_approval(create("t")).await);
    assert_eq!(hosted.name, CHILD_NAME);
    let mut nobody = create("t");
    nobody.session = "0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b".to_string();
    let (_, found): (_, v1::SessionNotFound) = refused(api.create_approval(nobody).await);
    assert_eq!(found.name, "0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b");
}

/// The ask stream is rooted on its session's id, so a session whose id is no
/// UUID (here the nil UUID, which a stream can be minted at and an index can
/// hold) is refused under the stream-id code, never as a request id: the
/// caller sent no request id wrong.
#[tokio::test]
async fn an_ask_of_a_session_whose_id_is_no_uuid_is_refused_as_a_stream_id() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-quiet-heron").await;
    let nil = "00000000-0000-0000-0000-000000000000";
    let root = angzarr_embedded::v1::Uuid::from_bytes([0; 16]);
    mint_child(&f, root.clone()).await;
    record_run_of(&f, nil, root, Some(60), "default").await;
    let api = f.restarted().await.approving(Approving {
        index: PendingApprovals::default(),
        names: Arc::new(Words(vec!["tidy-wren"])),
    });
    let mut ask = create("t");
    ask.session = nil.to_string();
    let (_, invalid): (_, v1::StreamIdInvalid) = refused(api.create_approval(ask).await);
    assert_eq!(invalid.id, nil);
}

/// A daemon wired with no approvals recorder fails create, get, wait and list instead of answering for nothing.
#[tokio::test]
async fn a_daemon_that_records_no_ask_fails_every_approvals_call() {
    let f = fixture(vec![]);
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
async fn an_ask_nobody_asked_is_refused_unknown_by_the_approvals_domain() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let (api, _) = asking(&f, 300, vec!["tidy-wren"]).await;
    for name in ["projects/calm-quiet-heron/approvals/ask-none", "nonsense"] {
        let (_, unknown): (_, approvals_proto::v1::ApprovalUnknown) = refused(
            api.get_approval(v1::GetApprovalRequest {
                name: name.to_string(),
            })
            .await,
        );
        assert!(!unknown.ask_id.is_empty());
        let (_, _): (_, approvals_proto::v1::ApprovalUnknown) = refused(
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
    let f = fixture(vec!["calm-quiet-heron"]);
    let (api, _) = asking_with(&f, None, vec!["tidy-wren"]).await;
    record_run(&f, Some(120), "reviewer").await;
    let made = api.create_approval(create("toolu_9")).await.unwrap();
    assert_eq!(made.timeout_seconds, 120, "the recorded spec's");
    assert_eq!(made.engine, "claude-code", "the recorded mint's");
}

/// A settling of the ask `made`, as its stream's next page.
fn settling(
    made: &v1::Approval,
    event: approvals::ApprovalEvent,
) -> angzarr_embedded::v1::EventBook {
    use angzarr_embedded::Payload;
    let root = uuid::Uuid::parse_str(&made.uid).unwrap();
    angzarr_embedded::v1::EventBook {
        cover: Some(Cover {
            domain: approvals::APPROVALS_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(*root.as_bytes())),
            edition: None,
        }),
        pages: vec![angzarr_embedded::v1::EventPage {
            sequence: 1,
            body: Some(angzarr_embedded::v1::event_page::Body::Event(
                event.to_any(),
            )),
            meta: None,
        }],
        next_sequence: 2,
        snapshot: None,
        ..Default::default()
    }
}

/// A wait on an ask stays pending, with no thread, while the ask waits and resolves when a fold settles it.
#[tokio::test]
async fn a_wait_is_answered_once_its_ask_is_settled_and_not_before() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    caught(&f, &index).await;
    let settled = settling(
        &made,
        approvals::ApprovalEvent::ApprovalWithdrawn(approvals::ApprovalWithdrawn {
            reason: "r".to_string(),
        }),
    );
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
            .dispatch(&angzarr_embedded::angzarr_router::hpb::ProjectRequest {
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
    let f = fixture(vec!["calm-quiet-heron"]);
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
    let withdrawn = settling(
        &made,
        approvals::ApprovalEvent::ApprovalWithdrawn(approvals::ApprovalWithdrawn {
            reason: String::new(),
        }),
    );
    {
        use angzarr_embedded::ProjectorHandler as _;
        index
            .dispatch(&angzarr_embedded::angzarr_router::hpb::ProjectRequest {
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
        domain: "approvals".to_string(),
        root: None,
        edition: None,
    };
    let page = |sequence| angzarr_embedded::v1::EventPage {
        sequence,
        ..angzarr_embedded::v1::EventPage::default()
    };
    assert_eq!(
        book_of(&cover, vec![page(0), page(1), page(2)]).next_sequence,
        3
    );
    assert_eq!(book_of(&cover, vec![page(0)]).next_sequence, 1);
    assert_eq!(book_of(&cover, Vec::new()).next_sequence, 0);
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
    let f = fixture(vec!["calm-quiet-heron"]);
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
    let f = fixture(vec!["calm-quiet-heron"]);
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
    let f = fixture(vec!["calm-quiet-heron"]);
    let (api, index) = asking(&f, 300, vec!["tidy-wren"]).await;
    let made = api.create_approval(create("toolu_1")).await.unwrap();
    caught(&f, &index).await;
    let (_, offered): (_, approvals_proto::v1::OptionNotOffered) = refused(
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
    let (_, settled): (_, approvals_proto::v1::ApprovalIsSettled) = refused(
        api.answer_approval(answer(&made.name, "allow-once", "a-3"))
            .await,
    );
    assert_eq!(settled.how, "answered (deny)");
}

/// An answer to an ask nobody asked is refused as unknown.
#[tokio::test]
async fn an_answer_to_an_ask_nobody_asked_is_refused_unknown() {
    let f = fixture(vec!["calm-quiet-heron"]);
    let (api, _) = asking(&f, 300, vec!["tidy-wren"]).await;
    let (_, unknown): (_, approvals_proto::v1::ApprovalUnknown) = refused(
        api.answer_approval(answer(
            "projects/calm-quiet-heron/approvals/ask-none",
            "deny",
            "a",
        ))
        .await,
    );
    assert!(!unknown.ask_id.is_empty());
}

/// viewless-porridge: `WaitApproval` is awaited on the edge's own task (the
/// wait lasts as long as the user takes), so its reads of the approval index
/// take the lock on the blocking side, never on the async worker.
#[tokio::test(flavor = "multi_thread")]
async fn a_wait_on_an_approval_reads_the_index_on_the_blocking_side() {
    let f = fixture(vec!["calm-quiet-heron"]);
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
    let f = fixture(vec!["calm-quiet-heron"]);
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
    let f = fixture(vec!["calm-quiet-heron"]);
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
    let f = fixture(vec!["calm-quiet-heron"]);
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
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    let refused = f.api.watch_approvals(watch_of_project()).await;
    assert!(matches!(refused, Err(ApiError::Failed { .. })));
}
