//! The use cases the daemon's `Ctxloom` service serves (slice 2 step 5).
//! Each answers the service's own message, read from the warm session
//! index the daemon's kernel keeps (S32): nothing replays the store per
//! call. `ResolveProject` writes through the core's edge (its `projects`
//! commands, keyed, so a retry is a DUPLICATE) and reads the project's own
//! stream.
//!
//! What the daemon's loop alone knows (what it hosts, how long it has been
//! idle, how to stop it) is the [`Hosting`] port; a session's state is its
//! lock's ([`SessionStates`]); a project's harp candidates are minted
//! outside the core ([`Harps`]).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use angzarr_embedded::v1::{event_page, Cover};
use angzarr_embedded::{Failure, Payload, Timestamp};
use daemon_proto::v1;
use daemon_proto::Carries as _;
use pending_messages::PendingMessages;
use projects::{
    ClaimProjectName, NameProject, ProjectEvent, ProjectNameEvent, RegisterProject,
    PROJECTS_DOMAIN, PROJECT_NAMES_DOMAIN,
};
use run_ports::Edge;
use session_index::{Captured, SessionIndex, SessionIndexes, SessionRecord, State, View};
use sessions::{keyed_book, project_id_root, ProjectName, SessionName, SessionRejection};

use daemon_api_contract::{ApiError, ApiRefusal};

/// The daemon's singleton name (AIP-156).
const DAEMON: &str = "daemon";

/// A session's transcript, as its resource name ends.
const TRANSCRIPT: &str = "/transcript";

/// A `ListSessions` parent naming every project.
pub(crate) const EVERY_PROJECT: &str = "projects/-";

/// The daemon's log, where the API says what it did that no answer tells.
pub trait DaemonLog: Send + Sync {
    /// One line of the log.
    fn say(&self, line: &str);
}

/// What a status read took of the daemon's loop without waiting for any lock:
/// a part whose lock was held is left at its empty value and its lock named
/// in `busy`.
#[derive(Clone, Debug, Default)]
pub struct Glance {
    pub endpoint: String,
    pub hosted: Vec<v1::HostedRun>,
    pub idle_seconds: u64,
    pub frontends: Vec<u32>,
    pub phase: i32,
    pub readiness: Vec<v1::ReadinessProbe>,
    pub draining: bool,
    pub hand_over_seconds: u64,
    pub start_up_failed: Option<String>,
    pub behind: Vec<held_projection::Behind>,
    /// The locks found held, by name.
    pub busy: Vec<&'static str>,
}

impl Glance {
    /// The glance a hosting gives by asking each part in turn, waiting for
    /// each: for a hosting with no lock a stuck holder could keep.
    pub fn of(hosting: &(impl Hosting + ?Sized)) -> Glance {
        Glance {
            endpoint: hosting.endpoint(),
            hosted: hosting.hosted(),
            idle_seconds: hosting.idle_seconds(),
            frontends: hosting.frontends(),
            phase: hosting.phase() as i32,
            readiness: hosting.readiness(),
            draining: hosting.draining(),
            hand_over_seconds: hosting.hand_over_seconds(),
            start_up_failed: hosting.start_up_failed(),
            behind: hosting.projections_behind(),
            busy: Vec::new(),
        }
    }
}

/// What the daemon's loop knows of itself.
pub trait Hosting: Send + Sync {
    /// Everything a status read (`GetDaemon`, the warnings every answer
    /// carries) needs, taken WITHOUT waiting for a lock: a held one is left
    /// out and named in [`Glance::busy`], so a stuck holder cannot stall the
    /// status that would tell of it.
    fn glance(&self) -> Glance {
        Glance::of(self)
    }
    /// Where it serves (`https://127.0.0.1:<port>`), once its port is bound.
    fn endpoint(&self) -> String;
    /// The runs it hosts now (live), each with its session's name.
    fn hosted(&self) -> Vec<v1::HostedRun>;
    /// How long it has had nothing to do.
    fn idle_seconds(&self) -> u64;
    /// The process ids of the live interactive frontends (the holders of
    /// the open leases of terminal runs).
    fn frontends(&self) -> Vec<u32> {
        Vec::new()
    }
    /// Ask it to stop: drain, or end what it hosts first (`end_hosted`).
    fn stop(&self, end_hosted: bool);
    /// Ask it to hand what it hosts over to the next daemon and exit
    /// (OD-54), waiting `within` for what it hosts (none: its configured
    /// `daemon.drain_timeout`).
    fn drain(&self, within: Option<std::time::Duration>);
    /// Whether it was asked to drain.
    fn draining(&self) -> bool;
    /// Where it is in its life: starting up, serving, draining, stopping.
    fn phase(&self) -> v1::daemon::Phase;
    /// The services it probes before it reports ready, and what each came
    /// to; none told, none.
    fn readiness(&self) -> Vec<v1::ReadinessProbe> {
        Vec::new()
    }
    /// How long is left of the drain in progress, in seconds: until its
    /// deadline, zero once past (OD-54; time left, owner 2026-12-03).
    fn hand_over_seconds(&self) -> u64;
    /// Why its start-up catch-up (or its sweep) failed, while no later
    /// catch-up has succeeded (OD-52): it serves anyway, and says so.
    fn start_up_failed(&self) -> Option<String>;
    /// Each stream a projector is behind on (a gap fill failed and no fold
    /// has passed it since): what it answers for them may be out of date.
    fn projections_behind(&self) -> Vec<held_projection::Behind>;
    /// The daemon's home's ctxloom directory, once it is gone (OD-60; owner
    /// ruling 2026-11-17: the daemon never makes a file in its home again
    /// once it has started); none while it is there, or cannot be told.
    fn home_gone(&self) -> Option<String>;
    /// The rounds its loop has finished (step 10c U13, G5(b)); none told,
    /// none.
    // Equivalent: its one mutant (`1`) is the count of a loop that tells
    // none, which no daemon is.
    #[cfg_attr(test, mutants::skip)]
    fn rounds(&self) -> u32 {
        0
    }
}

/// What a library read observes first (step 10a U2): the trees as last
/// observed (the kernel's `library-checkout`), each checkout's harp, and
/// git as the read's caller runs it.
#[derive(Clone)]
pub struct Observing {
    pub checkouts: library_checkout::LibraryCheckouts,
    pub harps: Arc<dyn library_station::CheckoutHarps>,
    pub observers: Arc<dyn library_station::Observers>,
    /// The atomic operations a write makes its change through (step 10b
    /// U8), whose staging of a tree is swept at its first observation.
    pub operations: Arc<dyn ctxloom_ports::Operations>,
    /// The version control each write's change is recorded in as a revision;
    /// none, no revision is recorded.
    pub versioning: Option<Arc<dyn ctxloom_ports::LibraryVcs>>,
    /// The daemon's clock, by which a kept trash slot's age is told and
    /// purged at its tree's observation (G12).
    pub clock: library_station::Clock,
    /// A tree's regenerable cache, which `clean` measures (step 10b U9).
    pub caches: Arc<dyn crate::Caches>,
}

/// A session's state now, from its liveness lock in its project (by its
/// id: the lock is in the ctxloom home, not the project's directory).
pub trait SessionStates: Send + Sync {
    fn state(&self, project_id: &str, harp: &str) -> State;

    /// Where the session's lock is, as its adapter forms it
    /// (`session_ports::lock_path`): what a refusal names.
    fn lock(&self, project_id: &str, harp: &str) -> String;
}

/// Fresh project harps to try, in order (minted outside the core).
pub trait Harps: Send + Sync {
    fn fresh(&self) -> Vec<String>;
}

/// The daemon's link to the broker its supervisor runs, as `GetDaemon` says
/// it: none where the home has no broker.
pub trait BrokerLinks: Send + Sync {
    fn link(&self) -> Option<v1::BrokerLink>;
}

/// What the daemon says of itself, fixed at its start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub pid: u32,
    /// The binary's full versionator stamp (M3).
    pub version: String,
    pub start_time: Timestamp,
    pub idle_limit_seconds: u64,
}

/// The API's ports, composed by the root.
pub struct Parts<E> {
    pub edge: Arc<E>,
    /// The session index the daemon's kernel keeps warm.
    pub index: SessionIndexes,
    /// The pending messages the daemon's kernel keeps warm (`show`'s, D30).
    pub pending: PendingMessages,
    /// The board the daemon's kernel keeps warm (its policies plan from
    /// it), told of a destroy as the index is.
    pub board: daemon_board::Boards,
    /// The store's commit signal, which a watch of a run waits on.
    pub commits: Arc<dyn angzarr_embedded::angzarr_ports::CommitNotify>,
    pub hosting: Arc<dyn Hosting>,
    pub states: Arc<dyn SessionStates>,
    pub harps: Arc<dyn Harps>,
    pub about: About,
    /// The daemon's connection to its broker, where it has one.
    pub broker: Option<Arc<dyn BrokerLinks>>,
}

/// An answer of a use case, boxed: what the API's edge awaits.
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, ApiError>> + Send + 'a>>;

