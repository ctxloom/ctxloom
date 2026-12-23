//! The session's run lifeline (plan 3.1): which incarnation it owes, whether
//! one is open, the stop flag. No mail, so no relaunch (owner ruling 101).
//! Each test is PORTED-FROM-GO (naming the Go test) or NEW-DESIGN.

use crate::aggregate::tests::{mint, Session};
use crate::MintSession;
use crate::{IncarnationEnded, IncarnationOwed, RecordIncarnationEnded, SessionEvent};

/// A message the ended run never answered: a wake from the user.
fn woken(id: &str) -> crate::UnhandedMessage {
    crate::UnhandedMessage {
        message_id: id.to_string(),
        delivery: crate::Delivery::Wake,
        sender: None,
        retry: false,
    }
}

fn ended(incarnation: u32, cause: &str) -> RecordIncarnationEnded {
    RecordIncarnationEnded {
        incarnation,
        cause: cause.to_string(),
        unfinished_messages: Vec::new(),
        failure: None,
    }
}

/// A session (its first incarnation owed by the mint) whose run ended by `cause`.
fn first_run_ended(cause: &str) -> Session {
    let mut session = Session::minted();
    session.fact(ended(1, cause), "end:s:1");
    session
}

/// NEW-DESIGN, owner ruling 2026-11-04 (S5 review Q1 (b)): the mint emits
/// [SessionMinted, IncarnationOwed{1}] (plan 3.1: "a new session then owes its
/// first incarnation"); this supersedes the separate OweIncarnation command.
#[test]
fn a_mint_records_the_session_and_owes_its_first_incarnation() {
    let mut session = Session::new();
    let events = session.run(mint(crate::aggregate::tests::HARP)).unwrap();
    assert!(matches!(events[0], SessionEvent::SessionMinted(_)));
    assert_eq!(
        events[1],
        SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 1,
            reason: "first".to_string(),
            runtime: String::new(),
        })
    );
    assert_eq!(events.len(), 2);
    let state = session.state();
    assert_eq!((state.incarnation, state.open_incarnation), (1, Some(1)));
}

/// NEW-DESIGN, owner ruling 2026-11-04 (S5 review Q2 (b)): minimal lineage, the
/// session's depth, is recorded at the mint. Parent and may_delegate are S10's.
#[test]
fn a_mint_records_the_sessions_depth() {
    let mut session = Session::new();
    session
        .run(MintSession {
            depth: 2,
            owner: None,
            ..mint(crate::aggregate::tests::HARP)
        })
        .unwrap();
    assert_eq!(session.state().depth, 2);
}

/// NEW-DESIGN (plan 3.1, owner ruling 101): an end closes the open
/// incarnation and notices the parent; nothing owes a relaunch.
#[test]
fn an_end_closes_the_incarnation_and_notices_the_parent() {
    let mut session = Session::minted();
    let events = session.fact(ended(1, "runner-exit"), "end:s:1");
    assert_eq!(
        events,
        vec![SessionEvent::IncarnationEnded(IncarnationEnded {
            incarnation: 1,
            cause: "runner-exit".to_string(),
            notice_parent: true,
            harp: crate::aggregate::tests::HARP.to_string(),
            owner: None,
            engine: "claude-code".to_string(),
            closed_by: None,
            close_cause: None,
            failure: None,
            requeued: Vec::new(),
        })]
    );
    assert_eq!(session.state().open_incarnation, None);
}

/// The end of a run is when the session's last run ended, its page's
/// instant.
#[test]
fn an_end_records_when_the_sessions_last_run_ended() {
    let mut session = Session::minted();
    assert_eq!(session.state().ended_at, None, "nothing has ended yet");
    session.fact(ended(1, "runner-exit"), "end:s:1");
    let state = session.state();
    let ended_at = state.ended_at.expect("the end is recorded");
    assert!(
        (ended_at.seconds, ended_at.nanos) >= (state.started_at.seconds, state.started_at.nanos),
        "ended {ended_at:?} before it started {:?}",
        state.started_at
    );
}

/// Owner ruling 101: no end owes a relaunch, whatever its cause; an idle reap, an expected end, notices nobody.
#[test]
fn no_end_owes_a_relaunch_and_an_idle_reap_notices_nobody() {
    for cause in ["runner-exit", "stopped", "orphaned", "launch-failed"] {
        let mut session = Session::minted();
        let events = session.fact(ended(1, cause), "end:s:1");
        assert_eq!(events.len(), 1, "{cause}: {events:?}");
        assert!(
            matches!(&events[0], SessionEvent::IncarnationEnded(e) if e.notice_parent),
            "{cause}"
        );
        assert_eq!(session.state().open_incarnation, None, "{cause}");
    }
    let mut reaped = Session::minted();
    let events = reaped.fact(ended(1, "idle-reaped"), "end:s:1");
    assert_eq!(
        events,
        vec![SessionEvent::IncarnationEnded(IncarnationEnded {
            incarnation: 1,
            cause: "idle-reaped".to_string(),
            notice_parent: false,
            harp: crate::aggregate::tests::HARP.to_string(),
            owner: None,
            engine: "claude-code".to_string(),
            closed_by: None,
            close_cause: None,
            failure: None,
            requeued: Vec::new(),
        })]
    );
}

/// NEW-DESIGN: an end told twice (a retried policy step) records nothing the
/// second time; the kernel answers it DUPLICATE by its external_id, and a
/// different external_id for an already-ended incarnation is a no-op by level.
#[test]
fn an_end_for_an_incarnation_already_ended_records_nothing() {
    let mut session = first_run_ended("runner-exit");
    let events = session.fact(ended(1, "runner-exit"), "end:s:1:again");
    assert!(events.is_empty());
}

/// A session whose first run bound the engine's session `native-1` and ended.
fn bound_and_ended() -> Session {
    bound_and_ended_in(None)
}

/// The same, minted on the workspace axis `workspace` (none recorded).
fn bound_and_ended_in(workspace: Option<&str>) -> Session {
    let mut session = Session::new();
    session
        .run(MintSession {
            workspace: workspace.unwrap_or_default().to_string(),
            ..mint(crate::aggregate::tests::HARP)
        })
        .unwrap();
    session
        .bound(crate::BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: String::new(),
        })
        .unwrap();
    session.fact(ended(1, "runner-exit"), "end:s:1");
    session
}

fn resume(engine: &str) -> crate::ResumeSession {
    crate::ResumeSession {
        harp: crate::aggregate::tests::HARP.to_string(),
        engine: engine.to_string(),
        workspace: String::new(),
        runtime: String::new(),
    }
}

/// Owner ruling 115: `run --session <harp>` is a new incarnation on the same
/// session stream, the next after the highest owed, opened by the resume.
#[test]
fn a_resume_owes_the_next_incarnation_on_the_same_stream() {
    let mut session = bound_and_ended();
    let events = session.run(resume("")).unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "resume".to_string(),
            runtime: String::new(),
        })]
    );
    assert_eq!(
        (
            session.state().incarnation,
            session.state().open_incarnation
        ),
        (2, Some(2))
    );
    // Its end closes it, and the next resume owes the third.
    session.fact(ended(2, "runner-exit"), "end:s:2");
    let events = session.run(resume("claude-code")).unwrap();
    assert!(matches!(&events[..], [SessionEvent::IncarnationOwed(o)] if o.incarnation == 3));
}

/// A message to a primary with no run open waits unhanded and owes no
/// incarnation (nothing starts a run for an owner-less session), so the
/// human's next resume is accepted and hands it.
#[test]
fn a_wake_to_a_primary_with_no_run_open_waits_and_the_resume_hands_it() {
    let mut session = bound_and_ended();
    let events = session
        .run(crate::SendMessage {
            message_id: "m1".to_string(),
            delivery: crate::Delivery::Wake,
            text: "while you were out".to_string(),
            requester: None,
            in_reply_to: None,
            record_unwakeable: false,
            sender_turn: None,
            notice_of: None,
        })
        .unwrap();
    assert!(
        matches!(&events[..], [SessionEvent::MessageSent(m)] if m.message_id == "m1" && m.run == 0),
        "{events:?}"
    );
    let state = session.state();
    assert_eq!(state.unhanded.len(), 1);
    assert_eq!(state.open_incarnation, None);
    let events = session.run(resume("")).unwrap();
    assert!(
        matches!(&events[..], [SessionEvent::IncarnationOwed(o)] if o.incarnation == 2),
        "{events:?}"
    );
    let handed = session.fact(
        crate::RecordRunEnqueued { incarnation: 2 },
        "run-enqueued:s:2",
    );
    assert!(
        matches!(&handed[..], [SessionEvent::RunEnqueuedSeen(_), SessionEvent::HandedOver(h)]
            if h.run == 2 && h.messages.len() == 1 && h.messages[0].message_id == "m1"),
        "{handed:?}"
    );
}

