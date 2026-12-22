//! A SESSION, or the USER, as the daemon's client (slice 3, T20; slice 4
//! U3, S2, S19): what ctxloom's MCP server asks of the daemon for the
//! session whose engine started it, and what the user's child verbs
//! (`session launch|send|clear|close`) ask of it. A session's identity is its
//! resource name, as the engine's environment carries it (`CTXLOOM_SESSION`,
//! s3-Q3); its project is that name's (`projects/{p}`, OD-2: never resolved
//! from a working directory, which may be a checkout). The user's project is
//! the one her command resolved, and she names no requester (D25: the user's
//! authority).
//!
//! The reads are the service's (`ListSessions`, `GetSession`,
//! `GetTranscript`, `AssembleContext`). A write is the domain's command sent
//! through the coordinator's `HandleSync` (S1 amended): its cover the
//! target's stream (the UUIDv5 of its name, B3), its `requester` the caller
//! session (an address, taken as sent: the session tree's owner rule
//! decides; none for the user), no evidence about the target (its aggregate
//! decides from its own record), and its command id keyed by an id minted ONCE per call, so its one retry on a
//! new daemon (S8) is a DUPLICATE. The answer is the target's session as the
//! session index projected it after the write, or, where the projection did
//! not come back (a duplicate), as `GetSession` reads it.
//!
//! A launch (T6, S10) is ONE call: the caller builds the owner's `LaunchChild`
//! whole (the child's name, its id, the free check on the filesystem, its
//! engine, its task, its environment in the clear) and sends it once; the
//! daemon's handler seals the environment and stamps its evidence before the
//! command reaches the owner. Nothing is written on the child's stream
//! before its mint, so a refused launch leaves nothing.

use std::sync::Arc;

use daemon_ports::{Called, DaemonApi, Daemons};
use daemon_proto::v1;
use sessions::{
    ClearChild, Delivery, LaunchChild, ProjectName, RepurposeChild, RequestRestart, RestartReason,
    SessionName, SessionRef, TargetTrust,
};

use crate::client::CallError;
use crate::RequestIds;
use daemon_api_contract::{ApiRejection, Rejection};

/// Every project's sessions, as a `ListSessions` parent, and the scope of a
/// `WatchTop` over a child that may be launched into another project.
const EVERY_PROJECT: &str = "projects/-";

/// The read model a session command's answer is projected by.
const SESSION_INDEX: &str = "session-index";

/// The code of the notice a queued write is answered with (wording DRAFT,
/// Q-N9: the owner's to word).
pub const HELD_QUEUED: &str = "daemon-api-client-held-queued";

/// The code of the notice a message is answered with when a daemon was reached
/// and did not answer it twice, and it is held to be sent again under its id.
pub const HELD_UNANSWERED: &str = "daemon-api-client-held-unanswered";

/// The id of a close's one need, its cascade's confirmation (D16).
pub const CLOSE_NEED: &str = "confirm";

/// `$body` (an `async` expression of `$api`, a daemon's API) on a reached
/// daemon, once more on the daemon reached again if this one could not be
/// reached (S8). A macro, not an `AsyncFn`: the futures stay `Send` (an
/// async closure's do not, rustc's limit), which the MCP server needs.
macro_rules! on_daemon {
    ($self:ident, |$api:ident| $body:expr) => {{
        let first = $self.daemons.reach().await.map_err(CallError::Unreached)?;
        let answered = {
            let $api = &first;
            $body
        };
        match answered {
            Err(Called::Unreachable { .. }) => {
                let again = $self.daemons.reach().await.map_err(CallError::Unreached)?;
                let $api = &again;
                $body.map_err(CallError::from)
            }
            answered => answered.map_err(CallError::from),
        }
    }};
}

pub(crate) use on_daemon;

/// A session, or the user, as the daemon's client.
pub struct Caller<D> {
    pub(crate) daemons: D,
    /// The project a target harp is of.
    pub(crate) project: ProjectName,
    /// The session this caller is; none: the user.
    me: Option<SessionName>,
    /// What every request made on its user's behalf carries of this client
    /// (owner, 2026-11-18): its directory, its whole environment (S7) and
    /// which client it is.
    pub(crate) context: v1::Caller,
    pub(crate) ids: RequestIds,
    /// Mints a child's harp where a launch names none.
    names: Option<RequestIds>,
    /// Whether a name is free on the filesystem: the session directory is not
    /// there. None: no check (a caller with no filesystem to look at).
    free: Option<Arc<dyn NameFree>>,
    /// What a launch into another project (`--project <dir>`, the tool's
    /// `project`, step 8 Q1) registers that project with: the directory as
    /// given, resolved where the caller resolves it (the CLI's working
    /// directory; a session's project root, Q-C); none, such a launch is
    /// refused.
    projects: Option<Arc<ProjectResolver>>,
    /// Where a keyed write is held when no daemon can be reached; none,
    /// such a write fails as it does for a person's command.
    outbox: Option<Outbox>,
    /// This session's owner, by name, as the daemon last said it (Q-N3: a
    /// message to `parent` is held addressed by name, so it needs no read
    /// while no daemon serves).
    parent: std::sync::Mutex<Option<String>>,
}

/// Where a session's name is looked for on the filesystem: the FILESYSTEM
/// decides a name is free (its session directory is not there), never the
/// daemon's records.
pub trait NameFree: Send + Sync {
    /// Whether `harp`'s session directory in the project `project_id` is
    /// there (or cannot be looked at: that counts as there).
    fn taken(&self, project_id: &str, harp: &str) -> bool;
}

/// How many names a launch that names none tries before it gives up.
const NAME_TRIES: usize = 8;

/// A directory's project as `ResolveProject` registers it: refused
/// `daemon-api-contract-project-unknown` for a directory in no ctxloom project.
pub type ProjectResolver =
    dyn Fn(&str) -> Result<v1::ResolveProjectRequest, CallError> + Send + Sync;

/// What a write came to: the target as the daemon has it after, the id the
/// write was sent under (a message's, a clear's; a close's and a launch's
/// are the session's), and whether this call applied it (false: it was
/// applied before, its command a DUPLICATE).
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub session: v1::Session,
    pub id: String,
    pub applied: bool,
    /// The delivery word a message was recorded under, as the daemon answered
    /// it (a message write only): the kind asked, or the nearest less urgent
    /// one the target's engine honours. None for any other write, and for one
    /// held for want of a daemon.
    pub delivered: Option<String>,
    /// Set where no daemon could be reached and the write is HELD for the
    /// next one that serves: it is neither done nor failed (`applied` is
    /// false, `session` names the target only).
    pub queued: Option<Queued>,
}

impl Written {
    /// The delivery a message was recorded as when that is not the `asked`
    /// word (the target's engine could not honour it exactly): what the sender
    /// is told it was lowered to.
    pub fn lowered_from(&self, asked: &str) -> Option<&str> {
        self.delivered.as_deref().filter(|word| *word != asked)
    }
}

/// A write held in its session's outbox for want of a daemon: the key it
/// will be delivered under, and the notice its caller is told it with.
#[derive(Clone, Debug, PartialEq)]
pub struct Queued {
    /// The command's idempotency key: a redelivery is a DUPLICATE.
    pub key: String,
    /// What the caller says beside the answer (wording DRAFT, Q-N9).
    pub notice: v1::Notice,
}

/// Where a session process holds the keyed writes it could not deliver: its
/// session's hold, and the stamp it holds them under.
pub struct Outbox {
    held: Arc<dyn run_ports::HeldFacts>,
    stamp: String,
    /// The `ctxloom-api` offer a held command is written under, which its
    /// flush presents.
    offer: daemon_proto::Packages,
    /// The time now, a held command's `held_at` (an age; it orders nothing).
    now: fn() -> Option<daemon_proto::google::protobuf::Timestamp>,
}