/// The use cases as the API's edge calls them, whatever the core's edge
/// is: one method per RPC served.
pub trait Calls: Send + Sync {
    fn get_daemon(&self) -> Answer<'_, v1::Daemon>;
    fn stop_daemon(&self, request: v1::StopDaemonRequest) -> Answer<'_, v1::Daemon>;
    fn resolve_project(&self, request: v1::ResolveProjectRequest) -> Answer<'_, v1::Project>;
    fn get_project(&self, request: v1::GetProjectRequest) -> Answer<'_, v1::Project>;
    fn get_session(&self, request: v1::GetSessionRequest) -> Answer<'_, v1::Session>;
    fn list_sessions(
        &self,
        request: v1::ListSessionsRequest,
    ) -> Answer<'_, v1::ListSessionsResponse>;
    fn search_sessions(
        &self,
        request: v1::SearchSessionsRequest,
    ) -> Answer<'_, v1::ListSessionsResponse>;
    /// `DeleteSession`: an edge serves it only in a `purge`
    /// build (M5).
    #[cfg(feature = "purge")]
    fn delete_session(
        &self,
        request: v1::DeleteSessionRequest,
    ) -> Answer<'_, v1::DeleteSessionResponse>;
    /// `SweepSessions`: as `DeleteSession`, a `purge` build's.
    #[cfg(feature = "purge")]
    fn sweep_sessions(
        &self,
        request: v1::SweepSessionsRequest,
    ) -> Answer<'_, v1::SweepSessionsResponse>;
    /// `GetSiteStatus`: an edge that serves none fails it.
    fn get_site_status(
        &self,
        request: v1::GetSiteStatusRequest,
    ) -> Answer<'_, v1::GetSiteStatusResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("GetSiteStatus")) })
    }
    /// `TakeOverStation`: as `GetSiteStatus`.
    fn take_over_station(
        &self,
        request: v1::TakeOverStationRequest,
    ) -> Answer<'_, v1::TakeOverStationResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("TakeOverStation")) })
    }
    /// `ExportSealKey` (ONE WRITER): an edge that serves none fails it.
    fn export_seal_key(
        &self,
        request: v1::ExportSealKeyRequest,
    ) -> Answer<'_, v1::ExportSealKeyResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("ExportSealKey")) })
    }
    /// `ImportSealKey` (ONE WRITER): as `ExportSealKey`.
    fn import_seal_key(
        &self,
        request: v1::ImportSealKeyRequest,
    ) -> Answer<'_, v1::ImportSealKeyResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("ImportSealKey")) })
    }
    /// `ReplaceSealKey`: an edge serves it only in a `purge` build.
    #[cfg(feature = "purge")]
    fn replace_seal_key(
        &self,
        request: v1::ReplaceSealKeyRequest,
    ) -> Answer<'_, v1::ReplaceSealKeyResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("ReplaceSealKey")) })
    }
    /// `GetTranscript` (slice 3 step 5); an edge that serves none fails it.
    fn get_transcript(&self, request: v1::GetTranscriptRequest) -> Answer<'_, v1::Transcript> {
        let _ = request;
        Box::pin(async { Err(not_served("GetTranscript")) })
    }
    /// `CreateHandOff` (slice 4 U3); as `GetTranscript`.
    fn create_hand_off(&self, request: v1::CreateHandOffRequest) -> Answer<'_, v1::HandOff> {
        let _ = request;
        Box::pin(async { Err(not_served("CreateHandOff")) })
    }
    /// `WatchLibrary` (step 10c G7): the named trees' changes from now on,
    /// awaited; as `GetTranscript`.
    fn watch_library(
        &self,
        request: v1::WatchLibraryRequest,
    ) -> Answer<'_, crate::reactions::LibraryTail> {
        let _ = request;
        Box::pin(async { Err(not_served("WatchLibrary")) })
    }
    /// `RedeliverContext` (step 10c U13); as `GetTranscript`.
    fn redeliver_context(
        &self,
        request: v1::RedeliverContextRequest,
    ) -> Answer<'_, v1::RedeliveredContext> {
        let _ = request;
        Box::pin(async { Err(not_served("RedeliverContext")) })
    }
    /// `DeliverHookContext` (10c, the lean hook RPC); as `GetTranscript`.
    fn deliver_hook_context(
        &self,
        request: v1::DeliverHookContextRequest,
    ) -> Answer<'_, v1::HookContext> {
        let _ = request;
        Box::pin(async { Err(not_served("DeliverHookContext")) })
    }
    /// `AcknowledgeHookDelivery` (message delivery, 2026-11-19); as
    /// `GetTranscript`.
    fn acknowledge_hook_delivery(
        &self,
        request: v1::AcknowledgeHookDeliveryRequest,
    ) -> Answer<'_, v1::HookDeliveryAcknowledged> {
        let _ = request;
        Box::pin(async { Err(not_served("AcknowledgeHookDelivery")) })
    }
    /// `AssembleContext` (slice 3 step 6); as `GetTranscript`.
    fn assemble_context(
        &self,
        request: v1::AssembleContextRequest,
    ) -> Answer<'_, v1::AssembledContext> {
        let _ = request;
        Box::pin(async { Err(not_served("AssembleContext")) })
    }
    /// `GetTrust` (step 8 U1); as `GetTranscript`.
    fn get_trust(&self, request: v1::GetTrustRequest) -> Answer<'_, v1::Trust> {
        let _ = request;
        Box::pin(async { Err(not_served("GetTrust")) })
    }
    /// `ListTrusts` (step 8 U1); as `GetTranscript`.
    fn list_trusts(&self, request: v1::ListTrustsRequest) -> Answer<'_, v1::ListTrustsResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("ListTrusts")) })
    }
    /// `ListHomeWrites`; as `GetTranscript`.
    fn list_home_writes(
        &self,
        request: v1::ListHomeWritesRequest,
    ) -> Answer<'_, v1::ListHomeWritesResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("ListHomeWrites")) })
    }
    /// `UpdateHomeWrite`; as `GetTranscript`.
    fn update_home_write(
        &self,
        request: v1::UpdateHomeWriteRequest,
    ) -> Answer<'_, v1::UpdateHomeWriteResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("UpdateHomeWrite")) })
    }
    /// `CreateApproval` (step 8 U4); as `GetTranscript`.
    fn create_approval(&self, request: v1::CreateApprovalRequest) -> Answer<'_, v1::Approval> {
        let _ = request;
        Box::pin(async { Err(not_served("CreateApproval")) })
    }
    /// `GetApproval` (step 8 U4); as `GetTranscript`.
    fn get_approval(&self, request: v1::GetApprovalRequest) -> Answer<'_, v1::Approval> {
        let _ = request;
        Box::pin(async { Err(not_served("GetApproval")) })
    }
    /// `SendMessage` (the console's actions); as `GetTranscript`.
    fn send_message(&self, request: v1::SendMessageRequest) -> Answer<'_, v1::SendMessageResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("SendMessage")) })
    }
    /// `CloseSession`; as `SendMessage`.
    fn close_session(
        &self,
        request: v1::CloseSessionRequest,
    ) -> Answer<'_, v1::CloseSessionResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("CloseSession")) })
    }
    /// `StopSession`; as `SendMessage`.
    fn stop_session(&self, request: v1::StopSessionRequest) -> Answer<'_, v1::StopSessionResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("StopSession")) })
    }
    /// `RenewLease`; as `SendMessage`.
    fn renew_lease(&self, request: v1::RenewLeaseRequest) -> Answer<'_, v1::RenewLeaseResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("RenewLease")) })
    }
    /// `AnswerApproval`; as `SendMessage`.
    fn answer_approval(
        &self,
        request: v1::AnswerApprovalRequest,
    ) -> Answer<'_, v1::AnswerApprovalResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("AnswerApproval")) })
    }
    /// `ListApprovals` (step 8 U4); as `GetTranscript`.
    fn list_approvals(
        &self,
        request: v1::ListApprovalsRequest,
    ) -> Answer<'_, v1::ListApprovalsResponse> {
        let _ = request;
        Box::pin(async { Err(not_served("ListApprovals")) })
    }
    /// `WaitApproval` (step 8 U4); as `GetTranscript`.
    fn wait_approval(&self, request: v1::WaitApprovalRequest) -> Answer<'_, v1::Approval> {
        let _ = request;
        Box::pin(async { Err(not_served("WaitApproval")) })
    }
    /// `CreateRun` (U4); as `GetTranscript`.
    fn create_run(&self, request: v1::CreateRunRequest) -> Answer<'_, v1::Run> {
        let _ = request;
        Box::pin(async { Err(not_served("CreateRun")) })
    }
    /// `GetRun` (U4); as `GetTranscript`.
    fn get_run(&self, request: v1::GetRunRequest) -> Answer<'_, v1::Run> {
        let _ = request;
        Box::pin(async { Err(not_served("GetRun")) })
    }
    /// `GetTreeState`: the record's state of one library tree, by path; as
    /// `GetTranscript`.
    fn get_tree_state(&self, request: v1::GetTreeStateRequest) -> Answer<'_, v1::TreeState> {
        let _ = request;
        Box::pin(async { Err(not_served("GetTreeState")) })
    }
    /// `WatchRun` (U4): the run's events, a stream the edge pumps from a
    /// blocking thread; as `GetTranscript`.
    fn watch_run(&self, request: v1::WatchRunRequest) -> Answer<'_, crate::RunStream> {
        let _ = request;
        Box::pin(async { Err(not_served("WatchRun")) })
    }
    /// The write a distill run's recorded answer is due (the policy, owner
    /// 2026-11-28): the daemon's loop sends each run the board lists.
    fn write_distilled(&self, due: run_control::DistillDue) -> Answer<'_, ()> {
        let _ = due;
        Box::pin(async { Err(not_served("write_distilled")) })
    }
    /// What titles a session owed a generated title, as `handed` (its
    /// session's recorded launch) has the agent run.
    fn title_request(
        &self,
        owed: &daemon_board::TitleOwed,
        handed: &daemon_application::ChildInputs,
    ) -> daemon_application::TitleHost {
        let _ = (owed, handed);
        daemon_application::TitleHost::Skip
    }
    /// `WatchSession` (the terminal wake): the session's signals, a stream
    /// the edge pumps from a blocking thread.
    fn watch_session(&self, request: v1::WatchSessionRequest) -> Answer<'_, crate::SessionTail> {
        let _ = request;
        Box::pin(async { Err(not_served("WatchSession")) })
    }
    /// `WatchApprovals` (`ctxloom run`'s bell): the asks, a stream the edge
    /// pumps from a task.
    fn watch_approvals(
        &self,
        request: v1::WatchApprovalsRequest,
    ) -> Answer<'_, crate::ApprovalTail> {
        let _ = request;
        Box::pin(async { Err(not_served("WatchApprovals")) })
    }
    /// `WatchTop` (`ctxloom top`, DRAFT); as `GetTranscript`.
    fn watch_top(&self, request: v1::WatchTopRequest) -> Answer<'_, crate::TopStream> {
        let _ = request;
        Box::pin(async { Err(not_served("WatchTop")) })
    }
    /// The daemon's standing warnings (OD-52's start-up, OD-54's
    /// hand-over), as they stand now: what its edge attaches to every
    /// answer it gives (owner ruling OD-55), so no command asks for them.
    /// An edge with none, none.
    fn warnings(&self) -> Vec<v1::Notice> {
        Vec::new()
    }
    /// The daemon's build stamp, the release its edge names on every
    /// answer (`ctxloom-version`). An edge with none, none.
    fn version(&self) -> String {
        String::new()
    }

    /// The "as of" notices a read of `projectors` carries (a read of a
    /// projection that is behind says how current it is, and only then):
    /// what its edge attaches to the answer's `NOTICE_METADATA`. An edge
    /// with no projections to ask, none.
    fn as_of(&self, projectors: &[&str]) -> Vec<v1::Notice> {
        let _ = projectors;
        Vec::new()
    }

    /// The offer the edge agreed to, told before the call's use case runs:
    /// every call is judged by the `ctxloom-api` header it carries
    /// (`daemon_api_contract::negotiate`), and the daemon says each lift in
    /// its log; an edge with no log says nothing.
    fn agreed(&self, agreed: &daemon_api_contract::Agreed) {
        let _ = agreed;
    }

    // The library's reads (step 10a U2, D12), from the one table; each
    // answers its message and the notices the read said. An edge that
    // serves one fails it.
    daemon_proto::library_reads!(library_read_calls);

    // The library's writes (step 10b U3, D12), from their one table.
    daemon_proto::library_writes!(library_write_calls);

    // The `container` verbs' unary calls (owner, 2026-12-03).
    daemon_proto::container_calls!(library_write_calls);

    /// `BuildContainerImage`: the output and result, a stream the edge pumps.
    fn build_container_image(
        &self,
        request: v1::BuildContainerImageRequest,
    ) -> Answer<'_, crate::ContainerStream<v1::ImageBuildEvent>> {
        let _ = request;
        Box::pin(async { Err(not_served("BuildContainerImage")) })
    }

    /// `PruneContainerImages`: each image's fate, a stream the edge pumps.
    fn prune_container_images(
        &self,
        request: v1::PruneContainerImagesRequest,
    ) -> Answer<'_, crate::ContainerStream<v1::ImagePruneEvent>> {
        let _ = request;
        Box::pin(async { Err(not_served("PruneContainerImages")) })
    }
}

