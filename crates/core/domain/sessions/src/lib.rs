//! The sessions domain. A session is one aggregate: its stream's root is the
//! UUIDv5 of its resource name, `projects/{project}/sessions/{session}`
//! ([`SessionName`], owner 2026-11-12, slice 2 B3/re-root), both harps
//! minted once and never changed. The name is kept unique by a claim stream
//! of its own at the same root, domain `session-names` (a destroyed
//! session's name stays claimed).
//!
//! The domain types, their wire conversions, their `DomainMessage` impls and
//! the [`SessionCommand`] and [`SessionEvent`] payloads are generated from
//! `proto/ctxloom/sessions/v1` (angzarr-build's markup layer);
//! [`SessionState`] and the rules are this crate's, and [`SessionAggregate`]
//! and [`NameClaimAggregate`] are the aggregates angzarr-embedded runs, on
//! those payloads.
//!
//! The rules are Go's, from `internal/core/sessions` (release/0.7): its
//! `BindSession` (a repeat of the bound id records nothing; a different id
//! with a transcript is a rotation that keeps the displaced binding; one
//! without never displaces), `AppendRotations`, `SetKeep` and `harp.Validate`;
//! a session's title is S55's (a harp never changes).

// Generated code: the event enum's conversions grow a line per event.
#[allow(dead_code, clippy::too_many_lines)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.sessions.v1.domain.rs"));
}
// The shared value types (`proto/ctxloom/type/v1`): this crate's own
// generated copy.
#[allow(dead_code)]
mod shared {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.type.v1.domain.rs"));
}
mod aggregate;
mod content;
mod context;
mod daemon;
mod deliveries;
mod harp;
mod ids;
mod launch;
mod lifeline;
mod name;
mod names;
mod outbox;
mod refusal;
mod rejection;
mod removal;
mod retry;
mod state;
mod upcast;
mod wake;

use angzarr_embedded::Timestamp;
use scheduler::RecordAlarmReached;

/// The session aggregate's commands, one variant per command type.
pub type SessionCommand = SessionStateCommand;
/// The session aggregate's events, one variant per event type.
pub type SessionEvent = SessionStateEvent;
/// The name-claim aggregate's commands, one variant per command type.
pub type NameClaimCommand = NameClaimStateCommand;
/// The name-claim aggregate's events, one variant per event type.
pub type NameClaimEvent = NameClaimStateEvent;
pub use aggregate::SessionAggregate;
pub use context::{drawn_on, owes, touched, CONFIG_CHANGED};
pub use daemon::{clear_handed_key, command_id, delivery_word, keyed_book, title_run_key};
pub use deliveries::{engine_deliveries, takes, told_by_the_daemon};
pub use generated::*;
pub use harp::{validate, validate_session_name, RESERVED_PREFIX, RESERVED_REASON};
pub use ids::{parse_id, request_id, IdInvalid};
pub use launch::{
    agent_launch_book, agent_launched_key, owned_child_grant, runner_hosts,
    DEFAULT_DELEGATION_LIMIT, RUNNER_HOSTED_ENGINES,
};
pub use lifeline::{DRAINED, REHOSTED, REHOST_BUDGET, RESTARTED};
pub use name::{project_id_root, root_of, ProjectName, SessionName, NAMESPACE};
pub use names::NameClaimAggregate;
pub use outbox::outbox_said_key;
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{SessionRejection, EN_US};
pub use removal::{removal_refused, OpenRemoval, RemovalStep};
pub use retry::{
    title_backoff_seconds, title_retry_alarm, title_retry_at, ArmsTitleRetry, DeliverToSessions,
    TITLE_RETRYABLE_ATTEMPTS, TITLE_RETRY_ALARM_PREFIX,
};
pub use shared::{Delivery, LoadedFile, Loadout, SessionRef};
pub use state::{Child, NameClaimState, SessionState, NAMES_DOMAIN, SESSION_DOMAIN};
#[cfg(any(test, feature = "test-support"))]
pub use upcast::recorded_inform;
pub use upcast::{session_upcaster, INFORM_RECAST_NOTE};
pub use wake::wakeable;