impl Outbox {
    /// The outbox over `held`, for a process of the versionator stamp
    /// `stamp` offering `offer`, its clock `now`.
    pub fn new(
        held: Arc<dyn run_ports::HeldFacts>,
        stamp: impl Into<String>,
        offer: daemon_proto::Packages,
        now: fn() -> Option<daemon_proto::google::protobuf::Timestamp>,
    ) -> Outbox {
        Outbox {
            held,
            stamp: stamp.into(),
            offer,
            now,
        }
    }
}

/// A child's launch, as asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// The owner: a session's harp in this project, or its full name; none,
    /// the caller itself (a session launching its own child).
    pub owner: Option<String>,
    /// The child's harp; none, one minted.
    pub harp: Option<String>,
    /// The child's engine; empty, the one a child is hosted on.
    pub engine: String,
    /// The agent it is planned for; empty, the project's default.
    pub agent: String,
    /// Its first task; empty, none.
    pub task: String,
    /// The directory of the ctxloom project it works in (step 8 Q1); none,
    /// the owner's.
    pub project: Option<String>,
    /// The title it is launched with, so none is generated for it; none, it
    /// is untitled until one is.
    pub title: Option<String>,
    /// The runtime axis the child is hosted on (`host`, `container-rootless`,
    /// `container-rootful`); the daemon refuses any other word.
    pub runtime: String,
    /// The workspace axis (`none`, `worktree`); the daemon refuses any other
    /// word.
    pub workspace: String,
}

/// `name`, refused as no session's name.
fn not_a_name(name: &str, reason: &str) -> CallError {
    CallError::Refused(Rejection::Api(ApiRejection::NameInvalid {
        name: name.to_string(),
        reason: reason.to_string(),
    }))
}

/// The reason a name was refused.
fn reason_of(rejection: &sessions::SessionRejection) -> String {
    match rejection {
        sessions::SessionRejection::NameMalformed { reason, .. } => reason.clone(),
        sessions::SessionRejection::HarpInvalid { reason, .. } => reason.clone(),
        _ => "shape".to_string(),
    }
}

/// The sessions domain's refusal of a message or a clear to the closed
/// session `target`, as the daemon would refuse it. Said here from the
/// target as the daemon has it: the coordinator's status carries a typed
/// refusal's type and not its object, so the domain's own refusal would
/// reach this client without the session it names.
fn closed_refusal(target: &SessionName) -> Called {
    let closed = sessions::SessionIsClosed {
        harp: target.harp().to_string(),
    };
    let refusal = daemon_api_contract::ApiRefusal::typed(
        &angzarr_embedded::markup::TypedRefusal::of(&closed),
        <sessions::SessionIsClosed as sessions::Refusal>::REFUSAL_STATUS,
    );
    Called::Refused {
        code: refusal.code,
        refusal: refusal.refusal.into(),
    }
}

/// A write's refusal as the session domain's, where the session is one
/// nobody recorded: the aggregate's `NoSession` names no session (the
/// coordinator's status carries a typed refusal's type alone), so it is said
/// as `SessionUnknown` of the harp this client wrote to.
fn known(error: CallError, target: &SessionName) -> CallError {
    match error {
        CallError::Refused(Rejection::Sessions(sessions::SessionRejection::NoSession)) => {
            CallError::Refused(Rejection::Sessions(
                sessions::SessionRejection::SessionUnknown {
                    harp: target.harp().to_string(),
                },
            ))
        }
        other => other,
    }
}

/// The delivery `word` names (`wake`, `steer`, `urgent`, `interrupt`).
pub fn delivery_of(word: &str) -> Option<Delivery> {
    match word {
        "wake" => Some(Delivery::Wake),
        "steer" => Some(Delivery::Steer),
        "urgent" => Some(Delivery::Urgent),
        "interrupt" => Some(Delivery::Interrupt),
        _ => None,
    }
}

impl<D: Daemons> Caller<D> {
    /// The session `session` names (its resource name), reaching its daemon
    /// through `daemons`, as `context` (its directory, its whole environment, S7, and which client it is), each
    /// write's id minted by `ids`.
    pub fn new(
        daemons: D,
        session: &str,
        context: v1::Caller,
        ids: RequestIds,
    ) -> Result<Caller<D>, CallError> {
        let session = SessionName::parse(session)
            .map_err(|rejection| not_a_name(session, &reason_of(&rejection)))?;
        Ok(Caller {
            daemons,
            project: session.project(),
            me: Some(session),
            context,
            ids,
            names: None,
            free: None,
            projects: None,
            outbox: None,
            parent: std::sync::Mutex::default(),
        })
    }

    /// The USER in the project `project` names (`projects/{p}`, as her
    /// command resolved it): her commands name no requester (D25).
    pub fn user(
        daemons: D,
        project: &str,
        context: v1::Caller,
        ids: RequestIds,
    ) -> Result<Caller<D>, CallError> {
        let project = ProjectName::parse(project)
            .map_err(|rejection| not_a_name(project, &reason_of(&rejection)))?;
        Ok(Caller {
            daemons,
            project,
            me: None,
            context,
            ids,
            names: None,
            free: None,
            projects: None,
            outbox: None,
            parent: std::sync::Mutex::default(),
        })
    }

    /// The USER where her directory is in no ctxloom project: she can name
    /// anything by its full name (an ask's `projects/{p}/approvals/{ask}`),
    /// and nothing that means "this project's" ([`Caller::here`]).
    pub fn user_anywhere(daemons: D, context: v1::Caller, ids: RequestIds) -> Caller<D> {
        Caller {
            daemons,
            project: ProjectName::parse(EVERY_PROJECT)
                .unwrap_or_else(|_| unreachable!("{EVERY_PROJECT} is a project name")),
            me: None,
            context,
            ids,
            names: None,
            free: None,
            projects: None,
            outbox: None,
            parent: std::sync::Mutex::default(),
        }
    }

    /// Whether this caller stands in no project ([`Caller::user_anywhere`]).
    pub(crate) fn is_anywhere(&self) -> bool {
        self.project.to_string() == EVERY_PROJECT
    }

    /// This caller, a launch into another project registering it through
    /// `projects` (step 8 Q1).
    #[must_use]
    pub fn resolving(self, projects: Arc<ProjectResolver>) -> Caller<D> {
        Caller {
            projects: Some(projects),
            ..self
        }
    }

    /// This caller, a keyed write it cannot deliver for want of a daemon
    /// held in `outbox` and answered `queued`, never as success or failure.
    #[must_use]
    pub fn outboxed(self, outbox: Outbox) -> Caller<D> {
        Caller {
            outbox: Some(outbox),
            ..self
        }
    }

    /// This caller, a launch that names no child's harp minting one with
    /// `names`.
    #[must_use]
    pub fn naming(self, names: RequestIds) -> Caller<D> {
        Caller {
            names: Some(names),
            ..self
        }
    }

    /// This caller, a launch's child name checked free on the filesystem
    /// with `free` before anything is sent.
    #[must_use]
    pub fn placing(self, free: Arc<dyn NameFree>) -> Caller<D> {
        Caller {
            free: Some(free),
            ..self
        }
    }

    /// The session this caller is; none, the user.
    pub fn session(&self) -> Option<&SessionName> {
        self.me.as_ref()
    }

    /// What this caller's requests carry of it.
    pub(crate) fn context(&self) -> &v1::Caller {
        &self.context
    }

    /// `own`, a request's own caller (a tool's presentable), with what this
    /// caller says that it does not.
    pub(crate) fn filled(&self, own: Option<&v1::Caller>) -> v1::Caller {
        let mut filled = own.cloned().unwrap_or_default();
        filled.fill_from(&self.context);
        filled
    }

