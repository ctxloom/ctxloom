//! The run aggregate on angzarr-embedded's markup: one run per incarnation.
//!
//! Commands are refusable (enqueue, queue a turn, request a stop). Facts are
//! what already happened and are never refused (owner ruling 2026-11-04, item
//! 16, totality): a fact the run cannot use records nothing. A run ends exactly
//! once. A run holds no credential (owner ruling s4-Q3: the hook bearer's
//! digest went with the per-run listener).

// The `#[aggregate]` macro generates the run's fact enum from its handlers, and
// every fact is `Record*` (the naming rule, OD-53), so its variants share
// the prefix by design.
#![allow(clippy::enum_variant_names)]

use angzarr_embedded::markup::{
    pack_message, Bug, Context, DomainMessage, Emit, FactEmit, Failed, PageContext, Refuses,
    Report, Snapshots, Unrefusable,
};
use angzarr_embedded_macros::{aggregate, applies, handles_cmd, handles_fact};

use crate::asks;
use crate::grants;
use crate::refusal::refuse;
use crate::DistillAnswered;
use crate::{
    apply, run_root, ClearFed, ClearQueued, CredentialKind, DistillWritten, EndCause, EnqueueRun,
    FeedGaveUp, FeedRefused, FinalReportedRecorded, LaunchPrepared, LoadoutRecorded, QueueClear,
    QueueTurn, RecordClearFed, RecordDistillWritten, RecordFeedRefused, RecordFinalReported,
    RecordLaunchFailed, RecordLaunchOrphaned, RecordLaunchPrepared, RecordLoadout,
    RecordRunCredential, RecordRunExited, RecordRunNoticed, RecordRunnerAttached, RecordRunnerLost,
    RecordRunnerStarted, RecordSummaryReported, RecordTitleWritten, RecordTurnCompleted,
    RecordTurnCut, RecordTurnFailed, RecordTurnFed, RecordTurnStarted, RequestStop, RunCommand,
    RunCredentialIssued, RunDiagnosis, RunEnded, RunEnqueued, RunEvent, RunNoticed, RunRejection,
    RunState, RunnerAttachedRecorded, RunnerStartedRecorded, StopRequested,
    SummaryReportedRecorded, TitleAnswered, TitleWritten, TurnCompletedRecorded,
    TurnFailedRecorded, TurnFed, TurnInterrupted, TurnQueued, TurnStartedRecorded,
};
use crate::{DAEMON_HOLDERS, LEASE_EXPIRED, LOST_TURN};
// What the engine's hooks observed (`capture.proto`).
use crate::{
    AssistantTextShown, CaptureGapped, Compacted, ConversationCleared, ElicitationAnswered,
    ElicitationAsked, EngineSessionEnded, InstructionsLoaded, Notified, PromptExpanded,
    PromptSubmitted, RecordAssistantText, RecordCaptureGap, RecordCompaction,
    RecordConversationCleared, RecordElicitationAnswered, RecordElicitationAsked,
    RecordEngineSessionEnded, RecordEngineTurnFailed, RecordInstructionsLoaded, RecordNotified,
    RecordPromptExpanded, RecordPromptSubmitted, RecordSubagentStarted, RecordSubagentStopped,
    RecordTaskCompleted, RecordTaskCreated, RecordToolCall, RecordToolDenied, RecordToolFailed,
    RecordToolStarted, RecordTurnEnded, SubagentStarted, SubagentStopped, TaskCompleted,
    TaskCreated, ToolCalled, ToolDenied, ToolFailed, ToolStarted, TurnEnded, TurnFailed,
};

/// What a cut nobody asked for is told as: a failure of the engine.
const UNASKED_CUT: &str = "the engine cut a turn nobody asked it to";
use crate::{
    AlreadyEnqueued, NoRun, NotItsStream, NotTheOpenIncarnation, RunIsEnded, StoppedBeforeEnqueue,
    TurnInFlight,
};
use crate::{
    AnswerRunAsk, AskIsSettled, AskMessageNotRelayed, AskOptionNotOffered, AskUnknown,
    GrantExtended, GrantMalformed, NeedsRelaunch, RecordRunAskWithdrawn, RecordRunAsked,
    RequestGrant, RunAskAnswered, RunAskExpired, RunAskWithdrawn, RunAsked,
};
use crate::{
    CredentialEvidence, FileOnlyCredential, LaunchRefusals, NoCredential, NoPrompt, Refusal,
    RunMode, UnknownEngine, UntrustedProjectSettings,
};
use crate::{
    HolderNotified, InterruptRequested, LaunchFinding, LeaseGraced, LeaseReleased, LeaseRenewed,
    LeaseTaken, MessagesJoined, NotifyHolder, RecordLeaseLapsed, RecordLeaseReleased,
    RecordLeaseTaken, TurnDelivery,
};
use scheduler::RecordAlarmReached;

/// The instant the page was recorded.
fn recorded_of(page: &PageContext) -> Option<angzarr_embedded::Timestamp> {
    page.meta.and_then(|meta| meta.recorded_at)
}

/// What the turn gate decided for a queued message.
enum TurnDecision {
    /// A steer, taken into the turn in flight.
    Join(MessagesJoined),
    /// A turn queued, with the cut of the turn in flight it asks, if any.
    Queue(Option<InterruptRequested>, TurnQueued),
}

/// The run aggregate: one run, folded from its stream.
#[derive(Clone, Debug, Default)]
pub struct RunAggregate {
    run: RunState,
}

impl RunAggregate {
    /// The folded run.
    pub fn state(&self) -> &RunState {
        &self.run
    }
}

impl RunAggregate {
    /// Whether an enqueue has been folded.
    fn enqueued(&self) -> bool {
        self.run.mode.is_some()
    }

    /// The turn a completed or failed fact ends: the open turn holding the
    /// first of its messages (the stream's own number, never the runner's),
    /// else the number the fact names (a turn of no message).
    fn resolved_turn(&self, named: u64, message_ids: &[String]) -> u64 {
        message_ids
            .first()
            .and_then(|id| self.run.turns.iter().find(|t| t.message_ids.contains(id)))
            .map_or(named, |open| open.turn)
    }

    /// Whether the run can still take an observation: enqueued, not ended.
    fn live(&self) -> bool {
        self.enqueued() && self.run.ended.is_none()
    }

    /// The lease, when it is held by `holder` on a live run.
    fn held_by(&self, holder: &str) -> Option<&crate::Lease> {
        self.run
            .lease
            .as_ref()
            .filter(|lease| self.live() && lease.holder == holder)
    }