/// A resume while a run is still open is refused as the session running.
#[test]
fn a_resume_while_an_incarnation_is_open_is_refused_as_running() {
    let mut session = Session::minted();
    session
        .bound(crate::BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: String::new(),
        })
        .unwrap();
    let (code, args) = session.run(resume("")).unwrap_err();
    assert_eq!(code, "sessions-session-running");
    assert_eq!(args["harp"], crate::aggregate::tests::HARP);
    assert_eq!(session.state().incarnation, 1);
}

/// A session the engine never bound has nothing to resume and is refused.
#[test]
fn a_resume_before_the_engine_bound_a_session_is_refused() {
    let mut session = first_run_ended("runner-exit");
    let (code, _) = session.run(resume("")).unwrap_err();
    assert_eq!(code, "sessions-no-native-session");
}

/// A resume asking for a different engine than the session's is refused, naming
/// both.
#[test]
fn a_resume_on_another_engine_is_refused_naming_both() {
    let mut session = bound_and_ended();
    let (code, args) = session.run(resume("opencode")).unwrap_err();
    assert_eq!(code, "sessions-engine-mismatch");
    assert_eq!(args["engine"], "claude-code");
    assert_eq!(args["asked"], "opencode");
}

/// The run application asks only for a claimed name, so a stream holding no
/// session is one `session remove` destroyed (its claim is kept, ruling 94c).
#[test]
fn a_resume_of_a_stream_holding_no_session_is_refused_as_destroyed() {
    let mut session = Session::new();
    let (code, args) = session.run(resume("")).unwrap_err();
    assert_eq!(code, "sessions-session-destroyed");
    assert_eq!(args["harp"], crate::aggregate::tests::HARP);
}

fn resume_in(workspace: &str) -> crate::ResumeSession {
    crate::ResumeSession {
        workspace: workspace.to_string(),
        ..resume("")
    }
}

/// A resume asking for another workspace than the session's is refused,
/// naming both (claude keys its conversation by where it works).
#[test]
fn a_resume_in_another_workspace_is_refused_naming_both() {
    let mut session = bound_and_ended_in(Some("worktree"));
    let (code, args) = session.run(resume_in("none")).unwrap_err();
    assert_eq!(code, "sessions-workspace-mismatch");
    assert_eq!(args["workspace"], "worktree");
    assert_eq!(args["asked"], "none");
    assert_eq!(session.state().incarnation, 1, "nothing owed");
}

/// The session's own workspace, asked or not, resumes it.
#[test]
fn a_resume_in_the_sessions_own_workspace_or_none_asked_resumes_it() {
    for asked in ["", "worktree"] {
        let mut session = bound_and_ended_in(Some("worktree"));
        assert!(session.run(resume_in(asked)).is_ok(), "{asked:?}");
    }
}

/// A session from before the axis was recorded worked in the project.
#[test]
fn a_session_with_no_workspace_recorded_resumes_as_one_in_the_project() {
    let mut session = bound_and_ended_in(None);
    assert!(session.run(resume_in("none")).is_ok());
    let mut session = bound_and_ended_in(None);
    let (code, args) = session.run(resume_in("worktree")).unwrap_err();
    assert_eq!(code, "sessions-workspace-mismatch");
    assert_eq!(args["workspace"], "none");
}

fn rehost(cause: &str) -> crate::RehostSession {
    crate::RehostSession {
        cause: cause.to_string(),
        runtime: String::new(),
        give_up_after_seconds: None,
    }
}

/// The paced retry, asked with the time limit `give_up_after` seconds the configuration says.
fn retry_within(give_up_after: u64) -> crate::RehostSession {
    crate::RehostSession {
        give_up_after_seconds: Some(give_up_after),
        ..rehost("retry")
    }
}

/// A child whose first run bound its native session and was lost: its
/// incarnation ended `orphaned` by a sweep.
fn lost_child() -> Session {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(crate::SessionRef {
                project_id: "calm-otter".to_string(),
                session: "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a".to_string(),
            }),
            depth: 1,
            ..mint(crate::aggregate::tests::HARP)
        })
        .unwrap();
    session
        .bound(crate::BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: String::new(),
        })
        .unwrap();
    session.fact(ended(1, "orphaned"), "end:s:1");
    session
}

/// T19, s4-Q9: a re-host owes the lost child its next incarnation, reason
/// `rehost`, on the same stream.
#[test]
fn a_rehost_owes_the_lost_childs_next_incarnation() {
    let mut session = lost_child();
    let events = session.run(rehost("")).unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "rehost".to_string(),
            runtime: String::new(),
        })]
    );
    assert_eq!(session.state().open_incarnation, Some(2));
}

/// `lost_child` re-hosted and lost again, `times` over: every re-host the
/// session records, and every loss after it, on its own stream.
fn lost_after_rehosts(times: u32) -> Session {
    let mut session = lost_child();
    for incarnation in 1..=times {
        session.run(rehost("")).unwrap();
        session.fact(
            ended(incarnation + 1, "orphaned"),
            &format!("end:s:{}", incarnation + 1),
        );
    }
    session
}

/// The `RehostGivenUp` the lost child of `lost_after_rehosts`/`lost_fresh` records at its
/// `incarnation`, `recent` re-hosts spent.
fn given_up(incarnation: u32, recent: u32) -> SessionEvent {
    SessionEvent::RehostGivenUp(crate::RehostGivenUp {
        streak_seconds: None,
        harp: crate::aggregate::tests::HARP.to_string(),
        limit: crate::REHOST_BUDGET,
        recent,
        incarnation,
        owner: Some(crate::SessionRef {
            project_id: "calm-otter".to_string(),
            session: "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a".to_string(),
        }),
    })
}

/// The command carries no count: the session decides the 61st on the 60
/// re-hosts it folded itself, and gives the child up as an event the owner's
/// notice follows, not as a refusal. The give-up is held, so the same loss is
/// given up once.
#[test]
fn a_rehost_past_the_budget_is_given_up_on_the_sessions_own_history() {
    let mut session = lost_after_rehosts(60);
    let events = session
        .run(rehost(""))
        .expect("a spent budget is an event, not a refusal");
    assert_eq!(events, vec![given_up(61, 60)]);
    let state = session.state();
    assert_eq!(state.rehost_given_up, 61);
    assert_eq!(state.open_incarnation, None, "no next incarnation is owed");
    let again = session.run(rehost("")).unwrap();
    assert!(
        again.is_empty(),
        "the same loss is given up once: {again:?}"
    );
}

/// One short of the budget is allowed.
#[test]
fn a_rehost_after_fifty_nine_of_its_own_is_allowed() {
    let mut session = lost_after_rehosts(59);
    assert!(session.run(rehost("")).is_ok());
}

/// A drain's or a restart's hand-over is never counted against the budget, and
/// is never refused for it, however many re-hosts the session holds.
#[test]
fn a_drain_and_a_restart_pass_a_spent_budget() {
    for cause in ["drain", "restart"] {
        let mut session = lost_after_rehosts(60);
        assert!(session.run(rehost(cause)).is_ok(), "{cause}");
    }
}

/// A drain's hand-over is no re-host: 59 re-hosts and a drain leave the budget
/// one short, so the next re-host is allowed.
#[test]
fn a_drain_is_not_counted_among_the_rehosts() {
    let mut session = lost_after_rehosts(59);
    session.run(rehost("drain")).unwrap();
    session.fact(ended(61, "orphaned"), "end:s:61");
    assert!(session.run(rehost("")).is_ok());
}

fn instant(seconds: i64) -> angzarr_embedded::Timestamp {
    angzarr_embedded::Timestamp { seconds, nanos: 0 }
}

/// The count: the re-hosts recorded in the hour up to and including the loss's
/// own second; one a second before the hour, and one after the loss, are not.
#[test]
fn only_rehosts_in_the_hour_before_the_loss_are_counted() {
    let held = crate::SessionState {
        incarnation_lost_at: Some(instant(10_000)),
        rehosted_at: [6_399, 6_400, 9_999, 10_000, 10_001].map(instant).to_vec(),
        ..crate::SessionState::default()
    };
    assert_eq!(super::recent_rehosts(&held), 3);
}

