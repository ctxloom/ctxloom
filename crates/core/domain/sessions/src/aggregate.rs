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

use angzarr_embedded::markup::{
    pack_message, Bug, Context, DomainMessage, Emit, FactEmit, Failed, PageContext, Refuses,
    Report, Snapshots,
};
use angzarr_embedded_macros::{aggregate, applies, handles_cmd, handles_fact};
use scheduler::RecordAlarmReached;

use crate::refusal::refuse;
use crate::{
    adopted, end_recorded, engine_bound, kept_changed, lifeline, live, record, retitle_requested,
    session_minted, title_failed, title_set, title_suggested, AdoptRotations, BindEngineSession,
    EndRecorded, EngineMismatch, EngineSessionBound, HarpInvalid, IncarnationEnded,
    IncarnationOwed, KeptChanged, MessagesRequeued, MintChild, MintSession, NoNativeSession,
    NoRunToRestart, NoSession, RecordEnd, RecordIncarnationEnded, RecordTitleFailed,
    RehostBudgetSpent, RehostSession, RequestRestart, RequestRetitle, RestartOwed, ResumeSession,
    RetitleRequested, SessionAdopted, SessionCommand, SessionEvent, SessionExists,
    SessionIsDestroyed, SessionMinted, SessionRejection, SessionRunning, SessionState,
    SessionUnknown, SetKept, SetSessionTitle, StopOrdered, SuggestTitle, TitleFailed, TitleSet,
    WorkspaceMismatch,
};
use crate::{
    daemon, AdmitInternalChild, AgentLaunched, ChildAdmissionRecorded, ChildAdmitted, ChildEnded,
    ChildForgotten, ChildLaunchFailed, ChildLaunched, ChildTargetMissing, ClearChild, ClearHanded,
    ClearRequested, CloseSession, DelegationLimit, DeliveryUnsupported, EndChild, ForgetChild,
    IsolationAxisInvalid, LaunchChild, LessContainedChild, MessageSent, NoOpenIncarnation,
    NotOwner, OneShotHanded, OwnerIsClosed, RecordAgentLaunch, RecordChildAdmission,
    RecordChildLaunchFailed, SendMessage, SessionClosed, SessionIsClosed, SessionNotWakeable,
    UntrustedTarget,
};
use crate::{title_retry_due, TitleRetryDue};
use crate::{
    wake, DeliverMessages, DisarmWake, IssueWake, MessagesDelivered, WakeDisarmed, WakeIssued,
    WakeOutstanding, WakeRedeemed,
};
use crate::{
    AssistantTextShown, CaptureGapped, Compacted, ContentOwed, ContextOwed, ContextRedelivered,
    ConversationCleared, LoadoutRecorded, PromptSubmitted, RecordAssistantText, RecordCaptureGap,
    RecordClearHanded, RecordCompaction, RecordContentChanged, RecordContextRedelivered,
    RecordConversationCleared, RecordLibraryChanged, RecordLoadout, RecordOneShotHanded,
    RecordPromptSubmitted, RecordToolCall, RecordToolStarted, RecordTurnEnded, SessionEnded,
    SessionReopened, ToolCalled, ToolStarted, TurnEnded,
};
use crate::{ElicitationAnswered, RecordElicitationAnswered};
use crate::{ElicitationAsked, RecordElicitationAsked};
use crate::{EngineSessionEnded, RecordEngineSessionEnded};
use crate::{InstructionsLoaded, RecordInstructionsLoaded};
use crate::{
    KeepsSession, RecordRemovalStepDone, RemovalStepDone, RemoveSession, SessionKept, SessionLive,
    SessionLockHeld, SessionRemovalIntended, WithinRetention,
};
use crate::{Notified, RecordNotified};
use crate::{
    OutboxDraining, OutboxFlushed, OutboxNoticeSaid, RecordOutboxDraining, RecordOutboxFlushed,
    RecordOutboxNoticeSaid,
};
use crate::{PromptExpanded, RecordPromptExpanded};
use crate::{RecordSubagentStarted, SubagentStarted};
use crate::{RecordSubagentStopped, SubagentStopped};
use crate::{RecordTaskCompleted, TaskCompleted};
use crate::{RecordTaskCreated, TaskCreated};
use crate::{RecordToolDenied, ToolDenied};
use crate::{RecordToolFailed, ToolFailed};
use crate::{RecordTurnFailed, TurnFailed};
use crate::{
    RecordTurnRefused, RecordWatchClosed, RecordWatchOpened, TurnRefused, WatchClosed, WatchOpened,
};

/// The session aggregate: one session, folded from its stream.
#[derive(Clone, Debug, Default)]
pub struct SessionAggregate {
    session: SessionState,
}

impl SessionAggregate {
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
/// Snapshots the folded state as its anchor, through the state's wire form:
/// a state its anchor cannot hold (a required field not yet recorded) offers
/// none, and the stream is replayed whole.
impl Snapshots for SessionAggregate {
    type Anchor = crate::generated::SessionState;