    /// The turn gate (S-b): none after the end, and one before the enqueue
    /// (the turn waits for its run); one turn in flight, which a steer joins
    /// (its messages ride the turn, nothing queued), behind which an
    /// interrupt or an urgent is queued, asking the turn in flight to be cut
    /// once; a wake waits, unless the run is a terminal's, whose turns are
    /// observed and not gated.
    fn decide_turn(&self, cmd: QueueTurn) -> Result<TurnDecision, RunRejection> {
        if !self.enqueued() {
            return Err(RunRejection::NoRun);
        }
        if self.run.ended.is_some() {
            return Err(RunRejection::Ended);
        }
        let mut interrupt = None;
        match self.run.turns.first() {
            None => {}
            Some(head) if cmd.delivery == TurnDelivery::Steer => {
                return Ok(TurnDecision::Join(MessagesJoined {
                    turn: head.turn,
                    message_ids: cmd.message_ids,
                    requester: cmd.requester,
                }));
            }
            Some(head)
                if matches!(cmd.delivery, TurnDelivery::Interrupt | TurnDelivery::Urgent) =>
            {
                interrupt = (!head.interrupt_requested).then(|| InterruptRequested {
                    turn: head.turn,
                    message_ids: head.message_ids.clone(),
                    requester: cmd.requester.clone(),
                });
            }
            Some(_) if self.run.face == Some(crate::Face::Terminal) => {}
            Some(head) => return Err(RunRejection::TurnInFlight { turn: head.turn }),
        }
        let queued = TurnQueued {
            prompt_ref: cmd.prompt_ref,
            resume: cmd.resume,
            message_ids: cmd.message_ids,
            delivery: cmd.delivery,
            session: cmd.session,
            requester: cmd.requester,
        };
        Ok(TurnDecision::Queue(interrupt, queued))
    }

    /// The stop request: recorded once, before the enqueue too (the enqueue is
    /// then refused); an ended run has nothing left to stop and a second
    /// request changes nothing.
    fn decide_stop(&self, cmd: RequestStop) -> Option<StopRequested> {
        let stoppable = self.run.ended.is_none() && !self.run.stop_requested;
        stoppable.then_some(StopRequested {
            reason: cmd.reason,
            requester: cmd.requester,
            cause: cmd.cause,
        })
    }

    /// The end of the run, once: `None` when it is not live.
    fn end(
        &self,
        cause: EndCause,
        exit_code: Option<i32>,
        detail: String,
        diagnosis: RunDiagnosis,
    ) -> Option<RunEnded> {
        self.live().then_some(RunEnded {
            cause,
            exit_code,
            detail,
            code: diagnosis.code,
            args: diagnosis.args,
            refusals: diagnosis.refusals,
            notices: diagnosis.notices,
            exit_status: diagnosis.exit_status,
            session: self.run.session.clone(),
            stop_cause: self.run.stop_cause.clone(),
            native_bound: self.run.native_bound,
            incarnation: self.run.incarnation,
            unfinished: self.run.unfinished(),
            unfinished_messages: self.run.unfinished_messages(),
            viewed_trees: self.run.viewed_trees.clone(),
        })
    }
}

/// The enqueue: once, on its own derived stream.
fn decide_enqueue(
    enqueued: bool,
    stop_requested: bool,
    ctx: &Context,
    cmd: EnqueueRun,
) -> Result<RunEnqueued, RunRejection> {
    // The folded state, never the router's `had_prior_events`: a purge's
    // tombstone leaves a stream with an event and no run.
    if enqueued {
        return Err(RunRejection::AlreadyEnqueued);
    }
    if stop_requested {
        return Err(RunRejection::StoppedBeforeEnqueue);
    }
    if ctx.root() != Some(&run_root(&cmd.session, cmd.incarnation)) {
        return Err(RunRejection::NotItsStream);
    }
    // The one-open-run rule (the session's stream decides which incarnation is
    // open): a run is enqueued for that one alone.
    if let Some(open) = cmd.open_incarnation.filter(|open| *open != cmd.incarnation) {
        return Err(RunRejection::NotTheOpenIncarnation {
            incarnation: cmd.incarnation,
            open,
        });
    }
    launchable(&cmd)?;
    Ok(RunEnqueued {
        session: cmd.session,
        incarnation: cmd.incarnation,
        mode: cmd.mode,
        grant: cmd.grant,
        spec: cmd.spec,
        face: cmd.face,
        owner: cmd.owner,
        harp: cmd.harp,
        engine: cmd.engine,
        location: cmd.location,
    })
}

/// The pre-launch checks, judged on the command's evidence (owner rulings 73,
/// 73a-73h), in their order: the prompt (a one-shot's), the engine, then a
/// child's credential, which an engine nobody drives has no policy for (73d).
/// There is no posture check (owner ruling 134: ctxloom has no posture of its
/// own; an engine's permissions are its own document).
/// One failure is its own refusal; two or more, or one beside the plan's
/// fatal findings, are one `LaunchRefusals` holding each in that order, and
/// the findings alone are an empty one (they are the library's to say).
fn launchable(cmd: &EnqueueRun) -> Result<(), RunRejection> {
    let mut refusals = Vec::new();
    if cmd.mode == RunMode::OneShot && !cmd.prompt_given {
        refusals.push(RunRejection::NoPrompt);
    }
    let driven = cmd.drivable_engines.contains(&cmd.engine);
    if !driven {
        refusals.push(RunRejection::UnknownEngine {
            name: cmd.engine.clone(),
            known: cmd.drivable_engines.join(", "),
        });
    }
    if driven {
        refusals.extend(credential(&cmd.engine, &cmd.credential));
    }
    // The last check (owner Q9): the untrusted project-only settings this
    // launch reads (step 8 U2, ruling 142).
    if !cmd.untrusted_settings.is_empty() {
        let mut paths = cmd.untrusted_settings.clone();
        paths.sort();
        paths.dedup();
        refusals.push(RunRejection::UntrustedProjectSettings {
            paths: paths.join(", "),
        });
    }
    match (refusals.len(), cmd.fatal_findings) {
        (0, 0) => Ok(()),
        (1, 0) => Err(refusals.remove(0)),
        (_, fatal_findings) => Err(RunRejection::LaunchRefused {
            refusals,
            fatal_findings,
            findings: cmd
                .fatal
                .iter()
                .map(|finding| LaunchFinding {
                    text: finding.text.clone(),
                    remedy: finding.remedy.clone(),
                    finding: finding.finding.clone(),
                })
                .collect(),
        }),
    }
}

/// The pre-launch checks of `cmd` as its enqueue decides them (rulings 73,
/// 73a-73h), judged on its evidence alone and before anything is recorded:
/// a child's launch is judged so when its hand-off is made (S10), so a
/// refused launch leaves nothing. The typed refusal the enqueue would answer,
/// and the status its message declares; none when every check passes.
pub fn pre_launch_refusal(
    cmd: &EnqueueRun,
) -> Option<(
    angzarr_embedded::markup::TypedRefusal,
    angzarr_embedded::markup::BusinessStatus,
)> {
    match enqueue_refusal(launchable(cmd).err()?) {
        Failed::Rejected { rejection, status } => Some((rejection.into(), status)),
        // The checks raise refusals alone.
        _ => None,
    }
}

/// A child's credential refusal, if it has one: a source that is a file
/// alone serves no child (ruling 53); otherwise one of the variables it
/// would be given one by must be set, unless its engine asks for none.
fn credential(engine: &str, evidence: &CredentialEvidence) -> Option<RunRejection> {
    if evidence.file_only {
        return Some(RunRejection::FileOnlyCredential {
            engine: engine.to_string(),
            variables: evidence.builtin_variables.join(", "),
        });
    }
    (!evidence.accepted_variables.is_empty() && !evidence.accepted_set).then(|| {
        RunRejection::NoCredential {
            engine: engine.to_string(),
            variables: evidence.accepted_variables.join(", "),
        }
    })
}