    /// `target`: a session of this caller's project by its harp, or any
    /// session by its full name.
    pub fn target(&self, target: &str) -> Result<SessionName, CallError> {
        let parsed = match target.contains('/') {
            true => SessionName::parse(target),
            false => self.project.session(target),
        };
        parsed.map_err(|rejection| not_a_name(target, &reason_of(&rejection)))
    }

    /// The full name of this caller's owner, the target `parent` stands for:
    /// refused as unknown when it has none (a top-level session).
    pub async fn parent(&self) -> Result<String, CallError> {
        let me = self
            .me
            .clone()
            .ok_or_else(|| not_a_name("parent", "the user is no session with an owner"))?;
        let held = match async { on_daemon!(self, |api| self.read(api, &me).await) }.await {
            Ok(held) => held,
            // No daemon to ask: the owner it last said stands (Q-N3), so a
            // message to the parent can be held addressed by name.
            Err(error) if unreached(&error) => {
                return self
                    .parent
                    .lock()
                    .ok()
                    .and_then(|known| known.clone())
                    .ok_or(error)
            }
            Err(error) => return Err(error),
        };
        match held.owner.is_empty() {
            true => Err(not_a_name("parent", "this session has no owner")),
            false => {
                if let Ok(mut known) = self.parent.lock() {
                    *known = Some(held.owner.clone());
                }
                Ok(held.owner)
            }
        }
    }

    /// `session_list`: this project's sessions (`all`: every project's), the
    /// ended ones too when `ended`.
    pub async fn list_sessions(
        &self,
        all: bool,
        ended: bool,
    ) -> Result<v1::ListSessionsResponse, CallError> {
        let parent = match all {
            true => EVERY_PROJECT.to_string(),
            false => self.project.to_string(),
        };
        let request = v1::ListSessionsRequest {
            parent,
            ended,
            ..v1::ListSessionsRequest::default()
        };
        on_daemon!(self, |api| api.list_sessions(request.clone()).await)
    }

    /// This caller's project's agents, each its id and what it says it is
    /// for (empty, nothing), in the daemon's order: what a launch that named
    /// no agent is refused with.
    pub async fn agents(&self) -> Result<Vec<(String, String)>, CallError> {
        self.agents_of(&self.project.to_string()).await
    }

    /// The agents of `project` (its parent name, `projects/<p>`), as
    /// [`Caller::agents`] reads them.
    pub async fn agents_of(&self, project: &str) -> Result<Vec<(String, String)>, CallError> {
        let request = v1::ListAgentsRequest {
            parent: project.to_string(),
            caller: Some(self.context.clone()),
            ..v1::ListAgentsRequest::default()
        };
        let listed = on_daemon!(self, |api| api.list_agents(request.clone()).await)?;
        Ok(listed
            .answer
            .agents
            .into_iter()
            .map(|agent| {
                let id = agent
                    .name
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                (id, agent.description)
            })
            .collect())
    }

    /// `agent edit --description`: `agent` of `project` (its parent name)
    /// given `description` in the project's own config, the Agent named by
    /// its resource name and the mask naming the one field.
    pub async fn describe_agent(
        &self,
        project: &str,
        agent: &str,
        description: &str,
    ) -> Result<(), CallError> {
        let request = v1::UpdateAgentRequest {
            agent: Some(v1::Agent {
                name: format!("{project}/agents/{agent}"),
                description: description.to_string(),
                ..<v1::Agent as Default>::default()
            }),
            update_mask: Some(daemon_proto::google::protobuf::FieldMask {
                paths: vec!["description".to_string()],
            }),
            request_id: (self.ids)(),
            caller: Some(self.context.clone()),
            ..v1::UpdateAgentRequest::default()
        };
        on_daemon!(self, |api| api.update_agent(request.clone()).await).map(drop)
    }

    /// `session_show`: the session `target` names.
    pub async fn get_session(&self, target: &str) -> Result<v1::Session, CallError> {
        let name = self.target(target)?;
        on_daemon!(self, |api| self.read(api, &name).await)
    }

    async fn read(&self, api: &D::Api, name: &SessionName) -> Result<v1::Session, Called> {
        api.get_session(v1::GetSessionRequest {
            name: name.to_string(),
            detail: false,
        })
        .await
    }

    /// `transcript_show`: the transcript of the session `target` names.
    pub async fn get_transcript(&self, target: &str) -> Result<v1::Transcript, CallError> {
        let name = self.target(target)?;
        let request = v1::GetTranscriptRequest {
            name: format!("{name}/transcript"),
        };
        on_daemon!(self, |api| api.get_transcript(request.clone()).await)
    }

    /// `child_close`'s preview (step 10c U11, D16; S40: a domain write is
    /// previewed by its resource's `Get`): a close of `target` that takes
    /// open children with it (the cascade closes each, and each of theirs)
    /// asks to confirm, naming every one, nearest first; a close that takes
    /// none asks nothing.
    pub async fn close_needs(&self, target: &str) -> Result<Vec<v1::Need>, CallError> {
        let name = self.target(target)?;
        let top = on_daemon!(self, |api| self.read(api, &name).await)?;
        let mut next: std::collections::VecDeque<String> = top.children.into();
        // The target itself is never one it takes with it (a family that
        // names its owner back).
        let mut seen = std::collections::BTreeSet::from([name.to_string()]);
        let mut taken = Vec::new();
        while let Some(child) = next.pop_front() {
            if !seen.insert(child.clone()) {
                continue;
            }
            let child = SessionName::parse(&child)
                .map_err(|rejection| not_a_name(&child, &reason_of(&rejection)))?;
            let held = on_daemon!(self, |api| self.read(api, &child).await)?;
            if held.closed {
                continue;
            }
            taken.push(child.harp().to_string());
            next.extend(held.children);
        }
        if taken.is_empty() {
            return Ok(Vec::new());
        }
        let quoted: Vec<String> = taken.iter().map(|harp| format!("\"{harp}\"")).collect();
        let arg = |name: &str, value: String| v1::NeedArg {
            name: name.to_string(),
            value,
        };
        Ok(vec![v1::Need {
            id: CLOSE_NEED.to_string(),
            kind: Some(v1::need::Kind::Confirm(v1::Confirm {
                text: format!(
                    "Close \"{}\" and, with it, {}?",
                    name.harp(),
                    quoted.join(", ")
                ),
                code: String::new(),
                args: vec![
                    arg("target", name.harp().to_string()),
                    arg("children", taken.join(", ")),
                ],
            })),
            optional: false,
        }])
    }

    /// `DeleteSession` of this caller's project's session `harp`, as
    /// `asked` (its preview, or the apply of one), under an id minted here
    /// and in the caller's environment (step 10c U11: the test build's
    /// tool presents its needs).
    pub async fn delete_session(
        &self,
        harp: &str,
        asked: v1::DeleteSessionRequest,
    ) -> Result<v1::DeleteSessionResponse, CallError> {
        let request = v1::DeleteSessionRequest {
            name: self.target(harp)?.to_string(),
            request_id: (self.ids)(),
            caller: Some(self.filled(asked.caller.as_ref())),
            ..asked
        };
        on_daemon!(self, |api| api.delete_session(request.clone()).await)
    }

    /// `CreateFragment` in the bundle `bundle` of this caller's project, as
    /// `asked`, under an id minted here and in the caller's environment
    /// (step 10c U11: the test build's tool presents its Edit need).
    pub async fn create_fragment(
        &self,
        bundle: &str,
        asked: v1::CreateFragmentRequest,
    ) -> Result<v1::CreateFragmentResponse, CallError> {
        let request = v1::CreateFragmentRequest {
            parent: crate::client::joined(
                &self.project.to_string(),
                &library_api::names::bundle_target(bundle).map_err(crate::client::diagnosed)?,
            )
            .map_err(CallError::from)?,
            request_id: (self.ids)(),
            caller: Some(self.filled(asked.caller.as_ref())),
            ..asked
        };
        on_daemon!(self, |api| api.create_fragment(request.clone()).await)
    }