/// A long-lived session folds one re-host per loss for its whole life; what is
/// kept after a loss is only what the next count can reach: the hour before it,
/// the edge second included. The count over what is kept is the count over all.
#[test]
fn a_loss_forgets_the_rehosts_older_than_the_counting_window() {
    let mut held = crate::SessionState {
        rehosted_at: [100, 6_399, 6_400, 9_999].map(instant).to_vec(),
        ..crate::SessionState::default()
    };
    let ended = SessionEvent::IncarnationEnded(IncarnationEnded {
        incarnation: 1,
        cause: "orphaned".to_string(),
        notice_parent: true,
        harp: String::new(),
        owner: None,
        engine: "claude-code".to_string(),
        closed_by: None,
        close_cause: None,
        failure: None,
        requeued: Vec::new(),
    });
    let counted_over_all = {
        let mut all = held.clone();
        all.incarnation_lost_at = Some(instant(10_000));
        super::recent_rehosts(&all)
    };
    super::apply(&mut held, &ended, instant(10_000));
    assert_eq!(held.rehosted_at, [6_400, 9_999].map(instant).to_vec());
    assert_eq!(super::recent_rehosts(&held), counted_over_all);
}

/// With no loss recorded there is nothing to count back from.
#[test]
fn no_loss_counts_no_rehosts() {
    let held = crate::SessionState {
        rehosted_at: vec![instant(10)],
        ..crate::SessionState::default()
    };
    assert_eq!(super::recent_rehosts(&held), 0);
}

/// A re-host while a run is open is refused as the session running.
#[test]
fn a_rehost_while_an_incarnation_is_open_is_refused_as_running() {
    let mut session = lost_child();
    session.run(rehost("")).unwrap();
    let (code, _) = session.run(rehost("")).unwrap_err();
    assert_eq!(code, "sessions-session-running");
}

/// A re-host of a child the engine never bound is refused for lacking a native
/// session.
#[test]
fn a_rehost_of_a_child_with_no_native_session_is_refused() {
    let mut session = first_run_ended("orphaned");
    let (code, _) = session.run(rehost("")).unwrap_err();
    assert_eq!(code, "sessions-no-native-session");
}

/// A re-host of a stream with no session is refused.
#[test]
fn a_rehost_of_no_session_is_refused() {
    let mut session = Session::new();
    let (code, _) = session.run(rehost("")).unwrap_err();
    assert_eq!(code, "sessions-no-session");
}

/// A closed child is not re-hosted; only an explicit resume reopens a session.
#[test]
fn a_rehost_of_a_closed_child_is_refused() {
    let mut session = lost_child();
    session
        .run(crate::CloseSession {
            requester: None,
            cause: "closed".to_string(),
            idle: None,
        })
        .unwrap();
    let (code, _) = session.run(rehost("")).unwrap_err();
    assert_eq!(code, "sessions-session-closed");
}

// ------------------------------------- a resume reopens a closed session
//
// Owner 2026-11-15: an explicit resume REOPENS a closed session. A close is
// ctxloom's control lifecycle of its sessions, apart from the engine's
// conversation: `run --session` on a closed session records that it was
// reopened, then owes its next incarnation, and the session takes work again
// with its close's cause cleared.

/// The bound session, its run ended, then closed by a human.
fn bound_ended_and_closed() -> Session {
    let mut session = bound_and_ended();
    session
        .run(crate::CloseSession {
            requester: None,
            cause: "closed".to_string(),
            idle: None,
        })
        .unwrap();
    assert!(session.state().closed);
    session
}

/// An explicit resume of a closed session records it reopened, clears its close
/// cause, then owes the next incarnation.
#[test]
fn a_resume_of_a_closed_session_reopens_it_then_owes_the_next_incarnation() {
    let mut session = bound_ended_and_closed();
    let events = session.run(resume("")).unwrap();
    assert_eq!(
        events,
        vec![
            SessionEvent::SessionReopened(crate::SessionReopened {
                cause: "resume".to_string(),
            }),
            SessionEvent::IncarnationOwed(IncarnationOwed {
                incarnation: 2,
                reason: "resume".to_string(),
                runtime: String::new(),
            }),
        ]
    );
    let state = session.state();
    assert!(!state.closed, "reopened: {state:?}");
    assert_eq!(state.closed_cause, "", "its close's cause cleared");
    assert_eq!(state.open_incarnation, Some(2));
}

/// A session reopened by a resume accepts messages again.
#[test]
fn a_reopened_session_takes_messages_again() {
    let mut session = bound_ended_and_closed();
    session.run(resume("")).unwrap();
    let sent = session.run(crate::SendMessage {
        message_id: "m1".to_string(),
        delivery: crate::Delivery::Wake,
        text: "after the reopen".to_string(),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
        sender_turn: None,
        notice_of: None,
    });
    assert!(sent.is_ok(), "{sent:?}");
}

/// A resume of a session that is not closed records no reopen.
#[test]
fn a_resume_of_an_open_session_records_no_reopen() {
    let mut session = bound_and_ended();
    let events = session.run(resume("")).unwrap();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, SessionEvent::SessionReopened(_))),
        "{events:?}"
    );
}

// Only an explicit resume reopens: a re-host of a closed child stays refused
// (`a_rehost_of_a_closed_child_is_refused`, above).

// -------------------------------------------- a restart (step 10e Stage 2a)
//
// Owner rulings 2026-11-20: the SESSION decides when a restart is owed. A
// request records `RestartOwed` for the open incarnation, once; the next
// incarnation owed closes it; it is checkable from the stream alone.

fn restart(reason: crate::RestartReason) -> crate::RequestRestart {
    crate::RequestRestart {
        reason,
        note: "the operator's note".to_string(),
    }
}

/// A child whose first run is open and bound to its native session.
fn running_child() -> Session {
    let mut session = Session::minted();
    session
        .bound(crate::BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: String::new(),
        })
        .unwrap();
    session
}

/// A restart request records a restart owed for the open incarnation, which the
/// folded state holds.
#[test]
fn a_restart_request_owes_a_restart_of_the_open_incarnation() {
    let mut session = running_child();
    let events = session
        .run(restart(crate::RestartReason::Operator))
        .unwrap();
    assert_eq!(
        events,
        vec![SessionEvent::RestartOwed(crate::RestartOwed {
            reason: crate::RestartReason::Operator,
            incarnation: 1,
            note: "the operator's note".to_string(),
        })]
    );
    let owed = session.state().restart_owed.expect("the fold holds it");
    assert_eq!(
        (owed.incarnation, owed.reason),
        (1, crate::RestartReason::Operator)
    );
}

/// A request while one is owed records nothing, whatever its reason: an
/// operator's too.
#[test]
fn a_request_while_a_restart_is_owed_records_nothing() {
    let mut session = running_child();
    session
        .run(restart(crate::RestartReason::Operator))
        .unwrap();
    let pages = session.pages().len();
    for reason in [
        crate::RestartReason::Operator,
        crate::RestartReason::Context,
        crate::RestartReason::Config,
    ] {
        assert_eq!(session.run(restart(reason)).unwrap(), vec![], "{reason:?}");
    }
    assert_eq!(session.pages().len(), pages);
    // The first reason stands.
    let owed = session.state().restart_owed.unwrap();
    assert_eq!(owed.reason, crate::RestartReason::Operator);
}

/// The same request replayed under its key is a DUPLICATE, not a second
/// event.
#[test]
fn a_replayed_request_is_one_restart() {
    let mut session = running_child();
    let request = restart(crate::RestartReason::Operator);
    let first = session.keyed(&request, "restart:s:1:operator").unwrap();
    assert!(matches!(
        first.as_deref(),
        Some([SessionEvent::RestartOwed(_)])
    ));
    assert_eq!(
        session.keyed(&request, "restart:s:1:operator").unwrap(),
        None
    );
}

/// The owed restart is in the stream, not in a process: it outlives the
/// incarnation's end, and the next incarnation owed closes it.
#[test]
fn an_owed_restart_survives_the_end_and_the_next_incarnation_closes_it() {
    let mut session = running_child();
    session
        .run(restart(crate::RestartReason::Operator))
        .unwrap();
    session.fact(ended(1, "restarted"), "end:s:1");
    assert!(
        session.state().restart_owed.is_some(),
        "owed until it is hosted again"
    );
    let events = session.run(rehost("restart")).unwrap();
    assert!(
        matches!(&events[..],
        [SessionEvent::IncarnationOwed(o)] if o.reason == "restart" && o.incarnation == 2),
        "a restart is never refused for the re-host budget: {events:?}"
    );
    let state = session.state();
    assert_eq!(state.restart_owed, None, "the next incarnation closed it");
    // A new request in the new incarnation is a new restart.
    let again = session
        .run(restart(crate::RestartReason::Operator))
        .unwrap();
    assert!(matches!(&again[..], [SessionEvent::RestartOwed(o)] if o.incarnation == 2));
}