/// [`Calls`]'s library writes, from `daemon_proto::library_writes!`.
macro_rules! library_write_calls {
    ($($method:ident ($rpc:ident) $request:ident => $response:ident),* $(,)?) => {
        $(
            #[doc = concat!("`", stringify!($rpc), "` (step 10b U3).")]
            fn $method(&self, request: v1::$request) -> Answer<'_, v1::$response> {
                let _ = request;
                Box::pin(async { Err(not_served(stringify!($rpc))) })
            }
        )*
    };
}
use library_write_calls;

/// [`Calls`]'s library reads, from `daemon_proto::library_reads!`.
macro_rules! library_read_calls {
    ($($method:ident ($rpc:ident) $request:ident . $target:ident => $response:ident),* $(,)?) => {
        $(
            #[doc = concat!("`", stringify!($rpc), "` (step 10a U2); as `GetTranscript`.")]
            fn $method(
                &self,
                request: v1::$request,
            ) -> Answer<'_, daemon_ports::Read<v1::$response>> {
                let _ = request;
                Box::pin(async { Err(not_served(stringify!($rpc))) })
            }
        )*
    };
}
use library_read_calls;

/// A deps write answered as another verb: a bug of the wiring.
pub(crate) fn misanswered(
    verb: &str,
    other: &(crate::deps_writes::DepsAnswer, String),
) -> ApiError {
    unanswered(verb, &other.0)
}

/// A deps call answered as another verb: a bug of the wiring.
pub(crate) fn unanswered(verb: &str, other: &crate::deps_writes::DepsAnswer) -> ApiError {
    ApiError::Failed {
        detail: format!("{verb} answered {other:?}"),
    }
}

/// A call this edge does not serve, failed.
fn not_served(method: &str) -> ApiError {
    ApiError::Failed {
        detail: format!("{method} is not served here"),
    }
}

