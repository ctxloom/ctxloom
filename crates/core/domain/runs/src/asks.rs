//! A run's permission asks (S25, S26): the engine asks, the run holds the ask
//! keyed by the engine's request id (claude's `tool_use_id`, ACP's JSON-RPC
//! request id), and it is settled once: answered with one of the options it
//! offers, expired by its own alarm, or withdrawn (its engine cancelled the
//! call, or the run ended with it waiting).
//!
//! The decisions here are pure functions of the folded [`RunState`] and what
//! the handlers of `aggregate.rs` receive; `state.rs` folds the events with
//! [`fold`]. The expiry alarm's id and instant are derived from the run's root
//! and the ask's recording ([`ask_expiry_alarm`], [`ask_expiry_at`]), which
//! the arming policy (`ctxloom-policies`) computes the same way.

use angzarr_embedded::markup::{DomainMessage, Failed};
use angzarr_embedded::v1::{Cover, FactOrigin, ReferenceBook};
use angzarr_embedded::{Any, ReferenceBookExt, Timestamp};

use crate::refusal::refuse;
use crate::{
    run_root, AnswerRunAsk, AnswerRunAskRefuses, ApprovalOption, ApprovalStatus, AskAnswered,
    AskExpired, AskRun, AskRunEmits, AskWithdrawn, Bug, RecordAskAlarmReached,
    RecordRunAskWithdrawn, RunAskSettled, RunAskSettledOutcome, RunAsked, RunEnded, RunRejection,
    RunState,
};

/// What an ask's expiry alarm's id begins with.
pub const ASK_EXPIRY_ALARM_PREFIX: &str = "run-ask-expiry:";

/// What a withdrawal for an ended run is told as.
pub const RUN_ENDED_REASON: &str = "the run ended";

/// `request_id`'s ask settled as `outcome`.
fn settled_as(request_id: String, outcome: RunAskSettledOutcome) -> RunAskSettled {
    RunAskSettled {
        request_id,
        outcome,
    }
}

/// `request_id`'s ask withdrawn for `reason`.
fn withdrawn(request_id: String, reason: String) -> RunAskSettled {
    settled_as(
        request_id,
        RunAskSettledOutcome::Withdrawn(AskWithdrawn { reason }),
    )
}

/// `request_id`'s ask denied for want of an answer.
fn expired(request_id: String) -> RunAskSettled {
    settled_as(request_id, RunAskSettledOutcome::Expired(AskExpired {}))
}

/// Where an ask stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskStatus {
    /// Asked, and waiting for its answer.
    Waiting,
    /// Answered with the option of this id.
    Answered(String),
    /// Denied for want of an answer (its time ran out, or it was 0).
    Expired,
    /// Withdrawn: its engine cancelled the call, or the run ended.
    Withdrawn,
}

impl AskStatus {
    /// How a settled ask was settled, as `runs-ask-settled` says it:
    /// `answered (<option>)`, `expired` or `withdrawn`; none while it waits.
    pub fn how(&self) -> Option<String> {
        match self {
            AskStatus::Answered(option) => Some(format!("answered ({option})")),
            AskStatus::Expired => Some("expired".to_string()),
            AskStatus::Withdrawn => Some("withdrawn".to_string()),
            AskStatus::Waiting => None,
        }
    }
}

/// An ask as the run holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct RunAsk {
    /// The engine's request id: the ask's key within the run.
    pub request_id: String,
    /// `ask-<adjective>-<noun>`: the name a person answers by.
    pub ask_id: String,
    pub engine: String,
    pub tool_name: String,
    pub options: Vec<ApprovalOption>,
    pub status: AskStatus,
    /// Its expiry alarm's id; empty for an ask with no time.
    pub alarm_id: String,
    /// When it runs out: recorded plus its time; none with no time.
    pub expires: Option<Timestamp>,
    /// The grant the ask is for, when it is a `RequestGrant`'s.
    pub grant: Option<crate::GrantRequest>,
}

/// The external id of the fact that the engine asked `request_id` in `run`
/// (its root as text): a redelivery is a DUPLICATE.
pub fn ask_key(run: &str, request_id: &str) -> String {
    format!("ask:{run}:{request_id}")
}