/// A restart of a stream with no session is refused.
#[test]
fn a_restart_of_no_session_is_refused() {
    let mut session = Session::new();
    let (code, _) = session
        .run(restart(crate::RestartReason::Operator))
        .unwrap_err();
    assert_eq!(code, "sessions-no-session");
}

/// A closed session cannot be restarted.
#[test]
fn a_restart_of_a_closed_session_is_refused() {
    let mut session = running_child();
    session
        .run(crate::CloseSession {
            requester: None,
            cause: "closed".to_string(),
            idle: None,
        })
        .unwrap();
    let (code, args) = session
        .run(restart(crate::RestartReason::Operator))
        .unwrap_err();
    assert_eq!(code, "sessions-session-closed");
    assert_eq!(args["harp"], crate::aggregate::tests::HARP);
}

/// A restart of a session with no open run is refused, and nothing is owed.
#[test]
fn a_restart_of_a_session_with_no_run_open_is_refused() {
    let mut session = bound_and_ended();
    let (code, args) = session
        .run(restart(crate::RestartReason::Operator))
        .unwrap_err();
    assert_eq!(code, "sessions-no-run-to-restart");
    assert_eq!(args["harp"], crate::aggregate::tests::HARP);
    assert_eq!(session.state().restart_owed, None);
}

/// A restart before the engine bound the session is refused for lacking a
/// native session.
#[test]
fn a_restart_before_the_engine_bound_a_session_is_refused() {
    let mut session = Session::minted();
    let (code, _) = session
        .run(restart(crate::RestartReason::Operator))
        .unwrap_err();
    assert_eq!(code, "sessions-no-native-session");
}

const OWNER: &str = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";

fn owner_ref() -> crate::SessionRef {
    crate::SessionRef {
        project_id: "calm-otter".to_string(),
        session: OWNER.to_string(),
    }
}

/// A child of `OWNER` whose engine never bound a native session, with its
/// first incarnation open.
fn unbound_child() -> Session {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(owner_ref()),
            depth: 1,
            ..mint(crate::aggregate::tests::HARP)
        })
        .unwrap();
    session
}

/// NEW-DESIGN (ruling "Unbound child loss"): an unbound child lost (its run
/// ended `orphaned`) is started fresh: its end and its next incarnation owed
/// are recorded together, the owner is not noticed, and the end names the
/// session and its owner for the policies.
#[test]
fn an_unbound_childs_loss_starts_it_fresh_without_noticing_the_owner() {
    let mut session = unbound_child();
    let events = session.fact(ended(1, "orphaned"), "end:s:1");
    assert_eq!(
        events,
        vec![
            SessionEvent::IncarnationEnded(IncarnationEnded {
                incarnation: 1,
                cause: "orphaned".to_string(),
                notice_parent: false,
                harp: crate::aggregate::tests::HARP.to_string(),
                owner: Some(owner_ref()),
                engine: "claude-code".to_string(),
                closed_by: None,
                close_cause: None,
                failure: None,
                requeued: Vec::new(),
            }),
            SessionEvent::IncarnationOwed(IncarnationOwed {
                incarnation: 2,
                reason: "fresh".to_string(),
                runtime: String::new(),
            }),
        ]
    );
    assert_eq!(session.state().open_incarnation, Some(2));
}

/// NEW-DESIGN: a bound child's loss is the re-host's to answer, so the end
/// alone is recorded (the policy re-hosts it, resuming its conversation).
#[test]
fn a_bound_childs_loss_records_only_the_end() {
    let session = lost_child();
    assert_eq!(session.state().open_incarnation, None);
    assert_eq!(session.state().incarnation, 1);
}

/// NEW-DESIGN: only a loss starts a child fresh; a run that ended on its own
/// (`runner-exit`) or by a launch failure leaves the unbound child ended.
#[test]
fn an_unbound_child_that_ended_by_itself_is_not_started_again() {
    for cause in ["runner-exit", "launch-failed", "stopped"] {
        let mut session = unbound_child();
        let events = session.fact(ended(1, cause), "end:s:1");
        assert_eq!(events.len(), 1, "{cause}: {events:?}");
        assert!(
            matches!(&events[0], SessionEvent::IncarnationEnded(e) if e.notice_parent),
            "{cause}"
        );
    }
}

/// NEW-DESIGN: a top-level session has no owner to start it for; its loss
/// records the end alone.
#[test]
fn an_unbound_top_level_sessions_loss_records_only_the_end() {
    let mut session = Session::minted();
    let events = session.fact(ended(1, "orphaned"), "end:s:1");
    assert_eq!(events.len(), 1, "{events:?}");
}

/// NEW-DESIGN: a closed child is not started again.
#[test]
fn an_unbound_closed_childs_loss_records_only_the_end() {
    let mut session = unbound_child();
    session
        .run(crate::CloseSession {
            cause: "done".to_string(),
            requester: Some(owner_ref()),
            idle: None,
        })
        .unwrap();
    let events = session.fact(ended(1, "orphaned"), "end:s:1");
    assert_eq!(events.len(), 1, "{events:?}");
}

/// An end after the session was closed records who closed it, so a policy can
/// tell an owner's own close from another's; an open session records none.
#[test]
fn test_end_after_a_close_records_who_closed_the_session() {
    let mut open = unbound_child();
    let events = open.fact(ended(1, "runner-exit"), "end:s:1");
    let SessionEvent::IncarnationEnded(end) = &events[0] else {
        panic!("{events:?}");
    };
    assert_eq!(end.closed_by, None);

    let mut closed = unbound_child();
    closed
        .run(crate::CloseSession {
            cause: "done".to_string(),
            requester: Some(owner_ref()),
            idle: None,
        })
        .unwrap();
    let events = closed.fact(ended(1, "closed"), "end:s:1");
    let SessionEvent::IncarnationEnded(end) = &events[0] else {
        panic!("{events:?}");
    };
    assert_eq!(end.closed_by, Some(owner_ref()));
}

/// An unbound child lost and started fresh `times` over, each start the
/// session's own fresh start.
fn lost_fresh(times: u32) -> Session {
    let mut session = unbound_child();
    for incarnation in 1..=times {
        session.fact(
            ended(incarnation, "orphaned"),
            &format!("end:s:{incarnation}"),
        );
    }
    session
}

/// NEW-DESIGN: fresh starts count against the re-host budget: the 60th is
/// allowed, and the loss after 60 of them is refused the start and tells the
/// owner (`notice_parent`), once: the end is the only event.
#[test]
fn a_spent_budget_leaves_the_unbound_child_ended_and_tells_the_owner() {
    let mut session = lost_fresh(crate::REHOST_BUDGET);
    assert_eq!(
        session.state().open_incarnation,
        Some(crate::REHOST_BUDGET + 1)
    );
    let events = session.fact(ended(crate::REHOST_BUDGET + 1, "orphaned"), "end:s:last");
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(matches!(
        &events[0],
        SessionEvent::IncarnationEnded(e) if e.notice_parent && e.owner == Some(owner_ref())
    ));
    assert_eq!(session.state().open_incarnation, None);
}

/// NEW-DESIGN: fresh starts and re-hosts share one budget, so a re-host of
/// the child that bound its native session in its last fresh start is given up
/// once the fresh starts have spent it.
#[test]
fn fresh_starts_spend_the_budget_a_rehost_checks() {
    let mut session = lost_fresh(crate::REHOST_BUDGET);
    session
        .bound(crate::BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: String::new(),
        })
        .unwrap();
    session.fact(ended(crate::REHOST_BUDGET + 1, "orphaned"), "end:s:last");
    let events = session
        .run(rehost(""))
        .expect("60 fresh starts in the hour spend the budget");
    assert_eq!(events, vec![given_up(crate::REHOST_BUDGET + 1, 60)]);
}

/// An unbound child whose run took its first task `m1` (delivered, so not
/// pending) and was lost mid-turn: the end carries the task as unfinished.
fn lost_mid_first_task(unfinished: &[&str]) -> (Session, Vec<SessionEvent>) {
    let mut session = unbound_child();
    let events = session.fact(
        RecordIncarnationEnded {
            incarnation: 1,
            cause: "orphaned".to_string(),
            unfinished_messages: unfinished.iter().map(|id| woken(id)).collect(),
            failure: None,
        },
        "end:s:1",
    );
    (session, events)
}