    /// `context_assemble`: the fragments `fragments` (and those of `tags`)
    /// of this caller's project, assembled in the daemon from its
    /// registered root, in the caller's environment; what it asked for and
    /// the catalog does not hold said among its notices (the tool's answer
    /// is the message alone, so a name nobody has is said, never refused).
    pub async fn assemble(
        &self,
        fragments: Vec<String>,
        tags: Vec<String>,
    ) -> Result<v1::AssembledContext, CallError> {
        let request = v1::AssembleContextRequest {
            name: self.project.to_string(),
            fragments,
            tags,
            caller: Some(self.context.clone()),
            ..v1::AssembleContextRequest::default()
        };
        let mut assembled: v1::AssembledContext =
            on_daemon!(self, |api| api.assemble_context(request.clone()).await)?;
        let missing = missing_notices(&assembled);
        assembled.notices.extend(missing);
        Ok(assembled)
    }

    /// The caller, as the `requester` of its commands: its project's id
    /// (the daemon's `GetProject`) and its own stable id; none for the user,
    /// who names none (D25).
    async fn requester(&self, api: &D::Api) -> Result<Option<SessionRef>, Called> {
        let Some(me) = &self.me else {
            return Ok(None);
        };
        let project = self.project_of(api).await?;
        Ok(Some(SessionRef {
            project_id: project.uid,
            session: me.uid(),
        }))
    }

    /// `called`, a refusal with its requester told: the coordinator names a
    /// refused command's refusal by its type alone (the status carries no
    /// object), so a `NotOwner` arrives with no requester and reads
    /// "session  is not this session's owner". The requester is this caller
    /// itself, whose id it knows. Any other call is as it came.
    fn naming_requester(&self, called: Called) -> Called {
        let (Called::Refused { code, refusal }, Some(me)) = (&called, &self.me) else {
            return called;
        };
        if !refusal.type_url.ends_with("/ctxloom.sessions.v1.NotOwner") || !refusal.value.is_empty()
        {
            return called;
        }
        let named = sessions_proto::v1::NotOwner {
            requester: me.uid(),
        };
        match angzarr_embedded::Any::from_msg(&named) {
            Ok(refusal) => Called::Refused {
                code: *code,
                refusal: refusal.into(),
            },
            Err(_) => called,
        }
    }

    /// This caller's project, as the daemon has it.
    async fn project_of(&self, api: &D::Api) -> Result<v1::Project, Called> {
        api.get_project(v1::GetProjectRequest {
            name: self.project.to_string(),
        })
        .await
    }