/// The book that records `fact` on the stream `cover` names, keyed
/// `external_id`: a redelivery is a DUPLICATE.
pub fn fact_book<M: DomainMessage>(cover: Cover, fact: &M, external_id: &str) -> ReferenceBook {
    ReferenceBook::fact(
        cover,
        Any::from_msg(&fact.to_wire()).expect("a fact encodes"),
        FactOrigin {
            external_id: external_id.to_string(),
            description: String::new(),
        },
    )
}

/// The identity of an ask across runs: its run's root (a UUID's text) and the
/// engine's request id, `<run>:<request id>`. A request id may hold any
/// character but is read after the first colon, which a UUID never holds.
pub fn ask_uid(run: &str, request_id: &str) -> String {
    format!("{run}:{request_id}")
}

/// The run and the request id an [`ask_uid`] names; none for text that is
/// neither a UUID nor a request id after it.
pub fn parse_ask_uid(uid: &str) -> Option<(uuid::Uuid, &str)> {
    let (run, request_id) = uid.split_once(':')?;
    let run = uuid::Uuid::parse_str(run).ok()?;
    (!request_id.is_empty()).then_some((run, request_id))
}

/// The expiry alarm of the ask `request_id` of the run whose stream's root is
/// `root`: `run-ask-expiry:<the root as a UUID's text>:<request id>`.
pub fn ask_expiry_alarm(root: &[u8], request_id: &str) -> String {
    let uid = uuid::Uuid::from_slice(root)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default();
    format!("{ASK_EXPIRY_ALARM_PREFIX}{uid}:{request_id}")
}

/// When an ask recorded at `asked` with `timeout_seconds` runs out.
pub fn ask_expiry_at(asked: Timestamp, timeout_seconds: u32) -> Timestamp {
    Timestamp {
        seconds: asked.seconds + i64::from(timeout_seconds),
        nanos: asked.nanos,
    }
}

impl RunState {
    /// The ask the engine's `request_id` keys, if the run holds it.
    pub fn ask(&self, request_id: &str) -> Option<&RunAsk> {
        self.asks.iter().find(|ask| ask.request_id == request_id)
    }

    /// The asks still waiting, oldest first.
    pub fn waiting_asks(&self) -> impl Iterator<Item = &RunAsk> {
        self.asks
            .iter()
            .filter(|ask| ask.status == AskStatus::Waiting)
    }
}

/// The events of an ask the engine made: recorded once (a redelivery is the
/// same ask), and with a timeout of 0 (`approval_timeout: now`) expired in
/// the same decide. Refused on a run that has ended.
pub(crate) fn decide_asked<S>(
    state: &RunState,
    live: bool,
    cmd: AskRun,
) -> Result<AskRunEmits<S>, RunRejection> {
    if !live {
        return Err(RunRejection::Ended);
    }
    if state.ask(&cmd.request_id).is_some() {
        return Ok(AskRunEmits::none());
    }
    let at_once = cmd.timeout_seconds == 0;
    let request_id = cmd.request_id.clone();
    let asked = RunAsked {
        request_id: cmd.request_id,
        ask_id: cmd.ask_id,
        engine: cmd.engine,
        root: cmd.root,
        tool_name: cmd.tool_name,
        input_excerpt: cmd.input_excerpt,
        input_bytes: cmd.input_bytes,
        input_sha256: cmd.input_sha256,
        timeout_seconds: cmd.timeout_seconds,
        options: cmd.options,
        name: cmd.name,
        child_name: cmd.child_name,
        root_name: cmd.root_name,
        child: cmd.child,
        grant: None,
    };
    let events = AskRunEmits::from(asked);
    Ok(match at_once {
        true => events.and(expired(request_id)),
        false => events,
    })
}

/// The engine cancelled its call: withdrawn while the ask waits; nothing on a
/// settled or unknown one.
pub(crate) fn decide_withdrawn(
    state: &RunState,
    fact: RecordRunAskWithdrawn,
) -> Option<RunAskSettled> {
    let waiting = state
        .ask(&fact.request_id)
        .is_some_and(|ask| ask.status == AskStatus::Waiting);
    waiting.then(|| withdrawn(fact.request_id, fact.reason))
}

