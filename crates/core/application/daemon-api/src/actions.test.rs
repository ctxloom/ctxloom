//! The console's session actions as the daemon serves them: a message sent,
//! a session closed, a run stopped, each thin over the domain command, the
//! daemon owning its key, its root and the checks a client used to make.

use angzarr_embedded::v1::Cover;
use daemon_proto::v1;
use run_ports::Edge;
use sessions::{MintSession, Origin, SessionName};

use crate::approvals::tests::{record_run, uid, CHILD_NAME, ROOT_NAME};
use crate::server::tests::{fixture_folding, refused, resolve, Fixture, COMMIT, PROJECT, ROOT};

fn caller() -> Option<v1::Caller> {
    Some(v1::Caller {
        cwd: ROOT.to_string(),
        ..v1::Caller::default()
    })
}

/// The project registered, a terminal session (`amber-quiet-heron`) and its
/// hosted child (`brisk-copper-moth`) with a run, minted.
async fn family(f: &Fixture) {
    family_on(f, "claude-code").await;
}

/// As [`family`], the child on `engine`.
async fn family_on(f: &Fixture, engine: &str) {
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-quiet-heron").await;
    let mint = MintSession {
        harp: "brisk-copper-moth".to_string(),
        project_id: PROJECT.to_string(),
        project_dir: ROOT.to_string(),
        output_dir: format!("{ROOT}/ctxloom/brisk-copper-moth"),
        engine: engine.to_string(),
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
        root: Some(SessionName::parse(CHILD_NAME).unwrap().root()),
        edition: None,
    };
    f.world
        .handle(sessions::keyed_book(cover, &mint, "mint:child"))
        .await
        .unwrap();
    record_run(f, Some(300), "default").await;
}

fn send(name: &str, delivery: &str, id: &str) -> v1::SendMessageRequest {
    v1::SendMessageRequest {
        name: name.to_string(),
        text: "look at the tests".to_string(),
        delivery: delivery.to_string(),
        request_id: id.to_string(),
        caller: caller(),
        ..v1::SendMessageRequest::default()
    }
}

fn pending_of(session: &v1::Session) -> Vec<(String, String)> {
    session
        .pending
        .iter()
        .map(|m| (m.message_id.clone(), m.delivery.clone()))
        .collect()
}

/// The simplest use: a wake to a child lands pending under the id the
/// client gave, and the same id sent again is the same message.
#[tokio::test]
async fn a_wake_is_recorded_under_the_clients_id_and_sent_again_is_one_message() {
    let f = fixture_folding();
    family(&f).await;
    let sent = f
        .api
        .send_message(send(CHILD_NAME, "", "m-1"))
        .await
        .unwrap();
    assert_eq!(sent.message_id, "m-1");
    assert_eq!(sent.applied, Some(true));
    let again = f
        .api
        .send_message(send(CHILD_NAME, "wake", "m-1"))
        .await
        .unwrap();
    assert_eq!(again.applied, Some(false));
    let shown = f
        .api
        .get_session(v1::GetSessionRequest {
            name: CHILD_NAME.to_string(),
            detail: false,
        })
        .await
        .unwrap();
    assert_eq!(
        pending_of(&shown),
        vec![("m-1".to_string(), "wake".to_string())]
    );
}

/// A send with no message id is given one, and sending again under that id applies nothing.
#[tokio::test]
async fn a_send_with_no_id_is_given_one_the_client_can_send_again() {
    let f = fixture_folding();
    family(&f).await;
    let first = f
        .api
        .send_message(send(CHILD_NAME, "wake", ""))
        .await
        .unwrap();
    assert!(!first.message_id.is_empty());
    let again = f
        .api
        .send_message(send(CHILD_NAME, "wake", &first.message_id))
        .await
        .unwrap();
    assert_eq!(again.applied, Some(false));
}

/// A child on claude takes a steer from its owner, named as the requester.
#[tokio::test]
async fn a_steer_from_the_owner_is_taken_by_the_child_it_owns() {
    let f = fixture_folding();
    family(&f).await;
    let mut steer = send(CHILD_NAME, "steer", "s-1");
    steer.requester = ROOT_NAME.to_string();
    let sent = f.api.send_message(steer).await.unwrap();
    assert_eq!(sent.applied, Some(true));
    let shown = f
        .api
        .get_session(v1::GetSessionRequest {
            name: CHILD_NAME.to_string(),
            detail: false,
        })
        .await
        .unwrap();
    assert_eq!(shown.pending[0].sender, ROOT_NAME);
}