/// The event of a fact the run could use, recorded; none when it could not.
fn recorded<E: DomainMessage>(event: Option<E>) -> Result<FactEmit<RunAggregate>, Bug> {
    Ok(FactEmit::of(event.map(|event| pack_message(&event))))
}

/// What the enqueue refuses with for `rejection`: its typed message, under
/// the status the message declares.
pub(crate) fn enqueue_refusal(
    rejection: RunRejection,
) -> Failed<Refuses<RunAggregate, EnqueueRun>> {
    if let RunRejection::LaunchRefused {
        refusals,
        fatal_findings,
        findings,
    } = rejection
    {
        return Failed::Rejected {
            rejection: Refuses::<RunAggregate, EnqueueRun>::from(launch_refused(
                refusals,
                fatal_findings,
                findings,
            )),
            status: <LaunchRefusals as Refusal>::REFUSAL_STATUS,
        };
    }
    refuse!(
        RunRejection,
        rejection,
        Refuses<RunAggregate, EnqueueRun>,
        [
            AlreadyEnqueued => AlreadyEnqueued,
            StoppedBeforeEnqueue => StoppedBeforeEnqueue,
            NotTheOpenIncarnation{incarnation, open} => NotTheOpenIncarnation,
            NotItsStream => NotItsStream,
            NoCredential{engine, variables} => NoCredential,
            FileOnlyCredential{engine, variables} => FileOnlyCredential,
            UntrustedProjectSettings{paths} => UntrustedProjectSettings,
            NoPrompt => NoPrompt,
            UnknownEngine{name, known} => UnknownEngine
        ]
    )
}

/// The aggregate's message: each refusal in the field of its kind, in check
/// order (one field per kind, so the fields' order is the checks').
fn launch_refused(
    refusals: Vec<RunRejection>,
    fatal_findings: u32,
    findings: Vec<LaunchFinding>,
) -> LaunchRefusals {
    let mut message = LaunchRefusals {
        no_prompt: Vec::new(),
        unknown_engine: Vec::new(),
        no_credential: Vec::new(),
        file_only_credential: Vec::new(),
        fatal_findings,
        untrusted_project_settings: Vec::new(),
        findings: findings
            .into_iter()
            .map(
                |LaunchFinding {
                     text,
                     remedy,
                     finding,
                 }| crate::FatalFinding {
                    text,
                    remedy,
                    finding,
                },
            )
            .collect(),
    };
    for refusal in refusals {
        match refusal {
            RunRejection::NoPrompt => message.no_prompt.push(NoPrompt {}),
            RunRejection::UnknownEngine { name, known } => {
                message.unknown_engine.push(UnknownEngine { name, known });
            }
            RunRejection::NoCredential { engine, variables } => {
                message
                    .no_credential
                    .push(NoCredential { engine, variables });
            }
            RunRejection::FileOnlyCredential { engine, variables } => message
                .file_only_credential
                .push(FileOnlyCredential { engine, variables }),
            RunRejection::UntrustedProjectSettings { paths } => message
                .untrusted_project_settings
                .push(UntrustedProjectSettings { paths }),
            // The checks raise nothing else.
            _ => {}
        }
    }
    message
}
/// The shape of the anchor this build writes and restores: 2 held each open
/// turn's `started` and `fed`, 3 held the clears queued, 4 held each open turn's messages with their delivery and requester, 5 holds the refusal counts. An anchor of a lower one is refused, and the run
/// refolds from its events.
const ANCHOR_SCHEMA: u32 = 5;

/// Snapshots the folded run as its anchor, which holds every field of it.
impl Snapshots for RunAggregate {
    type Anchor = crate::generated::RunState;

    fn snapshot(&self) -> Option<Self::Anchor> {
        Some(anchor_of(&self.run))
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
        if anchor.schema < ANCHOR_SCHEMA {
            // A snapshot of an earlier shape lacks what the fold of the open
            // turns now holds (`started`, `fed`): the run refolds from its
            // events instead. A snapshot is derived data, so nothing is
            // migrated.
            return Err(Report::of(&angzarr_embedded::NotSnapshotted::of::<
                <<Self as Snapshots>::Anchor as angzarr_embedded::markup::DomainMessage>::Wire,
            >()));
        }
        self.run = state_of(anchor);
        Ok(())
    }
}

/// The run as its anchor.
pub(crate) fn anchor_of(run: &RunState) -> crate::generated::RunState {
    crate::generated::RunState {
        session: run.session.clone(),
        incarnation: run.incarnation,
        mode: run.mode,
        face: run.face,
        owner: run.owner.clone(),
        harp: run.harp.clone(),
        engine: run.engine.clone(),
        schema: ANCHOR_SCHEMA,
        loadout: run.loadout.clone(),
        loadout_epoch: run.loadout_epoch,
        viewed_trees: run.viewed_trees.clone(),
        runner_attached: run.runner_attached,
        runner_started: run.runner_started.clone(),
        launch_prepared: run.launch_prepared,
        turn_in_flight: run.turn_in_flight,
        turns: run
            .turns
            .iter()
            .map(|open| crate::generated::OpenTurnState {
                turn: open.turn,
                message_ids: open.message_ids.clone(),
                joined: open.joined.clone(),
                delivery: open.delivery,
                interrupt_requested: open.interrupt_requested,
                interrupted_by: open.interrupted_by.clone(),
                started: open.started,
                fed: open.fed.clone(),
                messages: open.messages.clone(),
            })
            .collect(),
        stop_requested: run.stop_requested,
        stop_cause: run.stop_cause.clone(),
        stop_requester: run.stop_requester.clone(),
        summaries: run.summaries,
        clears: run.clears.clone(),
        refusals: run.refusals.clone().into_iter().collect(),
        final_reported: run.final_reported,
        ended: run.ended,
        grant: run.grant.clone(),
        lease: run
            .lease
            .as_ref()
            .map(|lease| crate::generated::LeaseState {
                holder: lease.holder.clone(),
                ttl_seconds: lease.ttl_seconds,
                expires: lease.expires,
            }),
        told: run.told.clone(),
        distill: run.distill.clone(),
        answer: run.answer.clone(),
        distill_written: run.distill_written,
        title: run.title.clone(),
        title_written: run.title_written,
        noticed: run.noticed,
        bootstrap_digest: run.bootstrap_digest.clone(),
        attach_digest: run.attach_digest.clone(),
        native_bound: run.native_bound,
        asks: run.asks.iter().map(asks::anchor_of).collect(),
    }
}

