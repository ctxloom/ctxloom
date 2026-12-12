//! The session and the name claim, folded from their events, and their wire
//! forms.

use angzarr_embedded::{Timestamp, WireError};

use crate::{Origin, Rotation, SessionRef};

/// The sessions domain's name: every session stream's `Cover.domain`.
pub const SESSION_DOMAIN: &str = "sessions";

/// The name claims' domain: every claim stream's `Cover.domain`.
pub const NAMES_DOMAIN: &str = "session-names";

/// The projects' domain (S54): one stream per project, holding its harp.
pub const PROJECTS_DOMAIN: &str = "projects";

/// The project harps' claim domain (S54): one stream per harp text.
pub const PROJECT_NAMES_DOMAIN: &str = "project-names";

/// The session, folded from its events. Derived values (its summary, its
/// state now) are computed when read, never stored.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionState {
    pub harp: String,
    pub project_id: String,
    pub project_dir: String,
    pub output_dir: String,
    pub engine: String,
    pub origin: Option<Origin>,
    pub native_id: String,
    pub transcript_path: String,
    pub engine_version: String,
    /// Every binding displaced, oldest first.
    pub rotations: Vec<Rotation>,
    pub kept: bool,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    /// The session's depth in its tree (minimal lineage, owner ruling
    /// 2026-11-04, S5 review Q2 (b)); 0 for an owner.
    pub depth: u32,
    /// The run lifeline (plan 3.1): the highest incarnation the session has
    /// owed; 0 until the first.
    pub incarnation: u32,
    /// The incarnation owed or running and not yet ended, if any.
    pub open_incarnation: Option<u32>,
    /// The owner a child was minted for (D26); `None` for a top-level
    /// session.
    pub owner: Option<SessionRef>,
    /// Set by `SessionClosed`, terminal (K1): no message, clear or new
    /// incarnation after it.
    pub closed: bool,
    pub closed_cause: String,
    /// Who asked for the close (`SessionClosed.requester`); `None`: the user,
    /// or not closed.
    pub closed_by: Option<SessionRef>,
    /// The children this session holds as an owner, oldest first: launched
    /// and not yet ended, failed or forgotten (K2).
    pub children: Vec<Child>,
    /// The free-text title `session title` sets (S55); empty when none is.
    pub title: String,
    /// A title was ever recorded or given, a clear included: a suggested
    /// title never overwrites one.
    pub titled: bool,
    /// The held title was suggested, not set by a person.
    pub title_generated: bool,
    /// The retitle requested and not yet answered or overtaken; empty when
    /// none is.
    pub retitle: String,
    /// The retitle id (empty: the automatic title) whose titler failed; none
    /// when none did.
    pub title_failed_for: Option<String>,
    /// Why it failed.
    pub title_failure: String,
    /// The failures recorded for `title_failed_for`: the next attempt is this
    /// plus one.
    pub title_failures: u32,
    /// When the last was recorded.
    pub title_failed_at: Option<Timestamp>,
    /// The last one's kind, as the wire's `TitleFailureKind` number.
    pub title_failure_kind: i32,
    /// The names the last one depended on.
    pub title_failure_inputs: String,
    /// The workspace axis it was minted on: `none` or `worktree`.
    pub workspace: String,
    /// The runtime axis it was minted on; empty when none was recorded.
    pub runtime: String,
    /// The terminal wake outstanding, by its nonce; empty when none is.
    pub wake_outstanding: String,
    /// The last wake, disarmed unanswered with nothing issued or redeemed
    /// after it, by its nonce: `session show`'s "wake sent, not answered".
    pub wake_unanswered: String,
    /// The ids of the pending messages a wake was issued for, in the order
    /// woken, dropped once delivered: what a restarted poster starts from.
    pub woken: Vec<String>,
    /// The ids of the messages sent and not yet delivered, in the order
    /// sent: what a `DeliverMessages` may still record (the lean hook RPC).
    pub pending_messages: Vec<String>,
    /// The ids of every message recorded, in the order sent, kept after
    /// delivery: a send naming one records nothing.
    pub sent_messages: Vec<String>,
    /// The watchers with a watch of the session open, in the order opened
    /// (P5): the session is wakeable while one is.
    pub watchers: Vec<String>,
    /// The restart owed for its open incarnation (step 10e Stage 2a), until
    /// the next incarnation is owed; none when none is.
    pub restart_owed: Option<crate::RestartOwed>,
    /// The context its loadout was handed, and where that stands: what the
    /// session decides a library change owes it on; none until a loadout is
    /// recorded.
    pub context: Option<crate::ContextHanded>,
    /// When each re-host was recorded, oldest first.
    pub rehosted_at: Vec<Timestamp>,
    /// When the last incarnation ended; none until one has.
    pub incarnation_lost_at: Option<Timestamp>,
    /// Where its outbox stands, as its last recorded outbox fact said; none
    /// until one is recorded.
    pub outbox: Option<crate::OutboxState>,
    /// The session has its own launch recorded (`AgentLaunched`): it is a
    /// driven session, hosted from that record whether an owner launched it
    /// or not.
    pub driven: bool,
    /// What its launch granted it; none: the defaults of its kind.
    pub grant: Option<crate::Grant>,
    /// The launch recorded before its mint, which `MintChild` mints from.
    pub launch: Option<crate::AgentLaunch>,
    /// The owner's admission, recorded before the mint.
    pub admission: Option<crate::ChildAdmissionRecorded>,
    /// How many times the engine's conversation was reset (a clear, a
    /// compaction's AFTER): the context epoch a hook's delivery of messages
    /// is keyed by.
    pub context_epoch: u32,
}