    /// `command` as a book on `target`'s stream, keyed `key`: what a write
    /// sends the coordinator, and what a held one keeps.
    pub(crate) fn keyed<M: angzarr_embedded::markup::DomainMessage>(
        target: &SessionName,
        command: &M,
        key: &str,
    ) -> angzarr_embedded::v1::CommandBook {
        let cover = angzarr_embedded::v1::Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(target.root()),
            edition: None,
        };
        sessions::keyed_book(cover, command, key)
    }

    /// `command` to `target`'s stream through the coordinator, keyed `key`,
    /// answered with the target as the index projected it (as `GetSession`
    /// reads it when no projection came back), and whether it was applied
    /// now.
    pub(crate) async fn write<M: angzarr_embedded::markup::DomainMessage>(
        &self,
        api: &D::Api,
        target: &SessionName,
        command: &M,
        key: &str,
    ) -> Result<(v1::Session, bool), Called> {
        let book = Self::keyed(target, command, key);
        let synced = api
            .handle_sync(book, vec![SESSION_INDEX.to_string()])
            .await
            .map_err(|called| self.naming_requester(called))?;
        let session = match synced.projection::<v1::Session>(SESSION_INDEX) {
            Some(session) => session,
            None => self.read(api, target).await?,
        };
        Ok((session, synced.applied))
    }

    /// The `SendMessage` of `message_id` to `target`: the daemon judges what
    /// the target takes, and owns the command and its key.
    fn message_request(
        &self,
        target: &SessionName,
        message_id: &str,
        delivery: Delivery,
        text: &str,
        in_reply_to: Option<&str>,
    ) -> v1::SendMessageRequest {
        v1::SendMessageRequest {
            name: target.to_string(),
            text: text.to_string(),
            delivery: sessions::delivery_word(delivery).to_string(),
            in_reply_to: in_reply_to.unwrap_or_default().to_string(),
            requester: self
                .me
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            request_id: message_id.to_string(),
            caller: Some(self.context.clone()),
        }
    }

    /// One `SendMessage` of `message_id` to `target` on `api`.
    async fn sent(
        &self,
        api: &D::Api,
        target: &SessionName,
        message_id: &str,
        delivery: Delivery,
        text: &str,
        in_reply_to: Option<&str>,
    ) -> Result<v1::SendMessageResponse, Called> {
        api.send_message(self.message_request(target, message_id, delivery, text, in_reply_to))
            .await
    }

    /// `body` held in this session's outbox under `key`, for the next daemon
    /// that serves, and what the caller is told of it; none where it cannot
    /// be held (this caller has no outbox, the hold is at its bound or
    /// cannot be written), so nothing is ever answered queued that is not on
    /// disk.
    pub(crate) fn queue(
        &self,
        key: &str,
        what: &str,
        body: run_ports::HeldBody,
        notice: fn(&str, &str) -> v1::Notice,
    ) -> Option<Queued> {
        let outbox = self.outbox.as_ref()?;
        let me = self.me.as_ref()?;
        let command = run_ports::HeldCommand {
            offer: Some(outbox.offer.clone()),
            stamp: outbox.stamp.clone(),
            session: me.to_string(),
            key: key.to_string(),
            held_at: (outbox.now)(),
            body,
        };
        match outbox.held.hold_command(&me.id(), command) {
            Ok(run_ports::Held::Kept) => Some(Queued {
                key: key.to_string(),
                notice: notice(what, key),
            }),
            Ok(run_ports::Held::Full { .. }) | Err(_) => None,
        }
    }

    /// One send of `message_id` to `target` on the daemon reached, once more on
    /// the daemon reached again if the first could not be reached (S8).
    async fn sent_once(
        &self,
        target: &SessionName,
        message_id: &str,
        delivery: Delivery,
        text: &str,
        in_reply_to: Option<&str>,
    ) -> Result<v1::SendMessageResponse, CallError> {
        // An async block: the macro's `?` ends the block, not the call, so
        // a daemon that cannot be reached is the held case in `message`.
        async {
            on_daemon!(self, |api| self
                .sent(api, target, message_id, delivery, text, in_reply_to)
                .await)
        }
        .await
    }

    /// `child_send`: `text` to the child `target`, at `delivery`, under an id
    /// minted here (the same on the retry).
    pub async fn send(
        &self,
        target: &str,
        delivery: Delivery,
        text: &str,
    ) -> Result<Written, CallError> {
        self.send_as(target, delivery, text, None).await
    }

    /// `session send`: `text` to `target`, at `delivery`, under `id` (none:
    /// one minted here, the same on the retry), so the same id sent again is
    /// one message.
    pub async fn send_as(
        &self,
        target: &str,
        delivery: Delivery,
        text: &str,
        id: Option<&str>,
    ) -> Result<Written, CallError> {
        self.message(target, delivery, text, id, None).await
    }

    /// `message_send`: `text` to `target`, at `delivery`, answering the
    /// message `in_reply_to` when it names one (a question is a send, its
    /// answer a send back). `target` is a harp of this caller's project or
    /// a full name; the domain judges who may send what.
    pub async fn message(
        &self,
        target: &str,
        delivery: Delivery,
        text: &str,
        id: Option<&str>,
        in_reply_to: Option<&str>,
    ) -> Result<Written, CallError> {
        let name = self.target(target)?;
        let message_id = match id.filter(|id| !id.is_empty()) {
            Some(id) => id.to_string(),
            None => (self.ids)(),
        };
        let mut sent = self
            .sent_once(&name, &message_id, delivery, text, in_reply_to)
            .await;
        // A send that reached a daemon and was not answered may have been
        // applied: it is sent once more under the SAME id, which the daemon
        // keys the message by, so it is one message either way.
        if matches!(sent, Err(CallError::Call(Called::Unanswered { .. }))) {
            sent = self
                .sent_once(&name, &message_id, delivery, text, in_reply_to)
                .await;
        }
        let session = v1::Session {
            name: name.to_string(),
            ..v1::Session::default()
        };
        let sent = match sent {
            Ok(sent) => sent,
            Err(error) if unreached(&error) || unanswered(&error) => {
                let request = self.message_request(&name, &message_id, delivery, text, in_reply_to);
                let body = run_ports::HeldBody::Request {
                    type_url: format!(
                        "type.googleapis.com/{}",
                        <v1::SendMessageRequest as prost::Name>::full_name()
                    ),
                    value: prost::Message::encode_to_vec(&request),
                };
                let what = format!("the message to {}", name.harp());
                let notice = match unanswered(&error) {
                    true => held_unanswered,
                    false => held_queued,
                };
                return match self.queue(&message_id, &what, body, notice) {
                    Some(queued) => Ok(Written {
                        session,
                        id: message_id,
                        applied: false,
                        delivered: None,
                        queued: Some(queued),
                    }),
                    // Nothing can hold it: an unanswered send says the id it
                    // was sent under, so it is sent again under it, not anew.
                    None => Err(match error {
                        CallError::Call(Called::Unanswered { detail }) => {
                            CallError::Call(Called::Unanswered {
                                detail: format!(
                                    "{detail}; the message may have arrived: its id is {message_id}, send it again under that id and it is one message"
                                ),
                            })
                        }
                        other => other,
                    }),
                };
            }
            Err(error) => return Err(error),
        };
        Ok(Written {
            session,
            id: message_id,
            applied: sent.applied.unwrap_or_default(),
            delivered: sent.delivered,
            queued: None,
        })
    }

    /// `child_close`, `session close`: `target` closed. The daemon keys it
    /// by its session, so a second close is the first's duplicate, and says
    /// whether this call closed it.
    pub async fn close(&self, target: &str) -> Result<Written, CallError> {
        let name = self.target(target)?;
        let request = v1::CloseSessionRequest {
            name: name.to_string(),
            requester: self
                .me
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            caller: Some(self.context.clone()),
        };
        let closed = on_daemon!(self, |api| api.close_session(request.clone()).await)?;
        Ok(Written {
            session: closed.session.unwrap_or_default(),
            id: name.uid(),
            applied: closed.applied.unwrap_or_default(),
            delivered: None,
            queued: None,
        })
    }

    /// One `keep` of `target` on `api`: the command, keyed by the call (a session nobody
    /// recorded is the domain's `SessionUnknown`).
    async fn kept(
        &self,
        api: &D::Api,
        target: &SessionName,
        kept: bool,
        key: &str,
    ) -> Result<(v1::Session, bool), Called> {
        self.write(api, target, &sessions::SetKept { kept }, key)
            .await
    }

    /// `session keep [--undo]` (ONE WRITER): the command `SetKept` sent to
    /// the daemon as the user, under an id minted once for the call, so a
    /// retry on a new daemon is its duplicate and a second call is not.
    pub async fn keep(&self, target: &str, kept: bool) -> Result<Written, CallError> {
        let name = self.target(target)?;
        let call = (self.ids)();
        let key = format!("keep:{}:{call}", name.uid());
        let (session, applied) = on_daemon!(self, |api| self.kept(api, &name, kept, &key).await)
            .map_err(|error| known(error, &name))?;
        Ok(Written {
            session,
            id: call,
            applied,
            delivered: None,
            queued: None,
        })
    }

    /// One `rename` of `target` on `api`, as [`Caller::kept`].
    async fn titled(
        &self,
        api: &D::Api,
        target: &SessionName,
        title: &str,
        key: &str,
    ) -> Result<(v1::Session, bool), Called> {
        let command = sessions::SetSessionTitle {
            title: title.to_string(),
            requester: None,
        };
        self.write(api, target, &command, key).await
    }

    /// `session title <harp> <title>` (ONE WRITER): the command
    /// `SetSessionTitle` sent to the daemon as the user, under an id minted
    /// once for the call.
    pub async fn title(&self, target: &str, title: &str) -> Result<Written, CallError> {
        let name = self.target(target)?;
        let call = (self.ids)();
        let key = format!("title:{}:{call}", name.uid());
        let (session, applied) = on_daemon!(self, |api| self.titled(api, &name, title, &key).await)
            .map_err(|error| known(error, &name))?;
        Ok(Written {
            session,
            id: call,
            applied,
            delivered: None,
            queued: None,
        })
    }

    /// `session title <harp>`, `child_retitle`, top's retitle key (ONE
    /// WRITER, the one implementation every frontend calls): the session's
    /// title generated again by the titler, which REPLACES the one held
    /// unless a title is set before its answer. `RequestRetitle` is sent as
    /// the user, under an id minted once for the call. Whether the project's
    /// config names a titling agent is the daemon's to judge: where it names
    /// none, the session records that titling is off.
    pub async fn retitle(&self, target: &str) -> Result<Written, CallError> {
        let name = self.target(target)?;
        let call = (self.ids)();
        let key = format!("retitle:{}:{call}", name.uid());
        let command = sessions::RequestRetitle {
            id: call.clone(),
            requester: None,
        };
        let written =
            async { on_daemon!(self, |api| self.write(api, &name, &command, &key).await) }
                .await
                .map_err(|error| known(error, &name));
        let (session, applied) = match written {
            Ok(written) => written,
            // The command is local (its key and its book need no read), so
            // it is held as it would be sent.
            Err(error) if unreached(&error) => {
                let book = Self::keyed(&name, &command, &key);
                let what = format!("the retitle of {}", name.harp());
                let body = run_ports::HeldBody::Book(prost::Message::encode_to_vec(&book));
                return match self.queue(&key, &what, body, held_queued) {
                    Some(queued) => Ok(Written {
                        session: v1::Session {
                            name: name.to_string(),
                            ..v1::Session::default()
                        },
                        id: call,
                        applied: false,
                        delivered: None,
                        queued: Some(queued),
                    }),
                    None => Err(error),
                };
            }
            Err(error) => return Err(error),
        };
        Ok(Written {
            session,
            id: call,
            applied,
            delivered: None,
            queued: None,
        })
    }

    /// `session stop` (S19, OD-57): the run `target` is on now asked to
    /// stop, the daemon keying it by that run; the session stays open.
    pub async fn stop(&self, target: &str) -> Result<Written, CallError> {
        let name = self.target(target)?;
        let request = v1::StopSessionRequest {
            name: name.to_string(),
            caller: Some(self.context.clone()),
        };
        let stopped = on_daemon!(self, |api| api.stop_session(request.clone()).await)?;
        Ok(Written {
            id: name.uid(),
            session: stopped.session.unwrap_or_default(),
            applied: stopped.applied.unwrap_or_default(),
            delivered: None,
            queued: None,
        })
    }

    /// `session restart` (step 10e Stage 2a): the session `target` asked to
    /// restart its engine with resume. The SESSION decides whether one is
    /// owed (`RequestRestart`); the daemon that hosts the engine acts on what
    /// it records. Keyed `restart:<session>:<incarnation>:operator`, so a
    /// replay is the first's duplicate. A terminal session is refused: its
    /// engine is its own `ctxloom run` process's, not the daemon's.
    pub async fn restart(&self, target: &str, note: &str) -> Result<Written, CallError> {
        let name = self.target(target)?;
        let asked = on_daemon!(self, |api| self.restarted(api, &name, note).await)?;
        let (session, applied) = asked.map_err(|why| unhosted(&name, why))?;
        Ok(Written {
            id: name.uid(),
            session,
            applied,
            delivered: None,
            queued: None,
        })
    }

    async fn restarted(
        &self,
        api: &D::Api,
        target: &SessionName,
        note: &str,
    ) -> Result<Result<(v1::Session, bool), NotHosted>, Called> {
        let held = self.read(api, target).await?;
        if held.owner.is_empty() {
            return Ok(Err(NotHosted::of(&held)));
        }
        let command = RequestRestart {
            reason: RestartReason::Operator,
            note: note.to_string(),
        };
        let key = format!("restart:{}:{}:operator", target.uid(), held.incarnation);
        self.write(api, target, &command, &key).await.map(Ok)
    }

    async fn cleared(
        &self,
        api: &D::Api,
        target: &SessionName,
        clear_id: &str,
    ) -> Result<(v1::Session, bool), Called> {
        if self.read(api, target).await?.closed {
            return Err(closed_refusal(target));
        }
        let command = ClearChild {
            clear_id: clear_id.to_string(),
            requester: self.requester(api).await?,
        };
        self.write(api, target, &command, clear_id).await
    }

    /// `child_clear`, `session clear`: the child `target`'s conversation
    /// cleared, under an id minted here.
    pub async fn clear(&self, target: &str) -> Result<Written, CallError> {
        let name = self.target(target)?;
        let clear_id = (self.ids)();
        let (session, applied) = on_daemon!(self, |api| self.cleared(api, &name, &clear_id).await)?;
        Ok(Written {
            session,
            id: clear_id,
            applied,
            delivered: None,
            queued: None,
        })
    }

    /// `child_repurpose`: the child `target` turned to a new task in one
    /// call: its conversation cleared, its title set, then `task` sent as a
    /// wake, as ONE `RepurposeChild` command the session decides whole
    /// (not the caller's child, closed, unknown: nothing is written). ONE id
    /// is minted for the call and keys the command (`repurpose:<id>`) and
    /// names its parts (the clear `clear:<id>`, the message `<id>`), so a
    /// command sent again to a new daemon is a duplicate. The daemon hands
    /// the engine the clear ahead of the task (the engine's one queue).
    pub async fn repurpose(
        &self,
        target: &str,
        title: &str,
        task: &str,
    ) -> Result<Written, CallError> {
        let name = self.target(target)?;
        let call = (self.ids)();
        let key = format!("repurpose:{call}");
        let (session, applied) = on_daemon!(self, |api| {
            let command = RepurposeChild {
                clear_id: format!("clear:{call}"),
                title: title.to_string(),
                message_id: call.clone(),
                text: task.to_string(),
                requester: self.requester(api).await?,
            };
            self.write(api, &name, &command, &key).await
        })
        .map_err(|error| known(error, &name))?;
        Ok(Written {
            session,
            id: call,
            applied,
            delivered: None,
            queued: None,
        })
    }

    /// `child_launch`, `session launch` (T6, S10): a child of `launch`'s
    /// owner (none: this caller), built whole here and sent as the owner's
    /// `LaunchChild`, ONE call: the daemon seals its environment and stamps
    /// its evidence before it reaches the owner. Its name is the one asked
    /// or one minted, and must be free on the filesystem; keyed by the owner
    /// and the child, so its retry on a new daemon, and a second launch of
    /// the same child made meanwhile, is one launch (the later write is a
    /// DUPLICATE, `applied: false`). Answered with the child as the daemon
    /// has it (as launched, until its daemon has minted it).
    pub async fn launch(&self, launch: &Launch) -> Result<Written, CallError> {
        let owner = match (&launch.owner, &self.me) {
            (Some(owner), _) => self.target(owner)?,
            (None, Some(me)) => me.clone(),
            (None, None) => return Err(not_a_name("", "shape")),
        };
        // The project the child works in: the one the launch names, as the
        // daemon registers it (step 8 Q1), else its owner's.
        let target = match &launch.project {
            Some(dir) => Some(self.registered(dir).await?),
            None => None,
        };
        let project = match &target {
            Some(target) => ProjectName::parse(&target.name)
                .map_err(|rejection| not_a_name(&target.name, &reason_of(&rejection)))?,
            None => owner.project(),
        };
        let harp = self.chosen(launch, &project, target.as_ref()).await?;
        let child = project
            .session(&harp)
            .map_err(|rejection| not_a_name(&harp, &reason_of(&rejection)))?;
        let into = LaunchInto {
            owner: &owner,
            child: &child,
            target: target.as_ref(),
            title: launch.title.as_deref(),
            runtime: &launch.runtime,
            workspace: &launch.workspace,
        };
        let launched = on_daemon!(self, |api| self
            .launched(api, &into, &launch.engine, launch)
            .await)?;
        let (session, applied) = match launched {
            Launched::Started(session, applied) => (*session, applied),
            Launched::Refused(refusal) => {
                return Err(CallError::Refused(Rejection::Launch(refusal)));
            }
        };
        Ok(Written {
            session,
            id: child.uid(),
            applied,
            delivered: None,
            queued: None,
        })
    }

    /// The harp the child is launched under: the one asked (a name that may
    /// not take an ask's form is refused, step 8 Q7), else one minted, and in
    /// either case free on the filesystem when a check is configured: a name
    /// asked that is taken is refused `SessionExists`; a minted one is tried
    /// again, up to [`NAME_TRIES`], then refused likewise. Nothing is written.
    async fn chosen(
        &self,
        launch: &Launch,
        project: &ProjectName,
        target: Option<&v1::Project>,
    ) -> Result<String, CallError> {
        let taken = |harp: &str, project_id: &str| {
            self.free
                .as_ref()
                .is_some_and(|free| free.taken(project_id, harp))
        };
        // The id of the project the child is placed in, which keys its
        // session directory; only read when there is a check to make.
        let project_id = match (&self.free, target) {
            (None, _) => String::new(),
            (Some(_), Some(target)) => target.uid.clone(),
            (Some(_), None) => {
                on_daemon!(self, |api| api
                    .get_project(v1::GetProjectRequest {
                        name: project.to_string()
                    })
                    .await)?
                .uid
            }
        };
        let exists = |harp: &str| {
            CallError::Refused(Rejection::Sessions(
                sessions::SessionRejection::SessionExists {
                    harp: harp.to_string(),
                },
            ))
        };
        match (&launch.harp, &self.names) {
            (Some(harp), _) => {
                sessions::validate_session_name(harp)
                    .map_err(|rejection| CallError::Refused(Rejection::Sessions(rejection)))?;
                match taken(harp, &project_id) {
                    true => Err(exists(harp)),
                    false => Ok(harp.clone()),
                }
            }
            (None, Some(names)) => {
                let mut last = String::new();
                for _ in 0..NAME_TRIES {
                    last = names();
                    if !taken(&last, &project_id) {
                        return Ok(last);
                    }
                }
                Err(exists(&last))
            }
            (None, None) => Ok(String::new()),
        }
    }

    /// The project at the directory `dir` (a launch's `--project`), as the
    /// daemon registers it: its name, id and root.
    async fn registered(&self, dir: &str) -> Result<v1::Project, CallError> {
        let resolve = self.projects.as_ref().ok_or_else(|| {
            CallError::Refused(Rejection::Api(ApiRejection::ProjectUnknown {
                cwd: dir.to_string(),
            }))
        })?;
        let request = resolve(dir)?;
        on_daemon!(self, |api| api.resolve_project(request.clone()).await)
    }

    /// One launch of `into`'s child for its owner on `api`: the owner's
    /// subtree watched, the one write, then what the daemon says of the
    /// child's start, then the child as the daemon has it.
    async fn launched(
        &self,
        api: &D::Api,
        into: &LaunchInto<'_>,
        engine: &str,
        launch: &Launch,
    ) -> Result<Launched, Called> {
        let (owner, child) = (into.owner, into.child);
        // Opened before the write: the daemon answers a watch at once while it
        // is idle, and not while its round is hosting the child the write
        // admitted. What happened between is the watch's snapshot and log.
        let mut watch = self.watching(api, owner).await?;
        let applied = self.launch_child(api, into, launch).await?;
        if let Some(refusal) = self.started_or_refused(&mut *watch, into).await? {
            return Ok(Launched::Refused(refusal));
        }
        let session = match self.read(api, child).await {
            Ok(session) => session,
            // Not minted yet: the child as launched. The engine is the one
            // asked, else the one a child is hosted on; the daemon resolves
            // the agent's own when it seals the launch.
            Err(Called::Refused { .. }) => v1::Session {
                name: child.to_string(),
                uid: child.uid(),
                engine: match engine.is_empty() {
                    true => session_policies::CHILD_ENGINE.to_string(),
                    false => engine.to_string(),
                },
                owner: owner.to_string(),
                ..v1::Session::default()
            },
            Err(other) => return Err(other),
        };
        Ok(Launched::Started(Box::new(session), applied))
    }

    /// A watch of `owner`'s subtree, with the owner's log: where a child's
    /// launch is answered. It is the owner that is scoped to (the child is
    /// not minted yet, so a watch scoped to it would be refused).
    async fn watching(
        &self,
        api: &D::Api,
        owner: &SessionName,
    ) -> Result<Box<dyn daemon_ports::TopEvents>, Called> {
        api.watch_top(v1::WatchTopRequest {
            parent: EVERY_PROJECT.to_string(),
            session: owner.to_string(),
            subtree: true,
            log_session: owner.to_string(),
            ..v1::WatchTopRequest::default()
        })
        .await
    }

    /// What the daemon says of the child's start: none when its runner is
    /// live, and the refusal when the launch failed (its mint's or its
    /// start's, from the owner's record of it). The daemon accepts a launch
    /// and judges it at the child's start, so the call is answered by what
    /// `watch` pushes, never by looking again. A watch that ends with
    /// neither is no answer.
    async fn started_or_refused(
        &self,
        watch: &mut dyn daemon_ports::TopEvents,
        into: &LaunchInto<'_>,
    ) -> Result<Option<coded_diagnostic::Report>, Called> {
        use v1::log_lifecycle::Kind;
        use v1::top_event::Event;
        let (owner, child) = (into.owner, into.child);
        let (name, harp) = (child.to_string(), child.harp());
        let live = |session: &v1::Session| {
            session.name == name && session.state == v1::session::State::Live as i32
        };
        while let Some(event) = watch.next().await {
            match event?.event {
                Some(Event::Snapshot(snapshot)) if snapshot.sessions.iter().any(live) => {
                    return Ok(None);
                }
                Some(Event::SessionChanged(changed))
                    if changed.session.as_ref().is_some_and(live) =>
                {
                    return Ok(None);
                }
                Some(Event::Log(log)) => {
                    let Some(v1::log_entry::Entry::Lifecycle(entry)) =
                        log.entry.and_then(|entry| entry.entry)
                    else {
                        continue;
                    };
                    if entry.kind == Kind::LaunchFailed as i32 && entry.child == harp {
                        return Ok(Some(refusal_of(&entry)));
                    }
                }
                _ => {}
            }
        }
        Err(Called::Unanswered {
            detail: format!("the watch of {owner} ended before {child} started or was refused"),
        })
    }

    /// The owner's `LaunchChild` of `into`'s child, whole: whether it was
    /// applied now. The child's project, its root and the target's trust are
    /// the daemon's answers (D8): its owner's project and root, or the project
    /// the launch named, registered, and whether the user trusts it. What the
    /// launch IS rides it (`AgentLaunch`), its environment in the clear: the
    /// daemon seals it before the owner sees the command.
    async fn launch_child(
        &self,
        api: &D::Api,
        into: &LaunchInto<'_>,
        launch: &Launch,
    ) -> Result<bool, Called> {
        let (owner, child) = (into.owner, into.child);
        let own = api
            .get_project(v1::GetProjectRequest {
                name: owner.project().to_string(),
            })
            .await?;
        let held = self.read(api, owner).await?;
        let (project_id, root, trust) = match into.target {
            Some(target) if target.uid != own.uid => {
                let trusted = api
                    .get_trust(v1::GetTrustRequest {
                        name: trust::TrustName::of(child.project()).to_string(),
                    })
                    .await?
                    .trusted;
                (
                    target.uid.clone(),
                    target.root.clone(),
                    TargetTrust {
                        same_project: false,
                        trusted,
                    },
                )
            }
            // Its owner's project: its trust is unread.
            _ => (
                own.uid.clone(),
                held.project_root,
                TargetTrust {
                    same_project: true,
                    trusted: false,
                },
            ),
        };
        let command = LaunchChild {
            child_project_id: project_id,
            child_session: child.uid(),
            child_root: root,
            trust,
            // The delegation limit is the daemon's gate's evidence.
            delegation_limit: 0,
            requester: self.requester(api).await?,
            runtime: into.runtime.to_string(),
            workspace: into.workspace.to_string(),
            harp: child.harp().to_string(),
            // The project's outputs folder is its config's, which this client
            // does not read: the daemon's gate stamps it.
            output_dir: String::new(),
            launch: Some(self.agent_launch(owner, &own.uid, into, launch)),
        };
        let key = format!("launch:{}:{}", owner.uid(), child.uid());
        Ok(self.write(api, owner, &command, &key).await?.1)
    }

    /// What the launch IS, as the client asks it: its owner, name, engine
    /// (empty: the daemon resolves its agent's), agent, task, title, axes and
    /// the caller's whole environment in the clear (the daemon's handler
    /// filters it to what the child may be given and seals it, and stamps
    /// the grant) and the program the client runs.
    fn agent_launch(
        &self,
        owner: &SessionName,
        owner_project_id: &str,
        into: &LaunchInto<'_>,
        launch: &Launch,
    ) -> sessions::AgentLaunch {
        sessions::AgentLaunch {
            owner: Some(SessionRef {
                project_id: owner_project_id.to_string(),
                session: owner.uid(),
            }),
            harp: into.child.harp().to_string(),
            engine: launch.engine.clone(),
            agent: launch.agent.clone(),
            prompt: launch.task.clone(),
            env: self
                .context
                .env
                .iter()
                .flat_map(|env| env.vars.iter())
                .map(|var| sessions::ChildEnvEntry {
                    name: var.name.clone(),
                    sealed: Vec::new(),
                    plain: var.value.clone(),
                })
                .collect(),
            settings_places: Vec::new(),
            client_program: self
                .context
                .client
                .as_ref()
                .filter(|client| !client.program.is_empty())
                .map(|client| sessions::ChildProgram {
                    name: client.program.clone(),
                    directory: client.program_dir.clone(),
                }),
            title: into.title.map(str::to_string),
            runtime: into.runtime.to_string(),
            workspace: into.workspace.to_string(),
            grant: None,
        }
    }
}