/// The run an anchor holds.
pub(crate) fn state_of(anchor: crate::generated::RunState) -> RunState {
    RunState {
        session: anchor.session,
        incarnation: anchor.incarnation,
        mode: anchor.mode,
        face: anchor.face,
        owner: anchor.owner,
        harp: anchor.harp,
        engine: anchor.engine,
        loadout: anchor.loadout,
        loadout_epoch: anchor.loadout_epoch,
        viewed_trees: anchor.viewed_trees,
        runner_attached: anchor.runner_attached,
        runner_started: anchor.runner_started,
        launch_prepared: anchor.launch_prepared,
        turn_in_flight: anchor.turn_in_flight,
        turns: anchor
            .turns
            .into_iter()
            .map(|open| crate::OpenTurn {
                turn: open.turn,
                message_ids: open.message_ids,
                joined: open.joined,
                delivery: open.delivery,
                interrupt_requested: open.interrupt_requested,
                interrupted_by: open.interrupted_by,
                started: open.started,
                fed: open.fed,
                messages: open.messages,
            })
            .collect(),
        stop_requested: anchor.stop_requested,
        stop_cause: anchor.stop_cause,
        stop_requester: anchor.stop_requester,
        summaries: anchor.summaries,
        clears: anchor.clears,
        refusals: anchor.refusals.into_iter().collect(),
        final_reported: anchor.final_reported,
        ended: anchor.ended,
        grant: anchor.grant,
        lease: anchor.lease.map(|lease| crate::Lease {
            holder: lease.holder,
            ttl_seconds: lease.ttl_seconds,
            expires: lease.expires,
        }),
        told: anchor.told,
        distill: anchor.distill,
        answer: anchor.answer,
        distill_written: anchor.distill_written,
        title: anchor.title,
        title_written: anchor.title_written,
        noticed: anchor.noticed,
        bootstrap_digest: anchor.bootstrap_digest,
        attach_digest: anchor.attach_digest,
        native_bound: anchor.native_bound,
        asks: anchor.asks.into_iter().map(asks::ask_of).collect(),
    }
}

/// A SHA-256 digest's length in bytes.
const DIGEST_LEN: usize = 32;

