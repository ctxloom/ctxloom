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

use angzarr_embedded::markup::{Context, Failed, PageContext, Report};

use crate::asks;
use crate::grants;
use crate::refusal::refuse;
use crate::DistillAnswered;
use crate::*;
use crate::{
    apply, run_root, ClearFed, ClearQueued, CredentialKind, DistillWritten, EndCause, EnqueueRun,
    FeedGaveUp, FeedRefused, FinalReportedRecorded, LaunchPrepared, LoadoutRecorded,
    OutageWarnGranted, QueueClear, QueueTurn, RecordClearFed, RecordDistillWritten,
    RecordFeedRefused, RecordFinalReported, RecordLaunchFailed, RecordLaunchOrphaned,
    RecordLaunchPrepared, RecordLoadout, RecordOutageWarnGranted, RecordRunCredential,
    RecordRunExited, RecordRunNoticed, RecordRunnerAttached, RecordRunnerLost, RecordRunnerStarted,
    RecordSummaryReported, RecordTitleWritten, RecordTurnCompleted, RecordTurnCut,
    RecordTurnFailed, RecordTurnFed, RecordTurnStarted, RequestStop, RunCredentialIssued,
    RunDiagnosis, RunEnded, RunEnqueued, RunNoticed, RunRejection, RunState,
    RunnerAttachedRecorded, RunnerStartedRecorded, StopRequested, SummaryReportedRecorded,
    TitleAnswered, TitleWritten, TurnCompletedRecorded, TurnFailedRecorded, TurnFed,
    TurnInterrupted, TurnQueued, TurnStartedRecorded,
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
use crate::{AlreadyEnqueued, NotItsStream, NotTheOpenIncarnation, StoppedBeforeEnqueue};
use crate::{
    AnswerRunAsk, GrantExtended, RecordRunAskWithdrawn, RecordRunAsked, RequestGrant,
    RunAskAnswered, RunAskExpired, RunAskWithdrawn, RunAsked,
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
/// and the status its message declares (`google.rpc.Code`); none when every check passes.
pub fn pre_launch_refusal(
    cmd: &EnqueueRun,
) -> Option<(angzarr_embedded::markup::TypedRefusal, i32)> {
    match enqueue_refusal(launchable(cmd).err()?) {
        Failed::Rejected(rejection) => {
            let status = match &*rejection {
                EnqueueRunRefuses::AlreadyEnqueued(_) => AlreadyEnqueued::REFUSAL_STATUS,
                EnqueueRunRefuses::NotItsStream(_) => NotItsStream::REFUSAL_STATUS,
                EnqueueRunRefuses::NoCredential(_) => NoCredential::REFUSAL_STATUS,
                EnqueueRunRefuses::FileOnlyCredential(_) => FileOnlyCredential::REFUSAL_STATUS,
                EnqueueRunRefuses::NoPrompt(_) => NoPrompt::REFUSAL_STATUS,
                EnqueueRunRefuses::UnknownEngine(_) => UnknownEngine::REFUSAL_STATUS,
                EnqueueRunRefuses::UntrustedProjectSettings(_) => {
                    UntrustedProjectSettings::REFUSAL_STATUS
                }
                EnqueueRunRefuses::LaunchRefusals(_) => LaunchRefusals::REFUSAL_STATUS,
                EnqueueRunRefuses::StoppedBeforeEnqueue(_) => StoppedBeforeEnqueue::REFUSAL_STATUS,
                EnqueueRunRefuses::NotTheOpenIncarnation(_) => {
                    NotTheOpenIncarnation::REFUSAL_STATUS
                }
            };
            Some(((*rejection).into(), status))
        }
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
fn recorded<E>(event: Option<E>) -> Result<Option<E>, Bug> {
    Ok(event)
}

/// What the enqueue refuses with for `rejection`: its typed message (its status is the
/// message type's declared one, [`Refusal::REFUSAL_STATUS`]).
pub(crate) fn enqueue_refusal(rejection: RunRejection) -> Failed<EnqueueRunRefuses> {
    if let RunRejection::LaunchRefused {
        refusals,
        fatal_findings,
        findings,
    } = rejection
    {
        return Failed::rejected(launch_refused(refusals, fatal_findings, findings));
    }
    refuse!(
        RunRejection,
        rejection,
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
pub const ANCHOR_SCHEMA: u32 = 5;

/// Why bytes are no run state this build holds.
#[derive(Debug, PartialEq)]
pub enum StateBytesError {
    /// The bytes are not the state message.
    Undecodable(prost::DecodeError),
    /// The message holds what a run cannot.
    Unholdable(angzarr_embedded::WireError),
    /// The state is of an earlier shape ([`ANCHOR_SCHEMA`]): its holder refolds from the events.
    Superseded { held: u32, now: u32 },
}

impl std::fmt::Display for StateBytesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StateBytesError::Undecodable(why) => write!(f, "{}: {why}", errmsg::UNDECODABLE),
            StateBytesError::Unholdable(why) => write!(f, "{}: {why}", errmsg::UNHOLDABLE),
            StateBytesError::Superseded { held, now } => {
                write!(
                    f,
                    "{}: shape {held}, this build holds {now}",
                    errmsg::SUPERSEDED
                )
            }
        }
    }
}

impl std::error::Error for StateBytesError {}

mod errmsg {
    pub const UNDECODABLE: &str = "the bytes are not a run state";
    pub const UNHOLDABLE: &str = "the run state holds what a run cannot";
    pub const SUPERSEDED: &str = "the run state is of an earlier shape";
}

impl RunState {
    /// The fully-qualified proto type name of the state's wire message
    /// (`ctxloom.runs.state.v<N>.RunState`), read from the generated type: what a holder of
    /// [`RunState::to_wire_bytes`] bytes records them against.
    pub fn wire_type_name() -> String {
        <<crate::state_layer::RunState as angzarr_embedded::markup::DomainMessage>::Wire as prost::Name>::full_name()
    }

    /// The state as its wire message's bytes (`ctxloom.runs.state.v1.RunState`): what a read
    /// model keeps of a run outside the stream.
    pub fn to_wire_bytes(&self) -> Vec<u8> {
        use angzarr_embedded::markup::DomainMessage as _;
        use prost::Message as _;
        anchor_of(self).to_wire().encode_to_vec()
    }

    /// The state `bytes` hold, as [`RunState::to_wire_bytes`] wrote them.
    ///
    /// # Errors
    ///
    /// [`StateBytesError`] where the bytes are not a state this build holds.
    pub fn from_wire_bytes(bytes: &[u8]) -> Result<RunState, StateBytesError> {
        use angzarr_embedded::markup::DomainMessage as _;
        use prost::Message as _;
        let wire = <<crate::state_layer::RunState as angzarr_embedded::markup::DomainMessage>::Wire>::decode(bytes)
            .map_err(StateBytesError::Undecodable)?;
        let anchor =
            crate::state_layer::RunState::from_wire(wire).map_err(StateBytesError::Unholdable)?;
        if anchor.schema < ANCHOR_SCHEMA {
            return Err(StateBytesError::Superseded {
                held: anchor.schema,
                now: ANCHOR_SCHEMA,
            });
        }
        Ok(state_of(anchor))
    }
}

/// The run as its anchor.
pub(crate) fn anchor_of(run: &RunState) -> crate::state_layer::RunState {
    crate::state_layer::RunState {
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
            .map(|open| crate::domain::OpenTurnState {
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
        lease: run.lease.as_ref().map(|lease| crate::domain::LeaseState {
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
pub(crate) fn state_of(anchor: crate::state_layer::RunState) -> RunState {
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

impl RunAggregate {
    /// Enqueue the run: once, on its own derived stream.
    fn decide_enqueue_run(
        &self,
        cmd: EnqueueRun,
        ctx: &Context,
    ) -> Result<RunEnqueued, Failed<EnqueueRunRefuses>> {
        decide_enqueue(self.enqueued(), self.run.stop_requested, ctx, cmd).map_err(enqueue_refusal)
    }
    /// Queue a turn: none before the run is enqueued or after its end, one in
    /// flight, a steer joining it, an interrupt or an urgent behind it
    /// cutting it.
    fn decide_queue_turn(
        &self,
        cmd: QueueTurn,
        ctx: &Context,
    ) -> Result<QueueTurnEmits<Self>, Failed<QueueTurnRefuses>> {
        let _ = ctx;
        let decision = self.decide_turn(cmd).map_err(|rejection| {
            refuse!(
                RunRejection,
                rejection,
                [NoRun => NoRun, Ended => RunIsEnded, TurnInFlight{turn} => TurnInFlight]
            )
        })?;
        Ok(match decision {
            TurnDecision::Join(joined) => QueueTurnEmits::from(joined),
            TurnDecision::Queue(Some(interrupt), queued) => QueueTurnEmits::from(interrupt)
                .then(move |_: &Self, _: &Context| Ok::<_, Failed<QueueTurnRefuses>>(queued)),
            TurnDecision::Queue(None, queued) => QueueTurnEmits::from(queued),
        })
    }
    /// Ask the run to stop: recorded once; the run ends later, by its exit.
    fn decide_request_stop(
        &self,
        cmd: RequestStop,
        ctx: &Context,
    ) -> Result<Option<StopRequested>, Failed<Unrefusable>> {
        let _ = ctx;
        Ok(self.decide_stop(cmd))
    }
    /// Tell the run's holder something for its human: once per distinct
    /// text, while the run lives.
    fn decide_notify_holder(
        &self,
        cmd: NotifyHolder,
        ctx: &Context,
    ) -> Result<Option<HolderNotified>, Failed<NotifyHolderRefuses>> {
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
                [NoRun => NoRun, Ended => RunIsEnded]
            ));
        }
        let again = self.run.told.as_deref() == Some(cmd.text.as_str());
        Ok((!again).then_some(HolderNotified { text: cmd.text }))
    }
    /// Queue a clear of the engine's conversation: once per clear id, on a live
    /// run.
    fn decide_queue_clear(
        &self,
        cmd: QueueClear,
        ctx: &Context,
    ) -> Result<Option<ClearQueued>, Failed<QueueClearRefuses>> {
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
    fn decide_record_clear_fed(
        &self,
        fact: RecordClearFed,
        ctx: &Context,
    ) -> Result<Option<ClearFed>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(ClearFed {
            clear_id: fact.clear_id,
        }))
    }
    /// The grant of an outage warning: a fact of a live run, which the fold
    /// does not keep (the runner holds the right).
    fn decide_record_outage_warn_granted(
        &self,
        fact: RecordOutageWarnGranted,
        ctx: &Context,
    ) -> Result<Option<OutageWarnGranted>, Bug> {
        let _ = ctx;
        recorded(self.live().then_some(OutageWarnGranted {
            attach: fact.attach,
        }))
    }
    /// That the daemon is back after a warned outage: a fact of a live run,
    /// which the fold does not keep.
    fn decide_record_outage_warn_withdrawn(
        &self,
        fact: RecordOutageWarnWithdrawn,
        ctx: &Context,
    ) -> Result<Option<OutageWarnWithdrawn>, Bug> {
        let _ = ctx;
        recorded(self.live().then_some(OutageWarnWithdrawn {
            attach: fact.attach,
        }))
    }
    fn decide_record_runner_attached(
        &self,
        fact: RecordRunnerAttached,
        ctx: &Context,
    ) -> Result<Option<RunnerAttachedRecorded>, Bug> {
        let _ = ctx;
        recorded(self.live().then_some(RunnerAttachedRecorded {
            runner_id: fact.runner_id,
            protocol: fact.protocol,
        }))
    }
    /// The digest of a credential the daemon issued the run's runner: recorded
    /// once per kind while the run is live. A digest is a SHA-256, never a
    /// token.
    fn decide_record_run_credential(
        &self,
        fact: RecordRunCredential,
        ctx: &Context,
    ) -> Result<Option<RunCredentialIssued>, Bug> {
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
    fn decide_record_launch_prepared(
        &self,
        fact: RecordLaunchPrepared,
        ctx: &Context,
    ) -> Result<Option<LaunchPrepared>, Bug> {
        let _ = ctx;
        recorded(
            (self.live() && !self.run.launch_prepared).then_some(LaunchPrepared {
                launch: fact.launch,
            }),
        )
    }
    /// What a distill run's answer came to: recorded once, for a run whose
    /// purpose is a distill's and that has an answer.
    fn decide_record_distill_written(
        &self,
        fact: RecordDistillWritten,
        ctx: &Context,
    ) -> Result<Option<DistillWritten>, Bug> {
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
    fn decide_record_title_written(
        &self,
        fact: RecordTitleWritten,
        ctx: &Context,
    ) -> Result<Option<TitleWritten>, Bug> {
        let _ = ctx;
        let due = self.run.title.is_some() && self.run.answer.is_some() && !self.run.title_written;
        recorded(due.then_some(TitleWritten {
            applied: fact.applied,
        }))
    }
    /// What the daemon says of a run after its end: recorded once, for a run
    /// that was enqueued, apart from the end.
    fn decide_record_run_noticed(
        &self,
        fact: RecordRunNoticed,
        ctx: &Context,
    ) -> Result<Option<RunNoticed>, Bug> {
        let _ = ctx;
        let due = self.run.mode.is_some() && !self.run.noticed;
        recorded(due.then_some(RunNoticed {
            notices: fact.notices,
        }))
    }
    /// The launcher made the runner's process: recorded while the run is live.
    fn decide_record_runner_started(
        &self,
        fact: RecordRunnerStarted,
        ctx: &Context,
    ) -> Result<Option<RunnerStartedRecorded>, Bug> {
        let _ = ctx;
        recorded(self.live().then_some(RunnerStartedRecorded {
            runtime: fact.runtime,
            workspace: fact.workspace,
            pid: fact.pid,
        }))
    }
    fn decide_record_turn_started(
        &self,
        fact: RecordTurnStarted,
        ctx: &Context,
    ) -> Result<Option<TurnStartedRecorded>, Bug> {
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
    /// folds nothing from it; the pending-messages model settles what it names.
    fn decide_record_turn_fed(
        &self,
        fact: RecordTurnFed,
        ctx: &Context,
    ) -> Result<Option<TurnFed>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(TurnFed {
            turn: fact.turn,
            message_ids: fact.message_ids,
        }))
    }
    /// The engine refused messages the feed gave it: recorded on an enqueued
    /// run, ended or not, as the fed record is. The aggregate folds nothing
    /// from it; the run feed owes the messages again.
    fn decide_record_feed_refused(
        &self,
        fact: RecordFeedRefused,
        ctx: &Context,
    ) -> Result<RecordFeedRefusedEmits, Bug> {
        let _ = ctx;
        if !self.enqueued() {
            return Ok(RecordFeedRefusedEmits::none());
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
        let refused = RecordFeedRefusedEmits::from(refused);
        Ok(match gave {
            Some(gave) => refused.and(gave),
            None => refused,
        })
    }
    /// The loadout the run's context was assembled from, recorded on a live
    /// run; nothing before the enqueue or after the end.
    fn decide_record_loadout(
        &self,
        fact: RecordLoadout,
        ctx: &Context,
    ) -> Result<Option<LoadoutRecorded>, Bug> {
        let _ = ctx;
        recorded(self.live().then_some(LoadoutRecorded {
            epoch: fact.epoch,
            loadout: fact.loadout,
            session: self.run.session.clone(),
        }))
    }
    fn decide_record_turn_completed(
        &self,
        fact: RecordTurnCompleted,
        ctx: &Context,
    ) -> Result<RecordTurnCompletedEmits, Bug> {
        let _ = ctx;
        if !self.enqueued() {
            return Ok(RecordTurnCompletedEmits::none());
        }
        let turn = self.resolved_turn(fact.turn, &fact.message_ids);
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
        let answer = completed.answer.clone();
        Ok(crate::answers::addressed(
            RecordTurnCompletedEmits::from(completed),
            &self.run,
            &answer,
        ))
    }
    fn decide_record_turn_failed(
        &self,
        fact: RecordTurnFailed,
        ctx: &Context,
    ) -> Result<Option<TurnFailedRecorded>, Bug> {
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
    fn decide_record_turn_cut(
        &self,
        fact: RecordTurnCut,
        ctx: &Context,
    ) -> Result<RecordTurnCutEmits, Bug> {
        let _ = ctx;
        if !self.enqueued() {
            return Ok(RecordTurnCutEmits::none());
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
            Some((cause, requester)) => Ok(TurnInterrupted {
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
            }
            .into()),
            None => Ok(TurnFailedRecorded {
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
            }
            .into()),
        }
    }
    fn decide_record_run_exited(
        &self,
        fact: RecordRunExited,
        ctx: &Context,
    ) -> Result<RecordRunExitedEmits, Bug> {
        let _ = ctx;
        let ended = self.end(
            EndCause::RunnerExit,
            Some(fact.code),
            String::new(),
            fact.diagnosis,
        );
        // The run's orderly end lets its holder's lease go first, so no
        // lapse follows an exit.
        let mut out = RecordRunExitedEmits::none();
        if ended.is_some() && self.run.lease.is_some() {
            out = out.and(LeaseReleased {});
        }
        out = asks::withdrawn_with(out, &self.run, &ended);
        Ok(match ended {
            Some(ended) => out.and(ended),
            None => out,
        })
    }
    fn decide_record_launch_failed(
        &self,
        fact: RecordLaunchFailed,
        ctx: &Context,
    ) -> Result<RecordLaunchFailedEmits, Bug> {
        let _ = ctx;
        asks::recorded_end(
            &self.run,
            self.end(EndCause::LaunchFailed, None, fact.detail, fact.diagnosis),
        )
    }
    /// A started run whose owner is gone (rulings 93, 95): it ends for
    /// runner loss, once.
    fn decide_record_runner_lost(
        &self,
        fact: RecordRunnerLost,
        ctx: &Context,
    ) -> Result<RecordRunnerLostEmits, Bug> {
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
    fn decide_record_launch_orphaned(
        &self,
        fact: RecordLaunchOrphaned,
        ctx: &Context,
    ) -> Result<RecordLaunchOrphanedEmits, Bug> {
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
    fn decide_record_summary_reported(
        &self,
        fact: RecordSummaryReported,
        ctx: &Context,
    ) -> Result<Option<SummaryReportedRecorded>, Bug> {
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
    fn decide_record_final_reported(
        &self,
        fact: RecordFinalReported,
        ctx: &Context,
    ) -> Result<Option<FinalReportedRecorded>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(FinalReportedRecorded {
            turn: fact.turn,
            text_ref: fact.text_ref,
        }))
    }
    /// A holder took the run's lease, replacing any (the last take holds).
    fn decide_record_lease_taken(
        &self,
        fact: RecordLeaseTaken,
        ctx: &Context,
    ) -> Result<Option<LeaseTaken>, Bug> {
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
    fn decide_record_lease_released(
        &self,
        fact: RecordLeaseReleased,
        ctx: &Context,
    ) -> Result<Option<LeaseReleased>, Bug> {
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
    fn decide_record_lease_lapsed(
        &self,
        fact: RecordLeaseLapsed,
        ctx: &Context,
    ) -> Result<RecordLeaseLapsedEmits, Bug> {
        let Some(lease) = self.held_by(&fact.holder) else {
            return Ok(RecordLeaseLapsedEmits::none());
        };
        if fact.holder.starts_with(DAEMON_HOLDERS) {
            return Ok(RecordLeaseLapsedEmits::none());
        }
        let at = ctx.recorded_at();
        let early = lease
            .lapse_due(fact.daemon_started)
            .is_some_and(|due| (at.seconds, at.nanos) < (due.seconds, due.nanos));
        if early {
            return Ok(RecordLeaseLapsedEmits::none());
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
            return Ok(RecordLeaseLapsedEmits::none());
        };
        let mut out = RecordLeaseLapsedEmits::none();
        for open in &self.run.turns {
            out = out.and(TurnFailedRecorded {
                turn: open.turn,
                class: crate::TurnFailureClass::RunnerLost,
                detail: LOST_TURN.to_string(),
                message_ids: open.message_ids.clone(),
                session: self.run.session.clone(),
                owner: self.run.owner.clone(),
                harp: self.run.harp.clone(),
                engine: self.run.engine.clone(),
                incarnation: self.run.incarnation,
            });
        }
        let ended = Some(ended);
        out = asks::withdrawn_with(out, &self.run, &ended);
        Ok(match ended {
            Some(ended) => out.and(ended),
            None => out,
        })
    }
    /// Answer one of the run's asks with one of its options.
    fn decide_answer_run_ask(
        &self,
        cmd: AnswerRunAsk,
        ctx: &Context,
    ) -> Result<AnswerRunAskEmits<Self>, Failed<AnswerRunAskRefuses>> {
        let _ = ctx;
        let answered = asks::decide_answer(&self.run, cmd).map_err(asks::answer_refused)?;
        // An allow of a grant ask extends the run's footprint in the same
        // decision that settles it.
        Ok(match grants::extended_by(&self.run, &answered) {
            Some(extended) => AnswerRunAskEmits::from(answered)
                .then(move |_: &Self, _: &Context| Ok::<_, Failed<AnswerRunAskRefuses>>(extended)),
            None => AnswerRunAskEmits::from(answered),
        })
    }
    /// The run asks for more than its footprint: held as an ask the user
    /// answers (`grants`).
    fn decide_request_grant(
        &self,
        cmd: RequestGrant,
        ctx: &Context,
    ) -> Result<Option<RunAsked>, Failed<RequestGrantRefuses>> {
        let _ = ctx;
        grants::decide_request(&self.run, self.live(), cmd).map_err(|rejection| {
            refuse!(
                RunRejection,
                rejection,
                [Ended => RunIsEnded, NeedsRelaunch{tree} => NeedsRelaunch, GrantMalformed{why} => GrantMalformed]
            )
        })
    }
    /// The engine asked for permission: held by its request id (`asks`).
    fn decide_record_run_asked(
        &self,
        fact: RecordRunAsked,
        ctx: &Context,
    ) -> Result<RecordRunAskedEmits, Bug> {
        let _ = ctx;
        Ok(asks::decide_asked(&self.run, self.live(), fact))
    }
    /// The engine cancelled its call: its waiting ask is withdrawn.
    fn decide_record_run_ask_withdrawn(
        &self,
        fact: RecordRunAskWithdrawn,
        ctx: &Context,
    ) -> Result<Option<RunAskWithdrawn>, Bug> {
        let _ = ctx;
        Ok(asks::decide_withdrawn(&self.run, fact))
    }
    /// RecordPromptSubmitted: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    fn decide_record_prompt_submitted(
        &self,
        fact: RecordPromptSubmitted,
        ctx: &Context,
    ) -> Result<Option<PromptSubmitted>, Bug> {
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
    fn decide_record_assistant_text(
        &self,
        fact: RecordAssistantText,
        ctx: &Context,
    ) -> Result<Option<AssistantTextShown>, Bug> {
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
    fn decide_record_tool_call(
        &self,
        fact: RecordToolCall,
        ctx: &Context,
    ) -> Result<Option<ToolCalled>, Bug> {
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
    fn decide_record_tool_started(
        &self,
        fact: RecordToolStarted,
        ctx: &Context,
    ) -> Result<Option<ToolStarted>, Bug> {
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
    fn decide_record_turn_ended(
        &self,
        fact: RecordTurnEnded,
        ctx: &Context,
    ) -> Result<Option<TurnEnded>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(TurnEnded {
            prompt_id: fact.prompt_id,
            extra: fact.extra,
        }))
    }
    /// RecordCompaction: a FACT (it already happened in the engine), so never refused;
    /// recorded as its event on a run that was enqueued, ended or not,
    /// nothing on a stream with none.
    fn decide_record_compaction(
        &self,
        fact: RecordCompaction,
        ctx: &Context,
    ) -> Result<Option<Compacted>, Bug> {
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
    fn decide_record_capture_gap(
        &self,
        fact: RecordCaptureGap,
        ctx: &Context,
    ) -> Result<Option<CaptureGapped>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(CaptureGapped {
            dropped: fact.dropped,
            why: fact.why,
            dropped_at: fact.dropped_at,
            stamp: fact.stamp,
        }))
    }
    fn decide_record_conversation_cleared(
        &self,
        fact: RecordConversationCleared,
        ctx: &Context,
    ) -> Result<Option<ConversationCleared>, Bug> {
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
    fn decide_record_tool_failed(
        &self,
        fact: RecordToolFailed,
        ctx: &Context,
    ) -> Result<Option<ToolFailed>, Bug> {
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
    fn decide_record_engine_turn_failed(
        &self,
        fact: RecordEngineTurnFailed,
        ctx: &Context,
    ) -> Result<Option<TurnFailed>, Bug> {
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
    fn decide_record_subagent_started(
        &self,
        fact: RecordSubagentStarted,
        ctx: &Context,
    ) -> Result<Option<SubagentStarted>, Bug> {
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
    fn decide_record_subagent_stopped(
        &self,
        fact: RecordSubagentStopped,
        ctx: &Context,
    ) -> Result<Option<SubagentStopped>, Bug> {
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
    fn decide_record_notified(
        &self,
        fact: RecordNotified,
        ctx: &Context,
    ) -> Result<Option<Notified>, Bug> {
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
    fn decide_record_tool_denied(
        &self,
        fact: RecordToolDenied,
        ctx: &Context,
    ) -> Result<Option<ToolDenied>, Bug> {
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
    fn decide_record_engine_session_ended(
        &self,
        fact: RecordEngineSessionEnded,
        ctx: &Context,
    ) -> Result<Option<EngineSessionEnded>, Bug> {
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
    fn decide_record_elicitation_asked(
        &self,
        fact: RecordElicitationAsked,
        ctx: &Context,
    ) -> Result<Option<ElicitationAsked>, Bug> {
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
    fn decide_record_elicitation_answered(
        &self,
        fact: RecordElicitationAnswered,
        ctx: &Context,
    ) -> Result<Option<ElicitationAnswered>, Bug> {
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
    fn decide_record_prompt_expanded(
        &self,
        fact: RecordPromptExpanded,
        ctx: &Context,
    ) -> Result<Option<PromptExpanded>, Bug> {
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
    fn decide_record_instructions_loaded(
        &self,
        fact: RecordInstructionsLoaded,
        ctx: &Context,
    ) -> Result<Option<InstructionsLoaded>, Bug> {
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
    fn decide_record_task_created(
        &self,
        fact: RecordTaskCreated,
        ctx: &Context,
    ) -> Result<Option<TaskCreated>, Bug> {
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
    fn decide_record_task_completed(
        &self,
        fact: RecordTaskCompleted,
        ctx: &Context,
    ) -> Result<Option<TaskCompleted>, Bug> {
        let _ = ctx;
        recorded(self.enqueued().then_some(TaskCompleted {
            prompt_id: fact.prompt_id,
            task_id: fact.task_id,
            subject: fact.subject,
            teammate_name: fact.teammate_name,
            extra: fact.extra,
        }))
    }
}

impl crate::domain::Run for RunAggregate {
    fn enqueue_run(
        &self,
        cmd: &EnqueueRun,
        ctx: &Context,
    ) -> Result<EnqueueRunEmits<Self>, Failed<EnqueueRunRefuses>> {
        self.decide_enqueue_run(cmd.clone(), ctx).map(Into::into)
    }

    fn queue_turn(
        &self,
        cmd: &QueueTurn,
        ctx: &Context,
    ) -> Result<QueueTurnEmits<Self>, Failed<QueueTurnRefuses>> {
        self.decide_queue_turn(cmd.clone(), ctx)
    }

    fn request_stop(
        &self,
        cmd: &RequestStop,
        ctx: &Context,
    ) -> Result<RequestStopEmits<Self>, Failed<Unrefusable>> {
        self.decide_request_stop(cmd.clone(), ctx)
            .map(|event| event.map_or_else(RequestStopEmits::none, Into::into))
    }

    fn notify_holder(
        &self,
        cmd: &NotifyHolder,
        ctx: &Context,
    ) -> Result<NotifyHolderEmits<Self>, Failed<NotifyHolderRefuses>> {
        self.decide_notify_holder(cmd.clone(), ctx)
            .map(|event| event.map_or_else(NotifyHolderEmits::none, Into::into))
    }

    fn queue_clear(
        &self,
        cmd: &QueueClear,
        ctx: &Context,
    ) -> Result<QueueClearEmits<Self>, Failed<QueueClearRefuses>> {
        self.decide_queue_clear(cmd.clone(), ctx)
            .map(|event| event.map_or_else(QueueClearEmits::none, Into::into))
    }

    fn record_clear_fed(
        &self,
        fact: &RecordClearFed,
        ctx: &Context,
    ) -> Result<RecordClearFedEmits, Bug> {
        self.decide_record_clear_fed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordClearFedEmits::none, Into::into))
    }

    fn record_outage_warn_granted(
        &self,
        fact: &RecordOutageWarnGranted,
        ctx: &Context,
    ) -> Result<RecordOutageWarnGrantedEmits, Bug> {
        self.decide_record_outage_warn_granted(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordOutageWarnGrantedEmits::none, Into::into))
    }

    fn record_outage_warn_withdrawn(
        &self,
        fact: &RecordOutageWarnWithdrawn,
        ctx: &Context,
    ) -> Result<RecordOutageWarnWithdrawnEmits, Bug> {
        self.decide_record_outage_warn_withdrawn(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordOutageWarnWithdrawnEmits::none, Into::into))
    }

    fn record_runner_attached(
        &self,
        fact: &RecordRunnerAttached,
        ctx: &Context,
    ) -> Result<RecordRunnerAttachedEmits, Bug> {
        self.decide_record_runner_attached(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordRunnerAttachedEmits::none, Into::into))
    }

    fn record_run_credential(
        &self,
        fact: &RecordRunCredential,
        ctx: &Context,
    ) -> Result<RecordRunCredentialEmits, Bug> {
        self.decide_record_run_credential(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordRunCredentialEmits::none, Into::into))
    }

    fn record_launch_prepared(
        &self,
        fact: &RecordLaunchPrepared,
        ctx: &Context,
    ) -> Result<RecordLaunchPreparedEmits, Bug> {
        self.decide_record_launch_prepared(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordLaunchPreparedEmits::none, Into::into))
    }

    fn apply_launch_prepared(state: &mut Self, event: &LaunchPrepared, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn record_distill_written(
        &self,
        fact: &RecordDistillWritten,
        ctx: &Context,
    ) -> Result<RecordDistillWrittenEmits, Bug> {
        self.decide_record_distill_written(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordDistillWrittenEmits::none, Into::into))
    }

    fn record_title_written(
        &self,
        fact: &RecordTitleWritten,
        ctx: &Context,
    ) -> Result<RecordTitleWrittenEmits, Bug> {
        self.decide_record_title_written(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTitleWrittenEmits::none, Into::into))
    }

    fn apply_title_written(state: &mut Self, event: &TitleWritten, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_title_answered(state: &mut Self, event: &TitleAnswered, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_distill_answered(state: &mut Self, event: &DistillAnswered, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_distill_written(state: &mut Self, event: &DistillWritten, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn record_run_noticed(
        &self,
        fact: &RecordRunNoticed,
        ctx: &Context,
    ) -> Result<RecordRunNoticedEmits, Bug> {
        self.decide_record_run_noticed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordRunNoticedEmits::none, Into::into))
    }

    fn apply_run_noticed(state: &mut Self, event: &RunNoticed, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn record_runner_started(
        &self,
        fact: &RecordRunnerStarted,
        ctx: &Context,
    ) -> Result<RecordRunnerStartedEmits, Bug> {
        self.decide_record_runner_started(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordRunnerStartedEmits::none, Into::into))
    }

    fn record_turn_started(
        &self,
        fact: &RecordTurnStarted,
        ctx: &Context,
    ) -> Result<RecordTurnStartedEmits, Bug> {
        self.decide_record_turn_started(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTurnStartedEmits::none, Into::into))
    }

    fn record_turn_fed(
        &self,
        fact: &RecordTurnFed,
        ctx: &Context,
    ) -> Result<RecordTurnFedEmits, Bug> {
        self.decide_record_turn_fed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTurnFedEmits::none, Into::into))
    }

    fn record_feed_refused(
        &self,
        fact: &RecordFeedRefused,
        ctx: &Context,
    ) -> Result<RecordFeedRefusedEmits, Bug> {
        self.decide_record_feed_refused(fact.clone(), ctx)
    }

    fn record_loadout(
        &self,
        fact: &RecordLoadout,
        ctx: &Context,
    ) -> Result<RecordLoadoutEmits, Bug> {
        self.decide_record_loadout(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordLoadoutEmits::none, Into::into))
    }

    fn record_turn_completed(
        &self,
        fact: &RecordTurnCompleted,
        ctx: &Context,
    ) -> Result<RecordTurnCompletedEmits, Bug> {
        self.decide_record_turn_completed(fact.clone(), ctx)
    }

    fn record_turn_failed(
        &self,
        fact: &RecordTurnFailed,
        ctx: &Context,
    ) -> Result<RecordTurnFailedEmits, Bug> {
        self.decide_record_turn_failed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTurnFailedEmits::none, Into::into))
    }

    fn record_turn_cut(
        &self,
        fact: &RecordTurnCut,
        ctx: &Context,
    ) -> Result<RecordTurnCutEmits, Bug> {
        self.decide_record_turn_cut(fact.clone(), ctx)
    }

    fn record_run_exited(
        &self,
        fact: &RecordRunExited,
        ctx: &Context,
    ) -> Result<RecordRunExitedEmits, Bug> {
        self.decide_record_run_exited(fact.clone(), ctx)
    }

    fn record_launch_failed(
        &self,
        fact: &RecordLaunchFailed,
        ctx: &Context,
    ) -> Result<RecordLaunchFailedEmits, Bug> {
        self.decide_record_launch_failed(fact.clone(), ctx)
    }

    fn record_runner_lost(
        &self,
        fact: &RecordRunnerLost,
        ctx: &Context,
    ) -> Result<RecordRunnerLostEmits, Bug> {
        self.decide_record_runner_lost(fact.clone(), ctx)
    }

    fn record_launch_orphaned(
        &self,
        fact: &RecordLaunchOrphaned,
        ctx: &Context,
    ) -> Result<RecordLaunchOrphanedEmits, Bug> {
        self.decide_record_launch_orphaned(fact.clone(), ctx)
    }

    fn record_summary_reported(
        &self,
        fact: &RecordSummaryReported,
        ctx: &Context,
    ) -> Result<RecordSummaryReportedEmits, Bug> {
        self.decide_record_summary_reported(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordSummaryReportedEmits::none, Into::into))
    }

    fn record_final_reported(
        &self,
        fact: &RecordFinalReported,
        ctx: &Context,
    ) -> Result<RecordFinalReportedEmits, Bug> {
        self.decide_record_final_reported(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordFinalReportedEmits::none, Into::into))
    }

    fn record_lease_taken(
        &self,
        fact: &RecordLeaseTaken,
        ctx: &Context,
    ) -> Result<RecordLeaseTakenEmits, Bug> {
        self.decide_record_lease_taken(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordLeaseTakenEmits::none, Into::into))
    }

    fn record_lease_released(
        &self,
        fact: &RecordLeaseReleased,
        ctx: &Context,
    ) -> Result<RecordLeaseReleasedEmits, Bug> {
        self.decide_record_lease_released(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordLeaseReleasedEmits::none, Into::into))
    }

    fn record_lease_lapsed(
        &self,
        fact: &RecordLeaseLapsed,
        ctx: &Context,
    ) -> Result<RecordLeaseLapsedEmits, Bug> {
        self.decide_record_lease_lapsed(fact.clone(), ctx)
    }

    fn answer_run_ask(
        &self,
        cmd: &AnswerRunAsk,
        ctx: &Context,
    ) -> Result<AnswerRunAskEmits<Self>, Failed<AnswerRunAskRefuses>> {
        self.decide_answer_run_ask(cmd.clone(), ctx)
    }

    fn request_grant(
        &self,
        cmd: &RequestGrant,
        ctx: &Context,
    ) -> Result<RequestGrantEmits<Self>, Failed<RequestGrantRefuses>> {
        self.decide_request_grant(cmd.clone(), ctx)
            .map(|event| event.map_or_else(RequestGrantEmits::none, Into::into))
    }

    fn record_run_asked(
        &self,
        fact: &RecordRunAsked,
        ctx: &Context,
    ) -> Result<RecordRunAskedEmits, Bug> {
        self.decide_record_run_asked(fact.clone(), ctx)
    }

    /// The scheduler's alarm for an ask's expiry is reached: re-checked against the
    /// ask's own state, it expires the ask only while it waits, for its own alarm at
    /// the instant it armed ([`asks::decide_expired`]); anything else records nothing.
    fn record_ask_alarm_reached(
        &self,
        fact: &RecordAskAlarmReached,
        _ctx: &Context,
    ) -> Result<RecordAskAlarmReachedEmits, Bug> {
        Ok(asks::decide_expired(&self.run, fact)
            .map_or_else(RecordAskAlarmReachedEmits::none, Into::into))
    }

    /// A lease alarm an earlier store armed is reached: a run holds none now, so it
    /// records nothing and ends nothing.
    fn record_lease_alarm_reached(
        &self,
        _fact: &RecordLeaseAlarmReached,
        _ctx: &Context,
    ) -> Result<RecordLeaseAlarmReachedEmits, Bug> {
        Ok(RecordLeaseAlarmReachedEmits::none())
    }

    fn record_run_ask_withdrawn(
        &self,
        fact: &RecordRunAskWithdrawn,
        ctx: &Context,
    ) -> Result<RecordRunAskWithdrawnEmits, Bug> {
        self.decide_record_run_ask_withdrawn(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordRunAskWithdrawnEmits::none, Into::into))
    }

    fn apply_run_enqueued(state: &mut Self, event: &RunEnqueued, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_run_credential_issued(
        state: &mut Self,
        event: &RunCredentialIssued,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_runner_attached_recorded(
        state: &mut Self,
        event: &RunnerAttachedRecorded,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_runner_started_recorded(
        state: &mut Self,
        event: &RunnerStartedRecorded,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_turn_queued(state: &mut Self, event: &TurnQueued, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_messages_joined(state: &mut Self, event: &MessagesJoined, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_interrupt_requested(
        state: &mut Self,
        event: &InterruptRequested,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_turn_started_recorded(
        state: &mut Self,
        event: &TurnStartedRecorded,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_loadout_recorded(state: &mut Self, event: &LoadoutRecorded, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_clear_queued(state: &mut Self, event: &ClearQueued, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_outage_warn_granted(
        state: &mut Self,
        event: &OutageWarnGranted,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_outage_warn_withdrawn(
        state: &mut Self,
        event: &OutageWarnWithdrawn,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_clear_fed(state: &mut Self, event: &ClearFed, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_feed_gave_up(state: &mut Self, event: &FeedGaveUp, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_feed_refused(state: &mut Self, event: &FeedRefused, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_turn_fed(state: &mut Self, event: &TurnFed, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_turn_completed_recorded(
        state: &mut Self,
        event: &TurnCompletedRecorded,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_turn_failed_recorded(
        state: &mut Self,
        event: &TurnFailedRecorded,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_turn_interrupted(state: &mut Self, event: &TurnInterrupted, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_stop_requested(state: &mut Self, event: &StopRequested, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_summary_reported_recorded(
        state: &mut Self,
        event: &SummaryReportedRecorded,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_final_reported_recorded(
        state: &mut Self,
        event: &FinalReportedRecorded,
        page: &PageContext<'_>,
    ) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_holder_notified(state: &mut Self, event: &HolderNotified, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_lease_taken(state: &mut Self, event: &LeaseTaken, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_lease_renewed(state: &mut Self, event: &LeaseRenewed, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_lease_released(state: &mut Self, event: &LeaseReleased, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_lease_graced(state: &mut Self, event: &LeaseGraced, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_grant_extended(state: &mut Self, event: &GrantExtended, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_run_asked(state: &mut Self, event: &RunAsked, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_run_ask_answered(state: &mut Self, event: &RunAskAnswered, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_run_ask_expired(state: &mut Self, event: &RunAskExpired, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_run_ask_withdrawn(state: &mut Self, event: &RunAskWithdrawn, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn apply_run_ended(state: &mut Self, event: &RunEnded, page: &PageContext<'_>) {
        apply(
            &mut state.run,
            &event.clone().into(),
            page.sequence.sequence,
            recorded_of(page),
        );
    }

    fn record_prompt_submitted(
        &self,
        fact: &RecordPromptSubmitted,
        ctx: &Context,
    ) -> Result<RecordPromptSubmittedEmits, Bug> {
        self.decide_record_prompt_submitted(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordPromptSubmittedEmits::none, Into::into))
    }

    // The capture events carry no state of the run: its snapshot holds none of
    // them, so it bounds the replay of a long transcript.
    fn apply_prompt_submitted(_state: &mut Self, event: &PromptSubmitted, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_assistant_text_shown(
        _state: &mut Self,
        event: &AssistantTextShown,
        page: &PageContext<'_>,
    ) {
        let _ = (event, page);
    }

    fn apply_tool_called(_state: &mut Self, event: &ToolCalled, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_tool_started(_state: &mut Self, event: &ToolStarted, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_turn_ended(_state: &mut Self, event: &TurnEnded, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_compacted(_state: &mut Self, event: &Compacted, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_capture_gapped(_state: &mut Self, event: &CaptureGapped, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_conversation_cleared(
        _state: &mut Self,
        event: &ConversationCleared,
        page: &PageContext<'_>,
    ) {
        let _ = (event, page);
    }

    fn apply_tool_failed(_state: &mut Self, event: &ToolFailed, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_turn_failed(_state: &mut Self, event: &TurnFailed, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_subagent_started(_state: &mut Self, event: &SubagentStarted, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_subagent_stopped(_state: &mut Self, event: &SubagentStopped, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_notified(_state: &mut Self, event: &Notified, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_tool_denied(_state: &mut Self, event: &ToolDenied, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_engine_session_ended(
        _state: &mut Self,
        event: &EngineSessionEnded,
        page: &PageContext<'_>,
    ) {
        let _ = (event, page);
    }

    fn apply_elicitation_asked(
        _state: &mut Self,
        event: &ElicitationAsked,
        page: &PageContext<'_>,
    ) {
        let _ = (event, page);
    }

    fn apply_elicitation_answered(
        _state: &mut Self,
        event: &ElicitationAnswered,
        page: &PageContext<'_>,
    ) {
        let _ = (event, page);
    }

    fn apply_prompt_expanded(_state: &mut Self, event: &PromptExpanded, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_instructions_loaded(
        _state: &mut Self,
        event: &InstructionsLoaded,
        page: &PageContext<'_>,
    ) {
        let _ = (event, page);
    }

    fn apply_task_created(_state: &mut Self, event: &TaskCreated, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn apply_task_completed(_state: &mut Self, event: &TaskCompleted, page: &PageContext<'_>) {
        let _ = (event, page);
    }

    fn record_assistant_text(
        &self,
        fact: &RecordAssistantText,
        ctx: &Context,
    ) -> Result<RecordAssistantTextEmits, Bug> {
        self.decide_record_assistant_text(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordAssistantTextEmits::none, Into::into))
    }

    fn record_tool_call(
        &self,
        fact: &RecordToolCall,
        ctx: &Context,
    ) -> Result<RecordToolCallEmits, Bug> {
        self.decide_record_tool_call(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordToolCallEmits::none, Into::into))
    }

    fn record_tool_started(
        &self,
        fact: &RecordToolStarted,
        ctx: &Context,
    ) -> Result<RecordToolStartedEmits, Bug> {
        self.decide_record_tool_started(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordToolStartedEmits::none, Into::into))
    }

    fn record_turn_ended(
        &self,
        fact: &RecordTurnEnded,
        ctx: &Context,
    ) -> Result<RecordTurnEndedEmits, Bug> {
        self.decide_record_turn_ended(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTurnEndedEmits::none, Into::into))
    }

    fn record_compaction(
        &self,
        fact: &RecordCompaction,
        ctx: &Context,
    ) -> Result<RecordCompactionEmits, Bug> {
        self.decide_record_compaction(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordCompactionEmits::none, Into::into))
    }

    fn record_capture_gap(
        &self,
        fact: &RecordCaptureGap,
        ctx: &Context,
    ) -> Result<RecordCaptureGapEmits, Bug> {
        self.decide_record_capture_gap(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordCaptureGapEmits::none, Into::into))
    }

    fn record_conversation_cleared(
        &self,
        fact: &RecordConversationCleared,
        ctx: &Context,
    ) -> Result<RecordConversationClearedEmits, Bug> {
        self.decide_record_conversation_cleared(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordConversationClearedEmits::none, Into::into))
    }

    fn record_tool_failed(
        &self,
        fact: &RecordToolFailed,
        ctx: &Context,
    ) -> Result<RecordToolFailedEmits, Bug> {
        self.decide_record_tool_failed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordToolFailedEmits::none, Into::into))
    }

    fn record_engine_turn_failed(
        &self,
        fact: &RecordEngineTurnFailed,
        ctx: &Context,
    ) -> Result<RecordEngineTurnFailedEmits, Bug> {
        self.decide_record_engine_turn_failed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordEngineTurnFailedEmits::none, Into::into))
    }

    fn record_subagent_started(
        &self,
        fact: &RecordSubagentStarted,
        ctx: &Context,
    ) -> Result<RecordSubagentStartedEmits, Bug> {
        self.decide_record_subagent_started(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordSubagentStartedEmits::none, Into::into))
    }

    fn record_subagent_stopped(
        &self,
        fact: &RecordSubagentStopped,
        ctx: &Context,
    ) -> Result<RecordSubagentStoppedEmits, Bug> {
        self.decide_record_subagent_stopped(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordSubagentStoppedEmits::none, Into::into))
    }

    fn record_notified(
        &self,
        fact: &RecordNotified,
        ctx: &Context,
    ) -> Result<RecordNotifiedEmits, Bug> {
        self.decide_record_notified(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordNotifiedEmits::none, Into::into))
    }

    fn record_tool_denied(
        &self,
        fact: &RecordToolDenied,
        ctx: &Context,
    ) -> Result<RecordToolDeniedEmits, Bug> {
        self.decide_record_tool_denied(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordToolDeniedEmits::none, Into::into))
    }

    fn record_engine_session_ended(
        &self,
        fact: &RecordEngineSessionEnded,
        ctx: &Context,
    ) -> Result<RecordEngineSessionEndedEmits, Bug> {
        self.decide_record_engine_session_ended(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordEngineSessionEndedEmits::none, Into::into))
    }

    fn record_elicitation_asked(
        &self,
        fact: &RecordElicitationAsked,
        ctx: &Context,
    ) -> Result<RecordElicitationAskedEmits, Bug> {
        self.decide_record_elicitation_asked(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordElicitationAskedEmits::none, Into::into))
    }

    fn record_elicitation_answered(
        &self,
        fact: &RecordElicitationAnswered,
        ctx: &Context,
    ) -> Result<RecordElicitationAnsweredEmits, Bug> {
        self.decide_record_elicitation_answered(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordElicitationAnsweredEmits::none, Into::into))
    }

    fn record_prompt_expanded(
        &self,
        fact: &RecordPromptExpanded,
        ctx: &Context,
    ) -> Result<RecordPromptExpandedEmits, Bug> {
        self.decide_record_prompt_expanded(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordPromptExpandedEmits::none, Into::into))
    }

    fn record_instructions_loaded(
        &self,
        fact: &RecordInstructionsLoaded,
        ctx: &Context,
    ) -> Result<RecordInstructionsLoadedEmits, Bug> {
        self.decide_record_instructions_loaded(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordInstructionsLoadedEmits::none, Into::into))
    }

    fn record_task_created(
        &self,
        fact: &RecordTaskCreated,
        ctx: &Context,
    ) -> Result<RecordTaskCreatedEmits, Bug> {
        self.decide_record_task_created(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTaskCreatedEmits::none, Into::into))
    }

    fn record_task_completed(
        &self,
        fact: &RecordTaskCompleted,
        ctx: &Context,
    ) -> Result<RecordTaskCompletedEmits, Bug> {
        self.decide_record_task_completed(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordTaskCompletedEmits::none, Into::into))
    }

    /// Snapshots the folded run as its anchor, which holds every field of it.
    fn snapshot(&self) -> Option<crate::state_layer::RunState> {
        Some(anchor_of(&self.run))
    }

    fn restore(&mut self, anchor: crate::state_layer::RunState) -> Result<(), Report> {
        if anchor.schema < ANCHOR_SCHEMA {
            // A snapshot of an earlier shape lacks what the fold of the open
            // turns now holds (`started`, `fed`): the run refolds from its
            // events instead. A snapshot is derived data, so nothing is
            // migrated.
            return Err(Report::of(&angzarr_embedded::NotSnapshotted::of::<
                <crate::state_layer::RunState as angzarr_embedded::markup::DomainMessage>::Wire,
            >()));
        }
        self.run = state_of(anchor);
        Ok(())
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
pub(crate) mod tests;