/// NEW-DESIGN: an unbound child that loses run 1 mid-first-task starts fresh
/// and its first task is pending again, exactly once: the requeue sits with
/// the fresh incarnation's owing, and a repeat of the end changes nothing.
#[test]
fn an_unbound_loss_mid_first_task_requeues_the_task_once() {
    let (mut session, events) = lost_mid_first_task(&["m1"]);
    let SessionEvent::IncarnationEnded(end) = &events[0] else {
        panic!("the end comes first: {events:?}");
    };
    assert_eq!(
        end.requeued,
        vec![crate::UnhandedMessage {
            message_id: "m1".to_string(),
            delivery: crate::Delivery::Wake,
            sender: None,
            retry: false,
        }],
        "the end names what it owes a run again"
    );
    assert_eq!(
        events.len(),
        2,
        "the end and the fresh incarnation: {events:?}"
    );
    assert_eq!(session.state().open_incarnation, Some(2));
    assert_eq!(
        session.state().unhanded.len(),
        1,
        "held for the fresh run, which does not exist until its enqueue"
    );
    let handed = session.fact(
        crate::RecordRunEnqueued { incarnation: 2 },
        "run-enqueued:s:2",
    );
    assert!(
        matches!(&handed[..], [SessionEvent::RunEnqueuedSeen(_), SessionEvent::HandedOver(h)]
            if h.run == 2 && h.messages.len() == 1 && h.messages[0].message_id == "m1"),
        "the fresh run is handed the task on its enqueue: {handed:?}"
    );
    let again = session.fact(ended(1, "orphaned"), "end:s:1:again");
    assert!(again.is_empty());
    assert!(session.state().unhanded.is_empty(), "handed once");
}

/// NEW-DESIGN: nothing unfinished requeues nothing, and a task still pending
/// is not pended twice.
#[test]
fn a_fresh_start_with_nothing_unfinished_requeues_nothing() {
    let (_, events) = lost_mid_first_task(&[]);
    assert_eq!(events.len(), 2, "{events:?}");
    let SessionEvent::IncarnationEnded(end) = &events[0] else {
        panic!("the end comes first: {events:?}");
    };
    assert!(end.requeued.is_empty(), "{end:?}");
}

/// NEW-DESIGN: a spent budget leaves the child ended, so there is no fresh
/// incarnation to carry the task: it is requeued unhanded and nothing is
/// handed to a run.
#[test]
fn a_spent_budget_requeues_nothing() {
    let mut session = lost_fresh(crate::REHOST_BUDGET);
    let events = session.fact(
        RecordIncarnationEnded {
            incarnation: crate::REHOST_BUDGET + 1,
            cause: "orphaned".to_string(),
            unfinished_messages: vec![woken("m1")],
            failure: None,
        },
        "end:s:last",
    );
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(
        matches!(&events[0], SessionEvent::IncarnationEnded(e) if e.requeued.len() == 1),
        "{events:?}"
    );
    assert_eq!(session.state().unhanded.len(), 1);
}

/// NEW-DESIGN: a bound child's loss requeues what the run left unfinished as
/// unhanded, with no fresh incarnation: its re-host hands it to the resumed run.
#[test]
fn a_bound_loss_requeues_the_unfinished_as_unhanded() {
    let mut session = Session::new();
    session.run(mint(crate::aggregate::tests::HARP)).unwrap();
    session
        .bound(crate::BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: String::new(),
        })
        .unwrap();
    let events = session.fact(
        RecordIncarnationEnded {
            incarnation: 1,
            cause: "orphaned".to_string(),
            unfinished_messages: vec![woken("m1")],
            failure: None,
        },
        "end:s:1",
    );
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(
        matches!(&events[0], SessionEvent::IncarnationEnded(e) if e.requeued.len() == 1),
        "{events:?}"
    );
    assert_eq!(session.state().unhanded.len(), 1);
}

fn wake(id: &str) -> crate::SendMessage {
    crate::SendMessage {
        message_id: id.to_string(),
        delivery: crate::Delivery::Wake,
        text: format!("text of {id}"),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
        sender_turn: None,
        notice_of: None,
    }
}

/// A message sent while a restart is owed waits for the run the restart
/// brings: it is parked unhanded (no run), and the restart's incarnation is
/// handed it, not the run being restarted.
#[test]
fn test_a_message_sent_while_a_restart_is_owed_is_handed_to_the_restarts_run() {
    let mut session = Session::new();
    session
        .run(MintSession {
            owner: Some(crate::SessionRef {
                project_id: "calm-otter".to_string(),
                session: "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a".to_string(),
            }),
            depth: 1,
            ..mint(crate::aggregate::tests::HARP)
        })
        .unwrap();
    session
        .bound(crate::BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: String::new(),
        })
        .unwrap();
    session
        .run(restart(crate::RestartReason::Operator))
        .unwrap();
    let sent = session.run(wake("m1")).unwrap();
    assert!(
        matches!(&sent[..], [SessionEvent::MessageSent(m)] if m.run == 0),
        "parked, no run, nothing handed: {sent:?}"
    );
    assert_eq!(session.state().unhanded.len(), 1);

    session.fact(ended(1, "restarted"), "end:s:1");
    let events = session.run(rehost("restart")).unwrap();
    assert!(
        matches!(&events[..], [SessionEvent::IncarnationOwed(_)]),
        "{events:?}"
    );
    let handed = session.fact(
        crate::RecordRunEnqueued { incarnation: 2 },
        "run-enqueued:s:2",
    );
    assert!(
        matches!(&handed[..], [SessionEvent::RunEnqueuedSeen(_), SessionEvent::HandedOver(h)]
            if h.run == 2 && h.messages.len() == 1 && h.messages[0].message_id == "m1"),
        "{handed:?}"
    );
    assert!(session.state().unhanded.is_empty());
}

/// What a bound child's lost run never answered is given back as unhanded, and
/// the next incarnation (a re-host) is handed it.
#[test]
fn test_a_lost_runs_unfinished_message_is_handed_to_the_rehosted_run() {
    let mut session = running_child();
    session.fact(
        RecordIncarnationEnded {
            incarnation: 1,
            cause: "orphaned".to_string(),
            unfinished_messages: vec![woken("m1")],
            failure: None,
        },
        "end:s:1",
    );
    assert_eq!(session.state().unhanded.len(), 1);
    let events = session.run(rehost("")).unwrap();
    assert!(
        matches!(&events[..], [SessionEvent::IncarnationOwed(_)]),
        "{events:?}"
    );
    let handed = session.fact(
        crate::RecordRunEnqueued { incarnation: 2 },
        "run-enqueued:s:2",
    );
    assert!(
        matches!(&handed[..], [SessionEvent::RunEnqueuedSeen(_), SessionEvent::HandedOver(h)]
            if h.run == 2 && h.messages.len() == 1 && h.messages[0].message_id == "m1"),
        "{handed:?}"
    );
}

/// What a run's end owes again comes back as it was sent: a steer or an urgent message keeps its
/// delivery, and a message from another session keeps its sender, in the session's unhanded list.
#[test]
fn test_a_requeued_message_keeps_its_delivery_and_sender() {
    let parent = crate::SessionRef {
        project_id: "calm-otter".to_string(),
        session: "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a".to_string(),
    };
    let mut session = running_child();
    session.fact(
        RecordIncarnationEnded {
            incarnation: 1,
            cause: "orphaned".to_string(),
            unfinished_messages: vec![
                crate::UnhandedMessage {
                    message_id: "s1".to_string(),
                    delivery: crate::Delivery::Steer,
                    sender: Some(parent.clone()),
                    retry: false,
                },
                crate::UnhandedMessage {
                    message_id: "u1".to_string(),
                    delivery: crate::Delivery::Urgent,
                    sender: None,
                    retry: false,
                },
            ],
            failure: None,
        },
        "end:s:1",
    );
    let held: Vec<_> = session
        .state()
        .unhanded
        .iter()
        .map(|m| (m.message_id.clone(), m.delivery, m.sender.clone()))
        .collect();
    assert_eq!(
        held,
        [
            ("s1".to_string(), crate::Delivery::Steer, Some(parent)),
            ("u1".to_string(), crate::Delivery::Urgent, None),
        ]
    );
}

/// A message a lost run's started turn held comes back marked as a retry, in the session's unhanded
/// list and in what is handed over; a message that was never started stays unmarked.
#[test]
fn test_a_requeued_retry_stays_a_retry_until_it_is_handed_over() {
    let mut session = running_child();
    let owed = |id: &str, retry| crate::UnhandedMessage {
        message_id: id.to_string(),
        delivery: crate::Delivery::Wake,
        sender: None,
        retry,
    };
    session.fact(
        RecordIncarnationEnded {
            incarnation: 1,
            cause: "orphaned".to_string(),
            unfinished_messages: vec![owed("started", true), owed("waiting", false)],
            failure: None,
        },
        "end:s:1",
    );
    let held: Vec<_> = session
        .state()
        .unhanded
        .iter()
        .map(|m| (m.message_id.clone(), m.retry))
        .collect();
    assert_eq!(
        held,
        [
            ("started".to_string(), true),
            ("waiting".to_string(), false)
        ]
    );
}