/// Fold a mint: every value the session holds from then on.
fn minted_applied(state: &mut SessionState, minted: &SessionMinted, recorded_at: Timestamp) {
    state.harp = minted.harp.clone();
    state.project_id = minted.project_id.clone();
    state.project_dir = minted.project_dir.clone();
    state.output_dir = minted.output_dir.clone();
    state.engine = minted.engine.clone();
    state.origin = Some(minted.origin);
    state.started_at = minted.started_at.unwrap_or(recorded_at);
    state.depth = minted.depth;
    state.owner = minted.owner.clone();
    state.workspace = minted.workspace.clone();
    state.runtime = minted.runtime.clone();
    launch_titled(state, minted.title.as_deref());
}

/// An adoption's rotations, each once, oldest first by when each rotated: an
/// adopted orphan older than everything on record lands before it (Go:
/// AppendRotations).
fn adopted_applied(state: &mut SessionState, adopted: &SessionAdopted, recorded_at: Timestamp) {
    for rotation in &adopted.rotations {
        if !state
            .rotations
            .iter()
            .any(|r| r.native_id == rotation.native_id)
        {
            state.rotations.push(stamped(rotation, recorded_at));
        }
    }
    state.rotations.sort_by_key(|r| {
        let at = r.rotated_at.unwrap_or_default();
        (at.seconds, at.nanos)
    });
}

/// Fold `event`, recorded at `recorded_at` (its page's
/// `EventMeta.recorded_at`), into `state`: what the aggregate's appliers do,
/// one place (public, so a reader of the stream folds as the aggregate does). A mint's start and a rotation's are
/// `recorded_at`, or the instant the event carries (an imported or adopted
/// one), read in preference. Pure: the same state, event and instant always
/// give the same result.
pub fn apply(state: &mut SessionState, event: &SessionEvent, recorded_at: Timestamp) {
    match event {
        SessionEvent::SessionMinted(minted) => minted_applied(state, minted, recorded_at),
        SessionEvent::EngineSessionBound(bound) => session_bound(state, bound, recorded_at),
        SessionEvent::KeptChanged(changed) => state.kept = changed.kept,
        SessionEvent::TitleSet(_) | SessionEvent::TitleFailed(_) => {
            on_title(state, event, recorded_at)
        }
        SessionEvent::TitleRetryDue(_) => {}
        SessionEvent::RetitleRequested(requested) => state.retitle = requested.id.clone(),
        SessionEvent::SessionAdopted(adopted) => adopted_applied(state, adopted, recorded_at),
        SessionEvent::EndRecorded(ended) => state.ended_at = Some(ended.at),
        // The transcript's observations are the read side's: no state of the session.
        SessionEvent::PromptSubmitted(_)
        | SessionEvent::AssistantTextShown(_)
        | SessionEvent::ToolCalled(_)
        | SessionEvent::ToolStarted(_)
        | SessionEvent::TaskCompleted(_)
        | SessionEvent::TaskCreated(_)
        | SessionEvent::InstructionsLoaded(_)
        | SessionEvent::PromptExpanded(_)
        | SessionEvent::ElicitationAnswered(_)
        | SessionEvent::ElicitationAsked(_)
        | SessionEvent::EngineSessionEnded(_)
        | SessionEvent::ToolDenied(_)
        | SessionEvent::Notified(_)
        | SessionEvent::SubagentStopped(_)
        | SessionEvent::SubagentStarted(_)
        | SessionEvent::TurnFailed(_)
        | SessionEvent::ToolFailed(_)
        | SessionEvent::TurnEnded(_)
        | SessionEvent::SessionEnded(_)
        | SessionEvent::CaptureGapped(_)
        | SessionEvent::ContextOwed(_)
        | SessionEvent::ContentOwed(_) => {}
        // A new context: a clear, and a compaction once finished (its
        // BEFORE leaves the context as it was). What a hook's delivery of
        // messages is keyed by (`hook_delivery_key`).
        SessionEvent::ConversationCleared(_) => state.context_epoch += 1,
        SessionEvent::Compacted(compacted) => {
            if compacted.phase == CompactionPhase::After {
                state.context_epoch += 1;
            }
        }
        // What the session's context covers: its loadout, and each
        // re-assembly's positions (the session decides what a library change
        // owes it on these).
        SessionEvent::LoadoutRecorded(loadout) => {
            state.context = Some(context::handed_by(loadout, recorded_at));
        }
        SessionEvent::ContextRedelivered(redelivered) => {
            if let Some(context) = state.context.as_mut() {
                context.cover(&redelivered.covered);
            }
        }
        // The watches of the session, and so whether a wake is offered it.
        SessionEvent::WatchOpened(_) | SessionEvent::WatchClosed(_) => wake::apply(state, event),
        SessionEvent::SessionRemovalIntended(_) | SessionEvent::RemovalStepDone(_) => {
            removal::apply(state, event)
        }
        // A run's end is when the session's last run ended (the proto's
        // RecordEnd: IncarnationEnded supersedes it), at its page's instant.
        SessionEvent::IncarnationEnded(_) => {
            state.ended_at = Some(recorded_at);
            lifeline::apply(state, event, recorded_at);
        }
        SessionEvent::IncarnationOwed(_)
        | SessionEvent::RestartOwed(_)
        | SessionEvent::MessagesRequeued(_) => {
            lifeline::apply(state, event, recorded_at);
        }
        // Retired (owner 2026-11-15: no stop latch): it folds to nothing.
        SessionEvent::StopOrdered(_) => {}
        // A clear is the read side's (the clear policy): no state of the
        // session.
        SessionEvent::ClearRequested(_) | SessionEvent::ClearHanded(_) => {}
        // A session's own launch: it is driven, with what its launch granted.
        SessionEvent::AgentLaunched(launched) => {
            state.driven = true;
            state.grant = launched
                .launch
                .as_ref()
                .and_then(|launch| launch.grant.clone());
            state.launch = launched.launch.clone();
        }
        SessionEvent::ChildAdmissionRecorded(recorded) => state.admission = Some(recorded.clone()),
        // A titler launch handed is the read side's, as a clear handed is.
        SessionEvent::OneShotHanded(_) => {}
        // Where its outbox stands: a flusher's draining and flushed facts.
        SessionEvent::OutboxDraining(_)
        | SessionEvent::OutboxFlushed(_)
        | SessionEvent::OutboxNoticeSaid(_) => {
            outbox::apply(state, event, recorded_at);
        }
        // The terminal wake's journal, and the messages still pending, so a
        // delivery records each once (the lean hook RPC).
        SessionEvent::WakeIssued(_)
        | SessionEvent::WakeDisarmed(_)
        | SessionEvent::WakeRedeemed(_)
        | SessionEvent::MessageSent(_)
        | SessionEvent::MessagesDelivered(_) => wake::apply(state, event),
        // A refused turn leaves its message pending: nothing to fold.
        SessionEvent::TurnRefused(_) => {}
        SessionEvent::SessionClosed(_)
        | SessionEvent::SessionReopened(_)
        | SessionEvent::ChildAdmitted(_)
        | SessionEvent::ChildLaunched(_)
        | SessionEvent::ChildLaunchFailed(_)
        | SessionEvent::ChildEnded(_)
        | SessionEvent::ChildForgotten(_) => daemon::apply(state, event),
    }
}