/// Every call but `GetDaemon`, `StopDaemon`, `GetConfig`, the project's names
/// (`ResolveProject`, `GetProject`) and the calls on work a client already
/// started (`WatchRun`) is taken only while the daemon is
/// open ([`Api::open`]): a draining one refuses it. The names are served
/// while it drains (owner, 2026-11-15): a command that only names its
/// project (a config change, which must land while a drain runs) starts no
/// work. Nor does a watch of a run it already hosts (its client opens it
/// only once `CreateRun` answered, so a drain asked in between would
/// otherwise refuse the one-shot the period then stops), or the withdrawal
/// of a hand-off whose launch the drain refused (OD-62: NEW invocations
/// are refused). Every approvals call is served while it drains too (D6):
/// an ask comes only from a session it already hosts, and its answer is
/// that session's held work.
impl<E: Edge + 'static> Calls for Api<E> {
    fn warnings(&self) -> Vec<v1::Notice> {
        Api::warnings(self)
    }

    fn version(&self) -> String {
        self.parts.about.version.clone()
    }

    fn as_of(&self, projectors: &[&str]) -> Vec<v1::Notice> {
        crate::AsOf::of_reads(projectors, &self.parts.hosting.projections_behind())
    }

    fn agreed(&self, agreed: &daemon_api_contract::Agreed) {
        if let (Some(said), Some(log)) = (agreed.said(), &self.log) {
            log.say(&said);
        }
    }

    fn get_daemon(&self) -> Answer<'_, v1::Daemon> {
        Box::pin(Api::get_daemon(self))
    }

    fn stop_daemon(&self, request: v1::StopDaemonRequest) -> Answer<'_, v1::Daemon> {
        Box::pin(Api::stop_daemon(self, request))
    }

    fn resolve_project(&self, request: v1::ResolveProjectRequest) -> Answer<'_, v1::Project> {
        Box::pin(Api::resolve_project(self, request))
    }

    fn get_project(&self, request: v1::GetProjectRequest) -> Answer<'_, v1::Project> {
        Box::pin(Api::get_project(self, request))
    }

    fn get_session(&self, request: v1::GetSessionRequest) -> Answer<'_, v1::Session> {
        Box::pin(async move {
            self.open()?;
            Api::get_session(self, request).await
        })
    }

    fn watch_session(&self, request: v1::WatchSessionRequest) -> Answer<'_, crate::SessionTail> {
        Box::pin(async move {
            self.open()?;
            Api::watch_session(self, request).await
        })
    }

    fn watch_approvals(
        &self,
        request: v1::WatchApprovalsRequest,
    ) -> Answer<'_, crate::ApprovalTail> {
        Box::pin(async move { Api::watch_approvals(self, request).await })
    }

    fn watch_top(&self, request: v1::WatchTopRequest) -> Answer<'_, crate::TopStream> {
        Box::pin(async move {
            self.open()?;
            Api::watch_top(self, request).await
        })
    }

    fn list_sessions(
        &self,
        request: v1::ListSessionsRequest,
    ) -> Answer<'_, v1::ListSessionsResponse> {
        Box::pin(async move {
            self.open()?;
            Api::list_sessions(self, request).await
        })
    }

    fn search_sessions(
        &self,
        request: v1::SearchSessionsRequest,
    ) -> Answer<'_, v1::ListSessionsResponse> {
        Box::pin(async move {
            self.open()?;
            Api::search_sessions(self, request).await
        })
    }

    #[cfg(feature = "purge")]
    fn delete_session(
        &self,
        request: v1::DeleteSessionRequest,
    ) -> Answer<'_, v1::DeleteSessionResponse> {
        Box::pin(async move {
            self.open()?;
            Api::delete_session(self, request).await
        })
    }

    fn get_site_status(
        &self,
        request: v1::GetSiteStatusRequest,
    ) -> Answer<'_, v1::GetSiteStatusResponse> {
        Box::pin(async move {
            self.open()?;
            Api::get_site_status(self, request).await
        })
    }

    fn take_over_station(
        &self,
        request: v1::TakeOverStationRequest,
    ) -> Answer<'_, v1::TakeOverStationResponse> {
        Box::pin(async move {
            self.open()?;
            Api::take_over_station(self, request).await
        })
    }

    fn export_seal_key(
        &self,
        request: v1::ExportSealKeyRequest,
    ) -> Answer<'_, v1::ExportSealKeyResponse> {
        Box::pin(async move {
            self.open()?;
            Api::export_seal_key(self, request).await
        })
    }

    fn import_seal_key(
        &self,
        request: v1::ImportSealKeyRequest,
    ) -> Answer<'_, v1::ImportSealKeyResponse> {
        Box::pin(async move {
            self.open()?;
            Api::import_seal_key(self, request).await
        })
    }

    #[cfg(feature = "purge")]
    fn replace_seal_key(
        &self,
        request: v1::ReplaceSealKeyRequest,
    ) -> Answer<'_, v1::ReplaceSealKeyResponse> {
        Box::pin(async move {
            self.open()?;
            Api::replace_seal_key(self, request).await
        })
    }

    #[cfg(feature = "purge")]
    fn sweep_sessions(
        &self,
        request: v1::SweepSessionsRequest,
    ) -> Answer<'_, v1::SweepSessionsResponse> {
        Box::pin(async move {
            self.open()?;
            Api::sweep_sessions(self, request).await
        })
    }

    fn get_transcript(&self, request: v1::GetTranscriptRequest) -> Answer<'_, v1::Transcript> {
        Box::pin(async move {
            self.open()?;
            Api::get_transcript(self, request).await
        })
    }

    fn assemble_context(
        &self,
        request: v1::AssembleContextRequest,
    ) -> Answer<'_, v1::AssembledContext> {
        Box::pin(async move {
            self.open()?;
            Api::assemble_context(self, request).await
        })
    }

    fn redeliver_context(
        &self,
        request: v1::RedeliverContextRequest,
    ) -> Answer<'_, v1::RedeliveredContext> {
        Box::pin(async move { Api::redeliver_context(self, request).await })
    }

    fn deliver_hook_context(
        &self,
        request: v1::DeliverHookContextRequest,
    ) -> Answer<'_, v1::HookContext> {
        Box::pin(async move { Api::deliver_hook_context(self, request).await })
    }

    fn acknowledge_hook_delivery(
        &self,
        request: v1::AcknowledgeHookDeliveryRequest,
    ) -> Answer<'_, v1::HookDeliveryAcknowledged> {
        Box::pin(async move { Api::acknowledge_hook_delivery(self, request).await })
    }

    fn watch_library(
        &self,
        request: v1::WatchLibraryRequest,
    ) -> Answer<'_, crate::reactions::LibraryTail> {
        Box::pin(async move {
            self.open()?;
            Api::watch_library(self, &request)
        })
    }

    fn create_run(&self, request: v1::CreateRunRequest) -> Answer<'_, v1::Run> {
        Box::pin(async move {
            self.creating()?;
            Api::create_run(self, request).await
        })
    }

    fn get_trust(&self, request: v1::GetTrustRequest) -> Answer<'_, v1::Trust> {
        Box::pin(async move {
            self.open()?;
            Api::get_trust(self, request).await
        })
    }

    fn list_trusts(&self, request: v1::ListTrustsRequest) -> Answer<'_, v1::ListTrustsResponse> {
        Box::pin(async move {
            self.open()?;
            Api::list_trusts(self, request).await
        })
    }

    fn list_home_writes(
        &self,
        request: v1::ListHomeWritesRequest,
    ) -> Answer<'_, v1::ListHomeWritesResponse> {
        Box::pin(async move {
            self.open()?;
            Api::list_home_writes(self, request).await
        })
    }

    fn update_home_write(
        &self,
        request: v1::UpdateHomeWriteRequest,
    ) -> Answer<'_, v1::UpdateHomeWriteResponse> {
        Box::pin(async move {
            self.open()?;
            Api::update_home_write(self, request).await
        })
    }

    fn get_run(&self, request: v1::GetRunRequest) -> Answer<'_, v1::Run> {
        Box::pin(async move {
            self.open()?;
            Api::get_run(self, request).await
        })
    }

    fn get_tree_state(&self, request: v1::GetTreeStateRequest) -> Answer<'_, v1::TreeState> {
        Box::pin(async move {
            self.open()?;
            Api::get_tree_state(self, request).await
        })
    }

    fn watch_run(&self, request: v1::WatchRunRequest) -> Answer<'_, crate::RunStream> {
        Box::pin(Api::watch_run(self, request))
    }

    fn check_container(
        &self,
        request: v1::CheckContainerRequest,
    ) -> Answer<'_, v1::ContainerCapability> {
        Box::pin(Api::check_container(self, request))
    }

    fn scaffold_devcontainer(
        &self,
        request: v1::ScaffoldDevcontainerRequest,
    ) -> Answer<'_, v1::ScaffoldDevcontainerResponse> {
        Box::pin(Api::scaffold_devcontainer(self, request))
    }

    fn list_container_tooling(
        &self,
        request: v1::ListContainerToolingRequest,
    ) -> Answer<'_, v1::ListContainerToolingResponse> {
        Box::pin(Api::list_container_tooling(self, request))
    }

    fn build_container_image(
        &self,
        request: v1::BuildContainerImageRequest,
    ) -> Answer<'_, crate::ContainerStream<v1::ImageBuildEvent>> {
        Box::pin(Api::build_container_image(self, request))
    }

    fn prune_container_images(
        &self,
        request: v1::PruneContainerImagesRequest,
    ) -> Answer<'_, crate::ContainerStream<v1::ImagePruneEvent>> {
        Box::pin(Api::prune_container_images(self, request))
    }

    fn write_distilled(&self, due: run_control::DistillDue) -> Answer<'_, ()> {
        Box::pin(async move { Api::write_distilled(self, &due).await })
    }

    fn title_request(
        &self,
        owed: &daemon_board::TitleOwed,
        handed: &daemon_application::ChildInputs,
    ) -> daemon_application::TitleHost {
        Api::title_request(self, owed, handed)
    }

    fn create_hand_off(&self, request: v1::CreateHandOffRequest) -> Answer<'_, v1::HandOff> {
        Box::pin(async move {
            self.creating()?;
            Api::create_hand_off(self, request).await
        })
    }

    fn create_approval(&self, request: v1::CreateApprovalRequest) -> Answer<'_, v1::Approval> {
        Box::pin(Api::create_approval(self, request))
    }

    fn get_approval(&self, request: v1::GetApprovalRequest) -> Answer<'_, v1::Approval> {
        Box::pin(Api::get_approval(self, request))
    }

    // The console's actions are served while the daemon drains, as the
    // commands they replace were (the coordinator never refuses one for it).
    fn send_message(&self, request: v1::SendMessageRequest) -> Answer<'_, v1::SendMessageResponse> {
        Box::pin(Api::send_message(self, request))
    }

    fn close_session(
        &self,
        request: v1::CloseSessionRequest,
    ) -> Answer<'_, v1::CloseSessionResponse> {
        Box::pin(Api::close_session(self, request))
    }

    fn stop_session(&self, request: v1::StopSessionRequest) -> Answer<'_, v1::StopSessionResponse> {
        Box::pin(Api::stop_session(self, request))
    }

    fn renew_lease(&self, request: v1::RenewLeaseRequest) -> Answer<'_, v1::RenewLeaseResponse> {
        Box::pin(Api::renew_lease(self, request))
    }

    fn answer_approval(
        &self,
        request: v1::AnswerApprovalRequest,
    ) -> Answer<'_, v1::AnswerApprovalResponse> {
        Box::pin(Api::answer_approval(self, request))
    }

    fn list_approvals(
        &self,
        request: v1::ListApprovalsRequest,
    ) -> Answer<'_, v1::ListApprovalsResponse> {
        Box::pin(Api::list_approvals(self, request))
    }

    fn wait_approval(&self, request: v1::WaitApprovalRequest) -> Answer<'_, v1::Approval> {
        Box::pin(Api::wait_approval(self, request))
    }

    // The library's reads served (step 10a U2, D12), from library-api's
    // table: each observed first, then answered by its use case.
    library_api::served!(served_library_reads);
    // The deps reads served (step 10a U2), as the library's.
    library_api::deps_served!(served_deps_reads);
    // The library's writes served (step 10b U3, D12), from library-api's
    // table: each observed, planned, intended, made and recorded.
    library_api::served_writes!(served_library_writes);

    /// `Clean` (step 10b U9): the cache's present trees into the trash.
    fn clean(&self, request: v1::CleanRequest) -> Answer<'_, v1::CleanResponse> {
        Box::pin(async move { self.serve_clean(request).await })
    }

    /// `Materialize` (step 10c U10): other tools' files, one sequence.
    fn materialize(&self, request: v1::MaterializeRequest) -> Answer<'_, v1::MaterializeResponse> {
        Box::pin(async move {
            let ask = crate::foreign::ForeignAsk::Materialize(&request);
            match self
                .foreign_write(&request, "project materialize", ask, request.dry_run)
                .await?
            {
                crate::foreign::ForeignAnswer::Materialized(answer) => Ok(answer),
                other => Err(ApiError::Failed {
                    detail: format!("materialize answered {other:?}"),
                }),
            }
        })
    }

    /// `UninstallManage` (step 10c U10): every engine's claims given back.
    fn uninstall_manage(
        &self,
        request: v1::UninstallManageRequest,
    ) -> Answer<'_, v1::UninstallManageResponse> {
        Box::pin(async move {
            let ask = crate::foreign::ForeignAsk::Uninstall;
            match self
                .foreign_write(&request, "project uninstall", ask, false)
                .await?
            {
                crate::foreign::ForeignAnswer::Uninstalled(answer) => Ok(answer),
                other => Err(ApiError::Failed {
                    detail: format!("project uninstall answered {other:?}"),
                }),
            }
        })
    }

    /// `RunDoctor` (step 10c U5): the checks, read where the caller stands.
    fn run_doctor(&self, request: v1::RunDoctorRequest) -> Answer<'_, v1::RunDoctorResponse> {
        Box::pin(async move {
            let ask = crate::setup_reads::SetupRead::Doctor { deps: request.deps };
            match self.setup_read(&request, ask).await? {
                crate::setup_reads::SetupAnswer::Doctor(answer) => Ok(answer),
                other => Err(ApiError::Failed {
                    detail: format!("doctor answered {other:?}"),
                }),
            }
        })
    }

    /// `CheckManage` (step 10c U5): read where the caller stands.
    fn check_manage(&self, request: v1::CheckManageRequest) -> Answer<'_, v1::CheckManageResponse> {
        Box::pin(async move {
            let ask = crate::setup_reads::SetupRead::CheckManage;
            match self.setup_read(&request, ask).await? {
                crate::setup_reads::SetupAnswer::CheckManage(answer) => Ok(answer),
                other => Err(ApiError::Failed {
                    detail: format!("doctor --check engine-wiring answered {other:?}"),
                }),
            }
        })
    }

    /// `GetInitPrompt` (step 10c U6): read where the caller stands.
    fn get_init_prompt(
        &self,
        request: v1::GetInitPromptRequest,
    ) -> Answer<'_, v1::GetInitPromptResponse> {
        Box::pin(async move {
            let ask = crate::setup_reads::SetupRead::InitPrompt;
            match self.setup_read(&request, ask).await? {
                crate::setup_reads::SetupAnswer::InitPrompt(answer) => Ok(answer),
                other => Err(ApiError::Failed {
                    detail: format!("init prompt answered {other:?}"),
                }),
            }
        })
    }

    /// `GetAuthStatus` (batch 12): read where the caller stands.
    fn get_auth_status(
        &self,
        request: v1::GetAuthStatusRequest,
    ) -> Answer<'_, v1::GetAuthStatusResponse> {
        Box::pin(async move {
            let ask = crate::setup_reads::SetupRead::AuthStatus;
            match self.setup_read(&request, ask).await? {
                crate::setup_reads::SetupAnswer::AuthStatus(answer) => Ok(answer),
                other => Err(ApiError::Failed {
                    detail: format!("the auth status answered {other:?}"),
                }),
            }
        })
    }

    /// `ListWorktrees` (batch 12): a project's scratch worktrees, read.
    fn list_worktrees(
        &self,
        request: v1::ListWorktreesRequest,
    ) -> Answer<'_, v1::ListWorktreesResponse> {
        Box::pin(Api::scratch_listing(self, request))
    }

    /// `InitProject` (step 10c U6): a project's `.ctxloom` created whole.
    fn init_project(&self, request: v1::InitProjectRequest) -> Answer<'_, v1::InitProjectResponse> {
        Box::pin(Api::init_project(self, request))
    }

    /// `CreateRemote` (step 10c U4): `remotes.yaml`, one library write.
    fn create_remote(
        &self,
        request: v1::CreateRemoteRequest,
    ) -> Answer<'_, v1::CreateRemoteResponse> {
        Box::pin(async move { self.create_remote_write(&request).await })
    }

    /// `UpdateRemote` (step 10c U4): the fields its mask names (all it
    /// carries, with none).
    fn update_remote(
        &self,
        request: v1::UpdateRemoteRequest,
    ) -> Answer<'_, v1::UpdateRemoteResponse> {
        Box::pin(async move {
            let remote = request.remote.clone().unwrap_or_default();
            // A field the mask names is written as given, empty too (a
            // forge cleared); with no mask, each field the remote carries.
            let named = |field: &str, value: &str| match request.update_mask.as_ref() {
                Some(mask) => mask
                    .paths
                    .iter()
                    .any(|path| path == field)
                    .then(|| value.to_string()),
                None => (!value.is_empty()).then(|| value.to_string()),
            };
            let current = remote
                .name
                .rsplit_once("/remotes/")
                .map_or(remote.name.as_str(), |(_, id)| id)
                .to_string();
            let renamed = named("name", &request.new_remote_id);
            let ask = crate::deps_writes::DepsAsk::EditRemote {
                remote: current,
                name: renamed,
                url: named("url", &remote.url),
                forge: named("forge", &remote.forge),
            };
            match self.deps_write(&request, "remote edit", &ask).await? {
                (crate::deps_writes::DepsAnswer::Edited(answer), etag) => {
                    Ok(v1::UpdateRemoteResponse { etag, ..answer })
                }
                other => Err(misanswered("remote edit", &other)),
            }
        })
    }

    /// `DeleteRemote` (step 10c U4): previewed without `--yes`.
    fn delete_remote(
        &self,
        request: v1::DeleteRemoteRequest,
    ) -> Answer<'_, v1::DeleteRemoteResponse> {
        Box::pin(async move {
            let name = request
                .name
                .rsplit_once("/remotes/")
                .map_or(request.name.as_str(), |(_, id)| id)
                .to_string();
            let ask = crate::deps_writes::DepsAsk::RemoveRemote {
                name,
                apply: !request.validate_only,
            };
            match self.deps_write(&request, "remote remove", &ask).await? {
                (crate::deps_writes::DepsAnswer::Removed(answer), etag) => {
                    Ok(v1::DeleteRemoteResponse { etag, ..answer })
                }
                other => Err(misanswered("remote remove", &other)),
            }
        })
    }

    /// `SetDefaultRemote` (step 10c U4): none named, the default cleared.
    fn set_default_remote(
        &self,
        request: v1::SetDefaultRemoteRequest,
    ) -> Answer<'_, v1::SetDefaultRemoteResponse> {
        Box::pin(async move {
            let name = request
                .remote
                .rsplit_once("/remotes/")
                .map_or(request.remote.as_str(), |(_, id)| id)
                .to_string();
            let ask = crate::deps_writes::DepsAsk::DefaultRemote {
                name: (!name.is_empty()).then_some(name),
            };
            match self.deps_write(&request, "remote default", &ask).await? {
                (crate::deps_writes::DepsAnswer::Defaulted(answer), etag) => {
                    Ok(v1::SetDefaultRemoteResponse { etag, ..answer })
                }
                other => Err(misanswered("remote default", &other)),
            }
        })
    }

    /// `PullDependencies` (step 10c U4): one sequence of whole trees, then
    /// the lock; its refresh previewed without `--yes` (`validate_only`).
    fn pull_dependencies(
        &self,
        request: v1::PullDependenciesRequest,
    ) -> Answer<'_, v1::PullDependenciesResponse> {
        Box::pin(async move {
            let ask = crate::deps_writes::DepsAsk::Pull {
                force: request.force,
                lock: request.lock.unwrap_or(true),
                yes: !request.validate_only,
            };
            match self.deps_write(&request, "deps pull", &ask).await? {
                (crate::deps_writes::DepsAnswer::Pulled(answer), _) => Ok(answer),
                other => Err(misanswered("deps pull", &other)),
            }
        })
    }

    /// `HoldDependency`: the lock entry the person typed, held.
    fn hold_dependency(
        &self,
        request: v1::HoldDependencyRequest,
    ) -> Answer<'_, v1::HoldDependencyResponse> {
        Box::pin(async move {
            let ask = crate::deps_writes::DepsAsk::Hold {
                reference: request.reference.clone(),
                held: true,
            };
            match self.deps_write(&request, "deps hold", &ask).await? {
                (crate::deps_writes::DepsAnswer::Held(answer), etag) => {
                    Ok(v1::HoldDependencyResponse { etag, ..answer })
                }
                other => Err(misanswered("deps hold", &other)),
            }
        })
    }

    /// `ReleaseDependency`: `deps hold --undo`.
    fn release_dependency(
        &self,
        request: v1::ReleaseDependencyRequest,
    ) -> Answer<'_, v1::ReleaseDependencyResponse> {
        Box::pin(async move {
            let ask = crate::deps_writes::DepsAsk::Hold {
                reference: request.reference.clone(),
                held: false,
            };
            match self.deps_write(&request, "deps hold --undo", &ask).await? {
                (crate::deps_writes::DepsAnswer::Released(answer), etag) => {
                    Ok(v1::ReleaseDependencyResponse { etag, ..answer })
                }
                other => Err(misanswered("deps hold --undo", &other)),
            }
        })
    }

    /// `CheckDependencies`: the lock's entries against their remotes, where
    /// the caller stands.
    fn check_dependencies(
        &self,
        request: v1::CheckDependenciesRequest,
    ) -> Answer<'_, v1::CheckDependenciesResponse> {
        Box::pin(async move {
            let ask = crate::deps_writes::DepsAsk::Check {
                reference: Some(request.reference.clone())
                    .filter(|reference| !reference.is_empty()),
            };
            match self.deps_call(&request, &ask).await? {
                crate::deps_writes::DepsAnswer::Checked(answer) => Ok(answer),
                other => Err(unanswered("deps check", &other)),
            }
        })
    }

    /// `DiscoverRemotes`: the forge searched where the caller stands; the
    /// page size is `--limit`, 30 where none is given.
    fn discover_remotes(
        &self,
        request: v1::DiscoverRemotesRequest,
    ) -> Answer<'_, v1::DiscoverRemotesResponse> {
        Box::pin(async move {
            let ask = crate::deps_writes::DepsAsk::Discover {
                query: request.query.clone(),
                source: request.source.clone(),
                limit: u32::try_from(request.page_size)
                    .ok()
                    .filter(|limit| *limit > 0)
                    .unwrap_or(30),
                min_stars: request.min_star_count,
            };
            match self.deps_call(&request, &ask).await? {
                crate::deps_writes::DepsAnswer::Discovered(answer) => Ok(answer),
                other => Err(unanswered("remote discover", &other)),
            }
        })
    }

    /// `PushBundle`: the bundle published where the caller stands, or, under
    /// `validate_only`, only said where it would go.
    fn push_bundle(&self, request: v1::PushBundleRequest) -> Answer<'_, v1::PushBundleResponse> {
        Box::pin(async move {
            let ask = crate::deps_writes::DepsAsk::Push {
                bundle: library_api::names::bundle_under(
                    library_api::names::parent_of(&request.name),
                    &request.name,
                )
                .unwrap_or_else(|| request.name.clone()),
                remote: library_api::names::remote_text(&request.remote),
                message: request.commit_message.clone(),
                pr: request.pull_request,
                preview: request.validate_only,
            };
            match self.deps_call(&request, &ask).await? {
                crate::deps_writes::DepsAnswer::Pushed(answer) => Ok(answer),
                other => Err(unanswered("bundle push", &other)),
            }
        })
    }

    /// `UpgradeDependencies` (step 10c U4): as a pull; a preview without
    /// `--yes`.
    fn upgrade_dependencies(
        &self,
        request: v1::UpgradeDependenciesRequest,
    ) -> Answer<'_, v1::UpgradeDependenciesResponse> {
        Box::pin(async move {
            let ask = crate::deps_writes::DepsAsk::Upgrade {
                reference: (!request.reference.is_empty()).then(|| request.reference.clone()),
                apply: !request.validate_only,
            };
            match self.deps_write(&request, "deps upgrade", &ask).await? {
                (crate::deps_writes::DepsAnswer::Upgraded(answer), _) => Ok(answer),
                other => Err(misanswered("deps upgrade", &other)),
            }
        })
    }

    /// `DistillFragment` (step 10b, owner 2026-11-18): the model asked as a
    /// run the daemon hosts, its distilled form written once it ends.
    fn distill_fragment(
        &self,
        request: v1::DistillFragmentRequest,
    ) -> Answer<'_, v1::DistillFragmentResponse> {
        Box::pin(async move { self.distill_fragment(request).await })
    }

    /// `DistillCommand`, as `DistillFragment`.
    fn distill_command(
        &self,
        request: v1::DistillCommandRequest,
    ) -> Answer<'_, v1::DistillCommandResponse> {
        Box::pin(async move { self.distill_command(request).await })
    }
}