/// An urgent to a child on an engine with no urgent (opencode) is recorded, and answered, as a
/// steer: the nearest less urgent kind it has. On claude, which has it, it is answered urgent.
#[tokio::test]
async fn an_urgent_to_an_engine_without_one_is_answered_and_recorded_as_a_steer() {
    for (engine, delivered) in [("opencode", "steer"), ("claude-code", "urgent")] {
        let f = fixture_folding();
        family_on(&f, engine).await;
        let mut urgent = send(CHILD_NAME, "urgent", "u-1");
        urgent.requester = ROOT_NAME.to_string();
        let sent = f.api.send_message(urgent.clone()).await.unwrap();
        assert_eq!(sent.delivered.as_deref(), Some(delivered), "{engine}");
        let shown = f
            .api
            .get_session(v1::GetSessionRequest {
                name: CHILD_NAME.to_string(),
                detail: false,
            })
            .await
            .unwrap();
        assert_eq!(
            pending_of(&shown),
            vec![("u-1".to_string(), delivered.to_string())],
            "{engine}"
        );
        let again = f.api.send_message(urgent).await.unwrap();
        assert_eq!(again.applied, Some(false), "{engine}");
        assert_eq!(
            again.delivered.as_deref(),
            Some(delivered),
            "{engine}: a resend is told the same"
        );
    }
}

/// A delivery word that is neither wake nor steer, and a target name that is no session name, are each refused as an invalid name.
#[tokio::test]
async fn a_word_that_is_no_delivery_is_refused_as_a_name_invalid_for_it() {
    let f = fixture_folding();
    family(&f).await;
    let (_, invalid): (_, v1::NameInvalid) =
        refused(f.api.send_message(send(CHILD_NAME, "shout", "m")).await);
    assert_eq!(invalid.name, "shout");
    assert_eq!(invalid.reason, "delivery");
    let (_, bad): (_, v1::NameInvalid) =
        refused(f.api.send_message(send("nonsense", "wake", "m")).await);
    assert_eq!(bad.name, "nonsense");
}

/// The terminal wake: a primary no MCP server watches takes no send an agent
/// or the user makes, said as its own typed refusal; nothing is written. The
/// request has no way to ask for the daemon-only record-without-wake. (A
/// primary with an engine is wakeable unwatched.)
#[tokio::test]
async fn a_wake_to_a_primary_nobody_watches_is_refused_and_writes_nothing() {
    let f = fixture_folding();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint_on("amber-quiet-heron", Origin::Session, "").await;
    let (_, refusal): (_, sessions_proto::v1::SessionNotWakeable) =
        refused(f.api.send_message(send(ROOT_NAME, "wake", "w-1")).await);
    assert_eq!(refusal.harp, "amber-quiet-heron");
    let shown = f
        .api
        .get_session(v1::GetSessionRequest {
            name: ROOT_NAME.to_string(),
            detail: false,
        })
        .await
        .unwrap();
    assert!(shown.pending.is_empty());
}

/// A closed session takes no message, and a session nobody recorded is refused as missing.
#[tokio::test]
async fn a_closed_session_takes_no_message_and_a_session_nobody_recorded_is_not_found() {
    let f = fixture_folding();
    family(&f).await;
    f.close("brisk-copper-moth").await;
    let (_, closed): (_, sessions_proto::v1::SessionIsClosed) =
        refused(f.api.send_message(send(CHILD_NAME, "wake", "m")).await);
    assert_eq!(closed.harp, "brisk-copper-moth");
    let nobody = "projects/calm-quiet-heron/sessions/pale-grey-owl";
    let (_, missing): (_, sessions_proto::v1::NoSession) =
        refused(f.api.send_message(send(nobody, "wake", "m")).await);
    let _ = missing;
}

fn close(name: &str) -> v1::CloseSessionRequest {
    v1::CloseSessionRequest {
        name: name.to_string(),
        requester: String::new(),
        caller: caller(),
    }
}