/// The scheduler says an alarm is reached: re-checked against the ask's own
/// state, it expires the ask only while it waits, for its own alarm at the
/// instant it armed. Anything else records nothing.
pub(crate) fn decide_expired(
    state: &RunState,
    fact: &RecordAskAlarmReached,
) -> Option<RunAskSettled> {
    let ask = state
        .asks
        .iter()
        .find(|ask| !ask.alarm_id.is_empty() && ask.alarm_id == fact.alarm_id)?;
    let due = ask.expires == Some(fact.at);
    (ask.status == AskStatus::Waiting && due).then(|| expired(ask.request_id.clone()))
}

/// The answer, or why it cannot be given, in the order judged: no ask, a
/// settled one, an option it does not offer, a message its engine cannot
/// carry.
pub(crate) fn decide_answer(
    state: &RunState,
    cmd: AnswerRunAsk,
) -> Result<RunAskSettled, RunRejection> {
    let request_id = cmd.request_id.clone();
    let Some(ask) = state.ask(&request_id) else {
        return Err(RunRejection::AskUnknown { request_id });
    };
    if let Some(how) = ask.status.how() {
        return Err(RunRejection::AskSettled { request_id, how });
    }
    let Some(option) = ask.options.iter().find(|o| o.id == cmd.option) else {
        let offered: Vec<&str> = ask.options.iter().map(|o| o.id.as_str()).collect();
        return Err(RunRejection::AskOptionNotOffered {
            request_id,
            option: cmd.option,
            offered: offered.join(", "),
        });
    };
    // An ACP option is relayed by its own id, and ACP's answer is that id
    // alone (Q6).
    if !cmd.message.is_empty() && !option.engine_option_id.is_empty() {
        return Err(RunRejection::AskMessageNotRelayed {
            request_id,
            engine: ask.engine.clone(),
        });
    }
    Ok(settled_as(
        request_id,
        RunAskSettledOutcome::Answered(AskAnswered {
            option: cmd.option,
            kind: option.kind,
            message: cmd.message,
        }),
    ))
}

/// An Emits value a handler's decision builds up one event at a time: what the helpers shared
/// by several facts build into (each fact's Emits implements it).
pub(crate) trait Emitted: Sized {
    /// No event.
    fn nothing() -> Self;
    /// These events, then `next`.
    fn then_record(self, next: impl Into<Self>) -> Self;
}

macro_rules! emitted {
    ($($emits:ident),* $(,)?) => {$(
        impl Emitted for crate::$emits {
            fn nothing() -> Self {
                crate::$emits::none()
            }
            fn then_record(self, next: impl Into<Self>) -> Self {
                self.and(next)
            }
        }
    )*};
}
emitted!(
    RecordTurnConcludedEmits,
    RecordRunExitedEmits,
    RecordLaunchFailedEmits,
    RecordRunLostEmits,
);

/// The run's end withdraws the asks still waiting, in the same decision
/// that records the end: `out` with those withdrawals appended, before `RunEnded`; `out` itself
/// when there is no end.
pub(crate) fn withdrawn_with<E: Emitted + From<RunAskSettled>>(
    out: E,
    state: &RunState,
    ended: &Option<RunEnded>,
) -> E {
    if ended.is_none() {
        return out;
    }
    state.waiting_asks().fold(out, |out, ask| {
        out.then_record(withdrawn(
            ask.request_id.clone(),
            RUN_ENDED_REASON.to_string(),
        ))
    })
}

/// An end fact's events: the run's end (none when it is not live) with the
/// withdrawal of the asks still waiting before it.
pub(crate) fn recorded_end<E: Emitted + From<RunAskSettled> + From<RunEnded>>(
    state: &RunState,
    ended: Option<RunEnded>,
) -> Result<E, Bug> {
    recorded_end_after(E::nothing(), state, ended)
}

/// [`recorded_end`] after `out`: the events `out` holds, the withdrawals, then the end.
pub(crate) fn recorded_end_after<E: Emitted + From<RunAskSettled> + From<RunEnded>>(
    out: E,
    state: &RunState,
    ended: Option<RunEnded>,
) -> Result<E, Bug> {
    let out = withdrawn_with(out, state, &ended);
    Ok(match ended {
        Some(ended) => out.then_record(ended),
        None => out,
    })
}

