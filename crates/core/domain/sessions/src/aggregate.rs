//! The session aggregate on angzarr-embedded's markup: thin handlers over
//! the rules in `lib.rs`.
//!
//! - the instance holds the folded [`SessionState`], read by
//!   [`SessionAggregate::state`];
//! - one `#[handles_cmd]` per command, the folded state saying
//!   whether the stream has history and `ctx.recorded_at()` the instant its
//!   events are recorded at: no clock;
//! - a bind, a keep, a rename return `Option`: a change that
//!   changes nothing records nothing;
//! - every refusal is message-only, a [`SessionRejection`] as a
//!   `Failed::Rejected`;
//! - one `#[applies]` per event, folding at its page's `recorded_at`;
//! - snapshots: the folded session is offered as its anchor with every answer,
//!   so a long stream loads from its last snapshot.

use angzarr_embedded::markup::{Context, DomainMessage, Failed, PageContext, Report};

use crate::refusal::refuse;
use crate::*;

/// The session aggregate: one session, folded from its stream.
#[derive(Clone, Debug, Default)]
pub struct SessionAggregate {
    session: SessionState,
}

impl SessionAggregate {
    /// What the open incarnation's run is handed now: the clears owed and what
    /// the session holds unhanded, once it has seen that run enqueued
    /// ([`wake::handed_over`]); never to a run that does not exist yet.
    fn handed_now(&self) -> Option<crate::HandedOver> {
        self.session
            .open_incarnation
            .and_then(|run| wake::handed_over(&self.session, run))
    }

    /// The aggregate holding `session`, as its fold left it: what a read model that kept the
    /// state restores a session from, to go on folding its stream.
    pub fn from_state(session: SessionState) -> SessionAggregate {
        SessionAggregate { session }
    }

    /// The folded session.
    pub fn state(&self) -> &SessionState {
        &self.session
    }
}

/// `event`, folded into the session at its page's `recorded_at`
/// ([`crate::apply`]).
fn fold(session: &mut SessionState, event: SessionEvent, page: &PageContext) {
    let recorded_at = page.meta.and_then(|meta| meta.recorded_at);
    crate::apply(session, &event, recorded_at.unwrap_or_default());
}

/// A part of a repurpose refused: the refusal the part has alone.
fn repurpose_refused(rejection: SessionRejection) -> Failed<RepurposeChildRefuses> {
    refuse!(
        SessionRejection,
        rejection,
        [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, NotOwner{requester} => NotOwner, DeliveryUnsupported{delivery, engine, takes} => DeliveryUnsupported, NotWakeable{harp} => SessionNotWakeable]
    )
}