    fn snapshot(&self) -> Option<Self::Anchor> {
        <Self::Anchor as DomainMessage>::from_wire(self.session.clone().into()).ok()
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
        self.session =
            SessionState::try_from(anchor.to_wire()).map_err(|error| Report::of(&error))?;
        Ok(())
    }
}

// The domain is SESSION_DOMAIN, spelled as the markup takes it, a literal
// (`aggregate.test.rs` holds them to each other).
#[aggregate(domain = "sessions", command = SessionCommand, event = SessionEvent)]
impl SessionAggregate {
    /// Create the session in the stream the caller addressed: refused on a
    /// stream with history, recorded at `ctx.recorded_at()`.
    #[handles_cmd(MintSession, refuses(SessionExists, HarpInvalid))]
    fn mint(
        &self,
        cmd: MintSession,
        ctx: &Context,
    ) -> Result<(SessionMinted, IncarnationOwed), Failed<Refuses<Self, MintSession>>> {
        let _ = ctx;
        let taken = !self.session.harp.is_empty();
        let minted = session_minted(&self.session, taken, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, MintSession>,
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
    #[handles_fact(BindEngineSession)]
    fn bind(&self, fact: BindEngineSession, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(engine_bound(&self.session, &fact).ok().flatten())
    }

    /// Mark or unmark the transcript kept; `None` when it changes nothing.
    #[handles_cmd(SetKept, refuses(NoSession))]
    fn set_kept(
        &self,
        cmd: SetKept,
        ctx: &Context,
    ) -> Result<Option<KeptChanged>, Failed<Refuses<Self, SetKept>>> {
        let _ = ctx;
        kept_changed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, SetKept>,
                [NoSession => NoSession]
            )
        })
    }