/// What `AnswerRunAsk` fails with for `rejection`, under the status its
/// refusal message declares.
pub(crate) fn answer_refused(rejection: RunRejection) -> Failed<AnswerRunAskRefuses> {
    refuse!(
        RunRejection,
        rejection,
        [
            AskUnknown{request_id} => AskUnknown,
            AskSettled{request_id, how} => AskIsSettled,
            AskOptionNotOffered{request_id, option, offered} => AskOptionNotOffered,
            AskMessageNotRelayed{request_id, engine} => AskMessageNotRelayed
        ]
    )
}

/// The anchor of an ask.
pub(crate) fn anchor_of(ask: &RunAsk) -> crate::domain::RunAskState {
    let (status, answered_option) = match &ask.status {
        AskStatus::Waiting => (ApprovalStatus::Waiting, String::new()),
        AskStatus::Answered(option) => (ApprovalStatus::Answered, option.clone()),
        AskStatus::Expired => (ApprovalStatus::Expired, String::new()),
        AskStatus::Withdrawn => (ApprovalStatus::Withdrawn, String::new()),
    };
    crate::domain::RunAskState {
        request_id: ask.request_id.clone(),
        ask_id: ask.ask_id.clone(),
        engine: ask.engine.clone(),
        tool_name: ask.tool_name.clone(),
        options: ask.options.clone(),
        status: Some(status),
        answered_option,
        alarm_id: ask.alarm_id.clone(),
        expires: ask.expires,
        grant: ask.grant.clone(),
    }
}

/// The ask an anchor holds; an anchor with no status reads as waiting.
pub(crate) fn ask_of(anchor: crate::domain::RunAskState) -> RunAsk {
    let status = match anchor.status {
        None | Some(ApprovalStatus::Waiting) => AskStatus::Waiting,
        Some(ApprovalStatus::Answered) => AskStatus::Answered(anchor.answered_option),
        Some(ApprovalStatus::Expired) => AskStatus::Expired,
        Some(ApprovalStatus::Withdrawn) => AskStatus::Withdrawn,
    };
    RunAsk {
        request_id: anchor.request_id,
        ask_id: anchor.ask_id,
        engine: anchor.engine,
        tool_name: anchor.tool_name,
        options: anchor.options,
        status,
        alarm_id: anchor.alarm_id,
        expires: anchor.expires,
        grant: anchor.grant,
    }
}

/// Fold an ask's event into `state`; `recorded` is the page's instant. The
/// expiry alarm is derived from the run's own root, which its session and
/// incarnation make.
pub(crate) fn fold(state: &mut RunState, event: &crate::RunEvent, recorded: Option<Timestamp>) {
    use crate::RunEvent;
    match event {
        RunEvent::RunAsked(asked) => {
            // An ask with no time is expired in its own decide: no alarm.
            let timed = asked.timeout_seconds > 0;
            let root = run_root(&state.session, state.incarnation);
            state.asks.push(RunAsk {
                request_id: asked.request_id.clone(),
                ask_id: asked.ask_id.clone(),
                engine: asked.engine.clone(),
                tool_name: asked.tool_name.clone(),
                options: asked.options.clone(),
                status: AskStatus::Waiting,
                alarm_id: match timed {
                    true => ask_expiry_alarm(&root.value, &asked.request_id),
                    false => String::new(),
                },
                expires: recorded
                    .filter(|_| timed)
                    .map(|at| ask_expiry_at(at, asked.timeout_seconds)),
                grant: asked.grant.clone(),
            });
        }
        RunEvent::RunAskSettled(settled) => {
            let status = match &settled.outcome {
                RunAskSettledOutcome::Answered(answered) => {
                    AskStatus::Answered(answered.option.clone())
                }
                RunAskSettledOutcome::Expired(_) => AskStatus::Expired,
                RunAskSettledOutcome::Withdrawn(_) => AskStatus::Withdrawn,
            };
            settle(state, &settled.request_id, status);
        }
        _ => {}
    }
}

fn settle(state: &mut RunState, request_id: &str, status: AskStatus) {
    if let Some(ask) = state.asks.iter_mut().find(|a| a.request_id == request_id) {
        ask.status = status;
    }
}

#[cfg(test)]
#[path = "asks.test.rs"]
mod tests;
