//! The runs domain. A run is one runner incarnation of a session: its stream's
//! root is UUIDv5(session, incarnation) (plan 3.3, D5 Q4), so a session's
//! second incarnation is a new stream and a late fact for an ended run can
//! never touch the resumed one. ONE run per incarnation, NOT per turn.

// The generated command enum: `EnqueueRun` carries the run's evidence and its
// lock (rulings 73e, 92), the other commands little, so its variants differ in
// size; a command is built once per run, so the size costs nothing. The event
// enum's conversions grow a line per event (as the sessions domain's do).
#[allow(dead_code, clippy::large_enum_variant, clippy::too_many_lines)]
pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.runs.v1.domain.rs"));
}
/// The aggregate's state, in the package of its own (`ctxloom.runs.state.v1`): its layer.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
pub mod state_layer {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.runs.state.v1.domain.rs"));
}
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));
/// The status a refusal message of a type URL declares: the wire crate's table, the one source.
pub use runs_proto::refusal_status_of;
// The generated adapters route every command and apply every event in one function each, which
// grows a line per event and command and nests a match per type: allowed here and nowhere else in
// the crate.
#[allow(clippy::too_many_lines, clippy::excessive_nesting)]
mod generated_adapters {
    include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
}
pub use generated_adapters::adapters;
/// The generated registration reads each component's first implementation at
/// `crate::default_<component>::Default<Component>`.
mod default_run {
    pub use crate::RunAggregate as DefaultRun;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
// The shared value types (`proto/ctxloom/type/v1`): this crate's own
// generated copy.
#[allow(dead_code)]
mod shared {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.type.v1.domain.rs"));
}
// The approvals' option and status types a run's asks carry (`ctxloom.approvals.v1`, a package of
// types alone): this crate's own generated copy.
#[allow(
    dead_code,
    unused_imports,
    clippy::large_enum_variant,
    clippy::too_many_lines
)]
mod approval_types {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.approvals.v1.domain.rs"));
}
mod aggregate;
mod answers;
mod asks;
mod grants;
mod lease;
#[cfg(test)]
#[path = "loadout.test.rs"]
mod loadout_tests;
mod options;
mod refusal;
mod rejection;
mod state;
mod turns;

pub use aggregate::{pre_launch_refusal, RunAggregate, StateBytesError, ANCHOR_SCHEMA};
pub use answers::FLOOR_PERCENT;
pub use approval_types::{ApprovalOption, ApprovalStatus, OptionKind};
pub use asks::{
    ask_expiry_alarm, ask_expiry_at, ask_key, ask_uid, fact_book, parse_ask_uid, AskStatus, RunAsk,
    ASK_EXPIRY_ALARM_PREFIX,
};
pub use domain::*;
pub use grants::{normalised, GRANT_ASK_SECONDS, GRANT_TOOL};
pub use lease::{lease_expires, Lease, DAEMON_HOLDERS, LEASE_EXPIRED, LOST_TURN};
pub use options::{
    bounded, claude_options, kind_word, Bounded, ALLOW_ALWAYS, ALLOW_ONCE, ALLOW_SESSION, DENY,
    DENY_ALWAYS, EXCERPT_BYTES,
};
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{LaunchFinding, RunRejection, EN_US};
/// The runs code keeps the names it already uses for the shared types.
pub use shared::{
    Delivery as TurnDelivery, LoadedFile, Loadout, SessionRef as Requester, TurnFailureClass,
};
pub use state::{apply, rode, OpenTurn, RunState, RUN_DOMAIN};

/// How many times in a row the engine may refuse one message before the run
/// gives it up: the session then holds it as a new delivery, so a message an
/// engine refuses for good leaves a bounded number of events.
pub const FEED_GIVE_UP_AFTER: u32 = 3;

/// The attempt number that keys the refusal recorded when an engine exits
/// holding messages, its `ordinal`th such exit (0 for the first): counted down
/// from the top, so no refusal of the feed's own, which counts up, reaches it.
pub fn held_lost_attempt(ordinal: u32) -> u32 {
    u32::MAX - ordinal
}

/// The root of the run stream for `session`'s `incarnation`: UUIDv5 of the
/// incarnation's decimal text in the session's own UUID namespace. FIXED once
/// chosen: run ids are derived from it. A session that is not UUID text has
/// the namespace of its own text, so the root is still a pure function of both.
pub fn run_root(session: &str, incarnation: u32) -> angzarr_embedded::v1::Uuid {
    let namespace = uuid::Uuid::parse_str(session)
        .unwrap_or_else(|_| uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, session.as_bytes()));
    let root = uuid::Uuid::new_v5(&namespace, incarnation.to_string().as_bytes());
    angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes())
}

/// The root of the run stream for `session`'s `incarnation`, as the text a
/// run is named by in an environment (`CTXLOOM_RUN`).
pub fn run_text(session: &str, incarnation: u32) -> String {
    uuid::Uuid::from_slice(&run_root(session, incarnation).value)
        .map(|run| run.to_string())
        .unwrap_or_default()
}