/// What a launch came to.
enum Launched {
    /// The child, as the daemon has it, and whether this write applied.
    Started(Box<v1::Session>, bool),
    /// The daemon refused it, at the child's mint or its start.
    Refused(coded_diagnostic::Report),
}

/// The refusal a launch-failed entry of the owner's log records: its code
/// and args, as the catalog tells them.
fn refusal_of(entry: &v1::LogLifecycle) -> coded_diagnostic::Report {
    match &entry.notice {
        Some(notice) => {
            let pairs: Vec<(&str, &str)> = notice
                .args
                .iter()
                .map(|arg| (arg.name.as_str(), arg.value.as_str()))
                .collect();
            daemon_ports::report_of_pairs(&notice.code, &pairs)
        }
        None => coded_diagnostic::Report::new(entry.cause.clone()),
    }
}

/// A launch's owner and child, and the project it named (none: the
/// owner's).
struct LaunchInto<'a> {
    owner: &'a SessionName,
    child: &'a SessionName,
    target: Option<&'a v1::Project>,
    /// The title the child is launched with.
    title: Option<&'a str>,
    /// The axes the child is launched on, as the client named them.
    runtime: &'a str,
    workspace: &'a str,
}

/// What `top` asks of the daemon about the agents of the sessions it shows.
#[allow(async_fn_in_trait)]
pub trait AgentDescriptions {
    /// The agents of `project` (`projects/<p>`), each its id and what it says
    /// it is for.
    async fn agent_descriptions(&self, project: &str) -> Result<Vec<(String, String)>, CallError>;