/// Every way a session's next incarnation is opened: a resume, a re-host, a wake sent to the
/// session with no run open.
#[derive(Clone, Copy, Debug)]
enum Opener {
    Resume,
    Rehost,
    Wake,
}

const OPENERS: [Opener; 3] = [Opener::Resume, Opener::Rehost, Opener::Wake];

impl Opener {
    /// This opener tried on `session`: the events it recorded, or its refusal's code.
    fn tries(self, session: &mut Session, id: &str) -> Result<Vec<SessionEvent>, String> {
        let outcome = match self {
            Opener::Resume => session.run(resume("")),
            Opener::Rehost => session.run(rehost("")),
            Opener::Wake => session.run(crate::SendMessage {
                message_id: id.to_string(),
                delivery: crate::Delivery::Wake,
                text: "wake".to_string(),
                requester: None,
                in_reply_to: None,
                record_unwakeable: false,
                sender_turn: None,
                notice_of: None,
            }),
        };
        outcome.map_err(|(code, _)| code)
    }
}

/// The incarnations the events owe.
fn owed(events: &[SessionEvent]) -> Vec<u32> {
    events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationOwed(owed) => Some(owed.incarnation),
            _ => None,
        })
        .collect()
}

/// The one-open-run rule is the session aggregate's, on every path that opens a run: two openers
/// racing for a session with no run open are decided by its stream, in either order. The first
/// owes the next incarnation; the second finds it open, and a resume or a re-host is refused as
/// the session running, a wake is recorded as a message and owes nothing. However the pair
/// races, the session owes the next incarnation once, and never the one after it.
#[test]
fn two_openers_racing_for_a_session_with_no_run_open_open_one_run_between_them() {
    for first in OPENERS {
        for second in OPENERS {
            let mut session = lost_child();
            let opened = first
                .tries(&mut session, "first")
                .unwrap_or_else(|code| panic!("{first:?} first was refused: {code}"));
            assert_eq!(owed(&opened), [2], "{first:?} then {second:?}");
            let raced = second.tries(&mut session, "second");
            match (second, raced) {
                (Opener::Wake, Ok(events)) => {
                    assert!(
                        owed(&events).is_empty(),
                        "{first:?} then a wake: {events:?}"
                    );
                }
                (_, Err(code)) => {
                    assert_eq!(
                        code, "sessions-session-running",
                        "{first:?} then {second:?}"
                    );
                }
                (_, Ok(events)) => panic!("{first:?} then {second:?} opened again: {events:?}"),
            }
            let state = session.state();
            assert_eq!(
                (state.incarnation, state.open_incarnation),
                (2, Some(2)),
                "{first:?} then {second:?}"
            );
        }
    }
}

/// A run that ended is no run open: the next opener opens the next incarnation, once more.
#[test]
fn an_opener_after_the_run_ended_opens_the_next_incarnation() {
    for opener in OPENERS {
        let mut session = lost_child();
        session.run(resume("")).unwrap();
        session.fact(ended(2, "runner-exit"), "end:s:2");
        let events = opener.tries(&mut session, "again").unwrap();
        assert_eq!(owed(&events), [3], "{opener:?}");
    }
}

/// A removal in progress on the session's stream shuts every opener out: a resume and a re-host
/// are refused (a resume as the session destroyed, a re-host as no session), and a wake is recorded as a message that owes nothing,
/// so no run opens in the directory and worktrees the removal's steps are taking.
#[test]
fn no_opener_opens_a_run_while_the_sessions_removal_is_open() {
    for opener in OPENERS {
        let mut session = lost_child();
        session
            .run(crate::RemoveSession {
                harp: crate::aggregate::tests::HARP.to_string(),
                even_if_live: false,
                evidence: crate::RemovalEvidence {
                    harp: crate::aggregate::tests::HARP.to_string(),
                    ended: true,
                    not_ended: String::new(),
                    kept: false,
                    retained: String::new(),
                    spared: 0,
                    skipped: 0,
                },
            })
            .unwrap();
        assert!(session.state().removal.is_some());
        match (opener, opener.tries(&mut session, "wake")) {
            (Opener::Wake, Ok(events)) => assert!(owed(&events).is_empty(), "{events:?}"),
            (Opener::Resume, Err(code)) => assert_eq!(code, "sessions-session-destroyed"),
            (Opener::Rehost, Err(code)) => assert_eq!(code, "sessions-no-session"),
            (opener, Err(code)) => panic!("{opener:?}: {code}"),
            (_, Ok(events)) => panic!("{opener:?} opened a run: {events:?}"),
        }
        assert_eq!(session.state().open_incarnation, None, "{opener:?}");
    }
}

/// The end of a run on a session closed for sitting idle says so, so the
/// owner's notice can name it; an end on an open session says nothing of a
/// close.
#[test]
fn test_an_end_after_an_idle_close_carries_the_close_cause() {
    let mut open = Session::minted();
    let events = open.fact(ended(1, "closed"), "end:s:1");
    let SessionEvent::IncarnationEnded(end) = &events[0] else {
        panic!("{events:?}");
    };
    assert_eq!(end.close_cause, None);

    let mut closed = Session::minted();
    closed
        .run(crate::CloseSession {
            cause: crate::CAUSE_IDLE.to_string(),
            requester: None,
            idle: Some(crate::IdleEvidence {
                idle_since: angzarr_embedded::Timestamp {
                    seconds: 1,
                    nanos: 0,
                },
                period_seconds: 60,
                incarnation: 1,
                owner_ended: false,
            }),
        })
        .unwrap();
    let events = closed.fact(ended(1, "closed"), "end:s:1");
    let SessionEvent::IncarnationEnded(end) = &events[0] else {
        panic!("{events:?}");
    };
    assert_eq!(end.close_cause.as_deref(), Some("idle"));
}

/// A start refused ends the incarnation `launch-failed` and keeps the refusal
/// it was refused with, code and args, on the end the owner and the child's
/// row are read from.
#[test]
fn a_launch_failed_end_keeps_the_refusal_it_was_refused_with() {
    let mut session = Session::minted();
    let refusal = crate::CodedNotice {
        code: "runs-untrusted-project-settings".to_string(),
        args: vec![crate::CodedNoticeArg {
            name: "setting".to_string(),
            text: "engines.claude-code.command".to_string(),
        }],
    };
    let events = session.fact(
        RecordIncarnationEnded {
            failure: Some(refusal.clone()),
            ..ended(1, "launch-failed")
        },
        "end:s:1",
    );
    let [SessionEvent::IncarnationEnded(end)] = events.as_slice() else {
        panic!("one end: {events:?}");
    };
    assert_eq!(end.cause, "launch-failed");
    assert_eq!(end.failure, Some(refusal));
}

/// The owed lease's alarm fired for `incarnation`: what the policy sends the session.
fn lapse(incarnation: u32) -> crate::LapseOwedLease {
    crate::LapseOwedLease { incarnation }
}

/// The owed lease lapses only if no runner claims it in time: a session that has
/// seen its open incarnation's run enqueued refuses the alarm's lapse with a coded
/// refusal, keeps the incarnation open, and the run's own end later ends it once.
/// The alarm and the lease's cancel are on different streams and nothing orders
/// them, so the session decides on its own state.
#[test]
fn a_lapse_after_the_run_was_enqueued_is_refused_and_the_runs_own_end_ends_it_once() {
    let mut session = Session::minted();
    session.fact(
        crate::RecordRunEnqueued { incarnation: 1 },
        "run-enqueued:s:1",
    );
    let (code, args) = session
        .run(lapse(1))
        .expect_err("a run that is enqueued is not lapsed by the owed lease");
    assert_eq!(code, "sessions-owed-lease-run-enqueued");
    assert_eq!(args["incarnation"], "1");
    assert_eq!(session.state().open_incarnation, Some(1), "still open");

    let ended_by_run = session.fact(ended(1, "runner-exit"), "end:s:1");
    assert!(
        matches!(&ended_by_run[..], [SessionEvent::IncarnationEnded(e)] if e.cause == "runner-exit"),
        "{ended_by_run:?}"
    );
    assert_eq!(session.state().open_incarnation, None);
    assert!(
        session
            .fact(ended(1, "runner-exit"), "end:s:1:again")
            .is_empty(),
        "ended once"
    );
}