impl SessionAggregate {
    /// Create the session in the stream the caller addressed: refused on a
    /// stream with history, recorded at `ctx.recorded_at()`.
    fn decide_mint_session(
        &self,
        cmd: MintSession,
        ctx: &Context,
    ) -> Result<(SessionMinted, IncarnationOwed), Failed<MintSessionRefuses>> {
        let _ = ctx;
        let taken = !self.session.harp.is_empty();
        let minted = session_minted(&self.session, taken, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [SessionExists{harp} => SessionExists, HarpInvalid{harp, reason} => HarpInvalid]
            )
        })?;
        // Owner ruling 2026-11-04 (S5 review Q1 (b)): a new session owes its
        // first incarnation in the same decision.
        Ok((minted, lifeline::first_owed(&cmd.runtime)))
    }
    /// Bind the engine's session and transcript: a FACT (owner ruling
    /// 2026-11-04, S5 review item 8), so it is never refused; records nothing
    /// when it changes nothing, or when the stream holds no live session.
    fn decide_bind_engine_session(
        &self,
        fact: BindEngineSession,
        ctx: &Context,
    ) -> Result<Option<EngineSessionBound>, Bug> {
        let _ = ctx;
        record(engine_bound(&self.session, &fact).ok().flatten())
    }
    /// Mark or unmark the transcript kept; `None` when it changes nothing.
    fn decide_set_kept(
        &self,
        cmd: SetKept,
        ctx: &Context,
    ) -> Result<Option<KeptChanged>, Failed<NoSession>> {
        let _ = ctx;
        kept_changed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession]
            )
        })
    }
    /// Set the session's title (S55); `None` when it is the one held.
    fn decide_set_session_title(
        &self,
        cmd: SetSessionTitle,
        ctx: &Context,
    ) -> Result<Option<TitleSet>, Failed<SetSessionTitleRefuses>> {
        let _ = ctx;
        title_set(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, NotOwner{requester} => NotOwner]
            )
        })
    }
    /// Offer a generated title; `None` when a title was ever recorded or the
    /// suggestion is unusable.
    fn decide_suggest_title(
        &self,
        cmd: SuggestTitle,
        ctx: &Context,
    ) -> Result<Option<TitleSet>, Failed<NoSession>> {
        let _ = ctx;
        title_suggested(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession]
            )
        })
    }
    /// Ask for the title to be generated again; `None` when that request
    /// already stands.
    fn decide_request_retitle(
        &self,
        cmd: RequestRetitle,
        ctx: &Context,
    ) -> Result<Option<RetitleRequested>, Failed<RequestRetitleRefuses>> {
        let _ = ctx;
        retitle_requested(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, NotOwner{requester} => NotOwner]
            )
        })
    }
    /// A fact of this session names a session that was minted: nothing records on a stream before
    /// its mint, so such a fact is impossible, and is a `Bug` (logged and dead-lettered), never a
    /// silent nothing.
    /// The outbox facts are not decided through here: a spool can hold a notice for a session the
    /// daemon has no record of (never minted, or destroyed), and the flush says it set aside.
    fn minted(&self, fact: &'static str) -> Result<(), Bug> {
        live(&self.session)
            .map(|_| ())
            .map_err(|_| Bug::new(coded_diagnostic::code!("fact-on-no-session")).arg("fact", fact))
    }
    /// A fact of this session names an incarnation it owed: a run exists only for an
    /// incarnation the session owed, so one it never owed is impossible, and is a `Bug`. An
    /// incarnation already ended, or ended and followed by another, is a late fact the decision
    /// records nothing of.
    fn owed_incarnation(&self, fact: &'static str, incarnation: u32) -> Result<(), Bug> {
        if incarnation > self.session.incarnation {
            return Err(Bug::new(coded_diagnostic::code!("incarnation-never-owed"))
                .arg("fact", fact)
                .arg("incarnation", incarnation));
        }
        Ok(())
    }
    /// A titler could not be hosted or answered (a fact): held once for the
    /// attempt, so the session is not owed that title again. A failure of an
    /// attempt that is not the next one (a resend, a raced earlier one) is a
    /// duplicate and records nothing.
    fn decide_record_title_failed(
        &self,
        fact: RecordTitleFailed,
        ctx: &Context,
    ) -> Result<Option<TitleFailed>, Bug> {
        self.minted("RecordTitleFailed")?;
        let _ = ctx;
        record(title_failed(&self.session, &fact))
    }
    /// Close the session: terminal (K1); nothing on one already closed. A
    /// close the owner asks of a child not yet minted is recorded as an
    /// intent, which the mint records as its close.
    fn decide_close_session(
        &self,
        cmd: CloseSession,
        ctx: &Context,
    ) -> Result<CloseSessionEmits<Self>, Failed<CloseSessionRefuses>> {
        let _ = ctx;
        let closing = daemon::closed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, NotOwner{requester} => NotOwner, SessionKept{harp} => SessionKept]
            )
        })?;
        Ok(match closing {
            Some(daemon::Closing::Closed(closed)) => CloseSessionEmits::from(closed),
            Some(daemon::Closing::Intended(intended)) => CloseSessionEmits::from(intended),
            None => CloseSessionEmits::none(),
        })
    }
    /// Send the session a message (D12); a wake to a session with no run
    /// open owes the next incarnation in the same decision (M2). The message
    /// is the run's to take only once the session has seen that run enqueued;
    /// until then it is held unhanded.
    fn decide_send_message(
        &self,
        cmd: SendMessage,
        ctx: &Context,
    ) -> Result<SendMessageEmits<Self>, Failed<SendMessageRefuses>> {
        let _ = ctx;
        let sent = daemon::message_sent(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, NotOwner{requester} => NotOwner, DeliveryUnsupported{delivery, engine, takes} => DeliveryUnsupported, NotWakeable{harp} => SessionNotWakeable]
            )
        })?;
        let Some((sent, owed)) = sent else {
            return Ok(SendMessageEmits::none());
        };
        let emit = SendMessageEmits::from(sent);
        // The message waits unhanded for a run that is not enqueued yet; the
        // run's enqueue hands it ([`Self::decide_record_run_enqueued`]).
        Ok(match owed {
            Some(owed) => {
                emit.then(move |_: &Self, _: &Context| Ok::<_, Failed<SendMessageRefuses>>(owed))
            }
            None => emit,
        })
    }
    /// Remove the session (O2): judged on its evidence, then intended under
    /// the request id, its steps listed ([`crate::RemovalStep`]).
    fn decide_remove_session(
        &self,
        cmd: RemoveSession,
        ctx: &Context,
    ) -> Result<Option<SessionRemovalIntended>, Failed<RemoveSessionRefuses>> {
        crate::removal::decide(&self.session, cmd, ctx).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [
                    NoSession => NoSession,
                    SessionLive{harp, reason} => SessionLive,
                    SessionKept{harp} => SessionKept,
                    WithinRetention{harp, detail} => WithinRetention,
                    KeepsSession{harp, spared, skipped} => KeepsSession,
                    SessionLockHeld{harp, lock} => SessionLockHeld,
                ]
            )
        })
    }
    /// A removal's next step done: recorded for the open removal at that
    /// step, nothing otherwise: a redelivery (the removal already closed or
    /// past that step) or a step out of order is a duplicate.
    fn decide_record_removal_step_done(
        &self,
        fact: RecordRemovalStepDone,
        ctx: &Context,
    ) -> Result<RecordRemovalStepDoneEmits, Bug> {
        self.minted("RecordRemovalStepDone")?;
        let _ = ctx;
        Ok(crate::removal::step_done(&self.session, fact)
            .map_or_else(RecordRemovalStepDoneEmits::none, Into::into))
    }
    /// Ask the session to clear its conversation (M1).
    fn decide_clear_child(
        &self,
        cmd: ClearChild,
        ctx: &Context,
    ) -> Result<ClearChildEmits<Self>, Failed<ClearChildRefuses>> {
        let _ = ctx;
        let requested = daemon::clear_requested(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, NotOwner{requester} => NotOwner]
            )
        })?;
        // A runner-hosted engine's clear is queued on its run by a policy.
        Ok(
            ClearChildEmits::from(requested).then(|me: &Self, _: &Context| {
                Ok::<_, Failed<ClearChildRefuses>>(
                    me.handed_now()
                        .map_or_else(ClearChildEmits::none, Into::into),
                )
            }),
        )
    }
    /// Turn the session to a new task in one decision (G6): its clear, its
    /// title and its task, each judged as it would be alone, the whole refused
    /// if any part is (nothing is written), and each part decided on the state
    /// the part before it left: the task goes behind the clear.
    fn decide_repurpose_child(
        &self,
        cmd: RepurposeChild,
        ctx: &Context,
    ) -> Result<RepurposeChildEmits<Self>, Failed<RepurposeChildRefuses>> {
        let _ = ctx;
        let clear = ClearChild {
            clear_id: cmd.clear_id,
            requester: cmd.requester.clone(),
        };
        let title = SetSessionTitle {
            title: cmd.title,
            requester: cmd.requester.clone(),
        };
        let send = SendMessage {
            message_id: cmd.message_id,
            delivery: Delivery::Wake,
            text: cmd.text,
            requester: cmd.requester,
            in_reply_to: None,
            record_unwakeable: false,
            sender_turn: None,
            notice_of: None,
        };
        // Every part is judged now, on the state as it is, so a refusal of the
        // later ones comes before anything is recorded; the parts are decided
        // again on the state each leaves.
        let requested =
            daemon::clear_requested(&self.session, &clear).map_err(repurpose_refused)?;
        title_set(&self.session, &title).map_err(repurpose_refused)?;
        daemon::message_sent(&self.session, &send).map_err(repurpose_refused)?;
        Ok(RepurposeChildEmits::from(requested)
            .then(|me: &Self, _: &Context| {
                Ok::<_, Failed<RepurposeChildRefuses>>(
                    me.handed_now()
                        .map_or_else(RepurposeChildEmits::none, Into::into),
                )
            })
            .then(move |me: &Self, _: &Context| {
                let titled = title_set(&me.session, &title).map_err(repurpose_refused)?;
                Ok::<_, Failed<RepurposeChildRefuses>>(
                    titled.map_or_else(RepurposeChildEmits::none, Into::into),
                )
            })
            .then(move |me: &Self, _: &Context| {
                let sent = daemon::message_sent(&me.session, &send).map_err(repurpose_refused)?;
                Ok::<_, Failed<RepurposeChildRefuses>>(match sent {
                    None => RepurposeChildEmits::none(),
                    Some((sent, None)) => RepurposeChildEmits::from(sent),
                    Some((sent, Some(owed))) => RepurposeChildEmits::from(sent).and(owed),
                })
            }))
    }
    /// Launch a child of this session, its owner (K2).
    fn decide_launch_child(
        &self,
        cmd: LaunchChild,
        ctx: &Context,
    ) -> Result<ChildAdmitted, Failed<LaunchChildRefuses>> {
        let me = ctx
            .root()
            .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
            .map(|id| id.hyphenated().to_string())
            .unwrap_or_default();
        daemon::child_launched(&self.session, &me, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, OwnerClosed{harp} => OwnerIsClosed, NoOpenIncarnation{harp} => NoOpenIncarnation, DelegationLimit{limit, open} => DelegationLimit, UntrustedTarget{root} => UntrustedTarget, NotOwner{requester} => NotOwner, ChildTargetMissing{field} => ChildTargetMissing, IsolationAxisInvalid{axis, value} => IsolationAxisInvalid, LessContainedChild{owner, child} => LessContainedChild, ChildOutputUnplaced{harp} => ChildOutputUnplaced]
            )
        })
    }
    /// Mint the child its owner admitted, on the admission's whole evidence
    /// and sealed launch in `cmd` and the stream's own state, and record its
    /// launch. A resend records nothing;
    /// the owner's close of the child before this records the close after the
    /// mint, with no incarnation owed.
    fn decide_mint_child(
        &self,
        cmd: MintChild,
        ctx: &Context,
    ) -> Result<MintChildEmits<Self>, Failed<MintChildRefuses>> {
        let _ = ctx;
        let refused = |rejection: SessionRejection| {
            refuse!(
                SessionRejection,
                rejection,
                [SessionExists{harp} => SessionExists, HarpInvalid{harp, reason} => HarpInvalid, ChildTargetMissing{field} => ChildTargetMissing]
            )
        };
        let (mint, launch, first_task, closed) =
            match daemon::child_minted(&self.session, &cmd).map_err(refused)? {
                daemon::Minted::Again => return Ok(MintChildEmits::none()),
                daemon::Minted::New {
                    mint,
                    launch,
                    first_task,
                    closed,
                } => (mint, launch, first_task, closed),
            };
        let minted = session_minted(&self.session, false, &mint).map_err(refused)?;
        let launched = AgentLaunched {
            launch: Some(*launch),
            first_task,
        };
        Ok(match closed {
            Some(closed) => MintChildEmits::from(minted).and(launched).and(*closed),
            None => MintChildEmits::from(minted)
                .and(launched)
                .and(lifeline::first_owed(&mint.runtime)),
        })
    }
    /// Resume the session (owner ruling 115): owe its next incarnation.
    fn decide_resume_session(
        &self,
        cmd: ResumeSession,
        ctx: &Context,
    ) -> Result<ResumeSessionEmits<Self>, Failed<ResumeSessionRefuses>> {
        let _ = ctx;
        let (reopened, owed) = lifeline::resumed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [SessionUnknown{harp} => SessionUnknown, SessionDestroyed{harp} => SessionIsDestroyed, SessionRunning{harp} => SessionRunning, NoNativeSession{harp} => NoNativeSession, EngineMismatch{harp, engine, asked} => EngineMismatch, WorkspaceMismatch{harp, workspace, asked} => WorkspaceMismatch]
            )
        })?;
        Ok(match reopened {
            Some(reopened) => ResumeSessionEmits::from(reopened)
                .then(move |_: &Self, _: &Context| Ok::<_, Failed<ResumeSessionRefuses>>(owed)),
            None => ResumeSessionEmits::from(owed),
        })
    }
    /// Re-host a lost child (T19, s4-Q9): owe its next incarnation.
    fn decide_rehost_session(
        &self,
        cmd: RehostSession,
        ctx: &Context,
    ) -> Result<RehostSessionEmits<Self>, Failed<RehostSessionRefuses>> {
        let _ = ctx;
        let rehosted = lifeline::rehosted(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, SessionRunning{harp} => SessionRunning, NoNativeSession{harp} => NoNativeSession]
            )
        })?;
        Ok(match rehosted {
            lifeline::Rehosted::Owed(owed) => RehostSessionEmits::from(owed),
            lifeline::Rehosted::GivenUp(given_up) => RehostSessionEmits::from(given_up),
            lifeline::Rehosted::AlreadyGivenUp => RehostSessionEmits::none(),
        })
    }
    /// Restart the session's engine with resume (step 10e Stage 2a): owe a
    /// restart of its open incarnation, once.
    fn decide_request_restart(
        &self,
        cmd: RequestRestart,
        ctx: &Context,
    ) -> Result<Option<RestartOwed>, Failed<RequestRestartRefuses>> {
        let _ = ctx;
        lifeline::restart_requested(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, NoRunToRestart{harp} => NoRunToRestart, NoNativeSession{harp} => NoNativeSession]
            )
        })
    }
    /// The owner's child ended; nothing for a child it does not hold.
    fn decide_end_child(
        &self,
        cmd: EndChild,
        ctx: &Context,
    ) -> Result<Option<ChildReleased>, Failed<NoSession>> {
        let _ = ctx;
        daemon::child_ended(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession]
            )
        })
    }
    /// The owner forgets its child, before the child's purge (M3).
    fn decide_forget_child(
        &self,
        cmd: ForgetChild,
        ctx: &Context,
    ) -> Result<Option<ChildReleased>, Failed<NoSession>> {
        let _ = ctx;
        daemon::child_forgotten(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession]
            )
        })
    }
    /// The launch policy could not mint the child (a fact, K2's
    /// compensation). A child the owner no longer holds (its compensation
    /// already recorded) is a duplicate and records nothing.
    fn decide_record_child_launch_failed(
        &self,
        fact: RecordChildLaunchFailed,
        ctx: &Context,
    ) -> Result<Option<ChildReleased>, Bug> {
        self.minted("RecordChildLaunchFailed")?;
        let _ = ctx;
        record(daemon::launch_failed(&self.session, &fact))
    }
    /// A run's end, told by the run application (a fact). An incarnation that is
    /// not the open one (it already ended, or a later one is open) is a
    /// duplicate and records nothing.
    fn decide_record_incarnation_ended(
        &self,
        fact: RecordIncarnationEnded,
        ctx: &Context,
    ) -> Result<RecordIncarnationEndedEmits, Bug> {
        self.minted("RecordIncarnationEnded")?;
        self.owed_incarnation("RecordIncarnationEnded", fact.incarnation)?;
        let _ = ctx;
        lifeline::ended(&self.session, &fact)
    }
    /// An owed lease's alarm fired: the end of the incarnation, orphaned,
    /// unless its run was seen enqueued, which only the run's own end ends
    /// ([`lifeline::lapsed`]).
    fn decide_lapse_owed_lease(
        &self,
        cmd: LapseOwedLease,
        ctx: &Context,
    ) -> Result<LapseOwedLeaseEmits<Self>, Failed<OwedLeaseRunEnqueued>> {
        let _ = ctx;
        let lapsed = lifeline::lapsed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [OwedLeaseRunEnqueued{harp, incarnation} => OwedLeaseRunEnqueued]
            )
        })?;
        Ok(match lapsed {
            Some(end) => {
                let mut events = LapseOwedLeaseEmits::from(end.ended);
                if let Some(owed) = end.owed {
                    events = events.and(owed);
                }
                events
            }
            None => LapseOwedLeaseEmits::none(),
        })
    }
    /// RecordOutboxMoved: a FACT (a flusher took a held batch, or a flush
    /// settled), so never refused; recorded on a live session, nothing on a
    /// stream with none.
    fn decide_record_outbox_moved(
        &self,
        fact: RecordOutboxMoved,
        ctx: &Context,
    ) -> Result<Option<OutboxMoved>, Bug> {
        let _ = ctx;
        record(crate::outbox::moved(&self.session, fact))
    }
    /// RecordOutboxNoticeSaid: a FACT (the agent was handed the line that its
    /// outbox is clear), so never refused; recorded on a live session,
    /// nothing on a stream with none.
    fn decide_record_outbox_notice_said(
        &self,
        fact: RecordOutboxNoticeSaid,
        ctx: &Context,
    ) -> Result<Option<OutboxNoticeSaid>, Bug> {
        let _ = ctx;
        record(crate::outbox::notice_said(&self.session, fact))
    }
    /// RecordConversationCleared: a FACT (the engine started a new
    /// conversation), so never refused; recorded as its event on a live
    /// session, nothing on a stream with none.
    /// RecordContextRedelivered (step 10c U13): the re-assembled context a
    /// live session's engine was handed, by size and digest; nothing on a
    /// stream with no session.
    fn decide_record_context_redelivered(
        &self,
        fact: RecordContextRedelivered,
        ctx: &Context,
    ) -> Result<Option<ContextRedelivered>, Bug> {
        self.minted("RecordContextRedelivered")?;
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ContextRedelivered {
            bundles: fact.bundles,
            cause: fact.cause,
            size: fact.size,
            sha256: fact.sha256,
            carried_by: fact.carried_by,
            files: fact.files,
        }))
    }
    /// A run refused the turn a pending message was queued as. A turn is queued only for a
    /// message the session was sent, so a refusal of any other is impossible, and is a `Bug`; one
    /// of a message the session already holds for its next run is a duplicate and records
    /// nothing.
    fn decide_record_turn_refused(
        &self,
        fact: RecordTurnRefused,
        ctx: &Context,
    ) -> Result<Option<HandRefused>, Bug> {
        self.minted("RecordTurnRefused")?;
        if !self.session.sent_messages.contains(&fact.message_id) {
            return Err(Bug::new(coded_diagnostic::code!("message-never-sent"))
                .arg("fact", "RecordTurnRefused")
                .arg("message_id", fact.message_id));
        }
        let _ = ctx;
        record(wake::turn_refused(&self.session, &fact))
    }
    /// The run of an incarnation was enqueued: the first moment it can take a
    /// turn. The session records it seen and hands that run what it holds, a
    /// clear owed first; nothing for an incarnation that is not the open one,
    /// or whose enqueue it already saw. A restart owed holds the messages for
    /// the restart's run.
    fn decide_record_run_enqueued(
        &self,
        fact: RecordRunEnqueued,
        ctx: &Context,
    ) -> Result<RecordRunEnqueuedEmits, Bug> {
        self.minted("RecordRunEnqueued")?;
        self.owed_incarnation("RecordRunEnqueued", fact.incarnation)?;
        let Some(seen) = wake::run_enqueued_seen(&self.session, &fact) else {
            return Ok(RecordRunEnqueuedEmits::none());
        };
        let mut after = self.clone();
        crate::apply(&mut after.session, &seen.clone().into(), ctx.recorded_at());
        let owed = after
            .handed_now()
            .map_or_else(RecordRunEnqueuedEmits::none, Into::into);
        Ok(RecordRunEnqueuedEmits::from(seen).and(owed))
    }
    /// The run refused to queue a clear: recorded, the next hand-over hands it
    /// again; recorded on a live session only.
    fn decide_record_clear_refused(
        &self,
        fact: RecordClearRefused,
        ctx: &Context,
    ) -> Result<Option<HandRefused>, Bug> {
        self.minted("RecordClearRefused")?;
        let _ = ctx;
        record(live(&self.session).ok().map(|_| HandRefused {
            refused: crate::HandRefusedRefused::ClearId(fact.clear_id),
        }))
    }
    /// RecordContentChanged: a library change told by content id, with the
    /// run's loadout as evidence; the session records what the ids owe it.
    /// Nothing on a stream with no live session, or with no loadout on the
    /// evidence.
    fn decide_record_content_changed(
        &self,
        fact: RecordContentChanged,
        ctx: &Context,
    ) -> Result<Option<ContentOwed>, Bug> {
        self.minted("RecordContentChanged")?;
        let _ = ctx;
        record(
            live(&self.session)
                .ok()
                .and_then(|_| crate::content::owed_by_content(&fact)),
        )
    }
    /// RecordClearHanded: a FACT (the daemon is about to hand a clear to the
    /// engine), so never refused; recorded on a live session, nothing on a
    /// stream with none.
    fn decide_record_clear_handed(
        &self,
        fact: RecordClearHanded,
        ctx: &Context,
    ) -> Result<RecordClearHandedEmits, Bug> {
        self.minted("RecordClearHanded")?;
        let handed = live(&self.session).ok().map(|_| ClearHanded {
            clear_id: fact.clear_id,
        });
        let Some(handed) = handed else {
            return Ok(RecordClearHandedEmits::none());
        };
        // The messages held behind the clear are handed once it is: judged on the session as
        // it stands after the clear is folded (a clear owed holds the messages back).
        let mut after = self.clone();
        crate::apply(
            &mut after.session,
            &handed.clone().into(),
            ctx.recorded_at(),
        );
        let pending = after
            .handed_now()
            .map_or_else(RecordClearHandedEmits::none, Into::into);
        Ok(RecordClearHandedEmits::from(handed).and(pending))
    }
    // Equivalent: a clear handed is the read side's, as a clear asked is;
    // `crate::apply` changes no state for it.
    #[cfg_attr(test, mutants::skip)]
    /// RecordOneShotHanded: a FACT (the daemon is about to launch a titler),
    /// so never refused; recorded on a live session, nothing on a stream
    /// with none.
    fn decide_record_one_shot_handed(
        &self,
        fact: RecordOneShotHanded,
        ctx: &Context,
    ) -> Result<Option<OneShotHanded>, Bug> {
        self.minted("RecordOneShotHanded")?;
        let _ = ctx;
        record(live(&self.session).ok().map(|_| OneShotHanded {
            retitle: fact.retitle,
            attempt: fact.attempt,
        }))
    }
}