/// [`Api`]'s served library writes, from `library_api::served_writes!`:
/// each the daemon's `library_write` of its use case, answered by its
/// response.
///
/// `MoveBundle` is the one row served by hand ([`Api::move_bundle_served`]):
/// its destination may be a remote, which git publishes to where the caller
/// stands before the library takes the source away.
macro_rules! served_library_writes {
    () => {};
    (move_bundle (MoveBundle) $request:ident => $response:ident, $verb:literal; $($rest:tt)*) => {
        fn move_bundle(&self, request: v1::$request) -> Answer<'_, v1::$response> {
            Box::pin(async move { self.move_bundle_served(request).await })
        }
        served_library_writes!($($rest)*);
    };
    ($method:ident ($rpc:ident) $request:ident => $response:ident, $verb:literal; $($rest:tt)*) => {
        fn $method(&self, request: v1::$request) -> Answer<'_, v1::$response> {
            Box::pin(async move {
                let wrote = self
                    .library_write(&request, $verb, |library, flags, apply| {
                        library_api::served_writes::$method::plan(library, flags, &request, apply)
                    })
                    .await?;
                Ok(library_api::served_writes::$method::respond(&request, wrote))
            })
        }
        served_library_writes!($($rest)*);
    };
}
use served_library_writes;

/// [`Api`]'s served deps reads, from `library_api::deps_served!`: each
/// taken only while the daemon is open, observed first, then answered by
/// `library_api::deps::$method`.
macro_rules! served_deps_reads {
    ($($method:ident ($rpc:ident) $request:ident . $target:ident => $response:ident),* $(,)?) => {
        $(
            fn $method(
                &self,
                request: v1::$request,
            ) -> Answer<'_, daemon_ports::Read<v1::$response>> {
                Box::pin(async move {
                    self.open()?;
                    self.deps_read(&request, |deps, parent| {
                        library_api::deps::$method(deps, parent, &request)
                    })
                    .await
                })
            }
        )*
    };
}
use served_deps_reads;

/// [`Api`]'s served library reads, from `library_api::served!`: each taken
/// only while the daemon is open (`GetConfig` while it drains too),
/// observed first, then answered by
/// `library_api::reads::$method`.
macro_rules! served_library_reads {
    ($($method:ident ($rpc:ident) $request:ident . $target:ident => $response:ident),* $(,)?) => {
        $(
            fn $method(
                &self,
                request: v1::$request,
            ) -> Answer<'_, daemon_ports::Read<v1::$response>> {
                Box::pin(async move {
                    // `GetConfig` is served while the daemon drains (step
                    // 10a U2): a drain's own timeout is changed and read
                    // back while it runs (daemon_stop.feature), and the read
                    // starts no work.
                    if stringify!($rpc) != "GetConfig" {
                        self.open()?;
                    }
                    self.library_read(&request, |library, flags, parent| {
                        library_api::reads::$method(library, flags, parent, &request)
                    })
                    .await
                })
            }
        )*
    };
}
use served_library_reads;

/// The use cases of the daemon's API.
pub struct Api<E> {
    pub(crate) parts: Parts<E>,
    /// The projects' places a destroy reaches (`DeleteSession`,
    /// `SweepSessions`) and the daemon's one store, as it purges it: set by
    /// [`Api::destroying`], which the daemon calls in a `purge` build alone.
    #[cfg(feature = "purge")]
    pub(crate) destroyers: Option<(Arc<dyn crate::Places>, Arc<dyn crate::Purges>)>,
    /// The one-shots the daemon hosts (U4); none, `CreateRun` fails.
    pub(crate) one_shots: Option<Arc<daemon_application::OneShots>>,
    /// Where a child's hand-off is planned and kept; none, `CreateHandOff`
    /// fails.
    pub(crate) launch_plans: Option<Arc<dyn crate::LaunchPlans>>,
    /// Seals what a launch's inputs hold that may be a secret, to the
    /// daemon's own key.
    pub(crate) sealing: Option<Arc<dyn run_ports::Sealing>>,
    /// What moves a project's seal key to and from a file (ONE WRITER); none,
    /// the key RPCs fail.
    pub(crate) keys: Option<Arc<dyn crate::Keys>>,
    /// The station RPCs' use cases, where the daemon serves them.
    pub(crate) stations: Option<Arc<dyn crate::Stations>>,
    /// The interactive sessions the daemon prepares (U5); none, a TERMINAL
    /// `CreateRun` fails.
    pub(crate) terminals: Option<Arc<daemon_application::Terminals>>,
    /// Where a trust is read (step 8 U1); none, `GetTrust` and `ListTrusts`
    /// fail.
    pub(crate) trusting: Option<crate::Trusting>,
    /// Where an ask is recorded and read (step 8 U4); none, the approvals
    /// calls fail.
    pub(crate) approving: Option<crate::Approving>,
    /// Each session's timeline (`ctxloom top`'s log); none, a watch carries
    /// no log.
    pub(crate) timelines: Option<session_timeline::SessionTimelines>,
    /// Where a library read is answered from (step 10a U2); none, every
    /// library read fails.
    pub(crate) libraries: Option<Arc<dyn crate::Libraries>>,
    /// What a library read observes first (step 10a U2), and git as its
    /// caller runs it; none, a read observes nothing.
    pub(crate) observing: Option<(
        library_station::Observations<E>,
        Arc<dyn library_station::Observers>,
    )>,
    /// The test-support kill points of a library write (step 10b U3);
    /// none, a write is never killed.
    pub(crate) write_dies_at: Option<crate::library_writes::DiesAt>,
    /// A tree's regenerable cache (step 10b U9); none, `Clean` fails.
    pub(crate) caches: Option<Arc<dyn crate::Caches>>,
    /// This API, once it is shared ([`Api::shared`]): what a reaction to a
    /// run it hosts (a distill's write, step 10b) makes its write through,
    /// after the call that started the run has answered. Unset, a distill
    /// that asks a model fails.
    pub(crate) me: std::sync::OnceLock<std::sync::Weak<Api<E>>>,
    /// The engines a live session's re-assembled context is handed through
    /// (step 10c U13); none, `RedeliverContext` answers nothing.
    pub(crate) deliveries: Option<Arc<dyn crate::reactions::Deliveries>>,
    /// The setup use cases that write other tools' files (step 10c U10);
    /// none, `Materialize` and `UninstallManage` fail.
    pub(crate) foreign: Option<Arc<dyn crate::foreign::ForeignPlans>>,
    /// The deps use cases that write the remotes, the lock and the cache
    /// (step 10c U4); none, the remotes' writes, `PullDependencies` and
    /// `UpgradeDependencies` fail.
    pub(crate) deps: Option<Arc<dyn crate::deps_writes::DepsPlans>>,
    /// The setup use cases that read (step 10c U5); none, `RunDoctor`,
    /// `CheckManage` and `GetInitPrompt` fail.
    pub(crate) setup_reads: Option<Arc<dyn crate::setup_reads::SetupReads>>,
    /// The project's scratch worktrees (`ListWorktrees`); none, it fails.
    pub(crate) scratches: Option<Arc<dyn crate::Scratches>>,
    /// The `container` verbs' work, run as the daemon (owner, 2026-12-03);
    /// none, they fail.
    pub(crate) containers: Option<Arc<dyn crate::containers::ContainerWork>>,
    /// The sessions watched for the terminal wake, shared with the daemon's
    /// loop; none, `WatchSession` fails and no session is wakeable.
    pub(crate) watches: Option<Arc<daemon_application::WatchPace>>,
    /// Which frontends are alive, shared with the daemon's loop, which ends
    /// the run of one that went silent; none, `RenewLease` fails.
    pub(crate) liveness: Option<Arc<daemon_application::Liveness>>,
    /// What the tasks it detaches (a watch's closing write) are registered
    /// with, so the daemon's exit waits for them before it closes the store.
    pub(crate) holders: crate::Holders,
    /// The daemon's log, which says each older client it agreed to; none,
    /// nothing is said.
    pub(crate) log: Option<Arc<dyn DaemonLog>>,
}