impl From<SessionState> for sessions_proto::v1::SessionState {
    fn from(value: SessionState) -> Self {
        sessions_proto::v1::SessionState {
            harp: value.harp,
            project_id: value.project_id,
            project_dir: value.project_dir,
            output_dir: value.output_dir,
            engine: value.engine,
            origin: value.origin.map_or(0, i32::from),
            native_id: value.native_id,
            transcript_path: value.transcript_path,
            engine_version: value.engine_version,
            rotations: value
                .rotations
                .into_iter()
                .map(sessions_proto::v1::Rotation::from)
                .collect(),
            kept: value.kept,
            started_at: Some(value.started_at),
            ended_at: value.ended_at,
            depth: value.depth,
            incarnation: value.incarnation,
            open_incarnation: value.open_incarnation,
            owner: value.owner.map(sessions_proto::v1::SessionRef::from),
            closed: value.closed,
            closed_cause: value.closed_cause,
            closed_by: value.closed_by.map(sessions_proto::v1::SessionRef::from),
            children: value
                .children
                .into_iter()
                .map(sessions_proto::v1::Child::from)
                .collect(),
            title: value.title,
            titled: value.titled,
            title_generated: value.title_generated,
            retitle: value.retitle,
            title_failed_for: value.title_failed_for,
            title_failure: value.title_failure,
            title_failures: value.title_failures,
            title_failed_at: value.title_failed_at,
            title_failure_kind: (value.title_failure_kind != 0).then_some(value.title_failure_kind),
            title_failure_inputs: value.title_failure_inputs,
            workspace: value.workspace,
            runtime: value.runtime,
            wake_outstanding: value.wake_outstanding,
            wake_unanswered: value.wake_unanswered,
            woken: value.woken,
            pending_messages: value.pending_messages,
            sent_messages: value.sent_messages,
            watchers: value.watchers,
            restart_owed: value
                .restart_owed
                .map(sessions_proto::v1::RestartOwed::from),
            context: value.context.map(sessions_proto::v1::ContextHanded::from),
            rehosted_at: value.rehosted_at,
            incarnation_lost_at: value.incarnation_lost_at,
            outbox: value.outbox.map(sessions_proto::v1::OutboxState::from),
            driven: value.driven,
            grant: value.grant.map(sessions_proto::v1::Grant::from),
            launch: value.launch.map(sessions_proto::v1::AgentLaunch::from),
            admission: value
                .admission
                .map(sessions_proto::v1::ChildAdmissionRecorded::from),
            context_epoch: value.context_epoch,
        }
    }
}

impl TryFrom<sessions_proto::v1::SessionState> for SessionState {
    type Error = WireError;