/// `rotation` with the instant it rotated: its own, else `recorded_at`.
fn stamped(rotation: &Rotation, recorded_at: Timestamp) -> Rotation {
    Rotation {
        rotated_at: Some(rotation.rotated_at.unwrap_or(recorded_at)),
        ..rotation.clone()
    }
}

/// A fact's answer: the event it records, or none when it changed nothing.
pub(crate) fn record<E: angzarr_embedded::markup::DomainMessage>(
    event: Option<E>,
) -> Result<angzarr_embedded::markup::FactEmit<SessionAggregate>, angzarr_embedded::markup::Bug> {
    Ok(angzarr_embedded::markup::FactEmit::of(event.map(|event| {
        angzarr_embedded::markup::pack_message(&event)
    })))
}

/// The workspace axis a mint records: the one asked for, `none` when the
/// command named none.
fn minted_workspace(asked: &str) -> String {
    match asked.is_empty() {
        true => isolation_axes::Workspace::None.word().to_string(),
        false => asked.to_string(),
    }
}

/// What a mint records: refused when the stream is `taken` (it holds a
/// session: its id is never reused) or the harp cannot be a
/// name.
fn session_minted(
    held: &SessionState,
    taken: bool,
    mint: &MintSession,
) -> Result<SessionMinted, SessionRejection> {
    if taken {
        return Err(SessionRejection::SessionExists {
            harp: held.harp.clone(),
        });
    }
    validate(&mint.harp)?;
    Ok(SessionMinted {
        harp: mint.harp.clone(),
        project_id: mint.project_id.clone(),
        project_dir: mint.project_dir.clone(),
        output_dir: mint.output_dir.clone(),
        engine: mint.engine.clone(),
        origin: mint.origin,
        started_at: mint.started_at,
        depth: mint.depth,
        owner: mint.owner.clone(),
        workspace: minted_workspace(&mint.workspace),
        title: mint.title.clone(),
        runtime: mint.runtime.clone(),
    })
}