/// A lapse with no run enqueued ends the incarnation `orphaned`, as the
/// run's `orphaned` end does: once.
#[test]
fn a_lapse_with_no_run_enqueued_orphans_the_incarnation_once() {
    let mut session = Session::minted();
    let lapsed = session.run(lapse(1)).expect("no run enqueued: it lapses");
    let mut witness = Session::minted();
    let witnessed = witness.fact(ended(1, "orphaned"), "end:s:1");
    assert_eq!(lapsed, witnessed);
    assert!(
        matches!(&lapsed[0], SessionEvent::IncarnationEnded(e) if e.cause == "orphaned"),
        "{lapsed:?}"
    );
    assert_eq!(session.state().open_incarnation, None);
    assert_eq!(
        session.run(lapse(1)).expect("an end already recorded"),
        Vec::new(),
        "orphaned once"
    );
}

/// An enqueue of another incarnation, which the session never owed, is a bug that records
/// nothing, so it does not stop the lapse of this one.
#[test]
fn a_lapse_is_not_refused_for_another_incarnations_enqueue() {
    let mut session = Session::minted();
    session.bug_coded(
        crate::RecordRunEnqueued { incarnation: 2 },
        "run-enqueued:s:2",
        "sessions-incarnation-never-owed",
    );
    let lapsed = session.run(lapse(1)).expect("incarnation 1 has no run");
    assert!(matches!(&lapsed[0], SessionEvent::IncarnationEnded(_)));
}

/// `ended(1, cause)` with the message `m1` the run never answered.
fn ended_owing(incarnation: u32, cause: &str) -> RecordIncarnationEnded {
    RecordIncarnationEnded {
        unfinished_messages: vec![woken("m1")],
        ..ended(incarnation, cause)
    }
}

/// R-retry-backoff: an end with mail waiting owes nothing at once, whatever its cause (but a
/// stop or a close, which owe nothing ever); the retry is asked of the session when its wait is
/// over (`RehostSession`, cause `retry`), and then owes the next incarnation, counted against
/// the budget: fresh for a child with no conversation, a re-host for one with.
#[test]
fn mail_waiting_at_an_end_owes_nothing_until_the_retry_is_asked() {
    for cause in [
        "runner-exit",
        "launch-failed",
        "idle-reaped",
        "engine-killed:9",
    ] {
        for (mut session, reason) in [
            (unbound_child(), "fresh"),
            (lost_child_not_ended(), "rehost"),
        ] {
            let events = session.fact(ended_owing(1, cause), "end:s:1");
            assert_eq!(events.len(), 1, "{cause}: the end alone: {events:?}");
            // Silent, but for the first failed launch of the hour (R3), which is told.
            let told = cause == "launch-failed";
            assert!(
                matches!(&events[0], SessionEvent::IncarnationEnded(e) if e.notice_parent == told && e.requeued.len() == 1),
                "{cause}: {events:?}"
            );
            assert_eq!(session.state().open_incarnation, None, "{cause}");
            let owed = session.run(rehost("retry")).unwrap();
            assert!(
                matches!(&owed[..], [SessionEvent::IncarnationOwed(o)] if o.incarnation == 2 && o.reason == reason),
                "{cause}: {owed:?}"
            );
            assert_eq!(session.state().rehosted_at.len(), 1, "counted");
        }
    }
}

/// Mail already held unhanded (sent while the child had no run) waits as well.
#[test]
fn mail_held_unhanded_waits_for_the_retry_too() {
    let mut session = unbound_child();
    session.run(send_text("m9", "hello")).unwrap();
    let events = session.fact(ended(1, "runner-exit"), "end:s:1");
    assert!(matches!(&events[0], SessionEvent::IncarnationEnded(e) if !e.notice_parent));
    assert_eq!(session.state().open_incarnation, None);
    session.run(rehost("retry")).unwrap();
    assert_eq!(session.state().open_incarnation, Some(2));
}

/// A stop or a close, an end with no mail, a top-level session and a closed child are notified
/// as before and owe nothing.
#[test]
fn a_stop_a_close_no_mail_no_owner_or_a_closed_child_is_owed_no_run() {
    for cause in ["stopped", "closed"] {
        let mut session = unbound_child();
        let events = session.fact(ended_owing(1, cause), "end:s:1");
        assert_eq!(events.len(), 1, "{cause}: {events:?}");
        assert!(matches!(&events[0], SessionEvent::IncarnationEnded(e) if e.notice_parent));
    }
    let mut quiet = unbound_child();
    let events = quiet.fact(ended(1, "runner-exit"), "end:s:1");
    assert!(matches!(&events[0], SessionEvent::IncarnationEnded(e) if e.notice_parent));
    let mut primary = Session::minted();
    let events = primary.fact(ended_owing(1, "runner-exit"), "end:s:1");
    assert_eq!(events.len(), 1, "a primary is not hosted: {events:?}");
    assert!(matches!(&events[0], SessionEvent::IncarnationEnded(e) if e.notice_parent));
}

/// The wait before the retry after the `n`th failure in a row: 5 seconds, doubling, at most 5
/// minutes.
#[test]
fn the_wait_doubles_from_five_seconds_to_five_minutes() {
    let waits: Vec<i64> = (1..=9).map(crate::retry_wait_seconds).collect();
    assert_eq!(waits, [5, 10, 20, 40, 80, 160, 300, 300, 300]);
    assert_eq!(crate::retry_wait_seconds(0), 5);
    assert_eq!(crate::retry_wait_seconds(u32::MAX), 300);
}

/// The streak is folded from the ends and their recorded times: each retried end adds one, and
/// the retry's due time follows; an end of another cause, an incarnation that lived past the cap
/// (5 minutes) and an incarnation owed for another reason (a message) begin it again.
#[test]
fn the_streak_counts_consecutive_retried_ends_and_is_broken_by_a_life_or_a_message() {
    let mut session = unbound_child();
    for n in 1..=3 {
        session.fact(ended_owing(n, "launch-failed"), &format!("end:s:{n}"));
        assert_eq!(session.state().retry_streak, n);
        let lost = session.state().incarnation_lost_at.unwrap();
        assert_eq!(
            crate::retry_due_at(&session.state()).seconds,
            lost.seconds + crate::retry_wait_seconds(n)
        );
        session.run(rehost("retry")).unwrap();
    }
    // An incarnation that lived past the cap: the next end begins a streak of one.
    session.pass(crate::RETRY_CAP_SECONDS);
    session.fact(ended_owing(4, "runner-exit"), "end:s:4");
    assert_eq!(
        session.state().retry_streak,
        1,
        "it lived, so this end begins again"
    );
    // An end of another cause ends it.
    session.run(rehost("retry")).unwrap();
    session.fact(ended(5, "stopped"), "end:s:5");
    assert_eq!(session.state().retry_streak, 0);
    assert_eq!(session.state().retry_streak_since, None);
    // A message that owes the next incarnation begins it again.
    session.run(send_text("m2", "again")).unwrap();
    session.fact(ended_owing(6, "runner-exit"), "end:s:6");
    assert_eq!(session.state().retry_streak, 1);
}

/// The hourly budget stays the backstop: after sixty retries in the hour the retry is given up
/// (the event the owner's notice follows), the end that came with it told once (the first failed
/// launch) and the mail kept.
#[test]
fn a_launch_that_always_fails_is_retried_to_the_budget_and_then_given_up() {
    let mut session = unbound_child();
    let mut told = 0;
    for incarnation in 1..=crate::REHOST_BUDGET + 1 {
        let events = session.fact(
            ended_owing(incarnation, "launch-failed"),
            &format!("end:s:{incarnation}"),
        );
        told += events
            .iter()
            .filter(|e| matches!(e, SessionEvent::IncarnationEnded(e) if e.notice_parent))
            .count();
        let retried = session.run(rehost("retry")).unwrap();
        if incarnation <= crate::REHOST_BUDGET {
            assert!(matches!(&retried[..], [SessionEvent::IncarnationOwed(_)]));
        } else {
            assert_eq!(retried, vec![given_up(incarnation, crate::REHOST_BUDGET)]);
        }
    }
    assert_eq!(
        told, 1,
        "the first failed launch: the give-up tells the rest"
    );
    assert_eq!(session.state().open_incarnation, None);
    assert_eq!(session.state().unhanded.len(), 1, "the mail is kept");
    // A second retry of the same loss records nothing.
    assert!(session.run(rehost("retry")).unwrap().is_empty());
}