/// A close is keyed by its session: the second is the first's duplicate and
/// says it applied nothing.
#[tokio::test]
async fn a_close_closes_the_session_and_a_second_close_applies_nothing() {
    let f = fixture_folding();
    family(&f).await;
    let closed = f.api.close_session(close(CHILD_NAME)).await.unwrap();
    assert_eq!(closed.applied, Some(true));
    assert!(closed.session.unwrap().closed);
    let again = f.api.close_session(close(CHILD_NAME)).await.unwrap();
    assert_eq!(again.applied, Some(false));
}

/// A closed session that `run --session` reopened is closed by the next close: that close is a
/// new one, not the first's duplicate.
#[tokio::test]
async fn a_reopened_session_is_closed_again() {
    let f = fixture_folding();
    family(&f).await;
    let cover = Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(SessionName::parse(CHILD_NAME).unwrap().root()),
        edition: None,
    };
    let facts = runs_application::Facts::new(std::sync::Arc::clone(&f.world));
    let bound = sessions::BindEngineSession {
        native_id: "native-1".to_string(),
        transcript_path: String::new(),
        engine_version: None,
    };
    f.world
        .record(sessions::fact_book(cover.clone(), &bound, "bind:child"))
        .await
        .unwrap();
    let first = f.api.close_session(close(CHILD_NAME)).await.unwrap();
    assert_eq!(first.applied, Some(true));
    facts
        .incarnation_ended(&uid(CHILD_NAME), 1, "stopped")
        .await
        .unwrap();
    let resume = sessions::ResumeSession {
        harp: "brisk-copper-moth".to_string(),
        engine: "claude-code".to_string(),
        workspace: String::new(),
        runtime: String::new(),
    };
    f.world
        .handle(sessions::keyed_book(cover, &resume, "resume:1"))
        .await
        .unwrap();
    let reopened = f
        .api
        .get_session(v1::GetSessionRequest {
            name: CHILD_NAME.to_string(),
            detail: false,
        })
        .await
        .unwrap();
    assert!(!reopened.closed, "the resume reopened it");
    let second = f.api.close_session(close(CHILD_NAME)).await.unwrap();
    assert!(second.session.unwrap().closed, "closed again");
    assert_eq!(second.applied, Some(true));
}

/// Closing a session nobody recorded is refused as not found, naming it.
#[tokio::test]
async fn a_close_of_a_session_nobody_recorded_is_not_found() {
    let f = fixture_folding();
    family(&f).await;
    let nobody = "projects/calm-quiet-heron/sessions/pale-grey-owl";
    let (_, missing): (_, v1::SessionNotFound) = refused(f.api.close_session(close(nobody)).await);
    assert_eq!(missing.name, nobody);
}

fn stop(name: &str) -> v1::StopSessionRequest {
    v1::StopSessionRequest {
        name: name.to_string(),
        caller: caller(),
    }
}

/// A stop is the run's own command, keyed by the run it is on; the session
/// stays open and a second stop of that run applies nothing.
#[tokio::test]
async fn a_stop_asks_the_hosted_sessions_run_to_stop_once() {
    let f = fixture_folding();
    family(&f).await;
    let stopped = f.api.stop_session(stop(CHILD_NAME)).await.unwrap();
    assert_eq!(stopped.applied, Some(true));
    let session = stopped.session.unwrap();
    assert_eq!(session.name, CHILD_NAME);
    assert!(!session.closed);
    let again = f.api.stop_session(stop(CHILD_NAME)).await.unwrap();
    assert_eq!(again.applied, Some(false));
}

/// R1: a stop of a child whose run ended with nothing waiting records nothing and says there was
/// no run to stop; with mail waiting (a retry to come) it is recorded, so it holds.
#[tokio::test]
async fn a_stop_of_a_child_whose_run_ended_with_nothing_waiting_applies_nothing() {
    let f = fixture_folding();
    family(&f).await;
    let uid = SessionName::parse(CHILD_NAME).unwrap().uid();
    let exit = runs::RecordRunExited {
        detail: String::new(),
        code: 1,
        signal: 0,
        diagnosis: Default::default(),
    };
    f.world
        .record(sessions::fact_book(
            Cover {
                aggregate: runs::RUN_DOMAIN.to_string(),
                root: Some(runs::run_root(&uid, 1)),
                edition: None,
            },
            &exit,
            "exit:r",
        ))
        .await
        .unwrap();
    f.catch_up().await;
    let stopped = f.api.stop_session(stop(CHILD_NAME)).await.unwrap();
    assert_eq!(stopped.applied, Some(false));
}