#[aggregate(domain = "runs", command = RunCommand, event = RunEvent)]
impl RunAggregate {
    /// Enqueue the run: once, on its own derived stream.
    #[handles_cmd(
        EnqueueRun,
        refuses(
            AlreadyEnqueued,
            NotItsStream,
            NoCredential,
            FileOnlyCredential,
            NoPrompt,
            UnknownEngine,
            UntrustedProjectSettings,
            LaunchRefusals,
            StoppedBeforeEnqueue,
            NotTheOpenIncarnation
        )
    )]
    // The refusal is the generated `Refuses` choice, which holds
    // `LaunchRefusals` by value (four lists of refusals): the
    // markup's type, not one this crate can box.
    #[allow(clippy::result_large_err)]
    fn enqueue(
        &self,
        cmd: EnqueueRun,
        ctx: &Context,
    ) -> Result<RunEnqueued, Failed<Refuses<Self, EnqueueRun>>> {
        decide_enqueue(self.enqueued(), self.run.stop_requested, ctx, cmd).map_err(enqueue_refusal)
    }

    /// Queue a turn: none before the run is enqueued or after its end, one in
    /// flight, a steer joining it, an interrupt or an urgent behind it
    /// cutting it.
    #[handles_cmd(QueueTurn, refuses(RunIsEnded, TurnInFlight, NoRun))]
    fn queue_turn(
        &self,
        cmd: QueueTurn,
        ctx: &Context,
    ) -> Result<Emit<Self>, Failed<Refuses<Self, QueueTurn>>> {
        let _ = ctx;
        let decision = self.decide_turn(cmd).map_err(|rejection| {
            refuse!(
                RunRejection,
                rejection,
                Refuses<Self, QueueTurn>,
                [NoRun => NoRun, Ended => RunIsEnded, TurnInFlight{turn} => TurnInFlight]
            )
        })?;
        Ok(match decision {
            TurnDecision::Join(joined) => Emit::of(joined),
            TurnDecision::Queue(Some(interrupt), queued) => {
                Emit::of(interrupt).then(move |_: &Self, _: &Context| {
                    Ok::<_, Failed<Refuses<Self, QueueTurn>>>(queued)
                })
            }
            TurnDecision::Queue(None, queued) => Emit::of(queued),
        })
    }

    /// Ask the run to stop: recorded once; the run ends later, by its exit.
    #[handles_cmd(RequestStop)]
    fn request_stop(
        &self,
        cmd: RequestStop,
        ctx: &Context,
    ) -> Result<Option<StopRequested>, Failed<Unrefusable>> {
        let _ = ctx;
        Ok(self.decide_stop(cmd))
    }

    /// Tell the run's holder something for its human: once per distinct
    /// text, while the run lives.
    #[handles_cmd(NotifyHolder, refuses(NoRun, RunIsEnded))]
    fn notify_holder(
        &self,
        cmd: NotifyHolder,
        ctx: &Context,
    ) -> Result<Option<HolderNotified>, Failed<Refuses<Self, NotifyHolder>>> {
        let _ = ctx;
        let refused = if !self.enqueued() {
            Some(RunRejection::NoRun)
        } else if self.run.ended.is_some() {
            Some(RunRejection::Ended)
        } else {
            None
        };
        if let Some(rejection) = refused {
            return Err(refuse!(
                RunRejection,
                rejection,
                Refuses<Self, NotifyHolder>,
                [NoRun => NoRun, Ended => RunIsEnded]
            ));
        }
        let again = self.run.told.as_deref() == Some(cmd.text.as_str());
        Ok((!again).then_some(HolderNotified { text: cmd.text }))
    }

    /// Queue a clear of the engine's conversation: once per clear id, on a live
    /// run.
    #[handles_cmd(QueueClear, refuses(RunIsEnded, NoRun))]
    fn queue_clear(
        &self,
        cmd: QueueClear,
        ctx: &Context,
    ) -> Result<Option<ClearQueued>, Failed<Refuses<Self, QueueClear>>> {
        let _ = ctx;
        let refused = if !self.enqueued() {
            Some(RunRejection::NoRun)
        } else if self.run.ended.is_some() {
            Some(RunRejection::Ended)
        } else {
            None
        };
        if let Some(rejection) = refused {
            return Err(refuse!(
                RunRejection,
                rejection,
                Refuses<Self, QueueClear>,
                [NoRun => NoRun, Ended => RunIsEnded]
            ));
        }
        let again = self.run.clears.contains(&cmd.clear_id);
        Ok((!again).then_some(ClearQueued {
            clear_id: cmd.clear_id,
            session: cmd.session,
        }))
    }

    /// The clear was handed to the runner: a fact of the run, recorded on an
    /// enqueued run, ended or not, as the fed record is.
    #[handles_fact(RecordClearFed)]
    fn clear_fed(&self, fact: RecordClearFed, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(ClearFed {
            clear_id: fact.clear_id,
        }))
    }

    #[handles_fact(RecordRunnerAttached)]
    fn runner_attached(
        &self,
        fact: RecordRunnerAttached,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.live().then_some(RunnerAttachedRecorded {
            runner_id: fact.runner_id,
            protocol: fact.protocol,
        }))
    }

    /// The digest of a credential the daemon issued the run's runner: recorded
    /// once per kind while the run is live. A digest is a SHA-256, never a
    /// token.
    #[handles_fact(RecordRunCredential)]
    fn credential_issued(
        &self,
        fact: RecordRunCredential,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let held = match fact.kind {
            CredentialKind::Bootstrap => &self.run.bootstrap_digest,
            CredentialKind::Attach => &self.run.attach_digest,
        };
        let due = self.live() && held.is_none() && fact.digest.len() == DIGEST_LEN;
        recorded(due.then_some(RunCredentialIssued {
            kind: fact.kind,
            digest: fact.digest,
        }))
    }

    /// The terminal launch prepared for the run's frontend: recorded once,
    /// while the run is live.
    #[handles_fact(RecordLaunchPrepared)]
    fn launch_prepared(
        &self,
        fact: RecordLaunchPrepared,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(
            (self.live() && !self.run.launch_prepared).then_some(LaunchPrepared {
                launch: fact.launch,
            }),
        )
    }

    #[applies(LaunchPrepared)]
    fn launch_prepared_recorded(&mut self, event: LaunchPrepared, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    /// What a distill run's answer came to: recorded once, for a run whose
    /// purpose is a distill's and that has an answer.
    #[handles_fact(RecordDistillWritten)]
    fn distill_written(
        &self,
        fact: RecordDistillWritten,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let due =
            self.run.distill.is_some() && self.run.answer.is_some() && !self.run.distill_written;
        recorded(due.then_some(DistillWritten {
            end: fact.end,
            notices: fact.notices,
            session: self.run.session.clone(),
        }))
    }

    /// What a titler run's answer came to: recorded once, for a run whose
    /// purpose is a title's and that has an answer.
    #[handles_fact(RecordTitleWritten)]
    fn title_written(
        &self,
        fact: RecordTitleWritten,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let due = self.run.title.is_some() && self.run.answer.is_some() && !self.run.title_written;
        recorded(due.then_some(TitleWritten {
            applied: fact.applied,
        }))
    }

    #[applies(TitleWritten)]
    fn title_written_recorded(&mut self, event: TitleWritten, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(TitleAnswered)]
    fn title_answered_applied(&mut self, event: TitleAnswered, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(DistillAnswered)]
    fn distill_answered_applied(&mut self, event: DistillAnswered, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(DistillWritten)]
    fn distill_written_recorded(&mut self, event: DistillWritten, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    /// What the daemon says of a run after its end: recorded once, for a run
    /// that was enqueued, apart from the end.
    #[handles_fact(RecordRunNoticed)]
    fn run_noticed(&self, fact: RecordRunNoticed, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let due = self.run.mode.is_some() && !self.run.noticed;
        recorded(due.then_some(RunNoticed {
            notices: fact.notices,
        }))
    }

    #[applies(RunNoticed)]
    fn run_noticed_recorded(&mut self, event: RunNoticed, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    /// The launcher made the runner's process: recorded while the run is live.
    #[handles_fact(RecordRunnerStarted)]
    fn runner_started(
        &self,
        fact: RecordRunnerStarted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.live().then_some(RunnerStartedRecorded {
            runtime: fact.runtime,
            workspace: fact.workspace,
            pid: fact.pid,
        }))
    }

    #[handles_fact(RecordTurnStarted)]
    fn turn_started(&self, fact: RecordTurnStarted, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let turn = self.resolved_turn(fact.turn, &fact.message_ids);
        recorded(self.enqueued().then_some(TurnStartedRecorded {
            turn,
            message_ids: fact.message_ids,
        }))
    }

    /// The daemon fed a turn's (or a join's) messages to the child's LLM:
    /// recorded on an enqueued run, ended or not (a fed record states the
    /// past: the run may have ended between the feed and it). The aggregate
    /// folds nothing from it; the pending-messages buffer drops what it names.
    #[handles_fact(RecordTurnFed)]
    fn turn_fed(&self, fact: RecordTurnFed, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(TurnFed {
            turn: fact.turn,
            message_ids: fact.message_ids,
        }))
    }

    /// The engine refused messages the feed gave it: recorded on an enqueued
    /// run, ended or not, as the fed record is. The aggregate folds nothing
    /// from it; the run feed owes the messages again.
    #[handles_fact(RecordFeedRefused)]
    fn feed_refused(&self, fact: RecordFeedRefused, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        if !self.enqueued() {
            return recorded::<FeedRefused>(None);
        }
        // A message refused `FEED_GIVE_UP_AFTER` times in a row is given up:
        // the session holds it as a new delivery.
        let given_up: Vec<String> = fact
            .message_ids
            .iter()
            .filter(|id| {
                self.run.refusals.get(*id).copied().unwrap_or(0) + 1 >= crate::FEED_GIVE_UP_AFTER
            })
            .cloned()
            .collect();
        let gave = (!given_up.is_empty()).then(|| FeedGaveUp {
            turn: fact.turn,
            messages: given_up
                .iter()
                .filter_map(|id| {
                    self.run
                        .turns
                        .iter()
                        .flat_map(|open| open.messages.iter())
                        .find(|message| &message.message_id == id)
                        .cloned()
                })
                .collect(),
            message_ids: given_up,
            session: self.run.session.clone(),
        });
        let refused = FeedRefused {
            turn: fact.turn,
            message_ids: fact.message_ids,
            held_lost: fact.held_lost,
        };
        Ok(FactEmit::of(
            std::iter::once(pack_message(&refused)).chain(gave.map(|gave| pack_message(&gave))),
        ))
    }

    /// The loadout the run's context was assembled from, recorded on a live
    /// run; nothing before the enqueue or after the end.
    #[handles_fact(RecordLoadout)]
    fn loadout(&self, fact: RecordLoadout, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.live().then_some(LoadoutRecorded {
            epoch: fact.epoch,
            loadout: fact.loadout,
            session: self.run.session.clone(),
        }))
    }

    #[handles_fact(RecordTurnCompleted)]
    fn turn_completed(
        &self,
        fact: RecordTurnCompleted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        if !self.enqueued() {
            return recorded::<TurnCompletedRecorded>(None);
        }
        let turn = self.resolved_turn(fact.turn, &fact.message_ids);
        let addressed = crate::answers::addressed(&self.run, &fact.answer);
        let completed = TurnCompletedRecorded {
            turn,
            native_key: fact.native_key,
            exit_code: fact.exit_code,
            message_ids: fact.message_ids,
            answer: fact.answer,
            session: self.run.session.clone(),
            owner: self.run.owner.clone(),
            harp: self.run.harp.clone(),
            engine: self.run.engine.clone(),
            incarnation: self.run.incarnation,
            ..Default::default()
        };
        Ok(FactEmit::of(
            std::iter::once(pack_message(&completed)).chain(addressed),
        ))
    }

    #[handles_fact(RecordTurnFailed)]
    fn turn_failed(&self, fact: RecordTurnFailed, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let turn = self.resolved_turn(fact.turn, &fact.message_ids);
        recorded(self.enqueued().then_some(TurnFailedRecorded {
            turn,
            class: fact.class,
            detail: fact.detail,
            message_ids: fact.message_ids,
            session: self.run.session.clone(),
            owner: self.run.owner.clone(),
            harp: self.run.harp.clone(),
            engine: self.run.engine.clone(),
            incarnation: self.run.incarnation,
        }))
    }

    /// The engine cut a turn: interrupted when the run's own record says
    /// someone asked (an interrupt naming the turn, else the run's stop), a
    /// real failure when nobody did.
    #[handles_fact(RecordTurnCut)]
    fn turn_cut(&self, fact: RecordTurnCut, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        if !self.enqueued() {
            return recorded::<TurnFailedRecorded>(None);
        }
        let turn = self.resolved_turn(fact.turn, &fact.message_ids);
        let open = self.run.turns.iter().find(|t| t.turn == turn);
        let asked = match open {
            Some(open) if open.interrupt_requested => {
                Some(("interrupted".to_string(), open.interrupted_by.clone()))
            }
            _ if self.run.stop_requested => {
                Some((self.run.stop_cause.clone(), self.run.stop_requester.clone()))
            }
            _ => None,
        };
        match asked {
            Some((cause, requester)) => recorded(Some(TurnInterrupted {
                turn,
                message_ids: fact.message_ids,
                requester,
                cause,
                output: fact.output,
                session: self.run.session.clone(),
                owner: self.run.owner.clone(),
                harp: self.run.harp.clone(),
                engine: self.run.engine.clone(),
                incarnation: self.run.incarnation,
            })),
            None => recorded(Some(TurnFailedRecorded {
                turn,
                class: crate::TurnFailureClass::EngineError,
                detail: if fact.engine_exited {
                    fact.output
                } else {
                    UNASKED_CUT.to_string()
                },
                message_ids: fact.message_ids,
                session: self.run.session.clone(),
                owner: self.run.owner.clone(),
                harp: self.run.harp.clone(),
                engine: self.run.engine.clone(),
                incarnation: self.run.incarnation,
            })),
        }
    }

    #[handles_fact(RecordRunExited)]
    fn run_exited(&self, fact: RecordRunExited, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let ended = self.end(
            EndCause::RunnerExit,
            Some(fact.code),
            String::new(),
            fact.diagnosis,
        );
        // The run's orderly end lets its holder's lease go first, so no
        // lapse follows an exit.
        let released = ended
            .as_ref()
            .and(self.run.lease.as_ref())
            .map(|_| pack_message(&LeaseReleased {}));
        let withdrawn = asks::withdrawn_with(&self.run, &ended);
        Ok(FactEmit::of(
            released
                .into_iter()
                .chain(withdrawn)
                .chain(ended.map(|ended| pack_message(&ended))),
        ))
    }

    #[handles_fact(RecordLaunchFailed)]
    fn launch_failed(
        &self,
        fact: RecordLaunchFailed,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        asks::recorded_end(
            &self.run,
            self.end(EndCause::LaunchFailed, None, fact.detail, fact.diagnosis),
        )
    }

    /// A started run whose owner is gone (rulings 93, 95): it ends for
    /// runner loss, once.
    #[handles_fact(RecordRunnerLost)]
    fn runner_lost(&self, fact: RecordRunnerLost, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let ended = self
            .end(
                EndCause::RunnerLoss,
                None,
                String::new(),
                RunDiagnosis::default(),
            )
            .map(|mut ended| {
                for owed in fact.unfinished {
                    if !ended.unfinished.contains(&owed.message_id) {
                        ended.unfinished.push(owed.message_id.clone());
                        ended.unfinished_messages.push(owed);
                    }
                }
                ended
            });
        asks::recorded_end(&self.run, ended)
    }

    /// A run owed a runner whose launcher died before starting one (ruling
    /// 100): it ends orphaned, once, and claims no launch failure.
    #[handles_fact(RecordLaunchOrphaned)]
    fn launch_orphaned(
        &self,
        fact: RecordLaunchOrphaned,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = (fact, ctx);
        asks::recorded_end(
            &self.run,
            self.end(
                EndCause::LaunchOrphaned,
                None,
                String::new(),
                RunDiagnosis::default(),
            ),
        )
    }

    /// A model's claim: advisory evidence, recorded and nothing else (owner
    /// ruling 2026-11-04, item 16). Total: it applies in every state.
    #[handles_fact(RecordSummaryReported)]
    fn summary_reported(
        &self,
        fact: RecordSummaryReported,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(SummaryReportedRecorded {
            turn: fact.turn,
            ordinal: fact.ordinal,
            scope: fact.scope,
            text_ref: fact.text_ref,
        }))
    }

    /// A model's final claim: notifies, transitions nothing (it neither ends
    /// the run nor revokes a credential). Total.
    #[handles_fact(RecordFinalReported)]
    fn final_reported(
        &self,
        fact: RecordFinalReported,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(FinalReportedRecorded {
            turn: fact.turn,
            text_ref: fact.text_ref,
        }))
    }

    /// A holder took the run's lease, replacing any (the last take holds).
    #[handles_fact(RecordLeaseTaken)]
    fn lease_taken(&self, fact: RecordLeaseTaken, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(
            (self.live() && fact.ttl_seconds > 0 && !fact.holder.is_empty()).then_some(
                LeaseTaken {
                    holder: fact.holder,
                    ttl_seconds: fact.ttl_seconds,
                },
            ),
        )
    }

    /// The holder let it go.
    #[handles_fact(RecordLeaseReleased)]
    fn lease_released(
        &self,
        fact: RecordLeaseReleased,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.held_by(&fact.holder).map(|_| LeaseReleased {}))
    }

    /// The daemon's liveness watch found the holder of the lease silent for
    /// longer than its time: ends a run whose holder stopped renewing
    /// (runner loss when its runner was started, orphaned when it never was),
    /// the turns still open failed first (S18: after the run's end it records
    /// no turn's end), so their owner is told of each. A lease the daemon
    /// holds is no lapse's to end: a daemon that died leaves it to the next
    /// one's start (which holds `daemon.lock`).
    #[handles_fact(RecordLeaseLapsed)]
    fn lease_lapsed(&self, fact: RecordLeaseLapsed, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let Some(lease) = self.held_by(&fact.holder) else {
            return Ok(FactEmit::of(None));
        };
        if fact.holder.starts_with(DAEMON_HOLDERS) {
            return Ok(FactEmit::of(None));
        }
        let at = ctx.recorded_at();
        let early = lease
            .lapse_due(fact.daemon_started)
            .is_some_and(|due| (at.seconds, at.nanos) < (due.seconds, due.nanos));
        if early {
            return Ok(FactEmit::of(None));
        }
        let cause = match self.run.runner_started {
            Some(_) => EndCause::RunnerLoss,
            None => EndCause::LaunchOrphaned,
        };
        let Some(ended) = self.end(
            cause,
            None,
            LEASE_EXPIRED.to_string(),
            RunDiagnosis::default(),
        ) else {
            return Ok(FactEmit::of(None));
        };
        let failed = self.run.turns.iter().map(|open| {
            pack_message(&TurnFailedRecorded {
                turn: open.turn,
                class: crate::TurnFailureClass::RunnerLost,
                detail: LOST_TURN.to_string(),
                message_ids: open.message_ids.clone(),
                session: self.run.session.clone(),
                owner: self.run.owner.clone(),
                harp: self.run.harp.clone(),
                engine: self.run.engine.clone(),
                incarnation: self.run.incarnation,
            })
        });
        Ok(FactEmit::of(
            failed
                .chain(asks::withdrawn_with(&self.run, &Some(ended.clone())))
                .chain(std::iter::once(pack_message(&ended))),
        ))
    }

    /// An alarm came due: an ask's own expiry denies the ask while it
    /// waits (`asks::decide_expired`). An alarm an earlier store armed for
    /// this run's lease ends nothing and settles: leases no longer arm one
    /// (the daemon's liveness watch ends a lapsed run).
    #[handles_fact(RecordAlarmReached)]
    fn alarm_reached(
        &self,
        fact: RecordAlarmReached,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        Ok(FactEmit::of(asks::decide_expired(&self.run, &fact)))
    }

    /// Answer one of the run's asks with one of its options.
    #[handles_cmd(
        AnswerRunAsk,
        refuses(AskUnknown, AskIsSettled, AskOptionNotOffered, AskMessageNotRelayed)
    )]
    fn answer_ask(
        &self,
        cmd: AnswerRunAsk,
        ctx: &Context,
    ) -> Result<Emit<Self>, Failed<Refuses<Self, AnswerRunAsk>>> {
        let _ = ctx;
        let answered = asks::decide_answer(&self.run, cmd).map_err(asks::answer_refused)?;
        // An allow of a grant ask extends the run's footprint in the same
        // decision that settles it.
        Ok(match grants::extended_by(&self.run, &answered) {
            Some(extended) => Emit::of(answered).then(move |_: &Self, _: &Context| {
                Ok::<_, Failed<Refuses<Self, AnswerRunAsk>>>(extended)
            }),
            None => Emit::of(answered),
        })
    }

    /// The run asks for more than its footprint: held as an ask the user
    /// answers (`grants`).
    #[handles_cmd(RequestGrant, refuses(RunIsEnded, NeedsRelaunch, GrantMalformed))]
    fn request_grant(
        &self,
        cmd: RequestGrant,
        ctx: &Context,
    ) -> Result<Option<RunAsked>, Failed<Refuses<Self, RequestGrant>>> {
        let _ = ctx;
        grants::decide_request(&self.run, self.live(), cmd).map_err(|rejection| {
            refuse!(
                RunRejection,
                rejection,
                Refuses<Self, RequestGrant>,
                [Ended => RunIsEnded, NeedsRelaunch{tree} => NeedsRelaunch, GrantMalformed{why} => GrantMalformed]
            )
        })
    }

    /// The engine asked for permission: held by its request id (`asks`).
    #[handles_fact(RecordRunAsked)]
    fn run_asked(&self, fact: RecordRunAsked, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        Ok(FactEmit::of(asks::decide_asked(
            &self.run,
            self.live(),
            fact,
        )))
    }

    /// The engine cancelled its call: its waiting ask is withdrawn.
    #[handles_fact(RecordRunAskWithdrawn)]
    fn run_ask_withdrawn(
        &self,
        fact: RecordRunAskWithdrawn,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        Ok(FactEmit::of(asks::decide_withdrawn(&self.run, fact)))
    }

    #[applies(RunEnqueued)]
    fn run_enqueued(&mut self, event: RunEnqueued, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(RunCredentialIssued)]
    fn run_credential_issued(&mut self, event: RunCredentialIssued, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(RunnerAttachedRecorded)]
    fn runner_attached_recorded(&mut self, event: RunnerAttachedRecorded, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(RunnerStartedRecorded)]
    fn runner_started_recorded(&mut self, event: RunnerStartedRecorded, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(TurnQueued)]
    fn turn_queued(&mut self, event: TurnQueued, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(MessagesJoined)]
    fn messages_joined(&mut self, event: MessagesJoined, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(InterruptRequested)]
    fn interrupt_requested(&mut self, event: InterruptRequested, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(TurnStartedRecorded)]
    fn turn_started_recorded(&mut self, event: TurnStartedRecorded, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(LoadoutRecorded)]
    fn loadout_recorded(&mut self, event: LoadoutRecorded, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(ClearQueued)]
    fn clear_queued(&mut self, event: ClearQueued, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(ClearFed)]
    fn clear_fed_recorded(&mut self, event: ClearFed, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(FeedGaveUp)]
    fn feed_gave_up_recorded(&mut self, event: FeedGaveUp, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(FeedRefused)]
    fn feed_refused_recorded(&mut self, event: FeedRefused, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(TurnFed)]
    fn turn_fed_recorded(&mut self, event: TurnFed, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(TurnCompletedRecorded)]
    fn turn_completed_recorded(&mut self, event: TurnCompletedRecorded, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(TurnFailedRecorded)]
    fn turn_failed_recorded(&mut self, event: TurnFailedRecorded, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(TurnInterrupted)]
    fn turn_interrupted(&mut self, event: TurnInterrupted, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(StopRequested)]
    fn stop_requested(&mut self, event: StopRequested, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(SummaryReportedRecorded)]
    fn summary_reported_recorded(&mut self, event: SummaryReportedRecorded, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(FinalReportedRecorded)]
    fn final_reported_recorded(&mut self, event: FinalReportedRecorded, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(HolderNotified)]
    fn holder_notified(&mut self, event: HolderNotified, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(LeaseTaken)]
    fn lease_taken_applied(&mut self, event: LeaseTaken, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(LeaseRenewed)]
    fn lease_renewed_applied(&mut self, event: LeaseRenewed, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(LeaseReleased)]
    fn lease_released_applied(&mut self, event: LeaseReleased, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(LeaseGraced)]
    fn lease_graced_applied(&mut self, event: LeaseGraced, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(GrantExtended)]
    fn grant_extended_applied(&mut self, event: GrantExtended, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(RunAsked)]
    fn run_asked_applied(&mut self, event: RunAsked, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(RunAskAnswered)]
    fn run_ask_answered_applied(&mut self, event: RunAskAnswered, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(RunAskExpired)]
    fn run_ask_expired_applied(&mut self, event: RunAskExpired, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(RunAskWithdrawn)]
    fn run_ask_withdrawn_applied(&mut self, event: RunAskWithdrawn, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    #[applies(RunEnded)]
    fn run_ended(&mut self, event: RunEnded, page: &PageContext) {
        apply(
            &mut self.run,
            &event.into(),
            page.sequence,
            recorded_of(page),
        );
    }

    /// RecordPromptSubmitted: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordPromptSubmitted)]
    fn hook_prompt_submitted(
        &self,
        fact: RecordPromptSubmitted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(PromptSubmitted {
            prompt_id: fact.prompt_id,
            prompt: fact.prompt,
            extra: fact.extra,
        }))
    }
    /// RecordAssistantText: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordAssistantText)]
    fn hook_assistant_text(
        &self,
        fact: RecordAssistantText,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(AssistantTextShown {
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
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordToolCall)]
    fn hook_tool_call(&self, fact: RecordToolCall, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(ToolCalled {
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
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordToolStarted)]
    fn hook_tool_started(
        &self,
        fact: RecordToolStarted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(ToolStarted {
            prompt_id: fact.prompt_id,
            tool_use_id: fact.tool_use_id,
            tool: fact.tool,
            extra: fact.extra,
        }))
    }
    /// RecordTurnEnded: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordTurnEnded)]
    fn hook_turn_ended(&self, fact: RecordTurnEnded, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(TurnEnded {
            prompt_id: fact.prompt_id,
            extra: fact.extra,
        }))
    }
    /// RecordCompaction: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordCompaction)]
    fn hook_compaction(
        &self,
        fact: RecordCompaction,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(Compacted {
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
        recorded(self.enqueued().then_some(CaptureGapped {
            dropped: fact.dropped,
            why: fact.why,
            dropped_at: fact.dropped_at,
            stamp: fact.stamp,
        }))
    }
    #[handles_fact(RecordConversationCleared)]
    fn hook_conversation_cleared(
        &self,
        fact: RecordConversationCleared,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(ConversationCleared {
            native_session: fact.native_session,
            trigger: fact.trigger,
            extra: fact.extra,
        }))
    }
    /// RecordToolFailed: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordToolFailed)]
    fn hook_tool_failed(
        &self,
        fact: RecordToolFailed,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(ToolFailed {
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
    /// RecordEngineTurnFailed: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordEngineTurnFailed)]
    fn hook_turn_failed(
        &self,
        fact: RecordEngineTurnFailed,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(TurnFailed {
            prompt_id: fact.prompt_id,
            error: fact.error,
            details_bytes: fact.details_bytes,
            details_sha256: fact.details_sha256,
            extra: fact.extra,
        }))
    }
    /// RecordSubagentStarted: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordSubagentStarted)]
    fn hook_subagent_started(
        &self,
        fact: RecordSubagentStarted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(SubagentStarted {
            prompt_id: fact.prompt_id,
            agent_id: fact.agent_id,
            agent_type: fact.agent_type,
            extra: fact.extra,
        }))
    }
    /// RecordSubagentStopped: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordSubagentStopped)]
    fn hook_subagent_stopped(
        &self,
        fact: RecordSubagentStopped,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(SubagentStopped {
            prompt_id: fact.prompt_id,
            agent_id: fact.agent_id,
            agent_type: fact.agent_type,
            message_bytes: fact.message_bytes,
            message_sha256: fact.message_sha256,
            extra: fact.extra,
        }))
    }
    /// RecordNotified: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordNotified)]
    fn hook_notified(&self, fact: RecordNotified, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(Notified {
            prompt_id: fact.prompt_id,
            notification_type: fact.notification_type,
            title: fact.title,
            message_bytes: fact.message_bytes,
            message_sha256: fact.message_sha256,
            extra: fact.extra,
        }))
    }
    /// RecordToolDenied: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordToolDenied)]
    fn hook_tool_denied(
        &self,
        fact: RecordToolDenied,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(ToolDenied {
            prompt_id: fact.prompt_id,
            tool_use_id: fact.tool_use_id,
            tool: fact.tool,
            reason: fact.reason,
            extra: fact.extra,
        }))
    }
    /// RecordEngineSessionEnded: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordEngineSessionEnded)]
    fn hook_engine_session_ended(
        &self,
        fact: RecordEngineSessionEnded,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(EngineSessionEnded {
            native_session: fact.native_session,
            reason: fact.reason,
            extra: fact.extra,
        }))
    }
    /// RecordElicitationAsked: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordElicitationAsked)]
    fn hook_elicitation_asked(
        &self,
        fact: RecordElicitationAsked,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(ElicitationAsked {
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
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordElicitationAnswered)]
    fn hook_elicitation_answered(
        &self,
        fact: RecordElicitationAnswered,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(ElicitationAnswered {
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
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordPromptExpanded)]
    fn hook_prompt_expanded(
        &self,
        fact: RecordPromptExpanded,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(PromptExpanded {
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
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordInstructionsLoaded)]
    fn hook_instructions_loaded(
        &self,
        fact: RecordInstructionsLoaded,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(InstructionsLoaded {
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
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordTaskCreated)]
    fn hook_task_created(
        &self,
        fact: RecordTaskCreated,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(TaskCreated {
            prompt_id: fact.prompt_id,
            task_id: fact.task_id,
            subject: fact.subject,
            teammate_name: fact.teammate_name,
            extra: fact.extra,
        }))
    }
    /// RecordTaskCompleted: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    #[handles_fact(RecordTaskCompleted)]
    fn hook_task_completed(
        &self,
        fact: RecordTaskCompleted,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(TaskCompleted {
            prompt_id: fact.prompt_id,
            task_id: fact.task_id,
            subject: fact.subject,
            teammate_name: fact.teammate_name,
            extra: fact.extra,
        }))
    }

    // The capture events carry no state of the run: its snapshot holds none of
    // them, so it bounds the replay of a long transcript.
    #[applies(PromptSubmitted)]
    fn captured_prompt_submitted(&mut self, event: PromptSubmitted, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(AssistantTextShown)]
    fn captured_assistant_text_shown(&mut self, event: AssistantTextShown, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(ToolCalled)]
    fn captured_tool_called(&mut self, event: ToolCalled, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(ToolStarted)]
    fn captured_tool_started(&mut self, event: ToolStarted, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(TurnEnded)]
    fn captured_turn_ended(&mut self, event: TurnEnded, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(Compacted)]
    fn captured_compacted(&mut self, event: Compacted, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(CaptureGapped)]
    fn captured_capture_gapped(&mut self, event: CaptureGapped, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(ConversationCleared)]
    fn captured_conversation_cleared(&mut self, event: ConversationCleared, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(ToolFailed)]
    fn captured_tool_failed(&mut self, event: ToolFailed, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(TurnFailed)]
    fn captured_turn_failed(&mut self, event: TurnFailed, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(SubagentStarted)]
    fn captured_subagent_started(&mut self, event: SubagentStarted, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(SubagentStopped)]
    fn captured_subagent_stopped(&mut self, event: SubagentStopped, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(Notified)]
    fn captured_notified(&mut self, event: Notified, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(ToolDenied)]
    fn captured_tool_denied(&mut self, event: ToolDenied, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(EngineSessionEnded)]
    fn captured_engine_session_ended(&mut self, event: EngineSessionEnded, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(ElicitationAsked)]
    fn captured_elicitation_asked(&mut self, event: ElicitationAsked, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(ElicitationAnswered)]
    fn captured_elicitation_answered(&mut self, event: ElicitationAnswered, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(PromptExpanded)]
    fn captured_prompt_expanded(&mut self, event: PromptExpanded, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(InstructionsLoaded)]
    fn captured_instructions_loaded(&mut self, event: InstructionsLoaded, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(TaskCreated)]
    fn captured_task_created(&mut self, event: TaskCreated, page: &PageContext) {
        let _ = (event, page);
    }

    #[applies(TaskCompleted)]
    fn captured_task_completed(&mut self, event: TaskCompleted, page: &PageContext) {
        let _ = (event, page);
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
pub(crate) mod tests;