impl crate::domain::Session for SessionAggregate {
    fn mint_session(
        &self,
        cmd: &MintSession,
        ctx: &Context,
    ) -> Result<MintSessionEmits<Self>, Failed<MintSessionRefuses>> {
        self.decide_mint_session(cmd.clone(), ctx)
            .map(|(a, b)| MintSessionEmits::from(a).and(b))
    }

    fn bind_engine_session(
        &self,
        fact: &BindEngineSession,
        ctx: &Context,
    ) -> Result<BindEngineSessionEmits, Bug> {
        self.decide_bind_engine_session(fact.clone(), ctx)
            .map(|event| event.map_or_else(BindEngineSessionEmits::none, Into::into))
    }

    fn set_kept(
        &self,
        cmd: &SetKept,
        ctx: &Context,
    ) -> Result<SetKeptEmits<Self>, Failed<NoSession>> {
        self.decide_set_kept(cmd.clone(), ctx)
            .map(|event| event.map_or_else(SetKeptEmits::none, Into::into))
    }

    fn set_session_title(
        &self,
        cmd: &SetSessionTitle,
        ctx: &Context,
    ) -> Result<SetSessionTitleEmits<Self>, Failed<SetSessionTitleRefuses>> {
        self.decide_set_session_title(cmd.clone(), ctx)
            .map(|event| event.map_or_else(SetSessionTitleEmits::none, Into::into))
    }