/// What a bind records: `None` when it changes nothing (Go's `BindSession`).
///
/// A bind naming nothing records nothing. On a session already bound, the
/// bound id again records nothing, an id that comes with no transcript never
/// displaces the binding, and one that comes with a transcript is a
/// rotation: the displaced binding is carried in the event. On a session not
/// yet bound, the id and the transcript named are set.
fn engine_bound(
    held: &SessionState,
    bind: &BindEngineSession,
) -> Result<Option<EngineSessionBound>, SessionRejection> {
    let held = live(held)?;
    let (id, path) = (bind.native_id.as_str(), bind.transcript_path.as_str());
    if id.is_empty() && path.is_empty() {
        return Ok(None);
    }
    let engine_version = match bind.engine_version.as_deref() {
        Some(version) if !version.is_empty() => version.to_string(),
        _ => held.engine_version.clone(),
    };
    if held.native_id.is_empty() {
        let bound = EngineSessionBound {
            native_id: if id.is_empty() {
                held.native_id.clone()
            } else {
                id.to_string()
            },
            transcript_path: if path.is_empty() {
                held.transcript_path.clone()
            } else {
                path.to_string()
            },
            engine_version,
            displaced: None,
        };
        let unchanged = bound.native_id == held.native_id
            && bound.transcript_path == held.transcript_path
            && bound.engine_version == held.engine_version;
        return Ok((!unchanged).then_some(bound));
    }
    if id == held.native_id || id.is_empty() || path.is_empty() {
        return Ok(None);
    }
    Ok(Some(EngineSessionBound {
        native_id: id.to_string(),
        transcript_path: path.to_string(),
        engine_version,
        displaced: Some(Rotation {
            native_id: held.native_id.clone(),
            transcript_path: held.transcript_path.clone(),
            rotated_at: None,
        }),
    }))
}

/// What marking or unmarking keep records: `None` when it changes nothing.
fn kept_changed(
    held: &SessionState,
    set: &SetKept,
) -> Result<Option<KeptChanged>, SessionRejection> {
    let held = live(held)?;
    Ok((held.kept != set.kept).then_some(KeptChanged { kept: set.kept }))
}

/// A mint's own title: held, and counted as a title given, so none is generated.
fn launch_titled(state: &mut SessionState, title: Option<&str>) {
    if let Some(title) = title.filter(|t| !t.is_empty()) {
        state.title = title.to_string();
        state.titled = true;
    }
}

/// An engine session bound: the displaced binding joins the lineage once (a
/// duplicate entry would convert the same segment twice on a rebuild), and
/// the binding is the session's.
fn session_bound(state: &mut SessionState, bound: &EngineSessionBound, recorded_at: Timestamp) {
    if let Some(displaced) = &bound.displaced {
        if !state
            .rotations
            .iter()
            .any(|r| r.native_id == displaced.native_id)
        {
            state.rotations.push(stamped(displaced, recorded_at));
        }
    }
    state.native_id = bound.native_id.clone();
    state.transcript_path = bound.transcript_path.clone();
    state.engine_version = bound.engine_version.clone();
}

/// A title recorded: held, a title given from now on, and generated or not.
fn titled(state: &mut SessionState, set: &TitleSet) {
    state.title = set.title.clone();
    state.titled = true;
    state.title_generated = set.generated;
    // Any title set ends a retitle's request: its answer, or a rename that
    // overtook it.
    state.retitle.clear();
    state.title_failed_for = None;
    state.title_failure.clear();
    state.title_failures = 0;
    state.title_failed_at = None;
    state.title_failure_kind = 0;
    state.title_failure_inputs.clear();
}

