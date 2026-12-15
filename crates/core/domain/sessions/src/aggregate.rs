//! The session aggregate on angzarr-embedded's markup: thin handlers over
//! the rules in `lib.rs`.
//!
//! - the instance holds the folded [`SessionState`], read by
//!   [`SessionAggregate::state`];
//! - one `#[handles_cmd]` per command, the folded state saying
//!   whether the stream has history and `ctx.recorded_at()` the instant its
//!   events are recorded at: no clock;
//! - a bind, a keep, a rename, an adopt return `Option`: a change that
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
    /// What the open incarnation is handed now, after the decision that owed
    /// it was applied: what the session holds unhanded ([`wake::handed`]).
    fn clears_due_now(&self) -> Option<crate::ClearsDue> {
        self.session
            .open_incarnation
            .and_then(|run| wake::clears_due(&self.session, run))
    }

    /// What the open incarnation is handed now, after the decision that owed
    /// it was applied: what the session holds unhanded ([`wake::handed`]).
    fn handed_now(&self) -> Option<crate::PendingHanded> {
        self.session
            .open_incarnation
            .and_then(|run| wake::handed(&self.session, run))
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
    /// A titler could not be hosted or answered (a fact): held once for the
    /// attempt, so the session is not owed that title again.
    fn decide_record_title_failed(
        &self,
        fact: RecordTitleFailed,
        ctx: &Context,
    ) -> Result<Option<TitleFailed>, Bug> {
        let _ = ctx;
        record(title_failed(&self.session, &fact))
    }
    /// Adopt rotations the lineage lacks; `None` when it lacks none.
    fn decide_adopt_rotations(
        &self,
        cmd: AdoptRotations,
        ctx: &Context,
    ) -> Result<Option<SessionAdopted>, Failed<NoSession>> {
        let _ = ctx;
        adopted(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession]
            )
        })
    }
    /// Record when the last run ended.
    fn decide_record_end(
        &self,
        cmd: RecordEnd,
        ctx: &Context,
    ) -> Result<EndRecorded, Failed<NoSession>> {
        let _ = ctx;
        end_recorded(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession]
            )
        })
    }
    /// Close the session: terminal (K1); nothing on one already closed.
    fn decide_close_session(
        &self,
        cmd: CloseSession,
        ctx: &Context,
    ) -> Result<Option<SessionClosed>, Failed<CloseSessionRefuses>> {
        let _ = ctx;
        daemon::closed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, NotOwner{requester} => NotOwner, SessionKept{harp} => SessionKept]
            )
        })
    }
    /// Send the session a message (D12); a wake to a session with no run
    /// open owes the next incarnation in the same decision (M2).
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
        Ok(match owed {
            // A run owed in the same decision takes what the session holds.
            Some(owed) => emit
                .then(move |_: &Self, _: &Context| Ok::<_, Failed<SendMessageRefuses>>(owed))
                .then(|me: &Self, _: &Context| {
                    Ok::<_, Failed<SendMessageRefuses>>(
                        me.handed_now()
                            .map_or_else(SendMessageEmits::none, Into::into),
                    )
                }),
            None => emit,
        })
    }
    /// Issue the terminal wake (one outstanding at a time).
    fn decide_issue_wake(
        &self,
        cmd: IssueWake,
        ctx: &Context,
    ) -> Result<WakeIssued, Failed<IssueWakeRefuses>> {
        let _ = ctx;
        wake::wake_issued(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, WakeOutstanding{nonce} => WakeOutstanding]
            )
        })
    }
    /// Disarm the outstanding wake; nothing for any other.
    fn decide_disarm_wake(
        &self,
        cmd: DisarmWake,
        ctx: &Context,
    ) -> Result<Option<WakeDisarmed>, Failed<NoSession>> {
        let _ = ctx;
        wake::wake_disarmed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession]
            )
        })
    }
    /// The messages a primary's hook delivered, and the wake its prompt
    /// redeemed.
    fn decide_deliver_messages(
        &self,
        cmd: DeliverMessages,
        ctx: &Context,
    ) -> Result<DeliverMessagesEmits<Self>, Failed<NoSession>> {
        let _ = ctx;
        let (delivered, redeemed) = wake::delivered(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession]
            )
        })?;
        Ok(delivered
            .map_or_else(DeliverMessagesEmits::none, Into::into)
            .then(move |_: &Self, _: &Context| {
                Ok::<_, Failed<NoSession>>(
                    redeemed.map_or_else(DeliverMessagesEmits::none, Into::into),
                )
            }))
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
    /// step, nothing otherwise (a redelivery, a step out of order).
    fn decide_record_removal_step_done(
        &self,
        fact: RecordRemovalStepDone,
        ctx: &Context,
    ) -> Result<RecordRemovalStepDoneEmits, Bug> {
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
                    me.clears_due_now()
                        .map_or_else(ClearChildEmits::none, Into::into),
                )
            }),
        )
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
    /// Admit an internal child of this session: no open run, no count.
    fn decide_admit_internal_child(
        &self,
        cmd: AdmitInternalChild,
        ctx: &Context,
    ) -> Result<ChildAdmitted, Failed<AdmitInternalChildRefuses>> {
        let me = ctx
            .root()
            .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
            .map(|id| id.hyphenated().to_string())
            .unwrap_or_default();
        daemon::internal_admitted(&self.session, &me, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, OwnerClosed{harp} => OwnerIsClosed, NotOwner{requester} => NotOwner, ChildTargetMissing{field} => ChildTargetMissing]
            )
        })
    }
    /// Mint the child this stream holds the launch and admission of; records
    /// nothing on a stream that holds neither (a name's claim answered by a
    /// session that is no child's).
    fn decide_mint_child(
        &self,
        cmd: MintChild,
        ctx: &Context,
    ) -> Result<MintChildEmits<Self>, Failed<MintChildRefuses>> {
        let _ = (cmd, ctx);
        let Some(mint) = daemon::child_minted(&self.session) else {
            return Ok(MintChildEmits::none());
        };
        let taken = !self.session.harp.is_empty();
        let minted = session_minted(&self.session, taken, &mint).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [SessionExists{harp} => SessionExists, HarpInvalid{harp, reason} => HarpInvalid]
            )
        })?;
        Ok(MintChildEmits::from(minted).and(lifeline::first_owed(&mint.runtime)))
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
        let emit = match reopened {
            Some(reopened) => ResumeSessionEmits::from(reopened)
                .then(move |_: &Self, _: &Context| Ok::<_, Failed<ResumeSessionRefuses>>(owed)),
            None => ResumeSessionEmits::from(owed),
        };
        Ok(emit.then(|me: &Self, _: &Context| {
            Ok::<_, Failed<ResumeSessionRefuses>>(
                me.handed_now()
                    .map_or_else(ResumeSessionEmits::none, Into::into),
            )
        }))
    }
    /// Re-host a lost child (T19, s4-Q9): owe its next incarnation.
    fn decide_rehost_session(
        &self,
        cmd: RehostSession,
        ctx: &Context,
    ) -> Result<RehostSessionEmits<Self>, Failed<RehostSessionRefuses>> {
        let _ = ctx;
        let owed = lifeline::rehosted(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, SessionRunning{harp} => SessionRunning, NoNativeSession{harp} => NoNativeSession, RehostBudgetSpent{harp, limit, recent} => RehostBudgetSpent]
            )
        })?;
        Ok(
            RehostSessionEmits::from(owed).then(|me: &Self, _: &Context| {
                Ok::<_, Failed<RehostSessionRefuses>>(
                    me.handed_now()
                        .map_or_else(RehostSessionEmits::none, Into::into),
                )
            }),
        )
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
    ) -> Result<Option<ChildEnded>, Failed<NoSession>> {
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
    ) -> Result<Option<ChildForgotten>, Failed<NoSession>> {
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
    /// compensation).
    fn decide_record_child_launch_failed(
        &self,
        fact: RecordChildLaunchFailed,
        ctx: &Context,
    ) -> Result<Option<ChildLaunchFailed>, Bug> {
        let _ = ctx;
        record(daemon::launch_failed(&self.session, &fact))
    }
    /// A run's end, told by the run application (a fact).
    fn decide_record_incarnation_ended(
        &self,
        fact: RecordIncarnationEnded,
        ctx: &Context,
    ) -> Result<RecordIncarnationEndedEmits, Bug> {
        let _ = ctx;
        lifeline::ended(&self.session, &fact)
    }
    /// RecordOutboxDraining: a FACT (a flusher took a held batch), so never
    /// refused; recorded on a live session, nothing on a stream with none.
    fn decide_record_outbox_draining(
        &self,
        fact: RecordOutboxDraining,
        ctx: &Context,
    ) -> Result<Option<OutboxDraining>, Bug> {
        let _ = ctx;
        record(crate::outbox::draining(&self.session, fact))
    }
    /// RecordOutboxFlushed: a FACT (a flush settled), so never refused;
    /// recorded on a live session, nothing on a stream with none.
    fn decide_record_outbox_flushed(
        &self,
        fact: RecordOutboxFlushed,
        ctx: &Context,
    ) -> Result<Option<OutboxFlushed>, Bug> {
        let _ = ctx;
        record(crate::outbox::flushed(&self.session, fact))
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
    /// A watch of the session was opened.
    fn decide_record_watch_opened(
        &self,
        fact: RecordWatchOpened,
        ctx: &Context,
    ) -> Result<Option<WatchOpened>, Bug> {
        let _ = ctx;
        record(wake::watch_opened(&self.session, &fact))
    }
    /// A watch of the session ended.
    fn decide_record_watch_closed(
        &self,
        fact: RecordWatchClosed,
        ctx: &Context,
    ) -> Result<Option<WatchClosed>, Bug> {
        let _ = ctx;
        record(wake::watch_closed(&self.session, &fact))
    }
    /// A run refused the turn a pending message was queued as.
    fn decide_record_turn_refused(
        &self,
        fact: RecordTurnRefused,
        ctx: &Context,
    ) -> Result<Option<TurnRefused>, Bug> {
        let _ = ctx;
        record(wake::turn_refused(&self.session, &fact))
    }
    /// A turn of the session's run ended: what it holds unhanded is handed to
    /// the open incarnation, unless a restart is owed (the restart's run takes
    /// it); nothing when nothing is held or no run is open.
    fn decide_record_run_turn_ended(
        &self,
        fact: RecordRunTurnEnded,
        ctx: &Context,
    ) -> Result<RecordRunTurnEndedEmits, Bug> {
        let _ = (fact, ctx);
        // A clear owed goes first: nothing is handed past it (`wake::handed`).
        if live(&self.session).is_err() {
            return Ok(RecordRunTurnEndedEmits::none());
        }
        Ok(match self.clears_due_now() {
            Some(due) => due.into(),
            None => self
                .handed_now()
                .map_or_else(RecordRunTurnEndedEmits::none, Into::into),
        })
    }
    /// The run refused to queue a clear: recorded, the next hand-over hands it
    /// again; recorded on a live session only.
    fn decide_record_clear_refused(
        &self,
        fact: RecordClearRefused,
        ctx: &Context,
    ) -> Result<Option<ClearRefused>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ClearRefused {
            clear_id: fact.clear_id,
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
        let _ = ctx;
        record(live(&self.session).ok().map(|_| OneShotHanded {
            retitle: fact.retitle,
            attempt: fact.attempt,
        }))
    }
    /// RecordAgentLaunch: a FACT (the description of a launch, on the launched
    /// session's own stream), never refused: it is recorded before the
    /// session's mint, and a resend is the same keyed fact.
    fn decide_record_agent_launch(
        &self,
        fact: RecordAgentLaunch,
        ctx: &Context,
    ) -> Result<Option<AgentLaunched>, Bug> {
        let _ = ctx;
        record(Some(AgentLaunched {
            launch: fact.launch,
        }))
    }
    /// RecordChildAdmission: a FACT (the owner's decision already happened),
    /// recorded on the child's own stream before its mint, once (the first
    /// is the owner's); never refused. An INTERNAL child takes no name claim,
    /// so its mint, from the launch recorded before, follows in the same
    /// decision.
    fn decide_record_child_admission(
        &self,
        fact: RecordChildAdmission,
        ctx: &Context,
    ) -> Result<RecordChildAdmissionEmits, Bug> {
        let _ = ctx;
        if self.session.admission.is_some() {
            return Ok(RecordChildAdmissionEmits::none());
        }
        let recorded = ChildAdmissionRecorded {
            project_id: fact.project_id,
            project_dir: fact.project_dir,
            output_dir: fact.output_dir,
            depth: fact.depth,
            internal: fact.internal,
        };
        let mint = self
            .session
            .launch
            .as_ref()
            .filter(|_| recorded.internal && self.session.harp.is_empty())
            .map(|launch| daemon::mint_of(launch, &recorded))
            .and_then(|mint| {
                session_minted(&self.session, false, &mint)
                    .ok()
                    .map(|m| (m, mint))
            });
        let mut events = RecordChildAdmissionEmits::from(recorded);
        if let Some((minted, mint)) = mint {
            events = events.and(minted).and(lifeline::first_owed(&mint.runtime));
        }
        Ok(events)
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

    fn apply_title_retry_due(state: &mut Self, event: &TitleRetryDue, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn adopt_rotations(
        &self,
        cmd: &AdoptRotations,
        ctx: &Context,
    ) -> Result<AdoptRotationsEmits<Self>, Failed<NoSession>> {
        self.decide_adopt_rotations(cmd.clone(), ctx)
            .map(|event| event.map_or_else(AdoptRotationsEmits::none, Into::into))
    }

    fn record_end(
        &self,
        cmd: &RecordEnd,
        ctx: &Context,
    ) -> Result<RecordEndEmits<Self>, Failed<NoSession>> {
        self.decide_record_end(cmd.clone(), ctx).map(Into::into)
    }

    fn close_session(
        &self,
        cmd: &CloseSession,
        ctx: &Context,
    ) -> Result<CloseSessionEmits<Self>, Failed<CloseSessionRefuses>> {
        self.decide_close_session(cmd.clone(), ctx)
            .map(|event| event.map_or_else(CloseSessionEmits::none, Into::into))
    }

    fn send_message(
        &self,
        cmd: &SendMessage,
        ctx: &Context,
    ) -> Result<SendMessageEmits<Self>, Failed<SendMessageRefuses>> {
        self.decide_send_message(cmd.clone(), ctx)
    }

    fn issue_wake(
        &self,
        cmd: &IssueWake,
        ctx: &Context,
    ) -> Result<IssueWakeEmits<Self>, Failed<IssueWakeRefuses>> {
        self.decide_issue_wake(cmd.clone(), ctx).map(Into::into)
    }

    fn disarm_wake(
        &self,
        cmd: &DisarmWake,
        ctx: &Context,
    ) -> Result<DisarmWakeEmits<Self>, Failed<NoSession>> {
        self.decide_disarm_wake(cmd.clone(), ctx)
            .map(|event| event.map_or_else(DisarmWakeEmits::none, Into::into))
    }

    fn deliver_messages(
        &self,
        cmd: &DeliverMessages,
        ctx: &Context,
    ) -> Result<DeliverMessagesEmits<Self>, Failed<NoSession>> {
        self.decide_deliver_messages(cmd.clone(), ctx)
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

    fn launch_child(
        &self,
        cmd: &LaunchChild,
        ctx: &Context,
    ) -> Result<LaunchChildEmits<Self>, Failed<LaunchChildRefuses>> {
        self.decide_launch_child(cmd.clone(), ctx).map(Into::into)
    }

    fn admit_internal_child(
        &self,
        cmd: &AdmitInternalChild,
        ctx: &Context,
    ) -> Result<AdmitInternalChildEmits<Self>, Failed<AdmitInternalChildRefuses>> {
        self.decide_admit_internal_child(cmd.clone(), ctx)
            .map(Into::into)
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

    fn record_outbox_draining(
        &self,
        fact: &RecordOutboxDraining,
        ctx: &Context,
    ) -> Result<RecordOutboxDrainingEmits, Bug> {
        self.decide_record_outbox_draining(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordOutboxDrainingEmits::none, Into::into))
    }

    fn record_outbox_flushed(
        &self,
        fact: &RecordOutboxFlushed,
        ctx: &Context,
    ) -> Result<RecordOutboxFlushedEmits, Bug> {
        self.decide_record_outbox_flushed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordOutboxFlushedEmits::none, Into::into))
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

    fn apply_outbox_draining(state: &mut Self, event: &OutboxDraining, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_outbox_flushed(state: &mut Self, event: &OutboxFlushed, page: &PageContext<'_>) {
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

    fn record_watch_opened(
        &self,
        fact: &RecordWatchOpened,
        ctx: &Context,
    ) -> Result<RecordWatchOpenedEmits, Bug> {
        self.decide_record_watch_opened(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordWatchOpenedEmits::none, Into::into))
    }

    fn record_watch_closed(
        &self,
        fact: &RecordWatchClosed,
        ctx: &Context,
    ) -> Result<RecordWatchClosedEmits, Bug> {
        self.decide_record_watch_closed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordWatchClosedEmits::none, Into::into))
    }

    fn record_turn_refused(
        &self,
        fact: &RecordTurnRefused,
        ctx: &Context,
    ) -> Result<RecordTurnRefusedEmits, Bug> {
        self.decide_record_turn_refused(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTurnRefusedEmits::none, Into::into))
    }

    fn apply_turn_refused(state: &mut Self, event: &TurnRefused, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn record_run_turn_ended(
        &self,
        fact: &RecordRunTurnEnded,
        ctx: &Context,
    ) -> Result<RecordRunTurnEndedEmits, Bug> {
        self.decide_record_run_turn_ended(fact.clone(), ctx)
    }

    /// The scheduler's alarm of this session is reached: re-checked against the
    /// session's own failures, it records [`TitleRetryDue`] only for the titler-retry
    /// alarm of the attempt now owed, at the instant it was armed, while that failure
    /// is retryable and the session is live. Anything else records nothing.
    fn record_title_alarm_reached(
        &self,
        fact: &RecordTitleAlarmReached,
        ctx: &Context,
    ) -> Result<RecordTitleAlarmReachedEmits, Bug> {
        let root = ctx
            .root()
            .map(|root| root.value.to_vec())
            .unwrap_or_default();
        Ok(crate::title_retry_due(&self.session, &root, fact)
            .map_or_else(RecordTitleAlarmReachedEmits::none, Into::into))
    }

    fn record_clear_refused(
        &self,
        fact: &RecordClearRefused,
        ctx: &Context,
    ) -> Result<RecordClearRefusedEmits, Bug> {
        self.decide_record_clear_refused(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordClearRefusedEmits::none, Into::into))
    }

    fn apply_clears_due(state: &mut Self, event: &ClearsDue, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_clear_refused(state: &mut Self, event: &ClearRefused, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_pending_handed(state: &mut Self, event: &PendingHanded, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_watch_opened(state: &mut Self, event: &WatchOpened, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_watch_closed(state: &mut Self, event: &WatchClosed, page: &PageContext<'_>) {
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

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    fn apply_session_ended(state: &mut Self, event: &SessionEnded, page: &PageContext<'_>) {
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

    fn apply_session_adopted(state: &mut Self, event: &SessionAdopted, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_end_recorded(state: &mut Self, event: &EndRecorded, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_incarnation_owed(state: &mut Self, event: &IncarnationOwed, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_messages_requeued(state: &mut Self, event: &MessagesRequeued, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_restart_owed(state: &mut Self, event: &RestartOwed, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_incarnation_ended(state: &mut Self, event: &IncarnationEnded, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    // Equivalent: retired (owner 2026-11-15), it folds to nothing
    // (`crate::apply`'s arm for it changes nothing).
    #[cfg_attr(test, mutants::skip)]
    fn apply_stop_ordered(state: &mut Self, event: &StopOrdered, page: &PageContext<'_>) {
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

    fn apply_wake_issued(state: &mut Self, event: &WakeIssued, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_wake_disarmed(state: &mut Self, event: &WakeDisarmed, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_wake_redeemed(state: &mut Self, event: &WakeRedeemed, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_messages_delivered(
        state: &mut Self,
        event: &MessagesDelivered,
        page: &PageContext<'_>,
    ) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn record_agent_launch(
        &self,
        fact: &RecordAgentLaunch,
        ctx: &Context,
    ) -> Result<RecordAgentLaunchEmits, Bug> {
        self.decide_record_agent_launch(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordAgentLaunchEmits::none, Into::into))
    }

    fn record_child_admission(
        &self,
        fact: &RecordChildAdmission,
        ctx: &Context,
    ) -> Result<RecordChildAdmissionEmits, Bug> {
        self.decide_record_child_admission(fact.clone(), ctx)
    }

    fn apply_child_admission_recorded(
        state: &mut Self,
        event: &ChildAdmissionRecorded,
        page: &PageContext<'_>,
    ) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_child_admitted(state: &mut Self, event: &ChildAdmitted, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_agent_launched(state: &mut Self, event: &AgentLaunched, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_child_launch_failed(
        state: &mut Self,
        event: &ChildLaunchFailed,
        page: &PageContext<'_>,
    ) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_child_ended(state: &mut Self, event: &ChildEnded, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }

    fn apply_child_forgotten(state: &mut Self, event: &ChildForgotten, page: &PageContext<'_>) {
        fold(&mut state.session, event.clone().into(), page);
    }
    /// Snapshots the folded state as its anchor, through the state's wire form:
    /// a state its anchor cannot hold (a required field not yet recorded) offers
    /// none, and the stream is replayed whole.
    fn snapshot(&self) -> Option<crate::domain::SessionState> {
        <crate::domain::SessionState as DomainMessage>::from_wire(self.session.clone().into()).ok()
    }

    fn restore(&mut self, anchor: crate::domain::SessionState) -> Result<(), Report> {
        let mut session =
            SessionState::try_from(anchor.to_wire()).map_err(|error| Report::of(&error))?;
        crate::upcast::snapshot(&mut session);
        self.session = session;
        Ok(())
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
pub(crate) mod tests;