    fn try_from(value: sessions_proto::v1::SessionState) -> Result<Self, WireError> {
        let origin = match value.origin {
            0 => None,
            other => Some(
                Origin::try_from(other).map_err(|value| WireError::UnknownEnum {
                    message: "ctxloom.sessions.v1.SessionState",
                    field: "origin",
                    value,
                })?,
            ),
        };
        Ok(SessionState {
            harp: value.harp,
            project_id: value.project_id,
            project_dir: value.project_dir,
            output_dir: value.output_dir,
            engine: value.engine,
            origin,
            native_id: value.native_id,
            transcript_path: value.transcript_path,
            engine_version: value.engine_version,
            rotations: value
                .rotations
                .into_iter()
                .map(Rotation::try_from)
                .collect::<Result<Vec<_>, _>>()?,
            kept: value.kept,
            started_at: value.started_at.ok_or(WireError::Missing {
                message: "ctxloom.sessions.v1.SessionState",
                field: "started_at",
            })?,
            ended_at: value.ended_at,
            depth: value.depth,
            incarnation: value.incarnation,
            open_incarnation: value.open_incarnation,
            owner: value.owner.map(SessionRef::try_from).transpose()?,
            closed: value.closed,
            closed_cause: value.closed_cause,
            closed_by: value.closed_by.map(SessionRef::try_from).transpose()?,
            children: value
                .children
                .into_iter()
                .map(Child::try_from)
                .collect::<Result<Vec<_>, _>>()?,
            title: value.title,
            titled: value.titled,
            title_generated: value.title_generated,
            retitle: value.retitle,
            title_failed_for: value.title_failed_for,
            title_failure: value.title_failure,
            title_failures: value.title_failures,
            title_failed_at: value.title_failed_at,
            title_failure_kind: value.title_failure_kind.unwrap_or_default(),
            title_failure_inputs: value.title_failure_inputs,
            workspace: value.workspace,
            runtime: value.runtime,
            wake_outstanding: value.wake_outstanding,
            wake_unanswered: value.wake_unanswered,
            woken: value.woken,
            pending_messages: value.pending_messages,
            sent_messages: value.sent_messages,
            watchers: value.watchers,
            restart_owed: value
                .restart_owed
                .map(crate::RestartOwed::try_from)
                .transpose()?,
            context: value
                .context
                .map(crate::ContextHanded::try_from)
                .transpose()?,
            rehosted_at: value.rehosted_at,
            incarnation_lost_at: value.incarnation_lost_at,
            outbox: value.outbox.map(crate::OutboxState::try_from).transpose()?,
            driven: value.driven,
            grant: value.grant.map(crate::Grant::try_from).transpose()?,
            launch: value.launch.map(crate::AgentLaunch::try_from).transpose()?,
            admission: value
                .admission
                .map(crate::ChildAdmissionRecorded::try_from)
                .transpose()?,
            context_epoch: value.context_epoch,
        })
    }
}

/// One child an owner holds (K2): the child session and the directory it
/// works in. Hand-written: no command or event carries it whole, so the
/// markup generates none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Child {
    pub session: Option<SessionRef>,
    pub root: String,
    /// Held but never counted toward the delegation limit.
    pub internal: bool,
}

impl From<Child> for sessions_proto::v1::Child {
    fn from(value: Child) -> Self {
        sessions_proto::v1::Child {
            session: value.session.map(sessions_proto::v1::SessionRef::from),
            root: value.root,
            internal: value.internal,
        }
    }
}

impl TryFrom<sessions_proto::v1::Child> for Child {
    type Error = WireError;

    fn try_from(value: sessions_proto::v1::Child) -> Result<Self, WireError> {
        Ok(Child {
            session: value.session.map(SessionRef::try_from).transpose()?,
            root: value.root,
            internal: value.internal,
        })
    }
}

/// A name's claim, folded from its events: held by a session, or free.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameClaimState {
    pub project_id: String,
    pub harp: String,
    /// The stable id of the holder; empty while the name is free.
    pub session: String,
    /// Whether the stream has history.
    pub claimed: bool,
}

impl From<NameClaimState> for sessions_proto::v1::NameClaimState {
    fn from(value: NameClaimState) -> Self {
        sessions_proto::v1::NameClaimState {
            project_id: value.project_id,
            harp: value.harp,
            session: value.session,
            claimed: value.claimed,
        }
    }
}

impl TryFrom<sessions_proto::v1::NameClaimState> for NameClaimState {
    type Error = WireError;