/// Fold a title's event: set, or failed to be written (for which attempt, and
/// why).
fn on_title(state: &mut SessionState, event: &SessionEvent, recorded_at: Timestamp) {
    match event {
        SessionEvent::TitleSet(set) => titled(state, set),
        SessionEvent::TitleFailed(failed) => {
            state.title_failures = failures_for(state, &failed.retitle) + 1;
            state.title_failed_for = Some(failed.retitle.clone());
            state.title_failure = failed.reason.clone();
            state.title_failed_at = Some(recorded_at);
            state.title_failure_kind = i32::from(failed.kind);
            state.title_failure_inputs = failed.inputs.clone();
        }
        _ => {}
    }
}

/// What setting the title records (S55): `None` when it is the one held.
fn title_set(
    held: &SessionState,
    set: &SetSessionTitle,
) -> Result<Option<TitleSet>, SessionRejection> {
    let held = live(held)?;
    daemon::owner_may(held, set.requester.as_ref())?;
    // A generated title the person sets again as their own becomes explicit.
    Ok(
        (held.title != set.title || held.title_generated).then(|| TitleSet {
            title: set.title.clone(),
            generated: false,
        }),
    )
}

/// The longest generated title, in characters.
pub const GENERATED_TITLE_CHARS: usize = 60;

/// A title from a titler's answer: its first non-blank line, with the quotes
/// the model wraps it in taken off, cut to [`GENERATED_TITLE_CHARS`]; `None`
/// when nothing is left.
pub fn generated_title(answer: &str) -> Option<String> {
    let line = answer.lines().map(str::trim).find(|l| !l.is_empty())?;
    let unquoted = line
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '\u{201c}' | '\u{201d}'))
        .trim();
    (!unquoted.is_empty()).then(|| unquoted.chars().take(GENERATED_TITLE_CHARS).collect())
}

/// What a retitle request records: the request, on a live session; `None`
/// when that request is the one standing.
fn retitle_requested(
    held: &SessionState,
    request: &RequestRetitle,
) -> Result<Option<RetitleRequested>, SessionRejection> {
    let held = live(held)?;
    daemon::owner_may(held, request.requester.as_ref())?;
    Ok((held.retitle != request.id).then(|| RetitleRequested {
        id: request.id.clone(),
    }))
}

/// The titler failures held for the retitle id `retitle`: the count restarts
/// with each id, and a title set ends it.
pub fn failures_for(held: &SessionState, retitle: &str) -> u32 {
    if held.title_failed_for.as_deref() == Some(retitle) {
        held.title_failures
    } else {
        0
    }
}

/// What a failed titler records: the failure, on a live session, for the
/// attempt that follows the failures held; `None` for any other attempt (a
/// resend, a failure that raced a later one, one out of order).
fn title_failed(held: &SessionState, failed: &RecordTitleFailed) -> Option<TitleFailed> {
    (live(held).is_ok() && failed.attempt == failures_for(held, &failed.retitle) + 1).then(|| {
        TitleFailed {
            retitle: failed.retitle.clone(),
            reason: failed.reason.clone(),
            attempt: failed.attempt,
            kind: failed.kind,
            inputs: failed.inputs.clone(),
        }
    })
}

/// What the scheduler's alarm reached records: the next titler attempt owed,
/// when `alarm` is the retry alarm armed for the failure held, at the instant
/// it was armed, on a live session whose failure is retryable; else `None`.
fn title_retry_due(
    held: &SessionState,
    root: &[u8],
    alarm: &RecordAlarmReached,
) -> Option<TitleRetryDue> {
    let failed_at = held.title_failed_at?;
    let failures = held.title_failures;
    let retryable = held.title_failure_kind == i32::from(TitleFailureKind::Retryable);
    let ours = alarm.alarm_id == title_retry_alarm(root, failures);
    let due = title_retry_at(failed_at, failures) == Some(alarm.at);
    (live(held).is_ok() && retryable && ours && due).then(|| TitleRetryDue {
        attempt: failures + 1,
    })
}