/// The external id of the fact that `message_ids` of `run` (its root as text)
/// were fed to the child's LLM, from the page (`turn`: the sequence of the
/// `TurnQueued`) they were queued by: `fed:<run>:<turn>:
/// <first message id>:<count>`. A resend of the same range is a DUPLICATE; a
/// partial feed's prefix is a range of its own.
pub fn turn_fed_key(run: &str, turn: u64, message_ids: &[String]) -> String {
    let first = message_ids.first().map_or("", String::as_str);
    format!("fed:{run}:{turn}:{first}:{}", message_ids.len())
}

/// [`turn_fed_key`] for the `attempt`th hand-over of the same messages (0 for
/// the first, whose key it is): after the engine refused or held them, the
/// re-send is recorded fed under its own key, or a DUPLICATE answer would leave
/// them un-fed and owed for good.
pub fn turn_fed_key_attempt(run: &str, turn: u64, message_ids: &[String], attempt: u32) -> String {
    let base = turn_fed_key(run, turn, message_ids);
    match attempt {
        0 => base,
        attempt => format!("{base}:{attempt}"),
    }
}

/// The external id of the fact that `message_ids` of `run`, recorded fed and
/// then recorded refused, were handed to the engine after all: `refed:<run>:
/// <turn>:<first message id>:<count>`. Another key than [`turn_fed_key`], whose
/// record stands already.
pub fn turn_refed_key(run: &str, turn: u64, message_ids: &[String]) -> String {
    let first = message_ids.first().map_or("", String::as_str);
    format!("refed:{run}:{turn}:{first}:{}", message_ids.len())
}

/// The external id of the fact that the engine of `run` (its root as text)
/// refused `message_ids` of the turn `turn` the feed gave it, the
/// `attempt`th time (0 for the first): `refused:<run>:<turn>:<first message
/// id>:<count>:<attempt>`. A resend of the same refusal is a DUPLICATE; a
/// refusal of the same range again is another.
pub fn feed_refused_key(run: &str, turn: u64, message_ids: &[String], attempt: u32) -> String {
    let first = message_ids.first().map_or("", String::as_str);
    format!(
        "refused:{run}:{turn}:{first}:{}:{attempt}",
        message_ids.len()
    )
}

/// The external id of the fact that the runner's engine of `run` (its root as text) took the
/// interrupt (or urgent) `message_ids` of the turn `turn` as the cut of the turn in flight:
/// `interrupt-observed:<run>:<turn>:<first message id>`. A report sent again is a DUPLICATE.
pub fn interrupt_observed_key(run: &str, turn: u64, message_ids: &[String]) -> String {
    let first = message_ids.first().map_or("", String::as_str);
    format!("interrupt-observed:{run}:{turn}:{first}")
}

/// The external id of the fact that the clear `clear_id` was handed to the
/// runner of `run` (its root as text): `clear-fed:<run>:<clear id>`.
pub fn clear_fed_key(run: &str, clear_id: &str) -> String {
    format!("clear-fed:{run}:{clear_id}")
}

/// The external id of the grant of an outage warning at the runner's attach
/// number `attach` of `run` (its root as text): `outage-warn:<run>:<attach>`.
pub fn outage_warn_key(run: &str, attach: u64) -> String {
    format!("outage-warn:{run}:{attach}")
}

/// The external id of the record that the daemon is back, at the runner's
/// attach number `attach` of `run` (its root as text), after an outage that
/// warned the engine: `outage-back:<run>:<attach>`.
pub fn outage_back_key(run: &str, attach: u64) -> String {
    format!("outage-back:{run}:{attach}")
}

/// The external id of the fact that `run` (its root as text) holds `loadout`
/// at `epoch`: `loadout:<run>:<epoch>:<H(files)>`, H the UUIDv5 of the sorted
/// `<tree>:<path>@<content id>` text. A resend of one recording is a
/// DUPLICATE, while a re-record at the same epoch over other ids (a
/// redelivery) is another.
pub fn loadout_key(run: &str, epoch: u32, loadout: &Loadout) -> String {
    let mut named: Vec<String> = loadout
        .files
        .iter()
        .map(|file| format!("{}:{}@{}", file.tree, file.path, file.content_id))
        .collect();
    named.sort();
    let hashed = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, named.join(",").as_bytes());
    format!("loadout:{run}:{epoch}:{hashed}")
}

/// The book that records `loadout` on the run of `session`'s `incarnation` at
/// `epoch`, keyed ([`loadout_key`]).
pub fn loadout_book(
    session: &str,
    incarnation: u32,
    epoch: u32,
    loadout: Loadout,
) -> angzarr_embedded::v1::ReferenceBook {
    let root = run_root(session, incarnation);
    let key = loadout_key(&root.to_string(), epoch, &loadout);
    let cover = angzarr_embedded::v1::Cover {
        aggregate: RUN_DOMAIN.to_string(),
        root: Some(root),
        edition: None,
    };
    fact_book(cover, &RecordLoadout { epoch, loadout }, &key)
}

#[cfg(test)]
#[path = "capture.test.rs"]
mod capture_tests;

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