/// R-retry-backoff D2: an unbroken streak of retried ends over 24 hours gives the child up, the
/// owner told by the event (its `streak_seconds` names the limit, absent for the hourly budget),
/// the mail kept; the hourly budget never counted it.
#[test]
fn an_unbroken_day_of_failing_gives_the_child_up() {
    let mut session = unbound_child();
    let mut incarnation = 1;
    let given = loop {
        session.fact(
            ended_owing(incarnation, "launch-failed"),
            &format!("end:s:{incarnation}"),
        );
        // The retries wait five minutes (the cap), and each incarnation dies at once.
        session.pass(crate::RETRY_CAP_SECONDS);
        let retried = session.run(rehost("retry")).unwrap();
        match &retried[..] {
            [SessionEvent::IncarnationOwed(_)] => {}
            [SessionEvent::RehostGivenUp(given)] => break given.clone(),
            other => panic!("{other:?}"),
        }
        incarnation += 1;
        assert!(incarnation < 400, "the day ends");
    };
    assert_eq!(given.streak_seconds, Some(24 * 3600));
    assert_eq!(given.incarnation, incarnation);
    assert!(session.state().retry_streak_since.is_some());
    assert_eq!(session.state().unhanded.len(), 1, "the mail is kept");
}

/// D3: a message to a child given up starts it again by the existing wake path, once, and begins
/// a new streak.
#[test]
fn a_message_to_a_child_given_up_starts_it_again() {
    let mut session = unbound_child();
    for incarnation in 1..=crate::REHOST_BUDGET + 1 {
        session.fact(
            ended_owing(incarnation, "launch-failed"),
            &format!("end:s:{incarnation}"),
        );
        session.run(rehost("retry")).unwrap();
    }
    assert_eq!(session.state().open_incarnation, None, "given up");
    let events = session.run(send_text("m-again", "try again")).unwrap();
    let owed: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, SessionEvent::IncarnationOwed(_)))
        .collect();
    assert_eq!(owed.len(), 1, "started once: {events:?}");
    assert_eq!(session.state().retry_streak, 0);
    // The message began a new streak: its first failed launch is told, though starts of the
    // streak before it still count in the hour.
    let last = session.state().incarnation;
    let events = session.fact(ended_owing(last, "launch-failed"), "end:s:again");
    assert!(matches!(&events[0], SessionEvent::IncarnationEnded(e) if e.notice_parent));
}

/// A launch that hangs past the cap before it fails lived no life: the streak goes on, so its
/// waits grow and the day gives it up.
#[test]
fn a_launch_that_fails_slowly_carries_the_streak_on() {
    let mut session = unbound_child();
    session.fact(ended_owing(1, "launch-failed"), "end:s:1");
    session.run(rehost("retry")).unwrap();
    session.pass(crate::RETRY_CAP_SECONDS + 60);
    session.fact(ended_owing(2, "launch-failed"), "end:s:2");
    assert_eq!(session.state().retry_streak, 2);
}

/// A bound child is brought back by the same retry, which resumes its conversation.
#[test]
fn a_bound_child_with_mail_waiting_is_silent_and_retried_when_asked() {
    let mut session = lost_child_not_ended();
    let events = session.fact(ended_owing(1, "runner-exit"), "end:s:1");
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(matches!(&events[0], SessionEvent::IncarnationEnded(e) if !e.notice_parent));
}

/// A bound child whose first run is still open.
fn lost_child_not_ended() -> Session {
    let mut session = unbound_child();
    session
        .bound(crate::BindEngineSession {
            native_id: "native-1".to_string(),
            transcript_path: String::new(),
        })
        .unwrap();
    session
}

/// A wake of `text` the user sends, under `id`.
fn send_text(id: &str, text: &str) -> crate::SendMessage {
    crate::SendMessage {
        message_id: id.to_string(),
        delivery: crate::Delivery::Wake,
        text: text.to_string(),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
        sender_turn: None,
        notice_of: None,
    }
}

/// A child whose launch fails again and again, each retried after the cap, until `retry_with`
/// (asked each time with the limit its argument says, none for the default) gives it up or the
/// streak is `most` seconds old: the event it was given up with, and how long the streak had
/// lasted at the last loss (the clock the limit is measured on).
fn fail_until_given_up(
    session: &mut Session,
    most: i64,
    retry_with: impl Fn(i64) -> crate::RehostSession,
) -> (Option<crate::RehostGivenUp>, i64) {
    let mut incarnation = 1;
    let mut elapsed = 0;
    while elapsed < most {
        session.fact(
            ended_owing(incarnation, "launch-failed"),
            &format!("end:s:{incarnation}"),
        );
        session.pass(crate::RETRY_CAP_SECONDS);
        elapsed += crate::RETRY_CAP_SECONDS;
        match &session.run(retry_with(elapsed)).unwrap()[..] {
            [SessionEvent::IncarnationOwed(_)] => incarnation += 1,
            [SessionEvent::RehostGivenUp(given)] => {
                return (Some(given.clone()), streak_age(session));
            }
            other => panic!("{other:?}"),
        }
    }
    (None, streak_age(session))
}

/// How long the session's streak of retried ends had lasted at its last loss.
fn streak_age(session: &Session) -> i64 {
    let state = session.state();
    state.incarnation_lost_at.unwrap().seconds - state.retry_streak_since.unwrap().seconds
}

/// A time limit shorter than the default gives the child up at that limit, and the event
/// carries it exactly: 90 minutes is not rounded to whole hours.
#[test]
fn a_shorter_configured_limit_gives_the_child_up_sooner() {
    let ninety_minutes = 90 * 60;
    let mut session = unbound_child();
    let (given, age) = fail_until_given_up(&mut session, 24 * 3600, |_| {
        retry_within(ninety_minutes as u64)
    });
    let given = given.expect("given up well before a day");
    assert_eq!(given.streak_seconds, Some(ninety_minutes as u64));
    assert!(
        (ninety_minutes..ninety_minutes + crate::RETRY_CAP_SECONDS).contains(&age),
        "given up at {age}s"
    );
}

/// A limit longer than the default keeps retrying past 24 hours and gives up at its own.
#[test]
fn a_longer_configured_limit_keeps_retrying_past_a_day() {
    let two_days = 48 * 3600;
    let mut session = unbound_child();
    let (given, age) = fail_until_given_up(&mut session, 3 * 24 * 3600, |_| retry_within(two_days));
    let given = given.expect("given up at two days");
    assert_eq!(given.streak_seconds, Some(two_days));
    assert!(
        (two_days as i64..two_days as i64 + crate::RETRY_CAP_SECONDS).contains(&age),
        "given up at {age}s"
    );
}

/// A command with no limit uses the default of 24 hours.
#[test]
fn a_retry_with_no_limit_gives_up_at_the_default() {
    let mut session = unbound_child();
    let (given, age) = fail_until_given_up(&mut session, 2 * 24 * 3600, |_| rehost("retry"));
    assert_eq!(
        given.expect("given up at a day").streak_seconds,
        Some(crate::DEFAULT_RETRY_GIVE_UP_SECONDS as u64)
    );
    assert!(
        (crate::DEFAULT_RETRY_GIVE_UP_SECONDS
            ..crate::DEFAULT_RETRY_GIVE_UP_SECONDS + crate::RETRY_CAP_SECONDS)
            .contains(&age),
        "given up at {age}s"
    );
}

/// The limit is the retry's evidence each time, so one changed while a streak runs applies to
/// the streak so far: two hours into a streak, a shortened limit gives it up at once, and a
/// lengthened one spares it.
#[test]
fn a_limit_changed_while_a_streak_runs_applies_to_the_streak() {
    let hour = 3600;
    let two_hours = 2 * hour;
    // Shortened: the default would hold on for a day.
    let mut session = unbound_child();
    let (given, _) = fail_until_given_up(&mut session, two_hours, |_| rehost("retry"));
    assert!(given.is_none(), "two hours is within the default");
    session.fact(
        ended_owing(session.state().incarnation, "launch-failed"),
        "end:s:late",
    );
    session.pass(crate::RETRY_CAP_SECONDS);
    let events = session.run(retry_within(hour as u64)).unwrap();
    assert!(
        matches!(&events[..], [SessionEvent::RehostGivenUp(g)] if g.streak_seconds == Some(hour as u64)),
        "{events:?}"
    );
    // Lengthened: a limit of an hour would have given it up.
    let mut session = unbound_child();
    let (given, _) = fail_until_given_up(&mut session, two_hours, |elapsed| {
        retry_within(if elapsed < hour {
            hour as u64
        } else {
            24 * 3600
        })
    });
    assert!(given.is_none(), "{given:?}");
}

/// A limit of 0 is no time limit: the child is retried past a day, and only the hourly budget
/// can give it up.
#[test]
fn no_time_limit_never_gives_the_child_up_for_time() {
    let mut session = unbound_child();
    let (given, age) = fail_until_given_up(&mut session, 3 * 24 * 3600, |_| retry_within(0));
    assert!(given.is_none(), "{given:?}");
    assert!(age >= 3 * 24 * 3600 - 2 * crate::RETRY_CAP_SECONDS, "{age}");
}