/// What a suggested title records: a generated `TitleSet`, or `None` when a
/// title was ever recorded (an earlier rename, a clear, a launch title wins)
/// or the suggestion is unusable.
fn title_suggested(
    held: &SessionState,
    suggest: &SuggestTitle,
) -> Result<Option<TitleSet>, SessionRejection> {
    let held = live(held)?;
    if held.titled && held.retitle.is_empty() {
        return Ok(None);
    }
    Ok(generated_title(&suggest.title).map(|title| TitleSet {
        title,
        generated: true,
    }))
}

/// What an adopt records: the rotations new to the lineage (not the current
/// binding, not already in it, once each); `None` when none is.
fn adopted(
    held: &SessionState,
    adopt: &AdoptRotations,
) -> Result<Option<SessionAdopted>, SessionRejection> {
    let held = live(held)?;
    let mut known: Vec<&str> = held
        .rotations
        .iter()
        .map(|r| r.native_id.as_str())
        .collect();
    if !held.native_id.is_empty() {
        known.push(&held.native_id);
    }
    let mut new: Vec<Rotation> = Vec::new();
    for rotation in &adopt.rotations {
        let id = rotation.native_id.as_str();
        if known.contains(&id) || new.iter().any(|r| r.native_id == id) {
            continue;
        }
        new.push(rotation.clone());
    }
    Ok((!new.is_empty()).then_some(SessionAdopted { rotations: new }))
}

/// What an end fact records.
fn end_recorded(held: &SessionState, end: &RecordEnd) -> Result<EndRecorded, SessionRejection> {
    live(held)?;
    Ok(EndRecorded { at: end.at })
}

/// The session, if the stream holds one.
pub(crate) fn live(state: &SessionState) -> Result<&SessionState, SessionRejection> {
    if state.harp.is_empty() {
        return Err(SessionRejection::NoSession);
    }
    Ok(state)
}

/// The external id of a session's loadout for its incarnation
/// `incarnation` (step 10c U13): `loadout:<session>:<incarnation>`.
pub fn loadout_key(session: &str, incarnation: u32) -> String {
    format!("loadout:{session}:{incarnation}")
}

/// The external id of a context redelivered to `session` covering the tree
/// positions `cause` names (step 10c U13 rework, [`positions_text`]):
/// `reinject:<session>:<H(positions)>`, H the UUIDv5 of the text, so a
/// batch handed again is a DUPLICATE.
pub fn redelivery_key(session: &str, cause: &str) -> String {
    let hashed = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, cause.as_bytes());
    format!("reinject:{session}:{hashed}")
}

/// Files as one text, each `<tree>:<path>@<content id>`, sorted: what a
/// content-id key hashes, so the key is the files' ids and nothing else.
fn files_text(files: &[LoadedFile]) -> String {
    let mut named: Vec<String> = files
        .iter()
        .map(|file| format!("{}:{}@{}", file.tree, file.path, file.content_id))
        .collect();
    named.sort();
    named.join(",")
}

/// The external id of the change of `files` of `tree` owed to `session`:
/// `owed-ids:<session>:<tree>:<H(files)>`, H the UUIDv5 of their text, so a
/// change told again (a replay, a resend) is a DUPLICATE and an id that
/// differs is another change.
pub fn owed_content_key(session: &str, tree: &str, files: &[LoadedFile]) -> String {
    let hashed = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, files_text(files).as_bytes());
    format!("owed-ids:{session}:{tree}:{hashed}")
}

/// The external id of a context redelivered to `session` that covers `files`
/// at the ids they hold: `reinject:<session>:<H(files)>`, so a batch handed
/// again is a DUPLICATE.
pub fn content_redelivery_key(session: &str, files: &[LoadedFile]) -> String {
    let hashed = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, files_text(files).as_bytes());
    format!("reinject:{session}:{hashed}")
}

/// The external id of a hook's delivery of pending messages `ids` to
/// `session` in its context epoch `epoch`, with the wake `nonce` its prompt
/// was (empty: none): `handed:<session>:<epoch>:<nonce>:<ids, comma-joined>`.
/// A repeat of one delivery in one context is a DUPLICATE; a new context
/// epoch (a clear, a finished compaction) is a new delivery under a new key.
pub fn hook_delivery_key(session: &str, epoch: u32, nonce: &str, ids: &[String]) -> String {
    format!("handed:{session}:{epoch}:{nonce}:{}", ids.join(","))
}