impl<E: Edge + 'static> Api<E> {
    /// The API, saying in `log` (the daemon's) each older client it agrees to.
    #[must_use]
    pub fn logging(self, log: Arc<dyn DaemonLog>) -> Api<E> {
        Api {
            log: Some(log),
            ..self
        }
    }

    /// This API's daemon generation set to `generation` (a test's daemon restarted).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn in_generation(self, generation: &str) -> Api<E> {
        Api {
            observing: self.observing.map(|(observations, observers)| {
                (observations.in_generation(generation), observers)
            }),
            ..self
        }
    }

    pub fn new(parts: Parts<E>) -> Api<E> {
        Api {
            parts,
            #[cfg(feature = "purge")]
            destroyers: None,
            one_shots: None,
            launch_plans: None,
            sealing: None,
            keys: None,
            stations: None,
            terminals: None,
            trusting: None,
            approving: None,
            timelines: None,
            libraries: None,
            observing: None,
            write_dies_at: None,
            caches: None,
            watches: None,
            liveness: None,
            holders: crate::Holders::default(),
            log: None,
            me: std::sync::OnceLock::new(),
            deliveries: None,
            foreign: None,
            setup_reads: None,
            scratches: None,
            containers: None,
            deps: None,
        }
    }

    /// The API, the remotes' and the dependencies' writes planned by
    /// `plans` (step 10c U4).
    #[must_use]
    pub fn writing_deps(self, plans: Arc<dyn crate::deps_writes::DepsPlans>) -> Api<E> {
        Api {
            deps: Some(plans),
            ..self
        }
    }

    /// The API running the `container` verbs through `work`.
    #[must_use]
    pub fn running_containers(self, work: Arc<dyn crate::containers::ContainerWork>) -> Api<E> {
        Api {
            containers: Some(work),
            ..self
        }
    }

    /// The API answering the setup reads through `reads` (step 10c U5).
    #[must_use]
    pub fn reading_setup(self, reads: Arc<dyn crate::setup_reads::SetupReads>) -> Api<E> {
        Api {
            setup_reads: Some(reads),
            ..self
        }
    }

    /// The API, other tools' files planned by `plans` (step 10c U10).
    #[must_use]
    pub fn writing_foreign(self, plans: Arc<dyn crate::foreign::ForeignPlans>) -> Api<E> {
        Api {
            foreign: Some(plans),
            ..self
        }
    }

    /// The API destroying through `places` (each session's project) and
    /// `purges` (the one store): what `DeleteSession` and `SweepSessions`
    /// run over.
    #[cfg(feature = "purge")]
    #[must_use]
    pub fn destroying(
        self,
        places: Arc<dyn crate::Places>,
        purges: Arc<dyn crate::Purges>,
    ) -> Api<E> {
        Api {
            destroyers: Some((places, purges)),
            ..self
        }
    }

    /// The API, a live session's re-assembled context handed through
    /// `deliveries`' engines (step 10c U13).
    #[must_use]
    pub fn delivering(self, deliveries: Arc<dyn crate::reactions::Deliveries>) -> Api<E> {
        Api {
            deliveries: Some(deliveries),
            ..self
        }
    }

    /// The API, each library write telling `dies_at` the points it reaches
    /// (`intended`, `staged`, `trashed`, `renamed`, `done`; test-support's
    /// kill switch).
    #[must_use]
    pub fn dying_at_writes(self, dies_at: crate::library_writes::DiesAt) -> Api<E> {
        Api {
            write_dies_at: Some(dies_at),
            ..self
        }
    }

    /// The API, each library read observing its trees first through
    /// `observing` (step 10a U2), recorded through its own edge.
    #[must_use]
    pub fn observing(self, observing: Observing) -> Api<E> {
        let observations = library_station::Observations::new(
            Arc::clone(&self.parts.edge),
            observing.checkouts,
            observing.harps,
        )
        .sweeping(observing.operations)
        .purging(observing.clock);
        let observations = match observing.versioning {
            Some(versioning) => observations.versioning(versioning),
            None => observations,
        };
        Api {
            observing: Some((observations, observing.observers)),
            caches: Some(observing.caches),
            ..self
        }
    }

    /// A library read's observations (step 10a U2): the project's checkout
    /// at `root` (none: a read outside a project), then the home's
    /// library, as the notices they say, in any directory (the library is
    /// git-free, owner 2026-11-18); a scan or a record failing fails it.
    pub(crate) async fn observed(
        &self,
        project: Option<(ProjectName, &str)>,
    ) -> Result<Vec<v1::Notice>, ApiError> {
        let Some((observations, observers)) = &self.observing else {
            return Ok(Vec::new());
        };
        let said = observations
            .observe_read(observers.as_ref(), project)
            .await
            .map_err(|library_station::ReadError::Failed(failure)| {
                ApiError::diagnosed(failure.as_ref())
            })?;
        Ok(said
            .iter()
            .map(|notice| v1::Notice {
                code: coded_diagnostic::Diagnostic::code(notice).to_string(),
                args: run_control::client::flat_args(notice),
                text: notice.to_string(),
            })
            .collect())
    }

    /// The API, its watches' logs read from `timelines`.
    #[must_use]
    pub fn timelining(self, timelines: session_timeline::SessionTimelines) -> Api<E> {
        Api {
            timelines: Some(timelines),
            ..self
        }
    }

    /// The API, its asks recorded and read through `approving` (step 8 U4).
    #[must_use]
    pub fn approving(self, approving: crate::Approving) -> Api<E> {
        Api {
            approving: Some(approving),
            ..self
        }
    }

    /// The API, its trusts read through `trusting` (step 8 U1).
    #[must_use]
    pub fn trusting(self, trusting: crate::Trusting) -> Api<E> {
        Api {
            trusting: Some(trusting),
            ..self
        }
    }

    /// The API, its interactive sessions prepared by `terminals` (U5).
    #[must_use]
    pub fn preparing_terminals(self, terminals: Arc<daemon_application::Terminals>) -> Api<E> {
        Api {
            terminals: Some(terminals),
            ..self
        }
    }

    /// The API, its one-shots hosted by `one_shots` (U4), the same the
    /// daemon's launcher stops.
    #[must_use]
    /// This API, shared: as the edge serves it, and as what follows from
    /// a run it hosts (a distill's write) reaches it once its call is over.
    pub fn shared(self) -> Arc<Api<E>> {
        let api = Arc::new(self);
        let _ = api.me.set(Arc::downgrade(&api));
        api
    }

    pub fn hosting_one_shots(self, one_shots: Arc<daemon_application::OneShots>) -> Api<E> {
        Api {
            one_shots: Some(one_shots),
            ..self
        }
    }

    /// The API, its children's launches planned by `plans`, their inputs
    /// sealed by `sealing`.
    #[must_use]
    pub fn handing_off(
        self,
        plans: Arc<dyn crate::LaunchPlans>,
        sealing: Arc<dyn run_ports::Sealing>,
    ) -> Api<E> {
        Api {
            launch_plans: Some(plans),
            sealing: Some(sealing),
            ..self
        }
    }

    /// The API, its library reads answered through `libraries` (step 10a
    /// U2).
    #[must_use]
    pub fn reading(self, libraries: Arc<dyn crate::Libraries>) -> Api<E> {
        Api {
            libraries: Some(libraries),
            ..self
        }
    }

    /// `GetTranscript` (slice 3 step 5): a session's D27 lines, from the
    /// warm index, as its hooks have delivered them so far; one with none
    /// is refused `TranscriptEmpty`.
    pub async fn get_transcript(
        &self,
        request: v1::GetTranscriptRequest,
    ) -> Result<v1::Transcript, ApiError> {
        let session = request
            .name
            .strip_suffix(TRANSCRIPT)
            .unwrap_or(request.name.as_str());
        let name =
            SessionName::parse(session).map_err(|rejection| invalid(&request.name, &rejection))?;
        let index = self.parts.index.index();
        let record = index.find_by_id(&name.uid()).ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                name: session.to_string(),
            }))
        })?;
        let text = index.transcript(&record.id).ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::TranscriptEmpty {
                name: session.to_string(),
            }))
        })?;
        Ok(v1::Transcript {
            name: format!("{name}{TRANSCRIPT}"),
            entries: text,
        })
    }

    /// `AssembleContext` (slice 3 step 6): the context of the project
    /// `request.name` names, assembled at its REGISTERED root in the
    /// caller's environment.
    pub async fn assemble_context(
        &self,
        request: v1::AssembleContextRequest,
    ) -> Result<v1::AssembledContext, ApiError> {
        // A refresh (step 10c U13 rework): what was seen of the trees is
        // forgotten first, so the read's observation hashes every file.
        if request.refresh {
            if let Some((observations, observers)) = self.observing.as_ref() {
                observations.forget(observers.as_ref());
            }
        }
        // A library read (step 10a U2, E1): at the caller's directory, in
        // its environment, observed first; what it said rides in the
        // message (the MCP tool's answer is the message alone).
        let read = self
            .library_read(&request, |library, flags, parent| {
                library_api::reads::assemble_context(library, flags, parent, &request)
            })
            .await?;
        let mut assembled = read.answer;
        assembled.notices.extend(read.notices);
        Ok(assembled)
    }

    /// The root project `name` is registered at and its id, from the warm
    /// index once it is fresh; a project nobody registered is refused
    /// `ProjectNotFound`.
    pub(crate) async fn registered_project(
        &self,
        name: &ProjectName,
    ) -> Result<(String, String), ApiError> {
        let row = self.parts.index.index().project_named_by(name.harp());
        let row = row.filter(|row| !row.root.is_empty());
        row.map(|row| (row.root, row.project_id)).ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::ProjectNotFound {
                name: name.to_string(),
            }))
        })
    }

    /// `GetDaemon`: the daemon, what it hosts and its idle time. Never its
    /// bearer.
    pub async fn get_daemon(&self) -> Result<v1::Daemon, ApiError> {
        Ok(self.daemon())
    }

    fn daemon(&self) -> v1::Daemon {
        let about = &self.parts.about;
        let glance = self.parts.hosting.glance();
        v1::Daemon {
            name: DAEMON.to_string(),
            pid: about.pid,
            endpoint: glance.endpoint.clone(),
            start_time: Some(about.start_time.into()),
            version: about.version.clone(),
            runs: glance.hosted.clone(),
            clients: 0,
            idle_seconds: glance.idle_seconds,
            idle_limit_seconds: about.idle_limit_seconds,
            warnings: self.warnings_of(&glance),
            rounds: self.parts.hosting.rounds(),
            health: v1::daemon::Health::Unspecified as i32,
            frontends: glance.frontends.clone(),
            accepts: daemon_api_contract::accepts(),
            phase: glance.phase,
            readiness: glance.readiness.clone(),
            broker: self.parts.broker.as_ref().and_then(|links| links.link()),
        }
    }

    /// The daemon's standing warnings, as they stand now: its start-up
    /// incomplete (OD-52), then its hand-over (OD-54). `GetDaemon` answers
    /// them as `Daemon.warnings`, and the edge attaches them to every
    /// answer (OD-55, [`Calls::warnings`]).
    pub fn warnings(&self) -> Vec<v1::Notice> {
        self.warnings_of(&self.parts.hosting.glance())
    }

    /// [`Self::warnings`] over a glance already taken, so one answer reads
    /// the loop once and waits for no lock.
    fn warnings_of(&self, glance: &Glance) -> Vec<v1::Notice> {
        glance
            .start_up_failed
            .clone()
            .map(|why| crate::StartUpIncomplete { why }.notice())
            .into_iter()
            .chain(
                glance
                    .behind
                    .iter()
                    .cloned()
                    .map(|behind| crate::ProjectionBehind::from(behind).notice()),
            )
            .chain(self.handing_over(glance))
            .chain((!glance.busy.is_empty()).then(|| {
                crate::LocksBusy {
                    locks: glance.busy.join(", "),
                }
                .notice()
            }))
            .collect()
    }

    /// The drain's warning (OD-54), while it drains and hosts anything:
    /// what it hands over, and within how long a busy child.
    fn handing_over(&self, glance: &Glance) -> Option<v1::Notice> {
        if !glance.draining {
            return None;
        }
        let harps: Vec<String> = glance.hosted.iter().map(|run| run.harp.clone()).collect();
        if harps.is_empty() {
            return None;
        }
        Some(
            crate::HandingOver {
                daemon: self.parts.about.version.clone(),
                harps,
                seconds: glance.hand_over_seconds,
            }
            .notice(),
        )
    }

    /// Whether the daemon takes a new call: not once it was asked to drain
    /// (OD-54, or a SIGTERM), when every call but `GetDaemon`, `StopDaemon`,
    /// the project's names and the calls on work already started
    /// (`WatchRun`) is refused
    /// `DaemonDraining`, naming its stamp and what it still hosts.
    pub(crate) fn open(&self) -> Result<(), ApiError> {
        if !self.parts.hosting.draining() {
            return Ok(());
        }
        Err(ApiRefusal::of(&v1::DaemonDraining {
            version: self.parts.about.version.clone(),
            harps: self
                .parts
                .hosting
                .hosted()
                .into_iter()
                .map(|run| run.harp)
                .collect(),
        })
        .into())
    }

    /// Whether the daemon takes a call that would create files under its
    /// home (`CreateRun`, `CreateHandOff`: hand-offs and their marks, run
    /// locks, a child's or one-shot's session directory and checkout): as
    /// [`open`](Self::open), and not once its home is gone, when it is
    /// refused `DaemonHomeGone` before anything is planned or written (owner,
    /// 2026-11-17); the loop exits on its next round on the same look. A
    /// launch the loop makes itself (a `LaunchChild`'s) is looked at by the
    /// loop's own round first (`serve::why_it_exits`). The accepted
    /// residual: a call already past this look while the home is removed
    /// can still make a file there.
    pub(crate) fn creating(&self) -> Result<(), ApiError> {
        self.open()?;
        match self.parts.hosting.home_gone() {
            None => Ok(()),
            Some(home) => Err(ApiRefusal::of(&v1::DaemonHomeGone { home }).into()),
        }
    }

    /// `StopDaemon`: refused `DaemonHosting` while it hosts live runs,
    /// unless `even_if_live`, which ends them first (S12), or `drain`
    /// (OD-54), which hands them over to the next daemon within the asked
    /// `drain_timeout_seconds` (else the configured one), never refused for
    /// them. Answers the daemon as it was
    /// asked to stop.
    pub async fn stop_daemon(
        &self,
        request: v1::StopDaemonRequest,
    ) -> Result<v1::Daemon, ApiError> {
        if request.drain && !request.even_if_live {
            let within = request
                .drain_timeout_seconds
                .map(std::time::Duration::from_secs);
            self.parts.hosting.drain(within);
            return Ok(self.daemon());
        }
        let daemon = self.daemon();
        if !daemon.runs.is_empty() && !request.even_if_live {
            return Err(ApiRefusal::of(&v1::DaemonHosting {
                runs: daemon.runs.len() as u64,
                harps: daemon.runs.iter().map(|run| run.harp.clone()).collect(),
            })
            .into());
        }
        self.parts.hosting.stop(request.even_if_live);
        Ok(daemon)
    }

    /// `ResolveProject`: register-or-recheck (owner, 2026-11-12). The
    /// project the client resolved is named on first sight (the first free
    /// harp offered, S54), then registered with its root and VCS identity,
    /// or rechecked against the identity registered; the project it is.
    pub async fn resolve_project(
        &self,
        request: v1::ResolveProjectRequest,
    ) -> Result<v1::Project, ApiError> {
        if request.project_id.is_empty() {
            return Err(ApiRefusal::of(&v1::ProjectUnknown {
                cwd: request.caller_cwd().to_string(),
            })
            .into());
        }
        let expected = match request.name.is_empty() {
            true => String::new(),
            false => ProjectName::parse(&request.name)
                .map_err(|rejection| invalid(&request.name, &rejection))?
                .harp()
                .to_string(),
        };
        let id = self.uid_of(&request.project_id).await?;
        let id = id.as_str();
        let before = self.project(id).await?;
        if before.harp.is_empty() {
            self.name(id).await?;
        }
        let register = RegisterProject {
            project_id: id.to_string(),
            root: request.root,
            git_common_dir: request.git_common_dir,
            root_commit: request.root_commit,
            expected_harp: expected,
        };
        // Keyed by all it says and the identity it is judged against: the
        // same recheck against the same registration is a DUPLICATE, and
        // decides as it did (a harp never changes, and an identity changes
        // only once, when an empty one is adopted, after which the key is
        // another and the recheck strict).
        let key = format!(
            "register:{id}:{}:{}:{}:{}:{}:{}",
            !before.root.is_empty(),
            before.root_commit,
            register.root,
            register.git_common_dir,
            register.root_commit,
            register.expected_harp
        );
        self.send(keyed_book(project_cover(id), &register, &key))
            .await?;
        let state = self.project(id).await?;
        Ok(v1::Project {
            name: format!("projects/{}", state.harp),
            root: state.root,
            uid: id.to_string(),
            git_common_dir: state.git_common_dir,
            root_commit: state.root_commit,
        })
    }

    /// The uid whose stream is the project a client names `id` (its
    /// marker's id): `id` itself, unless `id` is a harp another project is
    /// named with AND that project's directories moved to it (owner rulings
    /// 2026-12-08 and 2026-12-09), when it is that project's. A harp held
    /// by a project not moved is no evidence: the id is a project of its
    /// own, as a new project whose id collides with an old harp is.
    async fn uid_of(&self, id: &str) -> Result<String, ApiError> {
        let Ok(name) = ProjectName::new(id) else {
            return Ok(id.to_string());
        };
        let cover = Cover {
            domain: PROJECT_NAMES_DOMAIN.to_string(),
            root: Some(name.root()),
            edition: None,
        };
        let pages = self
            .parts
            .edge
            .events(&cover, 0)
            .await
            .map_err(ApiError::failed)?;
        let mut holder = String::new();
        for page in pages {
            let Some(event_page::Body::Event(event)) = page.body else {
                continue;
            };
            if let Ok(ProjectNameEvent::ProjectNameClaimed(claimed)) =
                ProjectNameEvent::from_any(&event)
            {
                holder = claimed.project_id;
            }
        }
        // Unclaimed (no holder) or held by `id` itself, the read below
        // answers `id`: an empty stream is a project not moved.
        let held = self.project(&holder).await?;
        Ok(match held.id_moved && held.harp == id {
            true => holder,
            false => id.to_string(),
        })
    }

    /// Record that the project `uid`'s directories moved from its id to its
    /// harp `harp` (the daemon-start move's last step): a fact on the
    /// project's own stream, keyed `project-id-moved:<uid>:<harp>`, so a
    /// resend is a DUPLICATE. The project records it only for its own harp.
    pub async fn record_project_id_moved(&self, uid: &str, harp: &str) -> Result<(), ApiError> {
        let fact = projects::RecordProjectIdMoved {
            harp: harp.to_string(),
        };
        let key = format!("project-id-moved:{uid}:{harp}");
        self.send(sessions::fact_book(project_cover(uid), &fact, &key))
            .await
    }

    /// Name the project `id` with the first harp that no other project
    /// holds (its claim first, then the name): its own id first, so a
    /// project's session names and the id its marker, homes, locks,
    /// worktrees and task log are keyed by are one id; then the harps
    /// offered.
    async fn name(&self, id: &str) -> Result<(), ApiError> {
        let candidates = std::iter::once(id.to_string()).chain(self.parts.harps.fresh());
        for harp in candidates {
            let Ok(name) = ProjectName::new(&harp) else {
                continue;
            };
            let claim = ClaimProjectName {
                harp: harp.clone(),
                project_id: id.to_string(),
            };
            let cover = Cover {
                domain: PROJECT_NAMES_DOMAIN.to_string(),
                root: Some(name.root()),
                edition: None,
            };
            let claimed = keyed_book(cover, &claim, &format!("project-claim:{id}:{harp}"));
            match self.send(claimed).await {
                Ok(()) => {}
                Err(ApiError::Refused(_)) => continue,
                Err(failed) => return Err(failed),
            }
            let named = NameProject {
                project_id: id.to_string(),
                harp: harp.clone(),
            };
            let key = format!("project-name:{id}:{harp}");
            return self.send(keyed_book(project_cover(id), &named, &key)).await;
        }
        Err(ApiError::Failed {
            detail: format!("no harp offered was free for the project {id}"),
        })
    }

    /// Send `book` through the core: a refusal is the domain's, as it
    /// refused.
    async fn send(&self, book: angzarr_embedded::v1::CommandBook) -> Result<(), ApiError> {
        match self.parts.edge.handle(book).await {
            Ok(_) => Ok(()),
            Err(Failure::Rejected(rejected)) => Err(ApiRefusal::rejected(&rejected).into()),
            Err(other) => Err(ApiError::failed(other)),
        }
    }

    /// The project `id` as its own stream says it now.
    pub(crate) async fn project(&self, id: &str) -> Result<projects::ProjectState, ApiError> {
        let pages = self
            .parts
            .edge
            .events(&project_cover(id), 0)
            .await
            .map_err(ApiError::failed)?;
        let mut state = projects::ProjectState::default();
        for page in pages {
            let Some(event_page::Body::Event(event)) = page.body else {
                continue;
            };
            projects::fold_project(
                &mut state,
                ProjectEvent::from_any(&event).map_err(ApiError::failed)?,
            );
        }
        Ok(state)
    }

    /// `GetProject`: a project by its resource name, from the warm index.
    pub async fn get_project(
        &self,
        request: v1::GetProjectRequest,
    ) -> Result<v1::Project, ApiError> {
        let name = ProjectName::parse(&request.name)
            .map_err(|rejection| invalid(&request.name, &rejection))?;
        // Read fresh, as every read is: a daemon just started answers what
        // was registered before it (a session's MCP call retried on it).
        let row = self.parts.index.index().project_named_by(name.harp());
        let row = row.ok_or_else(|| {
            ApiError::from(ApiRefusal::of(&v1::ProjectNotFound {
                name: request.name.clone(),
            }))
        })?;
        Ok(v1::Project {
            name: name.to_string(),
            root: row.root,
            uid: row.project_id,
            git_common_dir: row.git_common_dir,
            root_commit: row.root_commit,
        })
    }

    /// `GetSession`: a session by its resource name, from the warm index,
    /// its state its lock's.
    pub async fn get_session(
        &self,
        request: v1::GetSessionRequest,
    ) -> Result<v1::Session, ApiError> {
        let name = SessionName::parse(&request.name)
            .map_err(|rejection| invalid(&request.name, &rejection))?;
        // One projection's lock at a time (held-projection's `Lock`): the
        // index, then the pending messages, then the index again for the
        // senders' names, then the board, each copied out and let go.
        let (record, shaped) = {
            let index = self.parts.index.index();
            let record = index.find_by_id(&name.uid()).ok_or_else(|| {
                ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                    name: request.name.clone(),
                }))
            })?;
            let shaped = self.shape(&index, &record);
            (record, shaped)
        };
        let mut session = self.settle(shaped).0;
        // When the session's stream last changed as the index folded it (the
        // index's lock let go first: it is the fold's own).
        session.state_change_time = self.parts.index.last_recorded(&record.id).map(Into::into);
        if let Some(titling) = self.titling_off() {
            titling.mark([&mut session]);
        }
        let owed = self.parts.pending.pending().pending(&record.id);
        {
            let index = self.parts.index.index();
            session.pending = owed
                .into_iter()
                .map(|message| v1::PendingMessage {
                    message_id: message.message_id,
                    delivery: sessions::delivery_word(message.delivery).to_string(),
                    text: message.text,
                    sender: message
                        .sender
                        .map(|sender| index.name_of_ref(&sender))
                        .unwrap_or_default(),
                    in_reply_to: message.in_reply_to,
                })
                .collect();
        }
        // What its latest run was given and how it failed (step 9).
        {
            let board = self.parts.board.board();
            let latest = (1..=record.incarnation)
                .rev()
                .find_map(|incarnation| board.run(&record.id, incarnation));
            if let Some(run) = latest {
                session.grant = crate::shown::grant_of(run);
                session.last_failure =
                    crate::shown::failure_of(&record.harp, record.owner.is_some(), run);
                session.last_interruption =
                    crate::shown::interruption_of(run, request.detail, |id| {
                        board.session(id).map(|held| held.harp.clone())
                    });
            }
            // The terminal wake: whether its MCP server watches it (a watch
            // recorded open on its session), and its wake.
            session.wakeable = board.session(&record.id).is_some_and(sessions::wakeable);
            session.wake = crate::watch::wake_of(board.session(&record.id)).to_string();
        }
        Ok(session)
    }

    /// What the index says of the session `record`, taken under the index's
    /// lock: the resource without its state, and what a search matches.
    /// The state is its lock file, read from disk: [`Self::settle`] reads it
    /// once the lock is let go, so no commit's fold waits on a probe.
    fn shape(&self, index: &SessionIndex, record: &SessionRecord) -> Shaped {
        let session = index.resource(record);
        let title = match record.title.is_empty() {
            false => Some(record.title.clone()),
            true => index.first_prompt(&record.id),
        };
        Shaped {
            session,
            record: record.clone(),
            title,
            captured: index.captured(&record.id),
        }
    }

    /// `shaped` with its state read: the session as its resource, and as the
    /// view a search matches.
    fn settle(&self, shaped: Shaped) -> (v1::Session, View) {
        let Shaped {
            mut session,
            record,
            title,
            captured,
        } = shaped;
        let state = probe_state(self.parts.states.as_ref(), &record, &mut session);
        let view = View {
            record,
            state,
            title,
            captured,
            pending: Vec::new(),
        };
        (session, view)
    }

    /// Every session under `parent` (`projects/-`: every project's), as
    /// resources and views, most recently started first.
    pub(crate) async fn under(&self, parent: &str) -> Result<Vec<(v1::Session, View)>, ApiError> {
        let project = match parent == EVERY_PROJECT {
            true => None,
            false => Some(
                ProjectName::parse(parent)
                    .map_err(|rejection| invalid(parent, &rejection))?
                    .harp()
                    .to_string(),
            ),
        };
        let shaped: Vec<Shaped> = {
            let index = self.parts.index.index();
            index
                .records()
                .into_iter()
                .filter(|record| match &project {
                    None => true,
                    Some(harp) => index.project_harp(&record.project_id) == Some(harp.as_str()),
                })
                .map(|record| self.shape(&index, &record))
                .collect()
        };
        let mut found: Vec<(v1::Session, View)> = shaped
            .into_iter()
            .map(|shaped| self.settle(shaped))
            .collect();
        // When each session's stream last changed as the index folded it.
        for (session, _) in &mut found {
            session.state_change_time =
                self.parts.index.last_recorded(&session.uid).map(Into::into);
        }
        if let Some(titling) = self.titling_off() {
            titling.mark(found.iter_mut().map(|(session, _)| session));
        }
        Ok(found)
    }

    /// `ListSessions`: a project's sessions (or every project's), in a
    /// state (unspecified: any), only those with a transcript if asked.
    pub async fn list_sessions(
        &self,
        request: v1::ListSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, ApiError> {
        let sessions = self
            .under(&request.parent)
            .await?
            .into_iter()
            .filter(|(session, _)| shown_in_state(session, request.state, request.ended))
            .filter(|(_, view)| !request.has_transcript || view.captured.is_some())
            .filter(|(session, _)| request.oneshots || !session.internal)
            .map(|(mut session, view)| {
                if request.transcripts {
                    session.transcript_captured = view.captured.is_some();
                    session.transcript_bytes = view.captured.as_ref().map_or(0, |c| c.bytes);
                }
                session
            })
            .collect();
        Ok(v1::ListSessionsResponse {
            sessions,
            next_page_token: String::new(),
        })
    }

    /// `SearchSessions`: the sessions under `parent` whose harp or title
    /// holds every word, case-insensitively (the listing's search).
    pub async fn search_sessions(
        &self,
        request: v1::SearchSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, ApiError> {
        let sessions = self
            .under(&request.parent)
            .await?
            .into_iter()
            .filter(|(session, _)| shown_in_state(session, request.state, request.ended))
            .filter(|(session, _)| request.oneshots || !session.internal)
            .filter(|(_, view)| view.matches(&request.words))
            .map(|(session, _)| session)
            .collect();
        Ok(v1::ListSessionsResponse {
            sessions,
            next_page_token: String::new(),
        })
    }
}

/// What the index says of a session, before its state is read ([`Api::shape`]).
struct Shaped {
    session: v1::Session,
    record: SessionRecord,
    title: Option<String>,
    captured: Option<Captured>,
}

/// `session`'s state, which is its lock's (the index knows none), set on it,
/// and returned; a live session's end is blank: a resumed one keeps its last
/// run's stamp, which is no end of the run in progress. Reads the lock file:
/// never call it with a read model's lock held.
pub(crate) fn probe_state(
    states: &dyn SessionStates,
    record: &SessionRecord,
    session: &mut v1::Session,
) -> State {
    let state = states.state(&record.project_id, &record.harp);
    session.state = state_of(state) as i32;
    if state == State::Live {
        session.end_time = None;
    }
    state
}

/// A project's own stream, rooted on its id (S54).
fn project_cover(project_id: &str) -> Cover {
    Cover {
        domain: PROJECTS_DOMAIN.to_string(),
        root: Some(project_id_root(project_id)),
        edition: None,
    }
}

/// `name`, refused as no resource name: the reason the grammar gave.
pub(crate) fn invalid(name: &str, rejection: &SessionRejection) -> ApiError {
    let reason = match rejection {
        SessionRejection::NameMalformed { reason, .. } => reason.clone(),
        _ => "shape".to_string(),
    };
    ApiRefusal::of(&v1::NameInvalid {
        name: name.to_string(),
        reason,
    })
    .into()
}

/// A lock's state, as the API says it.
fn state_of(state: State) -> v1::session::State {
    match state {
        State::Live => v1::session::State::Live,
        State::Ended => v1::session::State::Ended,
        State::Unknown => v1::session::State::Unknown,
    }
}

/// Whether `session` is in `state` (unspecified: any).
fn in_state(session: &v1::Session, state: i32) -> bool {
    state == v1::session::State::Unspecified as i32 || session.state == state
}

/// Whether a listing or a search shows `session`: it is in `state`
/// (unspecified: any), and an ended one is shown only when `ended` asks for
/// it or `state` names it.
fn shown_in_state(session: &v1::Session, state: i32, ended: bool) -> bool {
    let hidden = session.state == v1::session::State::Ended as i32
        && !ended
        && state != v1::session::State::Ended as i32;
    in_state(session, state) && !hidden
}

#[cfg(test)]
#[path = "server.test.rs"]
pub(crate) mod tests;