/// R1: a child whose host was lost is started again with or without mail waiting, so a stop asked
/// after that end is recorded: it holds against the re-host.
#[tokio::test]
async fn a_stop_of_a_child_whose_host_was_lost_is_recorded_though_nothing_waits() {
    let f = fixture_folding();
    family(&f).await;
    let uid = SessionName::parse(CHILD_NAME).unwrap().uid();
    let lost = runs::RecordRunLost {
        cause: runs::RecordRunLostCause::RunnerLost(Default::default()),
    };
    f.world
        .record(sessions::fact_book(
            Cover {
                aggregate: runs::RUN_DOMAIN.to_string(),
                root: Some(runs::run_root(&uid, 1)),
                edition: None,
            },
            &lost,
            "runner-lost:r",
        ))
        .await
        .unwrap();
    f.catch_up().await;
    let stopped = f.api.stop_session(stop(CHILD_NAME)).await.unwrap();
    assert_eq!(stopped.applied, Some(true));
}

/// Stopping a terminal session, or one whose run already ended, is refused with a typed refusal of its own for each.
#[tokio::test]
async fn a_stop_of_a_terminal_session_or_an_ended_one_is_refused_in_its_own_words() {
    let f = fixture_folding();
    family(&f).await;
    let (_, primary): (_, v1::PrimaryIsNotHosted) =
        refused(f.api.stop_session(stop(ROOT_NAME)).await);
    assert_eq!(primary.harp, "amber-quiet-heron");
    f.mint("ended-primary").await;
    let ended = "projects/calm-quiet-heron/sessions/ended-primary";
    let (_, over): (_, v1::SessionRunIsEnded) = refused(f.api.stop_session(stop(ended)).await);
    assert_eq!(over.harp, "ended-primary");
}

/// The domain decides who may steer: a session that does not own the target
/// is refused `NotOwner`, naming it, as the kernel coded it.
#[tokio::test]
async fn a_steer_from_a_session_that_does_not_own_the_target_is_refused_naming_it() {
    let f = fixture_folding();
    family(&f).await;
    f.mint("calm-grey-fox").await;
    let stranger = "projects/calm-quiet-heron/sessions/calm-grey-fox";
    let mut steer = send(CHILD_NAME, "steer", "s-1");
    steer.requester = stranger.to_string();
    let (_, refusal): (_, sessions_proto::v1::NotOwner) = refused(f.api.send_message(steer).await);
    assert_eq!(refusal.requester, uid(stranger));
}

/// A session closed by another command is already closed: a close under the
/// daemon's own key still answers it closed, and says it applied nothing.
#[tokio::test]
async fn a_close_of_a_session_closed_another_way_applies_nothing() {
    let f = fixture_folding();
    family(&f).await;
    f.close("brisk-copper-moth").await;
    let closed = f.api.close_session(close(CHILD_NAME)).await.unwrap();
    assert_eq!(closed.applied, Some(false));
    assert!(closed.session.unwrap().closed);
}

/// A message a session sends is stamped with the turn it was in: its open
/// incarnation and the turn in flight on its run. The client names no turn,
/// and a send from the user, or from a session with no turn in flight, is
/// stamped none (an unknown turn).
#[tokio::test]
async fn a_send_from_a_session_is_stamped_with_the_turn_it_was_in() {
    let f = fixture_folding();
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-quiet-heron").await;
    f.report_while_working("amber-quiet-heron", "brisk-copper-moth", "r0", "working")
        .await;
    let mut report = send(ROOT_NAME, "wake", "r1");
    report.requester = CHILD_NAME.to_string();
    f.api.send_message(report).await.unwrap();
    f.api
        .send_message(send(ROOT_NAME, "wake", "u1"))
        .await
        .unwrap();
    f.catch_up().await;
    f.catch_up_pending().await;
    let owed = f.api.parts.delivery.delivery().pending(&uid(ROOT_NAME));
    let turn_of = |id: &str| {
        owed.iter()
            .find(|message| message.message_id == id)
            .unwrap_or_else(|| panic!("{id} is pending: {owed:?}"))
            .sender_turn
            .clone()
    };
    // The run's `TurnQueued` is its second event: turn 1 of incarnation 1.
    assert_eq!(
        turn_of("r1"),
        Some(sessions::SenderTurn {
            incarnation: 1,
            turn: 1
        })
    );
    assert_eq!(turn_of("u1"), None, "the user is in no turn");
}