    fn try_from(value: sessions_proto::v1::NameClaimState) -> Result<Self, WireError> {
        Ok(NameClaimState {
            project_id: value.project_id,
            harp: value.harp,
            session: value.session,
            claimed: value.claimed,
        })
    }
}

/// A project, folded from its events (S54): its harp, empty until named,
/// and its registration (owner, 2026-11-12): the root a daemon client
/// registered it from and its VCS identity, empty until registered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectState {
    pub project_id: String,
    pub harp: String,
    pub root: String,
    pub git_common_dir: String,
    pub root_commit: String,
    /// The session removals intended and not yet done, by request id (O2,
    /// step 10b U9).
    pub removals: std::collections::BTreeMap<String, OpenRemoval>,
    /// The seal keys seen, by id, each with its fingerprint (never a key).
    pub seal_keys: std::collections::BTreeMap<String, String>,
    /// The id of the project's current seal key; empty until one is seen.
    pub current_seal_key: String,
    /// Its directories are keyed by its harp, moved there from its id (owner
    /// rulings 2026-12-08 and 2026-12-09): a client naming it by its harp is
    /// this project.
    pub id_moved: bool,
}

impl From<ProjectState> for sessions_proto::v1::ProjectState {
    fn from(value: ProjectState) -> Self {
        sessions_proto::v1::ProjectState {
            project_id: value.project_id,
            harp: value.harp,
            root: value.root,
            git_common_dir: value.git_common_dir,
            root_commit: value.root_commit,
            removals: value
                .removals
                .into_iter()
                .map(|(id, removal)| (id, removal.into()))
                .collect(),
            seal_keys: value.seal_keys.into_iter().collect(),
            current_seal_key: value.current_seal_key,
            id_moved: value.id_moved,
        }
    }
}

impl TryFrom<sessions_proto::v1::ProjectState> for ProjectState {
    type Error = WireError;

    fn try_from(value: sessions_proto::v1::ProjectState) -> Result<Self, WireError> {
        Ok(ProjectState {
            project_id: value.project_id,
            harp: value.harp,
            root: value.root,
            git_common_dir: value.git_common_dir,
            root_commit: value.root_commit,
            removals: value
                .removals
                .into_iter()
                .map(|(id, removal)| Ok((id, removal.try_into()?)))
                .collect::<Result<_, WireError>>()?,
            seal_keys: value.seal_keys.into_iter().collect(),
            current_seal_key: value.current_seal_key,
            id_moved: value.id_moved,
        })
    }
}

/// A session removal intended and not yet done (O2, step 10b U9): its
/// steps in order, and how many are done.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenRemoval {
    pub request_id: String,
    pub harp: String,
    pub steps: Vec<String>,
    pub done: u32,
}

impl From<OpenRemoval> for sessions_proto::v1::OpenRemoval {
    fn from(value: OpenRemoval) -> Self {
        sessions_proto::v1::OpenRemoval {
            request_id: value.request_id,
            harp: value.harp,
            steps: value.steps,
            done: value.done,
        }
    }
}

impl TryFrom<sessions_proto::v1::OpenRemoval> for OpenRemoval {
    type Error = WireError;

    fn try_from(value: sessions_proto::v1::OpenRemoval) -> Result<Self, WireError> {
        Ok(OpenRemoval {
            request_id: value.request_id,
            harp: value.harp,
            steps: value.steps,
            done: value.done,
        })
    }
}

/// A project harp's claim, folded from its events: held by a project, or
/// free (never yet claimed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectNameState {
    pub harp: String,
    /// The project that holds the harp; empty while it is free.
    pub project_id: String,
}

impl From<ProjectNameState> for sessions_proto::v1::ProjectNameState {
    fn from(value: ProjectNameState) -> Self {
        sessions_proto::v1::ProjectNameState {
            harp: value.harp,
            project_id: value.project_id,
        }
    }
}

impl TryFrom<sessions_proto::v1::ProjectNameState> for ProjectNameState {
    type Error = WireError;

    fn try_from(value: sessions_proto::v1::ProjectNameState) -> Result<Self, WireError> {
        Ok(ProjectNameState {
            harp: value.harp,
            project_id: value.project_id,
        })
    }
}