    /// Set the session's title (S55); `None` when it is the one held.
    #[handles_cmd(SetSessionTitle, refuses(NoSession, NotOwner))]
    fn set_title(
        &self,
        cmd: SetSessionTitle,
        ctx: &Context,
    ) -> Result<Option<TitleSet>, Failed<Refuses<Self, SetSessionTitle>>> {
        let _ = ctx;
        title_set(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, SetSessionTitle>,
                [NoSession => NoSession, NotOwner{requester} => NotOwner]
            )
        })
    }

    /// Offer a generated title; `None` when a title was ever recorded or the
    /// suggestion is unusable.
    #[handles_cmd(SuggestTitle, refuses(NoSession))]
    fn suggest_title(
        &self,
        cmd: SuggestTitle,
        ctx: &Context,
    ) -> Result<Option<TitleSet>, Failed<Refuses<Self, SuggestTitle>>> {
        let _ = ctx;
        title_suggested(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, SuggestTitle>,
                [NoSession => NoSession]
            )
        })
    }

    /// Ask for the title to be generated again; `None` when that request
    /// already stands.
    #[handles_cmd(RequestRetitle, refuses(NoSession, NotOwner))]
    fn request_retitle(
        &self,
        cmd: RequestRetitle,
        ctx: &Context,
    ) -> Result<Option<RetitleRequested>, Failed<Refuses<Self, RequestRetitle>>> {
        let _ = ctx;
        retitle_requested(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, RequestRetitle>,
                [NoSession => NoSession, NotOwner{requester} => NotOwner]
            )
        })
    }

    #[applies(RetitleRequested)]
    fn retitle_requested_applied(&mut self, event: RetitleRequested, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    /// A titler could not be hosted or answered (a fact): held once for the
    /// attempt, so the session is not owed that title again.
    #[handles_fact(RecordTitleFailed)]
    fn record_title_failed(
        &self,
        fact: RecordTitleFailed,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(title_failed(&self.session, &fact))
    }

    #[applies(TitleFailed)]
    fn title_failed_applied(&mut self, event: TitleFailed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    /// The scheduler says an alarm of this session is reached: re-checked
    /// against the session's own failures, it records [`TitleRetryDue`] only
    /// for the titler-retry alarm of the attempt now owed, at the instant it
    /// was armed, while that failure is retryable and the session is live.
    /// Anything else (another alarm, another instant, a later failure, a
    /// needs-change one) records nothing.
    #[handles_fact(RecordAlarmReached)]
    fn alarm_reached(
        &self,
        fact: RecordAlarmReached,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let root = ctx
            .root()
            .map(|root| root.value.to_vec())
            .unwrap_or_default();
        record(title_retry_due(&self.session, &root, &fact))
    }

    #[applies(TitleRetryDue)]
    fn title_retry_due_applied(&mut self, event: TitleRetryDue, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    /// Adopt rotations the lineage lacks; `None` when it lacks none.
    #[handles_cmd(AdoptRotations, refuses(NoSession))]
    fn adopt(
        &self,
        cmd: AdoptRotations,
        ctx: &Context,
    ) -> Result<Option<SessionAdopted>, Failed<Refuses<Self, AdoptRotations>>> {
        let _ = ctx;
        adopted(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, AdoptRotations>,
                [NoSession => NoSession]
            )
        })
    }

    /// Record when the last run ended.
    #[handles_cmd(RecordEnd, refuses(NoSession))]
    fn record_end(
        &self,
        cmd: RecordEnd,
        ctx: &Context,
    ) -> Result<EndRecorded, Failed<Refuses<Self, RecordEnd>>> {
        let _ = ctx;
        end_recorded(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, RecordEnd>,
                [NoSession => NoSession]
            )
        })
    }

    /// Close the session: terminal (K1); nothing on one already closed.
    #[handles_cmd(CloseSession, refuses(NoSession, NotOwner))]
    fn close_session(
        &self,
        cmd: CloseSession,
        ctx: &Context,
    ) -> Result<Option<SessionClosed>, Failed<Refuses<Self, CloseSession>>> {
        let _ = ctx;
        daemon::closed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, CloseSession>,
                [NoSession => NoSession, NotOwner{requester} => NotOwner]
            )
        })
    }

    /// Send the session a message (D12); a wake to a session with no run
    /// open owes the next incarnation in the same decision (M2).
    #[handles_cmd(
        SendMessage,
        refuses(
            NoSession,
            SessionIsClosed,
            NotOwner,
            DeliveryUnsupported,
            SessionNotWakeable
        )
    )]
    fn send_message(
        &self,
        cmd: SendMessage,
        ctx: &Context,
    ) -> Result<Emit<Self>, Failed<Refuses<Self, SendMessage>>> {
        let _ = ctx;
        let sent = daemon::message_sent(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, SendMessage>,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, NotOwner{requester} => NotOwner, DeliveryUnsupported{delivery, engine, takes} => DeliveryUnsupported, NotWakeable{harp} => SessionNotWakeable]
            )
        })?;
        let Some((sent, owed)) = sent else {
            return Ok(Emit::of(None::<MessageSent>));
        };
        let emit = Emit::of(sent);
        Ok(match owed {
            Some(owed) => emit.then(move |_: &Self, _: &Context| {
                Ok::<_, Failed<Refuses<Self, SendMessage>>>(owed)
            }),
            None => emit,
        })
    }

    /// Issue the terminal wake (one outstanding at a time).
    #[handles_cmd(IssueWake, refuses(NoSession, SessionIsClosed, WakeOutstanding))]
    fn issue_wake(
        &self,
        cmd: IssueWake,
        ctx: &Context,
    ) -> Result<WakeIssued, Failed<Refuses<Self, IssueWake>>> {
        let _ = ctx;
        wake::wake_issued(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, IssueWake>,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, WakeOutstanding{nonce} => WakeOutstanding]
            )
        })
    }

    /// Disarm the outstanding wake; nothing for any other.
    #[handles_cmd(DisarmWake, refuses(NoSession))]
    fn disarm_wake(
        &self,
        cmd: DisarmWake,
        ctx: &Context,
    ) -> Result<Option<WakeDisarmed>, Failed<Refuses<Self, DisarmWake>>> {
        let _ = ctx;
        wake::wake_disarmed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, DisarmWake>,
                [NoSession => NoSession]
            )
        })
    }

    /// The messages a primary's hook delivered, and the wake its prompt
    /// redeemed.
    #[handles_cmd(DeliverMessages, refuses(NoSession))]
    fn deliver_messages(
        &self,
        cmd: DeliverMessages,
        ctx: &Context,
    ) -> Result<Emit<Self>, Failed<Refuses<Self, DeliverMessages>>> {
        let _ = ctx;
        let (delivered, redeemed) = wake::delivered(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, DeliverMessages>,
                [NoSession => NoSession]
            )
        })?;
        Ok(Emit::of(delivered).then(move |_: &Self, _: &Context| {
            Ok::<_, Failed<Refuses<Self, DeliverMessages>>>(redeemed)
        }))
    }

    /// Remove the session (O2): judged on its evidence, then intended under
    /// the request id, its steps listed ([`crate::RemovalStep`]).
    #[handles_cmd(
        RemoveSession,
        refuses(
            NoSession,
            SessionLive,
            SessionKept,
            WithinRetention,
            KeepsSession,
            SessionLockHeld
        )
    )]
    fn remove(
        &self,
        cmd: RemoveSession,
        ctx: &Context,
    ) -> Result<Option<SessionRemovalIntended>, Failed<Refuses<Self, RemoveSession>>> {
        crate::removal::decide(&self.session, cmd, ctx).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, RemoveSession>,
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
    #[handles_fact(RecordRemovalStepDone)]
    fn removal_step(
        &self,
        fact: RecordRemovalStepDone,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        Ok(FactEmit::of(
            crate::removal::step_done(&self.session, fact)
                .map(|done| angzarr_embedded::markup::pack_message(&done)),
        ))
    }

    #[applies(SessionRemovalIntended)]
    fn removal_intended(&mut self, event: SessionRemovalIntended, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(RemovalStepDone)]
    fn removal_step_done(&mut self, event: RemovalStepDone, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    /// Ask the session to clear its conversation (M1).
    #[handles_cmd(ClearChild, refuses(NoSession, SessionIsClosed, NotOwner))]
    fn clear_child(
        &self,
        cmd: ClearChild,
        ctx: &Context,
    ) -> Result<ClearRequested, Failed<Refuses<Self, ClearChild>>> {
        let _ = ctx;
        daemon::clear_requested(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, ClearChild>,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, NotOwner{requester} => NotOwner]
            )
        })
    }

    /// Launch a child of this session, its owner (K2).
    #[handles_cmd(
        LaunchChild,
        refuses(
            NoSession,
            OwnerIsClosed,
            NoOpenIncarnation,
            DelegationLimit,
            UntrustedTarget,
            NotOwner,
            ChildTargetMissing,
            IsolationAxisInvalid,
            LessContainedChild
        )
    )]
    fn launch_child(
        &self,
        cmd: LaunchChild,
        ctx: &Context,
    ) -> Result<ChildAdmitted, Failed<Refuses<Self, LaunchChild>>> {
        let me = ctx
            .root()
            .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
            .map(|id| id.hyphenated().to_string())
            .unwrap_or_default();
        daemon::child_launched(&self.session, &me, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, LaunchChild>,
                [NoSession => NoSession, OwnerClosed{harp} => OwnerIsClosed, NoOpenIncarnation{harp} => NoOpenIncarnation, DelegationLimit{limit, open} => DelegationLimit, UntrustedTarget{root} => UntrustedTarget, NotOwner{requester} => NotOwner, ChildTargetMissing{field} => ChildTargetMissing, IsolationAxisInvalid{axis, value} => IsolationAxisInvalid, LessContainedChild{owner, child} => LessContainedChild]
            )
        })
    }

    /// Admit an internal child of this session: no open run, no count.
    #[handles_cmd(
        AdmitInternalChild,
        refuses(NoSession, OwnerIsClosed, NotOwner, ChildTargetMissing)
    )]
    fn admit_internal_child(
        &self,
        cmd: AdmitInternalChild,
        ctx: &Context,
    ) -> Result<ChildAdmitted, Failed<Refuses<Self, AdmitInternalChild>>> {
        let me = ctx
            .root()
            .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
            .map(|id| id.hyphenated().to_string())
            .unwrap_or_default();
        daemon::internal_admitted(&self.session, &me, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, AdmitInternalChild>,
                [NoSession => NoSession, OwnerClosed{harp} => OwnerIsClosed, NotOwner{requester} => NotOwner, ChildTargetMissing{field} => ChildTargetMissing]
            )
        })
    }

    /// Mint the child this stream holds the launch and admission of; records
    /// nothing on a stream that holds neither (a name's claim answered by a
    /// session that is no child's).
    #[handles_cmd(MintChild, refuses(SessionExists, HarpInvalid))]
    fn mint_child(
        &self,
        cmd: MintChild,
        ctx: &Context,
    ) -> Result<Emit<Self>, Failed<Refuses<Self, MintChild>>> {
        let _ = (cmd, ctx);
        let Some(mint) = daemon::child_minted(&self.session) else {
            return Ok(Emit::of(Vec::<SessionMinted>::new()));
        };
        let taken = !self.session.harp.is_empty();
        let minted = session_minted(&self.session, taken, &mint).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, MintChild>,
                [SessionExists{harp} => SessionExists, HarpInvalid{harp, reason} => HarpInvalid]
            )
        })?;
        Ok(Emit::of((minted, lifeline::first_owed(&mint.runtime))))
    }

    /// Resume the session (owner ruling 115): owe its next incarnation.
    #[handles_cmd(
        ResumeSession,
        refuses(
            SessionUnknown,
            SessionIsDestroyed,
            SessionRunning,
            NoNativeSession,
            EngineMismatch,
            WorkspaceMismatch
        )
    )]
    fn resume(
        &self,
        cmd: ResumeSession,
        ctx: &Context,
    ) -> Result<Emit<Self>, Failed<Refuses<Self, ResumeSession>>> {
        let _ = ctx;
        let (reopened, owed) = lifeline::resumed(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, ResumeSession>,
                [SessionUnknown{harp} => SessionUnknown, SessionDestroyed{harp} => SessionIsDestroyed, SessionRunning{harp} => SessionRunning, NoNativeSession{harp} => NoNativeSession, EngineMismatch{harp, engine, asked} => EngineMismatch, WorkspaceMismatch{harp, workspace, asked} => WorkspaceMismatch]
            )
        })?;
        Ok(match reopened {
            Some(reopened) => Emit::of(reopened).then(move |_: &Self, _: &Context| {
                Ok::<_, Failed<Refuses<Self, ResumeSession>>>(owed)
            }),
            None => Emit::of(owed),
        })
    }

    /// Re-host a lost child (T19, s4-Q9): owe its next incarnation.
    #[handles_cmd(
        RehostSession,
        refuses(
            NoSession,
            SessionIsClosed,
            SessionRunning,
            NoNativeSession,
            RehostBudgetSpent
        )
    )]
    fn rehost(
        &self,
        cmd: RehostSession,
        ctx: &Context,
    ) -> Result<IncarnationOwed, Failed<Refuses<Self, RehostSession>>> {
        let _ = ctx;
        lifeline::rehosted(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, RehostSession>,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, SessionRunning{harp} => SessionRunning, NoNativeSession{harp} => NoNativeSession, RehostBudgetSpent{harp, limit, recent} => RehostBudgetSpent]
            )
        })
    }

    /// Restart the session's engine with resume (step 10e Stage 2a): owe a
    /// restart of its open incarnation, once.
    #[handles_cmd(
        RequestRestart,
        refuses(NoSession, SessionIsClosed, NoRunToRestart, NoNativeSession)
    )]
    fn request_restart(
        &self,
        cmd: RequestRestart,
        ctx: &Context,
    ) -> Result<Option<RestartOwed>, Failed<Refuses<Self, RequestRestart>>> {
        let _ = ctx;
        lifeline::restart_requested(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, RequestRestart>,
                [NoSession => NoSession, SessionClosed{harp} => SessionIsClosed, NoRunToRestart{harp} => NoRunToRestart, NoNativeSession{harp} => NoNativeSession]
            )
        })
    }

    /// The owner's child ended; nothing for a child it does not hold.
    #[handles_cmd(EndChild, refuses(NoSession))]
    fn end_child(
        &self,
        cmd: EndChild,
        ctx: &Context,
    ) -> Result<Option<ChildEnded>, Failed<Refuses<Self, EndChild>>> {
        let _ = ctx;
        daemon::child_ended(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, EndChild>,
                [NoSession => NoSession]
            )
        })
    }

    /// The owner forgets its child, before the child's purge (M3).
    #[handles_cmd(ForgetChild, refuses(NoSession))]
    fn forget_child(
        &self,
        cmd: ForgetChild,
        ctx: &Context,
    ) -> Result<Option<ChildForgotten>, Failed<Refuses<Self, ForgetChild>>> {
        let _ = ctx;
        daemon::child_forgotten(&self.session, &cmd).map_err(|rejection| {
            refuse!(
                SessionRejection,
                rejection,
                Refuses<Self, ForgetChild>,
                [NoSession => NoSession]
            )
        })
    }

    /// The launch policy could not mint the child (a fact, K2's
    /// compensation).
    #[handles_fact(RecordChildLaunchFailed)]
    fn record_child_launch_failed(
        &self,
        fact: RecordChildLaunchFailed,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(daemon::launch_failed(&self.session, &fact))
    }

    /// A run's end, told by the run application (a fact).
    #[handles_fact(RecordIncarnationEnded)]
    fn record_incarnation_ended(
        &self,
        fact: RecordIncarnationEnded,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        lifeline::ended(&self.session, &fact)
    }

    /// RecordPromptSubmitted: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordPromptSubmitted)]
    fn hook_prompt_submitted(
        &self,
        fact: RecordPromptSubmitted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| PromptSubmitted {
            prompt_id: fact.prompt_id,
            prompt: fact.prompt,
            extra: fact.extra,
        }))
    }

    /// RecordAssistantText: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordAssistantText)]
    fn hook_assistant_text(
        &self,
        fact: RecordAssistantText,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| AssistantTextShown {
            prompt_id: fact.prompt_id,
            turn_id: fact.turn_id,
            message_id: fact.message_id,
            index: fact.index,
            is_final: fact.is_final,
            text: fact.text,
            extra: fact.extra,
        }))
    }

    /// RecordToolCall: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordToolCall)]
    fn hook_tool_call(&self, fact: RecordToolCall, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ToolCalled {
            prompt_id: fact.prompt_id,
            tool_use_id: fact.tool_use_id,
            tool: fact.tool,
            input: fact.input,
            input_bytes: fact.input_bytes,
            input_sha256: fact.input_sha256,
            response_bytes: fact.response_bytes,
            response_sha256: fact.response_sha256.clone(),
            status: fact.status,
            extra: fact.extra,
        }))
    }

    /// RecordToolStarted: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordToolStarted)]
    fn hook_tool_started(
        &self,
        fact: RecordToolStarted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ToolStarted {
            prompt_id: fact.prompt_id,
            tool_use_id: fact.tool_use_id,
            tool: fact.tool,
            extra: fact.extra,
        }))
    }

    /// RecordToolFailed: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordToolFailed)]
    fn hook_tool_failed(
        &self,
        fact: RecordToolFailed,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ToolFailed {
            prompt_id: fact.prompt_id,
            tool_use_id: fact.tool_use_id,
            tool: fact.tool,
            error_bytes: fact.error_bytes,
            error_sha256: fact.error_sha256,
            is_interrupt: fact.is_interrupt,
            duration_ms: fact.duration_ms,
            extra: fact.extra,
        }))
    }

    /// RecordTurnFailed: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordTurnFailed)]
    fn hook_turn_failed(
        &self,
        fact: RecordTurnFailed,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| TurnFailed {
            prompt_id: fact.prompt_id,
            error: fact.error,
            details_bytes: fact.details_bytes,
            details_sha256: fact.details_sha256,
            extra: fact.extra,
        }))
    }

    /// RecordSubagentStarted: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordSubagentStarted)]
    fn hook_subagent_started(
        &self,
        fact: RecordSubagentStarted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| SubagentStarted {
            prompt_id: fact.prompt_id,
            agent_id: fact.agent_id,
            agent_type: fact.agent_type,
            extra: fact.extra,
        }))
    }

    /// RecordSubagentStopped: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordSubagentStopped)]
    fn hook_subagent_stopped(
        &self,
        fact: RecordSubagentStopped,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| SubagentStopped {
            prompt_id: fact.prompt_id,
            agent_id: fact.agent_id,
            agent_type: fact.agent_type,
            message_bytes: fact.message_bytes,
            message_sha256: fact.message_sha256,
            extra: fact.extra,
        }))
    }

    /// RecordNotified: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordNotified)]
    fn hook_notified(&self, fact: RecordNotified, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| Notified {
            prompt_id: fact.prompt_id,
            notification_type: fact.notification_type,
            title: fact.title,
            message_bytes: fact.message_bytes,
            message_sha256: fact.message_sha256,
            extra: fact.extra,
        }))
    }

    /// RecordToolDenied: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordToolDenied)]
    fn hook_tool_denied(
        &self,
        fact: RecordToolDenied,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ToolDenied {
            prompt_id: fact.prompt_id,
            tool_use_id: fact.tool_use_id,
            tool: fact.tool,
            reason: fact.reason,
            extra: fact.extra,
        }))
    }

    /// RecordEngineSessionEnded: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordEngineSessionEnded)]
    fn hook_engine_session_ended(
        &self,
        fact: RecordEngineSessionEnded,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| EngineSessionEnded {
            native_session: fact.native_session,
            reason: fact.reason,
            extra: fact.extra,
        }))
    }

    /// RecordElicitationAsked: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordElicitationAsked)]
    fn hook_elicitation_asked(
        &self,
        fact: RecordElicitationAsked,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ElicitationAsked {
            prompt_id: fact.prompt_id,
            mcp_server: fact.mcp_server,
            mode: fact.mode,
            elicitation_id: fact.elicitation_id,
            message_bytes: fact.message_bytes,
            message_sha256: fact.message_sha256,
            extra: fact.extra,
        }))
    }

    /// RecordElicitationAnswered: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordElicitationAnswered)]
    fn hook_elicitation_answered(
        &self,
        fact: RecordElicitationAnswered,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ElicitationAnswered {
            prompt_id: fact.prompt_id,
            mcp_server: fact.mcp_server,
            mode: fact.mode,
            elicitation_id: fact.elicitation_id,
            action: fact.action,
            content_bytes: fact.content_bytes,
            content_sha256: fact.content_sha256,
            extra: fact.extra,
        }))
    }

    /// RecordPromptExpanded: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordPromptExpanded)]
    fn hook_prompt_expanded(
        &self,
        fact: RecordPromptExpanded,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| PromptExpanded {
            prompt_id: fact.prompt_id,
            expansion_type: fact.expansion_type,
            command_name: fact.command_name,
            command_source: fact.command_source,
            args_bytes: fact.args_bytes,
            args_sha256: fact.args_sha256,
            expansion_bytes: fact.expansion_bytes,
            expansion_sha256: fact.expansion_sha256,
            extra: fact.extra,
        }))
    }

    /// RecordInstructionsLoaded: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordInstructionsLoaded)]
    fn hook_instructions_loaded(
        &self,
        fact: RecordInstructionsLoaded,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| InstructionsLoaded {
            prompt_id: fact.prompt_id,
            file_path: fact.file_path,
            memory_type: fact.memory_type,
            load_reason: fact.load_reason,
            globs: fact.globs,
            trigger_file_path: fact.trigger_file_path,
            parent_file_path: fact.parent_file_path,
            extra: fact.extra,
        }))
    }

    /// RecordTaskCreated: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordTaskCreated)]
    fn hook_task_created(
        &self,
        fact: RecordTaskCreated,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| TaskCreated {
            prompt_id: fact.prompt_id,
            task_id: fact.task_id,
            subject: fact.subject,
            teammate_name: fact.teammate_name,
            extra: fact.extra,
        }))
    }

    /// RecordTaskCompleted: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordTaskCompleted)]
    fn hook_task_completed(
        &self,
        fact: RecordTaskCompleted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| TaskCompleted {
            prompt_id: fact.prompt_id,
            task_id: fact.task_id,
            subject: fact.subject,
            teammate_name: fact.teammate_name,
            extra: fact.extra,
        }))
    }

    /// RecordTurnEnded: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordTurnEnded)]
    fn hook_turn_ended(&self, fact: RecordTurnEnded, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| TurnEnded {
            prompt_id: fact.prompt_id,
            extra: fact.extra,
        }))
    }

    /// RecordCompaction: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a live session, nothing on a stream with none.
    #[handles_fact(RecordCompaction)]
    fn hook_compaction(
        &self,
        fact: RecordCompaction,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| Compacted {
            prompt_id: fact.prompt_id,
            phase: fact.phase,
            trigger: fact.trigger,
            summary_bytes: fact.summary_bytes,
            summary_sha256: fact.summary_sha256,
            extra: fact.extra,
        }))
    }

    /// RecordCaptureGap (s4-Q14, H3): a FACT (a hook dropped what it
    /// observed), so never refused; recorded as its event on a live session,
    /// nothing on a stream with none.
    #[handles_fact(RecordCaptureGap)]
    fn hook_capture_gap(
        &self,
        fact: RecordCaptureGap,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| CaptureGapped {
            dropped: fact.dropped,
            why: fact.why,
            dropped_at: fact.dropped_at,
            stamp: fact.stamp,
        }))
    }

    /// RecordOutboxDraining: a FACT (a flusher took a held batch), so never
    /// refused; recorded on a live session, nothing on a stream with none.
    #[handles_fact(RecordOutboxDraining)]
    fn outbox_draining(
        &self,
        fact: RecordOutboxDraining,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(crate::outbox::draining(&self.session, fact))
    }

    /// RecordOutboxFlushed: a FACT (a flush settled), so never refused;
    /// recorded on a live session, nothing on a stream with none.
    #[handles_fact(RecordOutboxFlushed)]
    fn outbox_flushed(
        &self,
        fact: RecordOutboxFlushed,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(crate::outbox::flushed(&self.session, fact))
    }

    /// RecordOutboxNoticeSaid: a FACT (the agent was handed the line that its
    /// outbox is clear), so never refused; recorded on a live session,
    /// nothing on a stream with none.
    #[handles_fact(RecordOutboxNoticeSaid)]
    fn outbox_notice_said(
        &self,
        fact: RecordOutboxNoticeSaid,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(crate::outbox::notice_said(&self.session, fact))
    }

    #[applies(OutboxNoticeSaid)]
    fn applied_outboxnoticesaid(&mut self, event: OutboxNoticeSaid, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(OutboxDraining)]
    fn applied_outboxdraining(&mut self, event: OutboxDraining, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(OutboxFlushed)]
    fn applied_outboxflushed(&mut self, event: OutboxFlushed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    /// RecordConversationCleared: a FACT (the engine started a new
    /// conversation), so never refused; recorded as its event on a live
    /// session, nothing on a stream with none.
    /// RecordContextRedelivered (step 10c U13): the re-assembled context a
    /// live session's engine was handed, by size and digest; nothing on a
    /// stream with no session.
    #[handles_fact(RecordContextRedelivered)]
    fn context_redelivered(
        &self,
        fact: RecordContextRedelivered,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ContextRedelivered {
            bundles: fact.bundles,
            cause: fact.cause,
            size: fact.size,
            sha256: fact.sha256,
            carried_by: fact.carried_by,
            covered: fact.covered,
        }))
    }

    /// RecordLoadout (step 10c U13): what a live session's run was planned
    /// to draw on; nothing on a stream with no session.
    #[handles_fact(RecordLoadout)]
    fn loadout(&self, fact: RecordLoadout, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| LoadoutRecorded {
            loadout: fact.loadout,
            incarnation: fact.incarnation,
            covered: fact.covered,
        }))
    }

    /// A watch of the session was opened.
    #[handles_fact(RecordWatchOpened)]
    fn watch_opened_fact(
        &self,
        fact: RecordWatchOpened,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(wake::watch_opened(&self.session, &fact))
    }

    /// A watch of the session ended.
    #[handles_fact(RecordWatchClosed)]
    fn watch_closed_fact(
        &self,
        fact: RecordWatchClosed,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(wake::watch_closed(&self.session, &fact))
    }

    /// A run refused the turn a pending message was queued as.
    #[handles_fact(RecordTurnRefused)]
    fn turn_refused_fact(
        &self,
        fact: RecordTurnRefused,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(wake::turn_refused(&self.session, &fact))
    }

    #[applies(TurnRefused)]
    fn applied_turnrefused(&mut self, event: TurnRefused, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(WatchOpened)]
    fn applied_watchopened(&mut self, event: WatchOpened, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(WatchClosed)]
    fn applied_watchclosed(&mut self, event: WatchClosed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    /// RecordLibraryChanged (owner ruling 2026-11-27): a library change the
    /// daemon tells the session; the session decides, on its own loadout and
    /// handed positions, whether it owes it, and records it as owed. Nothing
    /// on a stream with no live session, or none with a loadout.
    #[handles_fact(RecordLibraryChanged)]
    fn library_changed(
        &self,
        fact: RecordLibraryChanged,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(
            live(&self.session)
                .ok()
                .and_then(|held| crate::context::owed_by(held.context.as_ref(), &fact)),
        )
    }

    /// RecordContentChanged: a library change told by content id, with the
    /// run's loadout as evidence; the session records what the ids owe it.
    /// Nothing on a stream with no live session, or with no loadout on the
    /// evidence.
    #[handles_fact(RecordContentChanged)]
    fn content_changed(
        &self,
        fact: RecordContentChanged,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(
            live(&self.session)
                .ok()
                .and_then(|_| crate::content::owed_by_content(&fact)),
        )
    }

    #[applies(ContentOwed)]
    fn applied_contentowed(&mut self, event: ContentOwed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[handles_fact(RecordConversationCleared)]
    fn hook_conversation_cleared(
        &self,
        fact: RecordConversationCleared,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ConversationCleared {
            native_session: fact.native_session,
            trigger: fact.trigger,
            extra: fact.extra,
        }))
    }

    #[applies(ConversationCleared)]
    fn applied_conversationcleared(&mut self, event: ConversationCleared, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(SessionReopened)]
    fn applied_sessionreopened(&mut self, event: SessionReopened, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(CaptureGapped)]
    fn applied_capturegapped(&mut self, event: CaptureGapped, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: an owed change carries no aggregate state (step 10c U13
    // rework; the session index folds it).
    #[cfg_attr(test, mutants::skip)]
    #[applies(ContextOwed)]
    fn applied_contextowed(&mut self, event: ContextOwed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(ContextRedelivered)]
    fn applied_contextredelivered(&mut self, event: ContextRedelivered, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(LoadoutRecorded)]
    fn applied_loadoutrecorded(&mut self, event: LoadoutRecorded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(PromptSubmitted)]
    fn applied_promptsubmitted(&mut self, event: PromptSubmitted, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(AssistantTextShown)]
    fn applied_assistanttextshown(&mut self, event: AssistantTextShown, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(ToolCalled)]
    fn applied_toolcalled(&mut self, event: ToolCalled, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(ToolStarted)]
    fn applied_toolstarted(&mut self, event: ToolStarted, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(TurnEnded)]
    fn applied_turnended(&mut self, event: TurnEnded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(TaskCompleted)]
    fn applied_task_completed(&mut self, event: TaskCompleted, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(TaskCreated)]
    fn applied_task_created(&mut self, event: TaskCreated, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(InstructionsLoaded)]
    fn applied_instructions_loaded(&mut self, event: InstructionsLoaded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(PromptExpanded)]
    fn applied_prompt_expanded(&mut self, event: PromptExpanded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(ElicitationAnswered)]
    fn applied_elicitation_answered(&mut self, event: ElicitationAnswered, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(ElicitationAsked)]
    fn applied_elicitation_asked(&mut self, event: ElicitationAsked, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(EngineSessionEnded)]
    fn applied_engine_session_ended(&mut self, event: EngineSessionEnded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(ToolDenied)]
    fn applied_tool_denied(&mut self, event: ToolDenied, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(Notified)]
    fn applied_notified(&mut self, event: Notified, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(SubagentStopped)]
    fn applied_subagent_stopped(&mut self, event: SubagentStopped, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(SubagentStarted)]
    fn applied_subagent_started(&mut self, event: SubagentStarted, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(TurnFailed)]
    fn applied_turn_failed(&mut self, event: TurnFailed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(ToolFailed)]
    fn applied_tool_failed(&mut self, event: ToolFailed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: the capture events carry no aggregate state; projectors fold them
    // (`crate::apply` has no arm that changes the state for them).
    #[cfg_attr(test, mutants::skip)]
    #[applies(SessionEnded)]
    fn applied_sessionended(&mut self, event: SessionEnded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(Compacted)]
    fn applied_compacted(&mut self, event: Compacted, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(SessionMinted)]
    fn session_minted(&mut self, event: SessionMinted, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(EngineSessionBound)]
    fn engine_session_bound(&mut self, event: EngineSessionBound, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(KeptChanged)]
    fn kept_changed(&mut self, event: KeptChanged, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(TitleSet)]
    fn title_set(&mut self, event: TitleSet, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(SessionAdopted)]
    fn session_adopted(&mut self, event: SessionAdopted, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(EndRecorded)]
    fn end_recorded(&mut self, event: EndRecorded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(IncarnationOwed)]
    fn incarnation_owed(&mut self, event: IncarnationOwed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(MessagesRequeued)]
    fn messages_requeued(&mut self, event: MessagesRequeued, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(RestartOwed)]
    fn restart_owed(&mut self, event: RestartOwed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(IncarnationEnded)]
    fn incarnation_ended(&mut self, event: IncarnationEnded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: retired (owner 2026-11-15), it folds to nothing
    // (`crate::apply`'s arm for it changes nothing).
    #[cfg_attr(test, mutants::skip)]
    #[applies(StopOrdered)]
    fn stop_ordered(&mut self, event: StopOrdered, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(SessionClosed)]
    fn session_closed(&mut self, event: SessionClosed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(MessageSent)]
    fn message_sent(&mut self, event: MessageSent, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    // Equivalent: a clear is the read side's; `crate::apply` changes no state
    // for it.
    #[cfg_attr(test, mutants::skip)]
    #[applies(ClearRequested)]
    fn clear_requested(&mut self, event: ClearRequested, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    /// RecordClearHanded: a FACT (the daemon is about to hand a clear to the
    /// engine), so never refused; recorded on a live session, nothing on a
    /// stream with none.
    #[handles_fact(RecordClearHanded)]
    fn clear_handed(&self, fact: RecordClearHanded, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| ClearHanded {
            clear_id: fact.clear_id,
        }))
    }

    // Equivalent: a clear handed is the read side's, as a clear asked is;
    // `crate::apply` changes no state for it.
    #[cfg_attr(test, mutants::skip)]
    /// RecordOneShotHanded: a FACT (the daemon is about to launch a titler),
    /// so never refused; recorded on a live session, nothing on a stream
    /// with none.
    #[handles_fact(RecordOneShotHanded)]
    fn one_shot_handed(
        &self,
        fact: RecordOneShotHanded,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        record(live(&self.session).ok().map(|_| OneShotHanded {
            retitle: fact.retitle,
            attempt: fact.attempt,
        }))
    }

    // Equivalent: a launch handed is the read side's; `crate::apply` changes
    // no state for it.
    #[cfg_attr(test, mutants::skip)]
    #[applies(OneShotHanded)]
    fn one_shot_handed_applied(&mut self, event: OneShotHanded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(ClearHanded)]
    fn clear_handed_applied(&mut self, event: ClearHanded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(WakeIssued)]
    fn wake_issued(&mut self, event: WakeIssued, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(WakeDisarmed)]
    fn wake_disarmed(&mut self, event: WakeDisarmed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(WakeRedeemed)]
    fn wake_redeemed(&mut self, event: WakeRedeemed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(MessagesDelivered)]
    fn messages_delivered(&mut self, event: MessagesDelivered, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    /// RecordAgentLaunch: a FACT (the description of a launch, on the launched
    /// session's own stream), never refused: it is recorded before the
    /// session's mint, and a resend is the same keyed fact.
    #[handles_fact(RecordAgentLaunch)]
    fn agent_launch(&self, fact: RecordAgentLaunch, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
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
    #[handles_fact(RecordChildAdmission)]
    fn child_admission(
        &self,
        fact: RecordChildAdmission,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        if self.session.admission.is_some() {
            return Ok(FactEmit::none());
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
            .filter(|launch| {
                recorded.internal
                    && self.session.harp.is_empty()
                    && crate::runner_hosts(&launch.engine)
            })
            .map(|launch| daemon::mint_of(launch, &recorded))
            .and_then(|mint| {
                session_minted(&self.session, false, &mint)
                    .ok()
                    .map(|m| (m, mint))
            });
        let mut events = vec![pack_message(&recorded)];
        if let Some((minted, mint)) = mint {
            events.push(pack_message(&minted));
            events.push(pack_message(&lifeline::first_owed(&mint.runtime)));
        }
        Ok(FactEmit::of(events))
    }

    #[applies(ChildAdmissionRecorded)]
    fn child_admission_recorded(&mut self, event: ChildAdmissionRecorded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(ChildAdmitted)]
    fn child_admitted(&mut self, event: ChildAdmitted, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(AgentLaunched)]
    fn agent_launched(&mut self, event: AgentLaunched, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(ChildLaunched)]
    fn child_launched(&mut self, event: ChildLaunched, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(ChildLaunchFailed)]
    fn child_launch_failed(&mut self, event: ChildLaunchFailed, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(ChildEnded)]
    fn child_ended(&mut self, event: ChildEnded, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }

    #[applies(ChildForgotten)]
    fn child_forgotten(&mut self, event: ChildForgotten, page: &PageContext) {
        fold(&mut self.session, event.into(), page);
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
pub(crate) mod tests;