    /// `agent edit --description` of `agent` of `project`.
    async fn describe(
        &self,
        project: &str,
        agent: &str,
        description: &str,
    ) -> Result<(), CallError>;
}

impl<D: Daemons> AgentDescriptions for Caller<D> {
    async fn agent_descriptions(&self, project: &str) -> Result<Vec<(String, String)>, CallError> {
        self.agents_of(project).await
    }

    async fn describe(
        &self,
        project: &str,
        agent: &str,
        description: &str,
    ) -> Result<(), CallError> {
        self.describe_agent(project, agent, description).await
    }
}

/// The child verbs a command sends as the user (`session launch|send|clear|
/// close`, S2, S19), as the CLI calls them.
#[allow(async_fn_in_trait)]
pub trait ChildWrites {
    /// `session launch`: a child of `launch`'s owner.
    async fn launch(&self, launch: &Launch) -> Result<Written, CallError>;

    /// `session send`: `text` to `target` at `delivery`, under `id` (none:
    /// one minted).
    async fn send_as(
        &self,
        target: &str,
        delivery: Delivery,
        text: &str,
        id: Option<&str>,
    ) -> Result<Written, CallError>;

    /// `session clear`: `target`'s conversation started again.
    async fn clear(&self, target: &str) -> Result<Written, CallError>;