/// Tree positions as one text, each `<tree>@<sequence>`, sorted by tree,
/// joined by `,` (step 10c U13 rework): what a redelivery's key hashes and
/// its record names as its cause.
pub fn positions_text(positions: &[TreePosition]) -> String {
    let mut named: Vec<String> = positions
        .iter()
        .map(|position| format!("{}@{}", position.tree, position.sequence))
        .collect();
    named.sort();
    named.join(",")
}

/// The external id of a change owed to `session` (step 10c U13 rework):
/// `owed:<session>:<tree>@<sequence>`, so a change told again (a book handed
/// again, the store replayed, a change found when a loadout was recorded) is
/// recorded once.
pub fn owed_key(session: &str, tree: &str, sequence: u64) -> String {
    format!("owed:{session}:{tree}@{sequence}")
}

/// The book that records `fact` on the session stream `cover` names, keyed
/// by `external_id`, so a repeat is answered DUPLICATE.
pub fn fact_book(
    cover: angzarr_embedded::v1::Cover,
    fact: &impl angzarr_embedded::markup::DomainMessage,
    external_id: &str,
) -> angzarr_embedded::v1::CommandBook {
    use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Fact, FactOrigin};
    CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(
                    angzarr_embedded::Any::from_msg(&fact.to_wire()).expect("a fact encodes"),
                ),
                origin: Some(FactOrigin {
                    external_id: external_id.to_string(),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

/// The cover of `session`'s (its stable id's text) stream; [`IdInvalid`]
/// for an id that names none.
pub(crate) fn session_cover(session: &str) -> Result<angzarr_embedded::v1::Cover, IdInvalid> {
    let id = parse_id(session)?;
    Ok(angzarr_embedded::v1::Cover {
        domain: SESSION_DOMAIN.to_string(),
        root: Some(angzarr_embedded::v1::Uuid::from_bytes(*id.as_bytes())),
        edition: None,
    })
}

/// The fact that `watcher` opened a watch of `session`
/// (`watch:<session>:<watcher>:open`: one watcher's watch is one).
pub fn watch_opened_book(
    session: &str,
    watcher: &str,
) -> Result<angzarr_embedded::v1::CommandBook, IdInvalid> {
    let fact = RecordWatchOpened {
        watcher: watcher.to_string(),
    };
    Ok(fact_book(
        session_cover(session)?,
        &fact,
        &format!("watch:{session}:{watcher}:open"),
    ))
}

/// The fact that `watcher`'s watch of `session` ended, for `cause` (the log's
/// word: `ended`, `dropped`, `daemon-start`), keyed
/// `watch:<session>:<watcher>:close`.
pub fn watch_closed_book(
    session: &str,
    watcher: &str,
    cause: &str,
) -> Result<angzarr_embedded::v1::CommandBook, IdInvalid> {
    let fact = RecordWatchClosed {
        watcher: watcher.to_string(),
        cause: cause.to_string(),
    };
    Ok(fact_book(
        session_cover(session)?,
        &fact,
        &format!("watch:{session}:{watcher}:close"),
    ))
}

/// The book that records `bind` on the session stream `cover` names: a Fact
/// body with `external_id` `bind:<session>:<native_id>` (plan 4.3), the session
/// being the cover's root, so a repeat is answered DUPLICATE. A bind that names
/// no native id is keyed by its transcript: `bind:<session>:path:<path>`.
/// (Owner ruling 2026-11-04, S5 review item 8.)
pub fn bind_book(
    cover: angzarr_embedded::v1::Cover,
    bind: &BindEngineSession,
) -> angzarr_embedded::v1::CommandBook {
    use angzarr_embedded::markup::DomainMessage;
    use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Fact, FactOrigin};
    let session = cover
        .root
        .as_ref()
        .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
        .map(|id| id.to_string())
        .unwrap_or_default();
    let key = if bind.native_id.is_empty() {
        format!("path:{}", bind.transcript_path)
    } else {
        bind.native_id.clone()
    };
    CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(
                    angzarr_embedded::Any::from_msg(&bind.to_wire()).expect("a bind encodes"),
                ),
                origin: Some(FactOrigin {
                    external_id: format!("bind:{session}:{key}"),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

#[cfg(test)]
#[path = "isolation.test.rs"]
mod isolation_tests;

#[cfg(test)]
#[path = "snapshots.test.rs"]
mod snapshots_tests;

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