    fn suggest_title(
        &self,
        cmd: &SuggestTitle,
        ctx: &Context,
    ) -> Result<SuggestTitleEmits<Self>, Failed<NoSession>> {
        self.decide_suggest_title(cmd.clone(), ctx)
            .map(|event| event.map_or_else(SuggestTitleEmits::none, Into::into))
    }

    fn request_retitle(
        &self,
        cmd: &RequestRetitle,
        ctx: &Context,
    ) -> Result<RequestRetitleEmits<Self>, Failed<RequestRetitleRefuses>> {
        self.decide_request_retitle(cmd.clone(), ctx)
            .map(|event| event.map_or_else(RequestRetitleEmits::none, Into::into))
    }

    fn apply_retitle_requested(state: &mut Self, event: &RetitleRequested, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn record_title_failed(
        &self,
        fact: &RecordTitleFailed,
        ctx: &Context,
    ) -> Result<RecordTitleFailedEmits, Bug> {
        self.decide_record_title_failed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTitleFailedEmits::none, Into::into))
    }

    fn apply_title_failed(state: &mut Self, event: &TitleFailed, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn close_session(
        &self,
        cmd: &CloseSession,
        ctx: &Context,
    ) -> Result<CloseSessionEmits<Self>, Failed<CloseSessionRefuses>> {
        self.decide_close_session(cmd.clone(), ctx)
    }

    fn send_message(
        &self,
        cmd: &SendMessage,
        ctx: &Context,
    ) -> Result<SendMessageEmits<Self>, Failed<SendMessageRefuses>> {
        self.decide_send_message(cmd.clone(), ctx)
    }

    fn remove_session(
        &self,
        cmd: &RemoveSession,
        ctx: &Context,
    ) -> Result<RemoveSessionEmits<Self>, Failed<RemoveSessionRefuses>> {
        self.decide_remove_session(cmd.clone(), ctx)
            .map(|event| event.map_or_else(RemoveSessionEmits::none, Into::into))
    }

    fn record_removal_step_done(
        &self,
        fact: &RecordRemovalStepDone,
        ctx: &Context,
    ) -> Result<RecordRemovalStepDoneEmits, Bug> {
        self.decide_record_removal_step_done(fact.clone(), ctx)
    }

    fn apply_session_removal_intended(
        state: &mut Self,
        event: &SessionRemovalIntended,
        page: &PageContext<'_>,
    ) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_removal_step_done(state: &mut Self, event: &RemovalStepDone, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn clear_child(
        &self,
        cmd: &ClearChild,
        ctx: &Context,
    ) -> Result<ClearChildEmits<Self>, Failed<ClearChildRefuses>> {
        self.decide_clear_child(cmd.clone(), ctx)
    }

    fn repurpose_child(
        &self,
        cmd: &RepurposeChild,
        ctx: &Context,
    ) -> Result<RepurposeChildEmits<Self>, Failed<RepurposeChildRefuses>> {
        self.decide_repurpose_child(cmd.clone(), ctx)
    }

    fn launch_child(
        &self,
        cmd: &LaunchChild,
        ctx: &Context,
    ) -> Result<LaunchChildEmits<Self>, Failed<LaunchChildRefuses>> {
        self.decide_launch_child(cmd.clone(), ctx).map(Into::into)
    }

    fn mint_child(
        &self,
        cmd: &MintChild,
        ctx: &Context,
    ) -> Result<MintChildEmits<Self>, Failed<MintChildRefuses>> {
        self.decide_mint_child(cmd.clone(), ctx)
    }

    fn resume_session(
        &self,
        cmd: &ResumeSession,
        ctx: &Context,
    ) -> Result<ResumeSessionEmits<Self>, Failed<ResumeSessionRefuses>> {
        self.decide_resume_session(cmd.clone(), ctx)
    }

    fn rehost_session(
        &self,
        cmd: &RehostSession,
        ctx: &Context,
    ) -> Result<RehostSessionEmits<Self>, Failed<RehostSessionRefuses>> {
        self.decide_rehost_session(cmd.clone(), ctx)
    }

    fn request_restart(
        &self,
        cmd: &RequestRestart,
        ctx: &Context,
    ) -> Result<RequestRestartEmits<Self>, Failed<RequestRestartRefuses>> {
        self.decide_request_restart(cmd.clone(), ctx)
            .map(|event| event.map_or_else(RequestRestartEmits::none, Into::into))
    }

    fn end_child(
        &self,
        cmd: &EndChild,
        ctx: &Context,
    ) -> Result<EndChildEmits<Self>, Failed<NoSession>> {
        self.decide_end_child(cmd.clone(), ctx)
            .map(|event| event.map_or_else(EndChildEmits::none, Into::into))
    }

    fn forget_child(
        &self,
        cmd: &ForgetChild,
        ctx: &Context,
    ) -> Result<ForgetChildEmits<Self>, Failed<NoSession>> {
        self.decide_forget_child(cmd.clone(), ctx)
            .map(|event| event.map_or_else(ForgetChildEmits::none, Into::into))
    }

    fn record_child_launch_failed(
        &self,
        fact: &RecordChildLaunchFailed,
        ctx: &Context,
    ) -> Result<RecordChildLaunchFailedEmits, Bug> {
        self.decide_record_child_launch_failed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordChildLaunchFailedEmits::none, Into::into))
    }

    fn record_incarnation_ended(
        &self,
        fact: &RecordIncarnationEnded,
        ctx: &Context,
    ) -> Result<RecordIncarnationEndedEmits, Bug> {
        self.decide_record_incarnation_ended(fact.clone(), ctx)
    }

    fn lapse_owed_lease(
        &self,
        cmd: &LapseOwedLease,
        ctx: &Context,
    ) -> Result<LapseOwedLeaseEmits<Self>, Failed<OwedLeaseRunEnqueued>> {
        self.decide_lapse_owed_lease(cmd.clone(), ctx)
    }

    fn record_outbox_moved(
        &self,
        fact: &RecordOutboxMoved,
        ctx: &Context,
    ) -> Result<RecordOutboxMovedEmits, Bug> {
        self.decide_record_outbox_moved(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordOutboxMovedEmits::none, Into::into))
    }

    fn record_outbox_notice_said(
        &self,
        fact: &RecordOutboxNoticeSaid,
        ctx: &Context,
    ) -> Result<RecordOutboxNoticeSaidEmits, Bug> {
        self.decide_record_outbox_notice_said(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordOutboxNoticeSaidEmits::none, Into::into))
    }

    fn apply_outbox_notice_said(
        state: &mut Self,
        event: &OutboxNoticeSaid,
        page: &PageContext<'_>,
    ) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_outbox_moved(state: &mut Self, event: &OutboxMoved, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn record_context_redelivered(
        &self,
        fact: &RecordContextRedelivered,
        ctx: &Context,
    ) -> Result<RecordContextRedeliveredEmits, Bug> {
        self.decide_record_context_redelivered(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordContextRedeliveredEmits::none, Into::into))
    }

    fn record_turn_refused(
        &self,
        fact: &RecordTurnRefused,
        ctx: &Context,
    ) -> Result<RecordTurnRefusedEmits, Bug> {
        self.decide_record_turn_refused(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTurnRefusedEmits::none, Into::into))
    }

    fn apply_hand_refused(state: &mut Self, event: &HandRefused, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn record_run_enqueued(
        &self,
        fact: &RecordRunEnqueued,
        ctx: &Context,
    ) -> Result<RecordRunEnqueuedEmits, Bug> {
        self.decide_record_run_enqueued(fact.clone(), ctx)
    }

    fn apply_run_enqueued_seen(state: &mut Self, event: &RunEnqueuedSeen, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn record_clear_refused(
        &self,
        fact: &RecordClearRefused,
        ctx: &Context,
    ) -> Result<RecordClearRefusedEmits, Bug> {
        self.decide_record_clear_refused(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordClearRefusedEmits::none, Into::into))
    }

    fn apply_handed_over(state: &mut Self, event: &HandedOver, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn record_content_changed(
        &self,
        fact: &RecordContentChanged,
        ctx: &Context,
    ) -> Result<RecordContentChangedEmits, Bug> {
        self.decide_record_content_changed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordContentChangedEmits::none, Into::into))
    }

    fn apply_content_owed(state: &mut Self, event: &ContentOwed, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_session_reopened(state: &mut Self, event: &SessionReopened, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_context_redelivered(
        state: &mut Self,
        event: &ContextRedelivered,
        page: &PageContext<'_>,
    ) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_session_minted(state: &mut Self, event: &SessionMinted, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_engine_session_bound(
        state: &mut Self,
        event: &EngineSessionBound,
        page: &PageContext<'_>,
    ) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_kept_changed(state: &mut Self, event: &KeptChanged, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_title_set(state: &mut Self, event: &TitleSet, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_incarnation_owed(state: &mut Self, event: &IncarnationOwed, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_rehost_given_up(state: &mut Self, event: &RehostGivenUp, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_restart_owed(state: &mut Self, event: &RestartOwed, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_incarnation_ended(state: &mut Self, event: &IncarnationEnded, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_session_closed(state: &mut Self, event: &SessionClosed, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_message_sent(state: &mut Self, event: &MessageSent, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_clear_requested(state: &mut Self, event: &ClearRequested, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn record_clear_handed(
        &self,
        fact: &RecordClearHanded,
        ctx: &Context,
    ) -> Result<RecordClearHandedEmits, Bug> {
        self.decide_record_clear_handed(fact.clone(), ctx)
    }

    fn record_one_shot_handed(
        &self,
        fact: &RecordOneShotHanded,
        ctx: &Context,
    ) -> Result<RecordOneShotHandedEmits, Bug> {
        self.decide_record_one_shot_handed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordOneShotHandedEmits::none, Into::into))
    }

    // Equivalent: a launch handed is the read side's; `crate::apply` changes
    // no state for it.
    #[cfg_attr(test, mutants::skip)]
    fn apply_one_shot_handed(state: &mut Self, event: &OneShotHanded, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_clear_handed(state: &mut Self, event: &ClearHanded, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_child_admitted(state: &mut Self, event: &ChildAdmitted, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_agent_launched(state: &mut Self, event: &AgentLaunched, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_child_released(state: &mut Self, event: &ChildReleased, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_close_intended(state: &mut Self, event: &CloseIntended, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    /// Snapshots the folded state as its anchor, through the state's wire form:
    /// a state its anchor cannot hold (a required field not yet recorded) offers
    /// none, and the stream is replayed whole.
    fn snapshot(&self) -> Option<crate::state_layer::SessionState> {
        <crate::state_layer::SessionState as DomainMessage>::from_wire(self.session.clone().into())
            .ok()
    }

    fn restore(&mut self, anchor: crate::state_layer::SessionState) -> Result<(), Report> {
        self.session =
            SessionState::try_from(anchor.to_wire()).map_err(|error| Report::of(&error))?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
pub(crate) mod tests;