    /// `session close`: `target` closed, with its children.
    async fn close(&self, target: &str) -> Result<Written, CallError>;

    /// `session stop`: `target`'s current run stopped, `target` left open.
    async fn stop(&self, target: &str) -> Result<Written, CallError>;

    /// `session keep`: `target`'s transcript marked kept, or released.
    async fn keep(&self, target: &str, kept: bool) -> Result<Written, CallError>;

    /// `session title`: `target`'s title set.
    async fn title(&self, target: &str, title: &str) -> Result<Written, CallError>;

    /// `session title`: `target`'s title generated again.
    async fn retitle(&self, target: &str) -> Result<Written, CallError>;

    /// `session restart`: `target`'s engine restarted with resume, at the end
    /// of its turn in flight.
    async fn restart(&self, target: &str, note: &str) -> Result<Written, CallError>;
}

impl<D: Daemons> ChildWrites for Caller<D> {
    async fn launch(&self, launch: &Launch) -> Result<Written, CallError> {
        Caller::launch(self, launch).await
    }

    async fn send_as(
        &self,
        target: &str,
        delivery: Delivery,
        text: &str,
        id: Option<&str>,
    ) -> Result<Written, CallError> {
        Caller::send_as(self, target, delivery, text, id).await
    }

    async fn clear(&self, target: &str) -> Result<Written, CallError> {
        Caller::clear(self, target).await
    }

    async fn close(&self, target: &str) -> Result<Written, CallError> {
        Caller::close(self, target).await
    }

    async fn stop(&self, target: &str) -> Result<Written, CallError> {
        Caller::stop(self, target).await
    }

    async fn keep(&self, target: &str, kept: bool) -> Result<Written, CallError> {
        Caller::keep(self, target, kept).await
    }

    async fn title(&self, target: &str, title: &str) -> Result<Written, CallError> {
        Caller::title(self, target, title).await
    }

    async fn retitle(&self, target: &str) -> Result<Written, CallError> {
        Caller::retitle(self, target).await
    }

    async fn restart(&self, target: &str, note: &str) -> Result<Written, CallError> {
        Caller::restart(self, target, note).await
    }
}

/// Whether `error` is that no daemon could be reached (none started, or the
/// one reached went away mid-call): the one failure a session's keyed write
/// is held for, never a refusal.
pub(crate) fn unreached(error: &CallError) -> bool {
    matches!(
        error,
        CallError::Unreached(_) | CallError::Call(Called::Unreachable { .. })
    )
}

/// Whether `error` is that a daemon was reached and did not answer in time.
fn unanswered(error: &CallError) -> bool {
    matches!(error, CallError::Call(Called::Unanswered { .. }))
}

/// The notice a message held after a daemon did not answer it twice is
/// answered with (DRAFT wording, for the owner to approve, as Q-N9).
fn held_unanswered(what: &str, key: &str) -> v1::Notice {
    v1::Notice {
        code: HELD_UNANSWERED.to_string(),
        args: vec![
            v1::NeedArg {
                name: "what".to_string(),
                value: what.to_string(),
            },
            v1::NeedArg {
                name: "key".to_string(),
                value: key.to_string(),
            },
        ],
        text: format!(
            "a daemon did not answer in time: {what} is held as {key} and will be sent when one serves, under the same id, so it arrives once"
        ),
    }
}

/// The notice a write held for want of a daemon is answered with (wording
/// DRAFT, Q-N9: the owner words it with the code).
fn held_queued(what: &str, key: &str) -> v1::Notice {
    v1::Notice {
        code: HELD_QUEUED.to_string(),
        args: vec![
            v1::NeedArg {
                name: "what".to_string(),
                value: what.to_string(),
            },
            v1::NeedArg {
                name: "key".to_string(),
                value: key.to_string(),
            },
        ],
        text: format!(
            "no daemon could be reached: {what} is queued as {key} and will be delivered when one serves"
        ),
    }
}

/// What an assembly was asked for and the catalog does not hold, as the
/// notices the MCP tool says (`daemon-api-assembly-missing-fragment` and
/// `-tag`, en-US beside the code).
pub fn missing_notices(assembled: &v1::AssembledContext) -> Vec<v1::Notice> {
    let missing = |code: &str, name: &str, what: String| v1::Notice {
        code: code.to_string(),
        args: vec![v1::NeedArg {
            name: "name".to_string(),
            value: name.to_string(),
        }],
        text: what,
    };
    let fragments = assembled.missing_fragments.iter().map(|name| {
        missing(
            "daemon-api-assembly-missing-fragment",
            name,
            format!("no fragment is named {name}"),
        )
    });
    let tags = assembled.missing_tags.iter().map(|name| {
        missing(
            "daemon-api-assembly-missing-tag",
            name,
            format!("no fragment is tagged {name}"),
        )
    });
    fragments.chain(tags).collect()
}

#[cfg(test)]
#[path = "caller.test.rs"]
mod tests;

/// Why the daemon hosts no run of a session to stop or restart.
#[derive(Clone, Copy)]
enum NotHosted {
    /// Its run has ended (a one-shot's, or a terminal session's): nothing
    /// runs to stop or restart.
    Ended,
    /// A terminal session still running, held by its own `ctxloom run`.
    Primary,
}

impl NotHosted {
    fn of(held: &v1::Session) -> Self {
        if held.state == v1::session::State::Ended as i32 {
            Self::Ended
        } else {
            Self::Primary
        }
    }
}

fn unhosted(name: &SessionName, why: NotHosted) -> CallError {
    let harp = name.harp().to_string();
    CallError::Refused(Rejection::Api(match why {
        NotHosted::Ended => ApiRejection::RunEnded { harp },
        NotHosted::Primary => ApiRejection::PrimaryNotHosted { harp },
    }))
}
