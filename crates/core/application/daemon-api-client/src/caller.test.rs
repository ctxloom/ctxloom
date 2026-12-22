//! A session as the daemon's client (slice 3): its project from its name
//! (OD-2), its reads, and its writes through the coordinator, keyed by one
//! id per call, so the retry on a new daemon is the same command (S8).

use std::sync::{Arc, Mutex};

use daemon_ports::{Called, CommandBook, DaemonApi, Daemons, Projection, Synced, Unreached};
use daemon_proto::v1;
use daemon_proto::Carries as _;
use prost::Message;
use sessions_proto::v1 as wire;

use super::{delivery_of, reason_of, Caller};
use crate::KeyWrites as _;
use crate::StationCalls as _;
use crate::{ApiRejection, CallError, Rejection};
use sessions::Delivery;

const ME: &str = "projects/calm-quiet-heron/sessions/amber-quiet-heron";
const CHILD: &str = "projects/calm-quiet-heron/sessions/brisk-copper-moth";

/// What one test's daemons saw.
/// A watch's events, said in order and then ended.
struct Scripted(std::collections::VecDeque<v1::TopEvent>);

impl daemon_ports::TopEvents for Scripted {
    fn next(&mut self) -> daemon_ports::NextTopEvent<'_> {
        let next = self.0.pop_front().map(Ok);
        Box::pin(async move { next })
    }
}

/// The watch's snapshot with the sessions `names` live: their runners started.
fn live_top(names: &[&str]) -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::Snapshot(v1::TopSnapshot {
            sessions: names
                .iter()
                .map(|name| v1::Session {
                    name: name.to_string(),
                    state: v1::session::State::Live as i32,
                    ..v1::Session::default()
                })
                .collect(),
            approvals: Vec::new(),
        })),
    }
}

/// The owner's log entry that the launch of `child` failed with `code` and
/// its args.
fn launch_failed_top(child: &str, code: &str, args: &[(&str, &str)]) -> v1::TopEvent {
    v1::TopEvent {
        event: Some(v1::top_event::Event::Log(v1::TopLog {
            session: ME.to_string(),
            entry: Some(v1::LogEntry {
                entry: Some(v1::log_entry::Entry::Lifecycle(v1::LogLifecycle {
                    kind: v1::log_lifecycle::Kind::LaunchFailed as i32,
                    cause: code.to_string(),
                    child: child.to_string(),
                    notice: Some(v1::Notice {
                        code: code.to_string(),
                        args: args
                            .iter()
                            .map(|(name, value)| v1::NeedArg {
                                name: name.to_string(),
                                value: value.to_string(),
                            })
                            .collect(),
                        text: String::new(),
                    }),
                    ..v1::LogLifecycle::default()
                })),
                ..v1::LogEntry::default()
            }),
            ..v1::TopLog::default()
        })),
    }
}

/// What the tests' caller's requests carry of it: its client, whose version
/// the daemon admits.
fn context() -> v1::Caller {
    v1::Caller {
        env: Some(v1::EnvVars::default()),
        client: Some(v1::Client {
            kind: v1::client::Kind::Mcp as i32,
            program: "ctxloom".to_string(),
            program_dir: "/opt/ctxloom".to_string(),
            version: "v1.2.3-abc".to_string(),
        }),
        ..v1::Caller::default()
    }
}

#[derive(Default)]
struct Seen {
    /// Whether every write the daemon answers was already recorded (a
    /// duplicate: applied false).
    duplicate: bool,
    /// The kinds of write (`ClearChild`, ...) the daemon answers as already
    /// recorded, whatever else it applies.
    duplicate_writes: Vec<&'static str>,
    /// Whether a sent message is answered as already recorded.
    duplicate_send: bool,
    /// Whether every write is applied and then not answered in time.
    unanswered: bool,
    /// How many of the next sent messages are applied and then not answered in time.
    unanswered_sends: usize,
    /// Each call, `<daemon>:<what>`.
    asked: Vec<String>,
    /// Each write's book.
    books: Vec<CommandBook>,
    /// Each write's projectors.
    projectors: Vec<Vec<String>>,
    /// The agents every project declares.
    agents: Vec<String>,
    /// Whether the daemon keys each write like the domain does: a command
    /// id it has recorded is answered as a duplicate (applied false).
    dedupe_by_key: bool,
    /// The command ids recorded so far, for `dedupe_by_key`.
    recorded: std::collections::BTreeSet<Vec<u8>>,
    /// While set, the first write waits on it before it is applied: an
    /// interleaving the test forces, never a race it waits for.
    park_first_write: Option<Arc<tokio::sync::Notify>>,
    /// The writes answered or parked so far.
    writes: usize,
    /// What every `WatchTop` the daemon serves says, in order, and then ends;
    /// none: the child `CHILD` is live.
    top: Option<Vec<v1::TopEvent>>,
}

/// A daemon numbered `n`; `dying` ones cannot be reached for a write, after
/// they applied it; `projecting` ones answer the session-index projection.
#[derive(Clone)]
struct Fake {
    n: usize,
    seen: Arc<Mutex<Seen>>,
    dying: Arc<Mutex<Vec<usize>>>,
    projecting: bool,
    /// Whether every write is refused.
    refusing: Arc<Mutex<bool>>,
    closed: Arc<Mutex<bool>>,
}

impl Fake {
    fn ask(&self, what: &str) {
        self.seen
            .lock()
            .unwrap()
            .asked
            .push(format!("{}:{what}", self.n));
    }
}

impl DaemonApi for Fake {
    async fn get_daemon(&self, _: v1::GetDaemonRequest) -> Result<v1::Daemon, Called> {
        unreachable!()
    }

    async fn stop_daemon(&self, _: v1::StopDaemonRequest) -> Result<v1::Daemon, Called> {
        unreachable!("a session's call never stops a daemon (OD-3)")
    }

    // Only a launch into another project resolves one (step 8 Q1): the
    // directory's, `bold-api-pine`.
    async fn resolve_project(&self, r: v1::ResolveProjectRequest) -> Result<v1::Project, Called> {
        self.ask(&format!("resolve {}", r.caller_cwd()));
        Ok(v1::Project {
            name: "projects/bold-api-pine".to_string(),
            uid: r.project_id,
            root: r.root,
            ..v1::Project::default()
        })
    }

    async fn get_trust(&self, r: v1::GetTrustRequest) -> Result<v1::Trust, Called> {
        self.ask(&format!("trust {}", r.name));
        Ok(v1::Trust {
            name: r.name,
            trusted: true,
            ..v1::Trust::default()
        })
    }

    async fn list_agents(
        &self,
        r: v1::ListAgentsRequest,
    ) -> Result<daemon_ports::Read<v1::ListAgentsResponse>, Called> {
        self.ask(&format!("agents {}", r.parent));
        let agents = self.seen.lock().unwrap().agents.clone();
        Ok(daemon_ports::Read {
            answer: v1::ListAgentsResponse {
                agents: agents
                    .iter()
                    .map(|agent| v1::Agent {
                        name: format!("{}/agents/{agent}", r.parent),
                        ..Default::default()
                    })
                    .collect(),
                ..v1::ListAgentsResponse::default()
            },
            notices: Vec::new(),
        })
    }

    async fn update_agent(
        &self,
        r: v1::UpdateAgentRequest,
    ) -> Result<v1::UpdateAgentResponse, Called> {
        let agent = r.agent.clone().unwrap_or_default();
        let mask = r.update_mask.clone().unwrap_or_default().paths.join(",");
        self.ask(&format!(
            "update-agent {} {mask} {:?} home={} validate={}",
            agent.name, agent.description, r.home, r.validate_only
        ));
        Ok(v1::UpdateAgentResponse {
            agent: Some(agent),
            ..v1::UpdateAgentResponse::default()
        })
    }

    async fn get_project(&self, r: v1::GetProjectRequest) -> Result<v1::Project, Called> {
        self.ask(&format!("project {}", r.name));
        Ok(v1::Project {
            name: r.name,
            uid: "calm-otter".to_string(),
            ..v1::Project::default()
        })
    }

    async fn get_session(&self, r: v1::GetSessionRequest) -> Result<v1::Session, Called> {
        self.ask(&format!("session {}", r.name));
        // A `lone-` harp is a primary (no owner); a `lone-awake-` one is
        // watched by its ctxloom MCP server (the terminal wake).
        let primary = r.name.contains("/sessions/lone-");
        let wakeable = r.name.contains("/sessions/lone-awake-");
        // A cascade's family (step 10c U11, D16): `tall-oak-crow` holds an
        // open child and a `shut-` (closed) one; its open child holds one
        // more, and names its owner back.
        let at = |harp: &str| format!("projects/calm-quiet-heron/sessions/{harp}");
        let children = match r.name.rsplit('/').next().unwrap_or_default() {
            "tall-oak-crow" => vec![at("olive-quiet-finch"), at("shut-tawny-wren")],
            "olive-quiet-finch" => vec![at("deep-grey-mole"), at("tall-oak-crow")],
            _ => Vec::new(),
        };
        let shut = r.name.contains("/sessions/shut-");
        // A `lone-over-` primary's run has ended (a one-shot's).
        let state = if r.name.contains("/sessions/lone-over-") {
            v1::session::State::Ended
        } else {
            v1::session::State::Live
        } as i32;
        Ok(v1::Session {
            children,
            owner: if primary {
                String::new()
            } else {
                ME.to_string()
            },
            wakeable,
            state,
            name: r.name,
            engine: "claude-code".to_string(),
            summary: "read".to_string(),
            closed: shut || *self.closed.lock().unwrap(),
            incarnation: 2,
            ..v1::Session::default()
        })
    }

    async fn list_sessions(
        &self,
        r: v1::ListSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        self.ask(&format!("list {} {}", r.parent, r.ended));
        Ok(v1::ListSessionsResponse::default())
    }

    async fn search_sessions(
        &self,
        _: v1::SearchSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        unreachable!()
    }

    async fn delete_session(
        &self,
        r: v1::DeleteSessionRequest,
    ) -> Result<v1::DeleteSessionResponse, Called> {
        assert_eq!(
            r.caller_client(),
            context().client.as_ref(),
            "the caller's working context is sent"
        );
        self.ask(&format!(
            "delete {} {} {} {} {}",
            r.name,
            r.request_id,
            r.validate_only,
            r.etag,
            r.answers.len()
        ));
        Ok(v1::DeleteSessionResponse::default())
    }

    async fn create_fragment(
        &self,
        r: v1::CreateFragmentRequest,
    ) -> Result<v1::CreateFragmentResponse, Called> {
        assert_eq!(
            r.caller_client(),
            context().client.as_ref(),
            "the caller's working context is sent"
        );
        self.ask(&format!(
            "fragment {} {} {} {}",
            r.parent, r.fragment_id, r.request_id, r.validate_only
        ));
        Ok(v1::CreateFragmentResponse::default())
    }

    async fn get_transcript(&self, r: v1::GetTranscriptRequest) -> Result<v1::Transcript, Called> {
        self.ask(&format!("transcript {}", r.name));
        Ok(v1::Transcript {
            name: r.name,
            ..v1::Transcript::default()
        })
    }

    async fn assemble_context(
        &self,
        r: v1::AssembleContextRequest,
    ) -> Result<v1::AssembledContext, Called> {
        self.ask(&format!(
            "assemble {} {} {}",
            r.name,
            r.fragments.join(","),
            r.tags.join(",")
        ));
        assert_eq!(
            r.caller_client(),
            context().client.as_ref(),
            "the caller's working context is sent"
        );
        Ok(v1::AssembledContext {
            context: "CTX".to_string(),
            ..v1::AssembledContext::default()
        })
    }

    async fn wait_approval(
        &self,
        r: v1::WaitApprovalRequest,
        until: daemon_ports::Until,
    ) -> Result<v1::Approval, Called> {
        self.ask(&format!("wait {} until {}", r.name, until.seconds));
        if self.dying.lock().unwrap().contains(&self.n) {
            return Err(Called::Unreachable {
                detail: "killed while it waited".to_string(),
            });
        }
        Ok(v1::Approval {
            name: r.name,
            state: "expired".to_string(),
            ..v1::Approval::default()
        })
    }

    async fn export_seal_key(
        &self,
        r: v1::ExportSealKeyRequest,
    ) -> Result<v1::ExportSealKeyResponse, Called> {
        assert!(
            r.caller.is_some(),
            "a request made for the user carries the caller"
        );
        self.ask(&format!(
            "export-key {} {} {}",
            r.project, r.path, r.request_id
        ));
        Ok(v1::ExportSealKeyResponse {
            key_id: "k-1".to_string(),
        })
    }

    async fn import_seal_key(
        &self,
        r: v1::ImportSealKeyRequest,
    ) -> Result<v1::ImportSealKeyResponse, Called> {
        assert!(
            r.caller.is_some(),
            "a request made for the user carries the caller"
        );
        self.ask(&format!(
            "import-key {} {} {}",
            r.project, r.path, r.request_id
        ));
        Ok(v1::ImportSealKeyResponse {
            key_id: "k-1".to_string(),
            installed: true,
        })
    }

    async fn get_site_status(
        &self,
        r: v1::GetSiteStatusRequest,
    ) -> Result<v1::GetSiteStatusResponse, Called> {
        self.ask(&format!("site-status [{}]", r.site));
        Ok(v1::GetSiteStatusResponse {
            site: r.site,
            attached_at: Some(Default::default()),
        })
    }

    async fn deliver_hook_context(
        &self,
        r: v1::DeliverHookContextRequest,
    ) -> Result<v1::HookContext, Called> {
        let caller = r.caller.unwrap_or_default();
        self.ask(&format!(
            "hook-context {} {} {} {} {}",
            r.name,
            caller.cwd,
            caller.client.map(|c| c.program).unwrap_or_default(),
            r.budget,
            r.prompt
        ));
        Ok(v1::HookContext {
            context: "owed".to_string(),
            ..v1::HookContext::default()
        })
    }

    async fn send_message(
        &self,
        r: v1::SendMessageRequest,
    ) -> Result<v1::SendMessageResponse, Called> {
        assert_eq!(
            r.caller_client(),
            context().client.as_ref(),
            "the caller's working context is sent"
        );
        self.ask(&format!(
            "send {} {} [{}] {} [{}] {}",
            r.name, r.delivery, r.requester, r.request_id, r.in_reply_to, r.text
        ));
        let harp = r.name.rsplit('/').next().unwrap_or_default().to_string();
        let typed = |refusal: prost_types::Any| Called::Refused { code: 9, refusal };
        if *self.closed.lock().unwrap() {
            return Err(typed(
                prost_types::Any::from_msg(&wire::SessionIsClosed { harp }).unwrap(),
            ));
        }
        if r.delivery == "wake"
            && r.name.contains("/sessions/lone-")
            && !r.name.contains("/sessions/lone-awake-")
        {
            return Err(typed(
                prost_types::Any::from_msg(&wire::SessionNotWakeable { harp }).unwrap(),
            ));
        }
        if r.text == "not mine" {
            let me = sessions::SessionName::parse(ME).unwrap();
            return Err(typed(
                prost_types::Any::from_msg(&wire::NotOwner {
                    requester: me.uid(),
                })
                .unwrap(),
            ));
        }
        if self.dying.lock().unwrap().contains(&self.n) {
            return Err(Called::Unreachable {
                detail: "killed after the apply".to_string(),
            });
        }
        {
            let mut seen = self.seen.lock().unwrap();
            if seen.unanswered_sends > 0 {
                seen.unanswered_sends -= 1;
                return Err(Called::Unanswered {
                    detail: "no answer within the deadline".to_string(),
                });
            }
        }
        Ok(v1::SendMessageResponse {
            message_id: r.request_id,
            applied: Some(!self.seen.lock().unwrap().duplicate_send),
            // The daemon's engines here have no urgent: it answers a steer.
            delivered: Some(match r.delivery.as_str() {
                "urgent" => "steer".to_string(),
                other => other.to_string(),
            }),
        })
    }

    async fn close_session(
        &self,
        r: v1::CloseSessionRequest,
    ) -> Result<v1::CloseSessionResponse, Called> {
        assert_eq!(
            r.caller_client(),
            context().client.as_ref(),
            "the caller's working context is sent"
        );
        self.ask(&format!("close {} [{}]", r.name, r.requester));
        if self.dying.lock().unwrap().contains(&self.n) {
            return Err(Called::Unreachable {
                detail: "killed after the apply".to_string(),
            });
        }
        if self.seen.lock().unwrap().unanswered {
            return Err(Called::Unanswered {
                detail: "no answer within the deadline".to_string(),
            });
        }
        let closed = *self.closed.lock().unwrap();
        Ok(v1::CloseSessionResponse {
            session: Some(v1::Session {
                name: r.name,
                summary: "closed".to_string(),
                closed: true,
                ..v1::Session::default()
            }),
            applied: Some(!closed),
        })
    }

    async fn stop_session(
        &self,
        r: v1::StopSessionRequest,
    ) -> Result<v1::StopSessionResponse, Called> {
        assert_eq!(
            r.caller_client(),
            context().client.as_ref(),
            "the caller's working context is sent"
        );
        self.ask(&format!("stop {}", r.name));
        let harp = r.name.rsplit('/').next().unwrap_or_default().to_string();
        let typed = |refusal: prost_types::Any| Called::Refused { code: 9, refusal };
        if harp.starts_with("lone-over-") {
            return Err(typed(
                prost_types::Any::from_msg(&v1::SessionRunIsEnded { harp }).unwrap(),
            ));
        }
        if harp.starts_with("lone-") {
            return Err(typed(
                prost_types::Any::from_msg(&v1::PrimaryIsNotHosted { harp }).unwrap(),
            ));
        }
        Ok(v1::StopSessionResponse {
            session: Some(v1::Session {
                name: r.name,
                summary: "stopped".to_string(),
                ..v1::Session::default()
            }),
            applied: Some(true),
        })
    }

    async fn watch_top(
        &self,
        request: v1::WatchTopRequest,
    ) -> Result<Box<dyn daemon_ports::TopEvents>, Called> {
        self.ask(&format!("watch {}", request.session));
        let said = self.seen.lock().unwrap().top.clone().unwrap_or_else(|| {
            // Every child a test launches is live: in its owner's project,
            // or in the one a launch names.
            vec![live_top(&[
                CHILD,
                "projects/bold-api-pine/sessions/brisk-copper-moth",
            ])]
        });
        Ok(Box::new(Scripted(said.into())))
    }

    // A write no projection is awaited for (a run's RequestStop): applied.
    async fn handle(&self, book: CommandBook) -> Result<bool, Called> {
        self.ask("handle");
        self.seen.lock().unwrap().books.push(book);
        Ok(true)
    }

    async fn handle_sync(
        &self,
        book: CommandBook,
        projectors: Vec<String>,
    ) -> Result<Synced, Called> {
        let parked = {
            let mut seen = self.seen.lock().unwrap();
            seen.writes += 1;
            seen.park_first_write.clone().filter(|_| seen.writes == 1)
        };
        if let Some(gate) = parked {
            gate.notified().await;
        }
        self.ask("write");
        if *self.refusing.lock().unwrap() {
            return Err(Called::Refused {
                code: 9,
                refusal: prost_types::Any::from_msg(&wire::DelegationLimit { limit: 4, open: 4 })
                    .unwrap(),
            });
        }
        let target = book
            .cover
            .as_ref()
            .and_then(|c| c.root.clone())
            .expect("a cover's root");
        let kind = book
            .page
            .as_ref()
            .and_then(|page| page.payload.clone())
            .map(|payload| payload.type_url.rsplit('.').next().unwrap().to_string())
            .unwrap_or_default();
        let key = book
            .page
            .as_ref()
            .and_then(|page| page.command_id.clone())
            .map(|id| id.value.to_vec())
            .unwrap_or_default();
        {
            let mut seen = self.seen.lock().unwrap();
            seen.books.push(book);
            seen.projectors.push(projectors);
        }
        if self.dying.lock().unwrap().contains(&self.n) {
            return Err(Called::Unreachable {
                detail: "killed after the apply".to_string(),
            });
        }
        if self.seen.lock().unwrap().unanswered {
            return Err(Called::Unanswered {
                detail: "no answer within the deadline".to_string(),
            });
        }
        let projections = match self.projecting {
            true => vec![Projection {
                projector: "session-index".to_string(),
                projection: Some(
                    angzarr_embedded::Any::from_msg(&v1::Session {
                        name: CHILD.to_string(),
                        uid: uuid::Uuid::from_slice(&target.value)
                            .unwrap()
                            .hyphenated()
                            .to_string(),
                        summary: "projected".to_string(),
                        ..v1::Session::default()
                    })
                    .unwrap(),
                ),
                ..Projection::default()
            }],
            false => Vec::new(),
        };
        let applied = {
            let mut seen = self.seen.lock().unwrap();
            let new_key = !seen.dedupe_by_key || seen.recorded.insert(key);
            new_key && !seen.duplicate && !seen.duplicate_writes.contains(&kind.as_str())
        };
        Ok(Synced {
            applied,
            projections,
        })
    }
}

/// The daemons a caller reaches, in turn: the first, then (reached again)
/// the next.
struct Reached {
    next: Mutex<usize>,
    seen: Arc<Mutex<Seen>>,
    dying: Arc<Mutex<Vec<usize>>>,
    projecting: bool,
    refusing: Arc<Mutex<bool>>,
    closed: Arc<Mutex<bool>>,
}

impl Daemons for Reached {
    type Api = Fake;

    async fn serving(&self) -> Result<Option<Fake>, Unreached> {
        self.reach().await.map(Some)
    }

    async fn reach(&self) -> Result<Fake, Unreached> {
        let mut next = self.next.lock().unwrap();
        *next += 1;
        Ok(Fake {
            n: *next,
            seen: Arc::clone(&self.seen),
            dying: Arc::clone(&self.dying),
            projecting: self.projecting,
            refusing: Arc::clone(&self.refusing),
            closed: Arc::clone(&self.closed),
        })
    }
}

struct World {
    seen: Arc<Mutex<Seen>>,
    dying: Arc<Mutex<Vec<usize>>>,
    refusing: Arc<Mutex<bool>>,
    /// Whether every session the daemon has is closed.
    closed: Arc<Mutex<bool>>,
}

impl World {
    fn new() -> World {
        World {
            seen: Arc::default(),
            dying: Arc::default(),
            refusing: Arc::default(),
            closed: Arc::default(),
        }
    }

    fn reached(&self, projecting: bool) -> Reached {
        Reached {
            next: Mutex::new(0),
            seen: Arc::clone(&self.seen),
            dying: Arc::clone(&self.dying),
            projecting,
            refusing: Arc::clone(&self.refusing),
            closed: Arc::clone(&self.closed),
        }
    }

    /// The USER in the caller's project.
    fn user(&self, projecting: bool) -> Caller<Reached> {
        let ids = Arc::new(Mutex::new(0));
        Caller::user(
            self.reached(projecting),
            "projects/calm-quiet-heron",
            context(),
            Box::new(move || {
                let mut n = ids.lock().unwrap();
                *n += 1;
                format!("id-{n}")
            }),
        )
        .unwrap()
    }

    fn caller(&self, projecting: bool) -> Caller<Reached> {
        let ids = Arc::new(Mutex::new(0));
        Caller::new(
            Reached {
                next: Mutex::new(0),
                seen: Arc::clone(&self.seen),
                dying: Arc::clone(&self.dying),
                projecting,
                refusing: Arc::clone(&self.refusing),
                closed: Arc::clone(&self.closed),
            },
            ME,
            context(),
            Box::new(move || {
                let mut n = ids.lock().unwrap();
                *n += 1;
                format!("id-{n}")
            }),
        )
        .unwrap()
    }

    fn asked(&self) -> Vec<String> {
        self.seen.lock().unwrap().asked.clone()
    }

    /// The commands written, in order, packed.
    fn commands(&self) -> Vec<prost_types::Any> {
        self.seen
            .lock()
            .unwrap()
            .books
            .iter()
            .map(|book| {
                let Some(command) = book.page.clone() else {
                    panic!("a command page")
                };
                command.payload.unwrap().into()
            })
            .collect()
    }

    fn command_ids(&self) -> Vec<angzarr_embedded::v1::Uuid> {
        self.seen
            .lock()
            .unwrap()
            .books
            .iter()
            .map(|book| book.page.as_ref().unwrap().command_id.clone().unwrap())
            .collect()
    }
}

/// A caller built from a bare harp rather than a session's full resource name
/// is refused as an invalid name.
#[test]
fn a_caller_is_a_sessions_resource_name_and_nothing_else() {
    let refused = Caller::new(
        Reached {
            next: Mutex::new(0),
            seen: Arc::default(),
            dying: Arc::default(),
            projecting: false,
            refusing: Arc::default(),
            closed: Arc::default(),
        },
        "brisk-copper-moth",
        context(),
        Box::new(String::new),
    );
    let Err(CallError::Refused(rejection)) = refused else {
        panic!("a bare harp is no caller");
    };
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&rejection.report()),
        "daemon-api-contract-name-invalid"
    );
}

/// A target given as a harp resolves under the caller's own project, a full
/// name stands as given, and anything else, including empty, is refused.
#[test]
fn a_target_is_a_harp_of_the_callers_project_or_a_full_name() {
    let world = World::new();
    let caller = world.caller(false);
    assert_eq!(caller.session().unwrap().to_string(), ME);
    assert_eq!(
        caller.target("brisk-copper-moth").unwrap().to_string(),
        CHILD
    );
    assert_eq!(
        caller
            .target("projects/far-otter/sessions/lone-wolf-pup")
            .unwrap()
            .to_string(),
        "projects/far-otter/sessions/lone-wolf-pup"
    );
    assert!(caller.target("projects/x").is_err());
    assert!(caller.target("").is_err());
}

/// Only wake, steer, urgent and interrupt read as deliveries; any other word is
/// none.
#[test]
fn a_delivery_is_one_of_four_words() {
    assert_eq!(delivery_of("wake"), Some(sessions::Delivery::Wake));
    assert_eq!(delivery_of("steer"), Some(sessions::Delivery::Steer));
    assert_eq!(delivery_of("urgent"), Some(sessions::Delivery::Urgent));
    assert_eq!(
        delivery_of("interrupt"),
        Some(sessions::Delivery::Interrupt)
    );
    assert_eq!(delivery_of("inform"), None);
    assert_eq!(delivery_of("shout"), None);
}

/// OD-2: the reads are under the project the caller's name names.
#[tokio::test]
async fn the_reads_ask_in_the_callers_own_project() {
    let world = World::new();
    let caller = world.caller(false);
    caller.list_sessions(false, false).await.unwrap();
    caller.list_sessions(true, true).await.unwrap();
    let shown = caller.get_session("brisk-copper-moth").await.unwrap();
    assert_eq!(shown.name, CHILD);
    let transcript = caller.get_transcript("brisk-copper-moth").await.unwrap();
    assert_eq!(transcript.name, format!("{CHILD}/transcript"));
    let assembled = caller
        .assemble(vec!["demo#fragments/go".to_string()], vec!["t".to_string()])
        .await
        .unwrap();
    assert_eq!(assembled.context, "CTX");
    let expected = [
        "1:list projects/calm-quiet-heron false".to_string(),
        "2:list projects/- true".to_string(),
        format!("3:session {CHILD}"),
        format!("4:transcript {CHILD}/transcript"),
        "5:assemble projects/calm-quiet-heron demo#fragments/go t".to_string(),
    ];
    assert_eq!(world.asked(), expected);
}

/// The user's `top` reads the agents of the project of the session it shows,
/// each with what it says it is for, and writes one's description as `agent
/// edit --description` does: the Agent named by its resource name, the mask
/// naming `description` alone, the project's config (not `--home`), applied.
#[tokio::test]
async fn the_agents_of_a_named_project_are_read_and_a_description_written() {
    let world = World::new();
    world.seen.lock().unwrap().agents = vec!["dev".to_string()];
    let caller = world.user(false);
    let agents = caller.agents_of("projects/bold-api-pine").await.unwrap();
    assert_eq!(agents, [("dev".to_string(), String::new())]);
    caller
        .describe_agent("projects/bold-api-pine", "dev", "Implements Rust changes")
        .await
        .unwrap();
    assert_eq!(
        world.asked(),
        [
            "1:agents projects/bold-api-pine".to_string(),
            "2:update-agent projects/bold-api-pine/agents/dev description \"Implements Rust changes\" home=false validate=false"
                .to_string(),
        ]
    );
}

/// A send names the target by its resource name and the sender by its own;
/// the id the caller minted is the message's, and the daemon answers with the
/// target as it has it. The command, its key and the evidence are the
/// daemon's.
#[tokio::test]
async fn a_send_names_its_target_and_sender_and_keeps_the_id_it_minted() {
    let world = World::new();
    let caller = world.caller(true);
    let written = caller
        .send(
            "brisk-copper-moth",
            sessions::Delivery::Wake,
            "check the tests",
        )
        .await
        .unwrap();
    assert_eq!(written.id, "id-1");
    assert!(written.applied);
    assert_eq!(written.session.name, CHILD);
    assert_eq!(
        world.asked(),
        [format!(
            "1:send {CHILD} wake [{ME}] id-1 [] check the tests"
        )]
    );
    assert!(
        world.commands().is_empty(),
        "no command of the client's own"
    );
}

/// A send is told what the daemon recorded it as: the kind asked when its engine honours it, and
/// the nearest less urgent one when it does not, which the sender can see by `lowered_from`.
#[tokio::test]
async fn a_send_is_told_the_delivery_the_daemon_recorded_it_as() {
    let world = World::new();
    let caller = world.caller(true);
    let urgent = caller
        .send("brisk-copper-moth", sessions::Delivery::Urgent, "stop")
        .await
        .unwrap();
    assert_eq!(urgent.delivered.as_deref(), Some("steer"));
    assert_eq!(urgent.lowered_from("urgent"), Some("steer"));
    let wake = caller
        .send("brisk-copper-moth", sessions::Delivery::Wake, "hi")
        .await
        .unwrap();
    assert_eq!(wake.delivered.as_deref(), Some("wake"));
    assert_eq!(wake.lowered_from("wake"), None);
}

/// S8: a daemon killed after it applied the write is reached again, and the
/// SAME request is sent to the new one; the daemon keys it by the session, so
/// the second is the first's duplicate.
#[tokio::test]
async fn a_write_whose_daemon_dies_is_sent_once_more_to_the_next_daemon() {
    let world = World::new();
    world.dying.lock().unwrap().push(1);
    let caller = world.caller(false);
    let written = caller.close("brisk-copper-moth").await.unwrap();
    let child = sessions::SessionName::parse(CHILD).unwrap();
    assert_eq!(written.id, child.uid());
    assert_eq!(written.session.summary, "closed");
    assert_eq!(
        world.asked(),
        [
            format!("1:close {CHILD} [{ME}]"),
            format!("2:close {CHILD} [{ME}]")
        ]
    );
}

/// T14: a daemon that was reached and did not answer in time may have applied
/// the write: it is asked once, never again on the next daemon (whose
/// DUPLICATE answer would read as "not mine"), and the caller is told it was
/// not answered.
#[tokio::test]
async fn a_write_not_answered_in_time_is_sent_once_and_fails_unanswered() {
    let world = World::new();
    world.seen.lock().unwrap().unanswered = true;
    let caller = world.caller(false);
    let failed = caller.close("brisk-copper-moth").await.unwrap_err();
    assert!(
        matches!(failed, CallError::Call(Called::Unanswered { .. })),
        "{failed:?}"
    );
    assert_eq!(world.asked(), [format!("1:close {CHILD} [{ME}]")]);
}

/// A clear is a ClearChild command carrying the id minted for the call, which
/// also keys its command id so a resend is one clear.
#[tokio::test]
async fn a_clear_is_keyed_by_the_id_minted_for_it() {
    let world = World::new();
    let caller = world.caller(true);
    let written = caller.clear("brisk-copper-moth").await.unwrap();
    assert_eq!(written.id, "id-1");
    let commands = world.commands();
    let [packed] = commands.as_slice() else {
        panic!("one clear");
    };
    let clear = wire::ClearChild::decode(packed.value.as_slice()).unwrap();
    assert_eq!(clear.clear_id, "id-1");
    assert_eq!(world.command_ids(), [sessions::command_id("id-1")]);
}

/// The commands written, as `(type name, command id)`, in order.
fn written_in_order(world: &World) -> Vec<(String, angzarr_embedded::v1::Uuid)> {
    world
        .commands()
        .iter()
        .zip(world.command_ids())
        .map(|(packed, id)| {
            let name = packed.type_url.rsplit('.').next().unwrap().to_string();
            (name, id)
        })
        .collect()
}

/// A retitle asks the session's own stream to be owed a title again, as the
/// user, keyed from the one id minted for the call. Whether the project's
/// config names a titling agent is the daemon's to say, on the session.
#[tokio::test]
async fn a_retitle_is_requested_keyed_from_one_id() {
    let world = World::new();
    let caller = world.caller(true);
    let written = caller.retitle("brisk-copper-moth").await.unwrap();
    assert_eq!(written.id, "id-1");
    let child = sessions::SessionName::parse(CHILD).unwrap();
    let commands = world.commands();
    let asked = wire::RequestRetitle::decode(commands[0].value.as_slice()).unwrap();
    assert_eq!(asked.id, "id-1");
    assert_eq!(
        world.command_ids(),
        [sessions::command_id(&format!(
            "retitle:{}:id-1",
            child.uid()
        ))]
    );
}

/// `child_repurpose`: one call is ONE command, `RepurposeChild`, keyed from the ONE id minted for
/// the call, carrying the clear, the title and the task; the client sends nothing else, so the
/// session decides the three together.
#[tokio::test]
async fn a_repurpose_is_one_command_keyed_from_one_id() {
    let world = World::new();
    let caller = world.caller(true);
    let written = caller
        .repurpose(
            "brisk-copper-moth",
            "fix the flaky test",
            "run the suite twice",
        )
        .await
        .unwrap();
    assert_eq!(written.id, "id-1");
    assert!(!written.session.name.is_empty());
    let names: Vec<String> = written_in_order(&world).into_iter().map(|w| w.0).collect();
    assert_eq!(names, ["RepurposeChild"]);
    let commands = world.commands();
    let repurpose = wire::RepurposeChild::decode(commands[0].value.as_slice()).unwrap();
    assert_eq!(repurpose.clear_id, "clear:id-1");
    assert_eq!(repurpose.title, "fix the flaky test");
    assert_eq!(repurpose.message_id, "id-1");
    assert_eq!(repurpose.text, "run the suite twice");
    assert_eq!(
        repurpose.requester.map(|r| r.session),
        Some(sessions::SessionName::parse(ME).unwrap().uid()),
        "the requester is the calling session"
    );
    assert_eq!(
        world.command_ids(),
        [sessions::command_id("repurpose:id-1")]
    );
    assert!(
        !world.asked().iter().any(|a| a.contains(":send ")),
        "the task is no message of its own: {:?}",
        world.asked()
    );
}

/// Only the caller's own child is repurposed: the session refuses the one command, and nothing
/// of the three is kept.
#[tokio::test]
async fn a_repurpose_of_a_session_that_is_not_its_callers_writes_nothing_after_the_refusal() {
    let world = World::new();
    *world.refusing.lock().unwrap() = true;
    let caller = world.caller(true);
    let refused = caller.repurpose("brisk-copper-moth", "title", "task").await;
    assert!(matches!(refused, Err(CallError::Refused(_))), "{refused:?}");
    assert!(world.commands().is_empty(), "the refused write is not kept");
    let asked = world.asked();
    assert_eq!(
        asked.iter().filter(|a| a.ends_with(":write")).count(),
        1,
        "the one command was tried: {asked:?}"
    );
}

/// A daemon killed after it applied the repurpose: the command is sent again to the next daemon
/// under the SAME command id, so a retry is a duplicate, never a second clear, title or task.
#[tokio::test]
async fn a_repurposes_retry_on_a_new_daemon_repeats_the_command_id() {
    let world = World::new();
    world.dying.lock().unwrap().push(1);
    let caller = world.caller(true);
    caller
        .repurpose("brisk-copper-moth", "t", "x")
        .await
        .unwrap();
    let ids = world.command_ids();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert_eq!(ids[0], ids[1], "the command, sent again as it was");
    let names: Vec<String> = written_in_order(&world).into_iter().map(|w| w.0).collect();
    assert_eq!(names, ["RepurposeChild", "RepurposeChild"]);
}

/// S19's `session stop` (OD-57): the session is named, and the daemon asks
/// its CURRENT run to stop, keyed by that run; the client sends no command.
#[tokio::test]
async fn a_stop_names_the_session_and_sends_no_command_of_its_own() {
    let world = World::new();
    let caller = world.user(true);
    let written = caller.stop("brisk-copper-moth").await.unwrap();
    assert!(written.applied);
    let child = sessions::SessionName::parse(CHILD).unwrap();
    assert_eq!(written.id, child.uid());
    assert_eq!(written.session.summary, "stopped");
    assert_eq!(world.asked(), [format!("1:stop {CHILD}")]);
    assert!(world.commands().is_empty());
}

/// Step 10e Stage 2a, `session restart`: the operator asks the session, which
/// decides (the domain's `RequestRestart`, reason operator, the note), keyed by
/// the incarnation it asks of, so a replay is the first's duplicate and a
/// restart of the next incarnation is a new one.
#[tokio::test]
async fn a_restart_asks_the_session_keyed_by_the_incarnation_it_asks_of() {
    let world = World::new();
    let caller = world.user(true);
    let written = caller
        .restart("brisk-copper-moth", "context is stale")
        .await
        .unwrap();
    assert!(written.applied);
    let child = sessions::SessionName::parse(CHILD).unwrap();
    assert_eq!(written.id, child.uid());
    let commands = world.commands();
    let [packed] = commands.as_slice() else {
        panic!("one restart: {commands:?}");
    };
    assert!(
        packed
            .type_url
            .ends_with("/ctxloom.sessions.v1.RequestRestart"),
        "{packed:?}"
    );
    let asked = wire::RequestRestart::decode(packed.value.as_slice()).unwrap();
    assert_eq!(asked.reason, wire::RestartReason::Operator as i32);
    assert_eq!(asked.note, "context is stale");
    let cover = world.seen.lock().unwrap().books[0].cover.clone().unwrap();
    assert_eq!(cover.aggregate, sessions::SESSION_DOMAIN);
    assert_eq!(
        world.command_ids(),
        [sessions::command_id(&format!(
            "restart:{}:2:operator",
            child.uid()
        ))]
    );
}

/// A terminal session's engine is held by its own `ctxloom run`, not the
/// daemon: refused before anything is written.
#[tokio::test]
async fn a_restart_of_a_primary_is_refused_and_writes_nothing() {
    let world = World::new();
    let caller = world.user(true);
    let refused = caller.restart("lone-awake-heron", "").await.unwrap_err();
    assert!(
        matches!(
            &refused,
            CallError::Refused(Rejection::Api(ApiRejection::PrimaryNotHosted { harp }))
                if harp == "lone-awake-heron"
        ),
        "{refused:?}"
    );
    assert!(world.commands().is_empty());
}

/// `session stop` (MVP, owner 2026-11-20): a stop is a child's run's; a
/// terminal session (a primary, no owner) is stopped from its terminal or
/// closed, so the stop is refused before any command is sent, in the
/// stopper's words.
#[tokio::test]
async fn a_stop_of_a_terminal_session_is_refused_before_anything_is_sent() {
    let world = World::new();
    let refused = world
        .user(true)
        .stop("lone-asleep-heron")
        .await
        .unwrap_err();
    let CallError::Refused(daemon_api_contract::Rejection::Api(
        daemon_api_contract::ApiRejection::PrimaryNotHosted { harp },
    )) = &refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(harp, "lone-asleep-heron");
    assert!(world.commands().is_empty(), "nothing sent");
}

/// An ended one-shot is no terminal session: stop and restart say its run has
/// ended, and that it resumes, before anything is sent.
#[tokio::test]
async fn a_stop_or_restart_of_an_ended_primary_says_its_run_ended() {
    let world = World::new();
    let caller = world.user(true);
    for refused in [
        caller.stop("lone-over-heron").await.unwrap_err(),
        caller.restart("lone-over-heron", "").await.unwrap_err(),
    ] {
        assert!(
            matches!(
                &refused,
                CallError::Refused(Rejection::Api(ApiRejection::RunEnded { harp }))
                    if harp == "lone-over-heron"
            ),
            "{refused:?}"
        );
    }
    assert!(world.commands().is_empty());
}

/// A refused name says why: the harp grammar's reason, or its shape.
#[test]
fn a_refused_names_reason_is_the_one_it_was_refused_for() {
    let malformed = sessions::SessionRejection::NameMalformed {
        name: "projects/a:b".to_string(),
        reason: "separator".to_string(),
    };
    assert_eq!(reason_of(&malformed), "separator");
    let invalid = sessions::SessionRejection::HarpInvalid {
        harp: String::new(),
        reason: "empty".to_string(),
    };
    assert_eq!(reason_of(&invalid), "empty");
    assert_eq!(reason_of(&sessions::SessionRejection::NoSession), "shape");
}

/// Slice 4 U3 (S2, D25): the user's writes name no requester, and a message
/// is keyed by the id she gave, so the same id again is one message.
#[tokio::test]
async fn the_users_writes_name_no_requester_and_keep_the_id_she_gave() {
    let world = World::new();
    let caller = world.user(true);
    assert!(caller.session().is_none());
    let written = caller
        .send_as(
            "brisk-copper-moth",
            sessions::Delivery::Wake,
            "check the tests",
            Some("m1"),
        )
        .await
        .unwrap();
    assert_eq!(written.id, "m1");
    assert!(written.applied);
    let closed = caller.close("brisk-copper-moth").await.unwrap();
    assert!(closed.applied);
    assert_eq!(
        world.asked(),
        [
            format!("1:send {CHILD} wake [] m1 [] check the tests"),
            format!("2:close {CHILD} []"),
        ]
    );
    assert!(
        !world.asked().iter().any(|asked| asked.contains("project ")),
        "the user names no requester, so no project is asked: {:?}",
        world.asked()
    );
}

/// A launch is ONE call (T6, S10): the caller builds the owner's `LaunchChild`
/// whole, with what the launch IS and its environment in the clear, keyed by
/// the owner and the child; no hand-off is asked first. The answer is the
/// child as the daemon has it.
#[tokio::test]
async fn a_launch_is_the_one_launch_child_carrying_the_whole_launch() {
    let world = World::new();
    let caller = world.user(false);
    let written = caller
        .launch(&super::Launch {
            owner: Some("amber-quiet-heron".to_string()),
            harp: Some("brisk-copper-moth".to_string()),
            task: "review the change".to_string(),
            agent: "dev".to_string(),
            ..super::Launch::default()
        })
        .await
        .unwrap();
    let child = sessions::SessionName::parse(CHILD).unwrap();
    assert_eq!(written.id, child.uid());
    assert_eq!(written.session.name, CHILD);
    let asked = world.asked();
    assert!(
        !asked.iter().any(|asked| asked.contains("hand-off")),
        "no hand-off: {asked:?}"
    );
    assert!(asked.contains(&"1:write".to_string()), "{asked:?}");
    let commands = world.commands();
    let [launched] = commands.as_slice() else {
        panic!("one launch: {commands:?}");
    };
    assert!(launched
        .type_url
        .ends_with("/ctxloom.sessions.v1.LaunchChild"));
    let launched = wire::LaunchChild::decode(launched.value.as_slice()).unwrap();
    assert_eq!(launched.child_session, child.uid());
    assert_eq!(launched.requester, None);
    // The delegation limit is the daemon's gate's evidence: the client names
    // none.
    assert_eq!(launched.delegation_limit, 0);
    // Its owner's project: the same project, its trust unread (step 8).
    let trust = launched.trust.expect("a trust");
    assert!(trust.same_project);
    assert!(!trust.trusted);
    assert_eq!(launched.child_project_id, "calm-otter");
    // What the launch IS rides this command (the daemon seals its
    // environment before the owner sees it): its name, task and agent, its
    // owner, and the caller's environment in the clear.
    let launch = launched.launch.expect("the launch rides the command");
    assert_eq!(launch.harp, "brisk-copper-moth");
    assert_eq!(launch.prompt, "review the change");
    assert_eq!(launch.agent, "dev");
    let owner =
        sessions::SessionName::parse("projects/calm-quiet-heron/sessions/amber-quiet-heron")
            .unwrap();
    assert_eq!(
        launch.owner,
        Some(wire::SessionRef {
            project_id: "calm-otter".to_string(),
            session: owner.uid(),
        })
    );
    assert!(
        launch.env.iter().all(|entry| entry.sealed.is_empty()),
        "the client seals nothing: the daemon does"
    );
    assert_eq!(
        world.command_ids(),
        [sessions::command_id(&format!(
            "launch:{}:{}",
            owner.uid(),
            child.uid()
        ))]
    );
}

/// Step 8 Q1, D8: a launch into another project registers it (the
/// caller's resolution of the directory), and names the child there: its project's id and root, and the daemon's word on the
/// target's trust.
#[tokio::test]
async fn a_launch_into_another_project_names_the_child_there_with_its_trust() {
    let world = World::new();
    let resolved = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&resolved);
    let caller = world.user(false).resolving(Arc::new(move |dir: &str| {
        seen.lock().unwrap().push(dir.to_string());
        Ok(v1::ResolveProjectRequest {
            caller: Some(v1::Caller {
                cwd: "/work/api".to_string(),
                ..v1::Caller::default()
            }),
            project_id: "api-otter".to_string(),
            root: "/work/api".to_string(),
            ..v1::ResolveProjectRequest::default()
        })
    }));
    let written = caller
        .launch(&super::Launch {
            owner: Some("amber-quiet-heron".to_string()),
            harp: Some("brisk-copper-moth".to_string()),
            project: Some("../api".to_string()),
            ..super::Launch::default()
        })
        .await
        .unwrap();
    assert_eq!(*resolved.lock().unwrap(), ["../api"]);
    let child =
        sessions::SessionName::parse("projects/bold-api-pine/sessions/brisk-copper-moth").unwrap();
    assert_eq!(written.id, child.uid());
    let asked = world.asked();
    assert_eq!(asked[0], "1:resolve /work/api");
    assert!(
        asked.contains(&"2:trust projects/bold-api-pine/trust".to_string()),
        "{asked:?}"
    );
    let commands = world.commands();
    let [launched] = commands.as_slice() else {
        panic!("one launch: {commands:?}");
    };
    let launched = wire::LaunchChild::decode(launched.value.as_slice()).unwrap();
    assert_eq!(launched.child_project_id, "api-otter");
    assert_eq!(launched.child_root, "/work/api");
    assert_eq!(launched.child_session, child.uid());
    let trust = launched.trust.expect("a trust");
    assert!(!trust.same_project);
    assert!(trust.trusted);
}

/// A caller that resolves no directory refuses a launch into another
/// project, as a directory in no project is refused, and asks nothing.
#[tokio::test]
async fn a_launch_into_another_project_with_no_resolution_is_refused() {
    let world = World::new();
    let refused = world
        .user(false)
        .launch(&super::Launch {
            owner: Some("amber-quiet-heron".to_string()),
            harp: Some("brisk-copper-moth".to_string()),
            project: Some("/nowhere".to_string()),
            ..super::Launch::default()
        })
        .await;
    let Err(CallError::Refused(crate::Rejection::Api(crate::ApiRejection::ProjectUnknown { cwd }))) =
        refused
    else {
        panic!("refused: {refused:?}");
    };
    assert_eq!(cwd, "/nowhere");
    assert!(world.asked().is_empty(), "{:?}", world.asked());
}

/// Step 8 Q7: a chosen name of the ask form is refused before anything is
/// asked of the daemon, in the sessions domain's words.
#[tokio::test]
async fn a_launch_naming_its_child_as_an_ask_is_refused_and_asks_nothing() {
    let world = World::new();
    let refused = world
        .user(false)
        .launch(&super::Launch {
            owner: Some("amber-quiet-heron".to_string()),
            harp: Some("ask-tidy-wren".to_string()),
            ..super::Launch::default()
        })
        .await;
    let Err(CallError::Refused(crate::Rejection::Sessions(
        sessions::SessionRejection::HarpInvalid { harp, reason },
    ))) = refused
    else {
        panic!("refused: {refused:?}");
    };
    assert_eq!(harp, "ask-tidy-wren");
    assert_eq!(reason, sessions::RESERVED_REASON);
    assert!(world.asked().is_empty(), "{:?}", world.asked());
}

/// A refused LaunchChild leaves nothing to take back: nothing was written
/// before it (its inputs ride the `LaunchChild` that was refused), and the
/// refusal is the sessions domain's own.
#[tokio::test]
async fn a_refused_launch_is_refused_in_the_sessions_domains_words() {
    let world = World::new();
    *world.refusing.lock().unwrap() = true;
    let caller = world.user(false);
    let refused = caller
        .launch(&super::Launch {
            owner: Some("amber-quiet-heron".to_string()),
            harp: Some("brisk-copper-moth".to_string()),
            ..super::Launch::default()
        })
        .await;
    let Err(CallError::Refused(crate::Rejection::Sessions(rejection))) = refused else {
        panic!("refused in the sessions domain's words: {refused:?}");
    };
    assert_eq!(
        rejection,
        sessions::SessionRejection::DelegationLimit { limit: 4, open: 4 }
    );
    assert!(
        !world.asked().iter().any(|asked| asked.contains("withdraw")),
        "{:?}",
        world.asked()
    );
}

/// A session's own launch is its child's (the owner itself, its requester),
/// its harp minted where none is named.
#[tokio::test]
async fn a_sessions_launch_is_of_its_own_child_named_when_unnamed() {
    let world = World::new();
    let caller = world
        .caller(false)
        .naming(Box::new(|| "brisk-copper-moth".to_string()));
    let written = caller.launch(&super::Launch::default()).await.unwrap();
    let child = sessions::SessionName::parse(CHILD).unwrap();
    assert_eq!(written.id, child.uid());
    let commands = world.commands();
    let launched = wire::LaunchChild::decode(commands[0].value.as_slice()).unwrap();
    let me = sessions::SessionName::parse(ME).unwrap();
    assert_eq!(
        launched.requester,
        Some(wire::SessionRef {
            project_id: "calm-otter".to_string(),
            session: me.uid(),
        })
    );
}

/// A message, a clear and a close to a closed session: the first two are
/// refused in the domain's words, naming it, and nothing is written; a
/// close of one says it was closed already.
#[tokio::test]
async fn a_closed_session_takes_no_message_or_clear_and_its_close_says_so() {
    let world = World::new();
    *world.closed.lock().unwrap() = true;
    let caller = world.user(false);
    let refused = caller
        .send_as("brisk-copper-moth", sessions::Delivery::Wake, "x", None)
        .await;
    assert_eq!(
        refused,
        Err(CallError::Refused(crate::Rejection::Sessions(
            sessions::SessionRejection::SessionClosed {
                harp: "brisk-copper-moth".to_string()
            }
        )))
    );
    assert!(caller.clear("brisk-copper-moth").await.is_err());
    assert!(world.commands().is_empty(), "nothing written");
    let closed = caller.close("brisk-copper-moth").await.unwrap();
    assert!(!closed.applied, "closed already");
}

/// The names a filesystem holds the session directories of.
struct Dirs(Vec<&'static str>);

impl crate::NameFree for Dirs {
    fn taken(&self, _: &str, harp: &str) -> bool {
        self.0.contains(&harp)
    }
}

/// The FILESYSTEM decides a name is free: a child named for a session
/// directory that is there is refused `SessionExists`, and nothing is written.
#[tokio::test]
async fn a_launch_naming_a_taken_name_is_refused_and_writes_nothing() {
    let world = World::new();
    let caller = world
        .user(false)
        .placing(Arc::new(Dirs(vec!["brisk-copper-moth"])));
    let refused = caller.launch(&a_launch()).await;
    assert_eq!(
        refused.map(|_| ()),
        Err(CallError::Refused(crate::Rejection::Sessions(
            sessions::SessionRejection::SessionExists {
                harp: "brisk-copper-moth".to_string()
            }
        )))
    );
    assert!(world.commands().is_empty(), "nothing written");
}

/// A name the launch mints is tried again while its directory is there, and
/// the first free one is the child's.
#[tokio::test]
async fn a_minted_name_is_tried_again_until_its_directory_is_not_there() {
    let world = World::new();
    let tries = Mutex::new(vec!["brisk-copper-moth", "taken-one", "taken-two"]);
    let caller = world
        .user(false)
        .naming(Box::new(move || {
            tries.lock().unwrap().pop().unwrap().to_string()
        }))
        .placing(Arc::new(Dirs(vec!["taken-one", "taken-two"])));
    let written = caller
        .launch(&super::Launch {
            owner: Some("amber-quiet-heron".to_string()),
            ..super::Launch::default()
        })
        .await
        .unwrap();
    assert_eq!(written.session.name, CHILD);
}

fn a_launch() -> super::Launch {
    super::Launch {
        owner: Some("amber-quiet-heron".to_string()),
        harp: Some("brisk-copper-moth".to_string()),
        ..super::Launch::default()
    }
}

/// container-children U5: two launches of one child, forced to interleave (the
/// first parked before its write until the second has finished), make
/// ONE child. The daemon keys `LaunchChild`, so the second to write is a
/// duplicate: `applied: false`, never a refusal. No lock is taken.
#[tokio::test]
async fn two_concurrent_launches_of_one_child_make_one_child_and_the_second_is_a_duplicate() {
    let world = World::new();
    let gate = Arc::new(tokio::sync::Notify::new());
    {
        let mut seen = world.seen.lock().unwrap();
        seen.dedupe_by_key = true;
        seen.park_first_write = Some(Arc::clone(&gate));
    }
    let caller = world.user(false);
    let launch = a_launch();
    let first = caller.launch(&launch);
    let second = async {
        let second = caller.launch(&launch).await;
        gate.notify_one();
        second
    };
    let (first, second) = tokio::join!(first, second);
    let applied = |launched: Result<super::Written, CallError>| {
        launched
            .expect("a concurrent launch of one child is answered, not refused")
            .applied
    };
    // The second runs while the first is parked, so it writes first.
    assert_eq!(
        (applied(first), applied(second)),
        (false, true),
        "the launch that wrote second is the duplicate"
    );
    assert_eq!(world.commands().len(), 2, "both sent the one keyed command");
    let ids = world.command_ids();
    assert_eq!(ids[0], ids[1], "one command id: one child");
}

/// U5: a wait retried on a new daemon (the first died while it waited) ends
/// at the same instant as the first would have, never a second span later.
#[tokio::test]
async fn a_wait_retried_on_a_new_daemon_ends_when_the_first_would_have() {
    let w = World::new();
    w.dying.lock().unwrap().push(1);
    let caller = w.caller(false);
    let name = "projects/calm-quiet-heron/approvals/ask-tidy-wren";
    let until = daemon_ports::Until {
        seconds: 1_360,
        nanos: 0,
    };
    let waited = caller.wait_approval(name, until).await.unwrap();
    assert_eq!(waited.state, "expired");
    assert_eq!(
        w.asked(),
        [
            format!("1:wait {name} until 1360"),
            format!("2:wait {name} until 1360"),
        ]
    );
}

/// Step 8 Q1: a `project` that resolves to the owner's own project is the
/// same project: its trust is unread, as with no project named.
#[tokio::test]
async fn a_launch_into_its_owners_own_project_is_the_same_project() {
    let world = World::new();
    let caller = world.user(false).resolving(Arc::new(|_: &str| {
        Ok(v1::ResolveProjectRequest {
            caller: Some(v1::Caller {
                cwd: "/work/app".to_string(),
                ..v1::Caller::default()
            }),
            project_id: "calm-otter".to_string(),
            root: "/work/app".to_string(),
            ..v1::ResolveProjectRequest::default()
        })
    }));
    caller
        .launch(&super::Launch {
            owner: Some("amber-quiet-heron".to_string()),
            harp: Some("brisk-copper-moth".to_string()),
            project: Some(".".to_string()),
            ..super::Launch::default()
        })
        .await
        .unwrap();
    let asked = world.asked();
    assert!(
        !asked.iter().any(|a| a.contains(":trust ")),
        "its trust is unread: {asked:?}"
    );
    let commands = world.commands();
    let [launched] = commands.as_slice() else {
        panic!("one launch: {commands:?}");
    };
    let launched = wire::LaunchChild::decode(launched.value.as_slice()).unwrap();
    assert_eq!(launched.child_project_id, "calm-otter");
    let trust = launched.trust.expect("a trust");
    assert!(trust.same_project);
    assert!(!trust.trusted);
}

/// A notice as its code, its args by name and its text.
type Said = (String, Vec<(String, String)>, String);

/// What an assembly did not find is said as the MCP tool's notices: each
/// missing fragment, then each missing tag, its name the arg.
#[test]
fn an_assemblys_missing_fragments_and_tags_are_its_notices() {
    let assembled = v1::AssembledContext {
        missing_fragments: vec!["gone".to_string()],
        missing_tags: vec!["nope".to_string()],
        ..v1::AssembledContext::default()
    };
    let said: Vec<Said> = super::missing_notices(&assembled)
        .into_iter()
        .map(|n| {
            let args = n.args.into_iter().map(|a| (a.name, a.value)).collect();
            (n.code, args, n.text)
        })
        .collect();
    let arg = |value: &str| vec![("name".to_string(), value.to_string())];
    assert_eq!(
        said,
        [
            (
                "daemon-api-assembly-missing-fragment".to_string(),
                arg("gone"),
                "no fragment is named gone".to_string()
            ),
            (
                "daemon-api-assembly-missing-tag".to_string(),
                arg("nope"),
                "no fragment is tagged nope".to_string()
            ),
        ]
    );
}

/// A wake to a primary that names no engine is refused by the daemon, the
/// sender told it cannot be woken; a wake to an awake primary goes as ever.
#[tokio::test]
async fn a_wake_to_a_primary_with_no_engine_is_refused_in_the_senders_words() {
    let world = World::new();
    let refused = world
        .caller(true)
        .send("lone-asleep-heron", sessions::Delivery::Wake, "wake up")
        .await
        .unwrap_err();
    let CallError::Refused(daemon_api_contract::Rejection::Sessions(
        sessions::SessionRejection::NotWakeable { harp },
    )) = &refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(harp, "lone-asleep-heron");
    assert!(world.commands().is_empty(), "nothing sent");
    let awake = World::new();
    awake
        .caller(true)
        .send("lone-awake-heron", sessions::Delivery::Wake, "wake up")
        .await
        .unwrap();
    assert_eq!(awake.asked().len(), 1, "an awake primary takes the wake");
}

/// Step 10c U11, D16 (S40): a close that takes open children with it asks
/// to confirm, naming each it takes, nearest first, and none closed already;
/// a close that takes none asks nothing.
#[tokio::test]
async fn a_close_that_takes_children_asks_to_confirm_naming_each() {
    let world = World::new();
    let needs = world
        .caller(false)
        .close_needs("tall-oak-crow")
        .await
        .unwrap();
    let asked: Vec<(&str, &str)> = needs
        .iter()
        .filter_map(|need| match &need.kind {
            Some(v1::need::Kind::Confirm(c)) if !need.optional => {
                Some((need.id.as_str(), c.text.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        asked,
        [(
            "confirm",
            "Close \"tall-oak-crow\" and, with it, \"olive-quiet-finch\", \"deep-grey-mole\"?"
        )]
    );
    assert!(world
        .caller(false)
        .close_needs("deep-grey-mole")
        .await
        .unwrap()
        .is_empty());
}

/// The test build's tools' calls (step 10c U11): a removal and a fragment's
/// creation, each of this caller's project, under an id minted for it.
#[tokio::test]
async fn a_removal_and_a_fragment_are_asked_in_the_callers_project() {
    let world = World::new();
    let caller = world.caller(false);
    let apply = v1::DeleteSessionRequest {
        etag: "e-1".to_string(),
        answers: vec![v1::Answer::default()],
        ..v1::DeleteSessionRequest::default()
    };
    caller
        .delete_session("ended-amber-owl", apply)
        .await
        .unwrap();
    let asked = v1::CreateFragmentRequest {
        fragment_id: "brief".to_string(),
        validate_only: true,
        ..v1::CreateFragmentRequest::default()
    };
    caller.create_fragment("notes", asked).await.unwrap();
    assert_eq!(
        world.asked(),
        [
            "1:delete projects/calm-quiet-heron/sessions/ended-amber-owl id-1 false e-1 1",
            "2:fragment projects/calm-quiet-heron/bundles/notes brief id-2 true"
        ]
    );
}

/// A send refused because its sender is not the target's owner is the
/// domain's `NotOwner`, as the daemon said it, naming the sender.
#[tokio::test]
async fn a_not_owner_refusal_of_a_send_names_its_requester() {
    let world = World::new();
    let caller = world.caller(true);
    let refused = caller
        .send("brisk-copper-moth", sessions::Delivery::Wake, "not mine")
        .await;
    let me = sessions::SessionName::parse(ME).unwrap();
    let Err(CallError::Refused(crate::Rejection::Sessions(rejection))) = refused else {
        panic!("refused in the sessions domain's words: {refused:?}");
    };
    assert_eq!(
        rejection,
        sessions::SessionRejection::NotOwner {
            requester: me.uid()
        }
    );
}

/// Only an empty NotOwner is told its requester: one that carries it, any
/// other refusal, any other call, and the user (who names none) are as they
/// came.
#[test]
fn only_an_empty_not_owner_is_told_its_requester() {
    let world = World::new();
    let caller = world.caller(true);
    let refused = |any| Called::Refused {
        code: 9,
        refusal: any,
    };
    let filled = refused(
        prost_types::Any::from_msg(&wire::NotOwner {
            requester: "theirs".to_string(),
        })
        .unwrap(),
    );
    assert_eq!(caller.naming_requester(filled.clone()), filled);
    let other = refused(prost_types::Any {
        type_url: "type.googleapis.com/ctxloom.sessions.v1.SessionIsClosed".to_string(),
        value: Vec::new(),
    });
    assert_eq!(caller.naming_requester(other.clone()), other);
    let down = Called::Unreachable {
        detail: "gone".to_string(),
    };
    assert_eq!(caller.naming_requester(down.clone()), down);
    let bare = refused(prost_types::Any {
        type_url: "type.googleapis.com/ctxloom.sessions.v1.NotOwner".to_string(),
        value: Vec::new(),
    });
    assert_eq!(world.user(false).naming_requester(bare.clone()), bare);
}

/// A repurpose is one command, so it is applied or it is a duplicate whole: a first one applied,
/// a second under the same call's key (the daemon already holds it) not.
#[tokio::test]
async fn a_repurpose_is_applied_once_and_a_duplicate_is_not() {
    let world = World::new();
    let applied = world
        .caller(true)
        .repurpose("brisk-copper-moth", "t", "x")
        .await
        .unwrap();
    assert!(applied.applied, "a new repurpose applies");
    world.seen.lock().unwrap().duplicate = true;
    let again = world
        .caller(true)
        .repurpose("brisk-copper-moth", "t", "x")
        .await
        .unwrap();
    assert!(!again.applied, "the daemon held it already");
}

/// A hook's call carries the caller's own context (its client) with the
/// hook's working directory laid over it.
#[tokio::test]
async fn a_hooks_context_carries_the_callers_client_and_the_hooks_cwd() {
    let world = World::new();
    let caller = world.caller(false);
    let context = caller
        .hook_context("hook", true, 500, "/work/dir")
        .await
        .unwrap();
    assert_eq!(context.context, "owed");
    assert_eq!(
        world.asked(),
        [format!("1:hook-context {ME} /work/dir ctxloom 500 true")]
    );
}

/// The caller's owner is the owner its own session names; the user has none.
#[tokio::test]
async fn a_callers_parent_is_the_owner_its_session_names_and_the_user_has_none() {
    let world = World::new();
    assert_eq!(world.caller(false).parent().await.unwrap(), ME);
    let refused = world.user(false).parent().await.unwrap_err();
    assert!(matches!(
        refused,
        CallError::Refused(crate::Rejection::Api(
            crate::ApiRejection::NameInvalid { .. }
        ))
    ));
    let primary = Caller::new(
        world.reached(false),
        "projects/calm-quiet-heron/sessions/lone-over-bird",
        context(),
        Box::new(|| "id".to_string()),
    )
    .unwrap();
    assert!(primary.parent().await.is_err(), "a primary has no owner");
}

/// A keep is the domain's `SetKept` on the target under the call's id, and
/// answers the session as the projection has it.
#[tokio::test]
async fn a_keep_sends_set_kept_and_answers_the_projected_session() {
    let world = World::new();
    let caller = world.user(true);
    let written = caller.keep("brisk-copper-moth", true).await.unwrap();
    assert!(written.applied);
    assert_eq!(written.id, "id-1");
    assert_eq!(written.session.summary, "projected");
    let commands = world.commands();
    let kept = wire::SetKept::decode(commands[0].value.as_slice()).unwrap();
    assert!(kept.kept);
}

/// A key export is the daemon's: it is asked the project named, else the
/// caller's own, the absolute path and an id minted for the call; the answer
/// holds the key's id.
#[tokio::test]
async fn a_key_export_is_asked_of_the_daemon_for_the_named_project_under_the_calls_id() {
    let world = World::new();
    let caller = world.user(false);
    let named = caller
        .export_key(Some("other-project"), "/out/k")
        .await
        .unwrap();
    assert_eq!(named.key_id, "k-1");
    let own = caller.export_key(None, "/out/k").await.unwrap();
    assert_eq!(own.key_id, "k-1");
    let asked = world.asked();
    assert_eq!(asked[0], "1:export-key other-project /out/k id-1");
    assert!(
        asked[1].contains(":export-key calm-quiet-heron /out/k id-2"),
        "{asked:?}"
    );
    assert!(!asked[1].contains("other-project"), "{asked:?}");
}

/// An imported key is asked of the daemon for the named project and path under
/// the call's own request id, and the answer says it was installed.
#[tokio::test]
async fn a_key_import_is_asked_of_the_daemon_under_the_calls_id() {
    let world = World::new();
    let done = world
        .user(false)
        .import_key(Some("demo"), "/in/k")
        .await
        .unwrap();
    assert!(done.installed);
    assert_eq!(world.asked(), ["1:import-key demo /in/k id-1"]);
}

/// A site's status is asked of the daemon for the site named, or the host's when none is.
#[tokio::test]
async fn test_a_site_status_is_asked_of_the_daemon_for_the_named_site_or_the_hosts() {
    let world = World::new();
    let caller = world.user(false);
    assert!(caller
        .site_status(Some("site-9"))
        .await
        .unwrap()
        .attached_at
        .is_some());
    caller.site_status(None).await.unwrap();
    let asked: Vec<String> = world
        .asked()
        .iter()
        .filter_map(|line| line.split_once(':').map(|(_, said)| said.to_string()))
        .collect();
    assert_eq!(asked, ["site-status [site-9]", "site-status []"]);
}

// ------------------------------------- a session's writes, queued offline

/// A session's hold in memory: the commands held, in order, by the session's
/// root; `full` refuses each as a hold at its bound does.
#[derive(Default)]
struct Spool {
    commands: Mutex<Vec<(uuid::Uuid, run_ports::HeldCommand)>>,
    full: bool,
}

impl run_ports::HeldFacts for Spool {
    fn hold(
        &self,
        _: &uuid::Uuid,
        _: run_ports::HeldFact,
    ) -> Result<run_ports::Held, run_ports::HoldError> {
        unreachable!("a caller holds commands, never facts")
    }

    fn hold_command(
        &self,
        session: &uuid::Uuid,
        command: run_ports::HeldCommand,
    ) -> Result<run_ports::Held, run_ports::HoldError> {
        if self.full {
            return Ok(run_ports::Held::Full {
                bound: run_ports::Bound::Session(1),
                gap: false,
            });
        }
        self.commands.lock().unwrap().push((*session, command));
        Ok(run_ports::Held::Kept)
    }

    fn count(&self, _: &uuid::Uuid) -> Result<u64, run_ports::HoldError> {
        Ok(self.commands.lock().unwrap().len() as u64)
    }

    fn holds_command(&self, _: &uuid::Uuid, _: &str) -> Result<bool, run_ports::HoldError> {
        Ok(false)
    }

    fn is_empty(&self, _: &uuid::Uuid) -> Result<bool, run_ports::HoldError> {
        Ok(self.commands.lock().unwrap().is_empty())
    }

    fn sessions(&self) -> Result<Vec<uuid::Uuid>, run_ports::HoldError> {
        Ok(Vec::new())
    }

    fn take(&self, _: &uuid::Uuid) -> Result<Option<run_ports::Batch>, run_ports::HoldError> {
        Ok(None)
    }

    fn discard(&self, _: &uuid::Uuid) -> Result<u64, run_ports::HoldError> {
        Ok(0)
    }

    fn survey(&self) -> Result<Vec<run_ports::HoldSummary>, run_ports::HoldError> {
        Ok(Vec::new())
    }
}

/// Daemons that serve while `up` and cannot be reached once it is lowered.
struct Switched {
    up: Arc<std::sync::atomic::AtomicBool>,
    inner: Reached,
}

impl Daemons for Switched {
    type Api = Fake;

    async fn serving(&self) -> Result<Option<Fake>, Unreached> {
        self.reach().await.map(Some)
    }

    async fn reach(&self) -> Result<Fake, Unreached> {
        match self.up.load(std::sync::atomic::Ordering::SeqCst) {
            true => self.inner.reach().await,
            false => Err(Unreached::NotStarted {
                log: "daemon.log".to_string(),
            }),
        }
    }
}

/// A session's caller, its daemon `up` (or down), its outbox `spool`.
fn session_caller(
    world: &World,
    up: &Arc<std::sync::atomic::AtomicBool>,
    spool: Option<&Arc<Spool>>,
) -> Caller<Switched> {
    let ids = Arc::new(Mutex::new(0));
    let caller = Caller::new(
        Switched {
            up: Arc::clone(up),
            inner: world.reached(true),
        },
        ME,
        context(),
        Box::new(move || {
            let mut n = ids.lock().unwrap();
            *n += 1;
            format!("id-{n}")
        }),
    )
    .unwrap();
    match spool {
        Some(spool) => caller.outboxed(crate::Outbox::new(
            spool.clone(),
            "v0.2.0-aaaaaaa",
            daemon_proto::Packages::of(["ctxloom.v1"]),
            || None,
        )),
        None => caller,
    }
}

fn down() -> Arc<std::sync::atomic::AtomicBool> {
    Arc::default()
}

/// `message_send` with no daemon to reach holds the request in its session's
/// outbox, under the message's id, and answers `queued{key}` with a notice:
/// not applied, not an error. The held record is the request as the daemon
/// will be sent it (its name, text, requester and `request_id`), for the
/// session's root, under the session's stamp.
#[tokio::test]
async fn a_message_with_no_daemon_is_held_and_answered_queued() {
    let world = World::new();
    let spool = Arc::new(Spool::default());
    let caller = session_caller(&world, &down(), Some(&spool));
    let written = caller
        .message("brisk-copper-moth", Delivery::Wake, "hello", None, None)
        .await
        .unwrap();
    let queued = written.queued.expect("answered queued");
    assert_eq!(queued.key, "id-1", "the message's own id is its key");
    assert_eq!(written.id, "id-1");
    assert!(!written.applied, "nothing was applied");
    assert_eq!(queued.notice.code, crate::HELD_QUEUED);
    assert!(!queued.notice.text.is_empty());
    assert!(world.asked().is_empty(), "no daemon was asked");
    let held = spool.commands.lock().unwrap();
    assert_eq!(held.len(), 1);
    let (root, command) = &held[0];
    assert_eq!(*root, sessions::SessionName::parse(ME).unwrap().id());
    assert_eq!(command.key, "id-1");
    assert_eq!(command.session, ME);
    assert_eq!(command.stamp, "v0.2.0-aaaaaaa");
    assert_eq!(
        command.offer,
        Some(daemon_proto::Packages::of(["ctxloom.v1"])),
        "the offer it was written under travels with it"
    );
    let run_ports::HeldBody::Request { type_url, value } = &command.body else {
        panic!("a daemon-API request")
    };
    assert!(
        type_url.ends_with("/ctxloom.v1.SendMessageRequest"),
        "{type_url}"
    );
    let request = v1::SendMessageRequest::decode(value.as_slice()).unwrap();
    assert_eq!(
        (
            request.name.as_str(),
            request.text.as_str(),
            request.requester.as_str(),
            request.request_id.as_str()
        ),
        (CHILD, "hello", ME, "id-1")
    );
}

/// Without an outbox (a person's command) nothing is held: it fails as it did.
#[tokio::test]
async fn a_message_with_no_daemon_and_no_outbox_fails_as_before() {
    let world = World::new();
    let caller = session_caller(&world, &down(), None);
    let error = caller
        .message("brisk-copper-moth", Delivery::Wake, "hello", None, None)
        .await
        .unwrap_err();
    assert!(matches!(error, CallError::Unreached(_)), "{error:?}");
}

/// A hold at its bound refuses the command, and nothing is answered queued
/// that is not on disk: the caller sees the failure it would have seen.
#[tokio::test]
async fn a_full_outbox_does_not_answer_queued() {
    let world = World::new();
    let spool = Arc::new(Spool {
        full: true,
        ..Spool::default()
    });
    let caller = session_caller(&world, &down(), Some(&spool));
    let error = caller
        .message("brisk-copper-moth", Delivery::Wake, "hello", None, None)
        .await
        .unwrap_err();
    assert!(matches!(error, CallError::Unreached(_)), "{error:?}");
    assert!(spool.commands.lock().unwrap().is_empty());
}

/// A message sent while a daemon is up is delivered and not queued, so nothing
/// lands in the outbox.
#[tokio::test]
async fn a_message_with_a_daemon_is_sent_and_not_held() {
    let world = World::new();
    let spool = Arc::new(Spool::default());
    let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let caller = session_caller(&world, &up, Some(&spool));
    let written = caller
        .message("brisk-copper-moth", Delivery::Wake, "hello", None, None)
        .await
        .unwrap();
    assert_eq!(written.queued, None);
    assert!(spool.commands.lock().unwrap().is_empty());
}

/// Q-N3: a message to `parent` is held addressed by NAME. The owner the
/// daemon once said is kept, so a send to `parent` after the daemon is gone
/// needs no read: the held request names the owner, and is the one command held.
#[tokio::test]
async fn a_message_to_the_parent_is_held_by_the_parents_name() {
    let world = World::new();
    let spool = Arc::new(Spool::default());
    let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let caller = session_caller(&world, &up, Some(&spool));
    assert_eq!(caller.parent().await.unwrap(), ME);
    up.store(false, std::sync::atomic::Ordering::SeqCst);
    let asked = world.asked().len();
    let parent = caller.parent().await.unwrap();
    assert_eq!(
        parent, ME,
        "the daemon said it once; no read is needed again"
    );
    assert_eq!(world.asked().len(), asked, "no daemon was asked");
    let written = caller
        .message(&parent, Delivery::Wake, "hello", None, None)
        .await
        .unwrap();
    assert!(written.queued.is_some(), "held, answered queued");
    let held = spool.commands.lock().unwrap();
    assert_eq!(held.len(), 1);
    let run_ports::HeldBody::Request { value, .. } = &held[0].1.body else {
        panic!("a daemon-API request")
    };
    let request = v1::SendMessageRequest::decode(value.as_slice()).unwrap();
    assert_eq!(request.name, parent, "held addressed by the parent's name");
}

/// `child_retitle` with no daemon holds the command, its book built as it
/// is sent (the session's stream, keyed `retitle:<uid>:<call>`), and answers
/// queued under that key.
#[tokio::test]
async fn a_retitle_with_no_daemon_is_held_and_answered_queued() {
    let world = World::new();
    let spool = Arc::new(Spool::default());
    let caller = session_caller(&world, &down(), Some(&spool));
    let written = caller.retitle("brisk-copper-moth").await.unwrap();
    let child = sessions::SessionName::parse(CHILD).unwrap();
    let key = format!("retitle:{}:id-1", child.uid());
    assert_eq!(
        written.queued.as_ref().map(|q| q.key.as_str()),
        Some(key.as_str())
    );
    assert_eq!(written.id, "id-1", "the call's id, as when it is sent");
    let held = spool.commands.lock().unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].1.key, key);
    let run_ports::HeldBody::Book(bytes) = &held[0].1.body else {
        panic!("a coordinator book")
    };
    let book = angzarr_embedded::v1::CommandBook::decode(bytes.as_slice()).unwrap();
    assert_eq!(book.cover.unwrap().root, Some(child.root()));
    let Some(command) = book.page else {
        panic!("a command page")
    };
    let asked = wire::RequestRetitle::decode(command.payload.unwrap().value.as_ref()).unwrap();
    assert_eq!(asked.id, "id-1");
}

/// A launch the daemon refuses at the child's start is refused at the call,
/// as the refusal it was: its code and its args, from the owner's record of
/// the failed launch, which the call watched the owner's subtree for. The
/// watch is on the owner (the child is not minted yet, so a watch scoped to
/// it would be refused), opened before the write.
#[tokio::test]
async fn a_launch_the_daemon_refuses_at_its_start_returns_the_coded_refusal_with_its_args() {
    let world = World::new();
    world.seen.lock().unwrap().top = Some(vec![
        // Another child's earlier failure is not this launch's.
        launch_failed_top("swift-amber-wren", "runs-no-credential", &[]),
        launch_failed_top(
            "brisk-copper-moth",
            "runs-untrusted-project-settings",
            &[("paths", "engines.claude-code.command")],
        ),
    ]);
    let caller = world.user(false);
    let refused = caller.launch(&a_launch()).await;
    let Err(CallError::Refused(Rejection::Launch(report))) = refused else {
        panic!("refused with the launch's own refusal: {refused:?}");
    };
    use coded_diagnostic::Diagnostic as _;
    assert_eq!(report.code(), "runs-untrusted-project-settings");
    let args = report.args();
    let [("paths", coded_diagnostic::Arg::Str(paths))] = args.as_slice() else {
        panic!("the refusal's args are kept: {:?}", report.args());
    };
    assert_eq!(paths, "engines.claude-code.command");
    let asked = world.asked();
    let write = asked.iter().position(|a| a.ends_with(":write")).unwrap();
    let watch = asked
        .iter()
        .position(|a| a.starts_with("1:watch "))
        .unwrap_or_else(|| panic!("the owner's subtree is watched: {asked:?}"));
    assert!(
        watch < write,
        "the watch is open before the write: {asked:?}"
    );
    assert_eq!(
        asked[watch],
        "1:watch projects/calm-quiet-heron/sessions/amber-quiet-heron"
    );
}

/// Two launches by one owner, in flight together, each get their own
/// outcome: the one whose child is live is answered, the one whose launch
/// failed is refused, whichever the daemon says first. The write of the
/// first is parked until the second has finished: the interleaving is forced.
#[tokio::test]
async fn two_concurrent_launches_by_one_owner_each_get_their_own_outcome() {
    let world = World::new();
    let gate = Arc::new(tokio::sync::Notify::new());
    {
        let mut seen = world.seen.lock().unwrap();
        seen.park_first_write = Some(Arc::clone(&gate));
        // Both watches hear the same: the second child failed, the first is
        // live, and neither is answered the other's.
        seen.top = Some(vec![
            launch_failed_top("swift-amber-wren", "runs-no-credential", &[]),
            live_top(&[CHILD]),
        ]);
    }
    let caller = world.user(false);
    let (one, other) = (
        a_launch(),
        super::Launch {
            harp: Some("swift-amber-wren".to_string()),
            ..a_launch()
        },
    );
    let first = caller.launch(&one);
    let second = async {
        let second = caller.launch(&other).await;
        gate.notify_one();
        second
    };
    let (first, second) = tokio::join!(first, second);
    let started = first.expect("the first child started");
    assert_eq!(started.session.name, CHILD);
    let Err(CallError::Refused(Rejection::Launch(report))) = second else {
        panic!("the second launch was refused: {second:?}");
    };
    use coded_diagnostic::Diagnostic as _;
    assert_eq!(report.code(), "runs-no-credential");
}

/// A watch that ends with no word of the child leaves the call unanswered,
/// never reported as started.
#[tokio::test]
async fn a_watch_that_ends_without_the_childs_outcome_is_no_start() {
    let world = World::new();
    world.seen.lock().unwrap().top = Some(Vec::new());
    let caller = world.user(false);
    let launched = caller.launch(&a_launch()).await;
    assert!(
        matches!(launched, Err(CallError::Call(Called::Unanswered { .. }))),
        "{launched:?}"
    );
}

fn sends(world: &World) -> Vec<String> {
    world
        .asked()
        .into_iter()
        .filter(|line| line.contains(":send "))
        .collect()
}

/// B5: a send that reached a daemon and was not answered is sent once more under the SAME
/// message id (the daemon keys a message by it, so it is one message); answered then, the caller
/// is told as if it had been answered the first time.
#[tokio::test]
async fn a_message_not_answered_in_time_is_sent_again_under_the_same_id() {
    let world = World::new();
    world.seen.lock().unwrap().unanswered_sends = 1;
    let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let caller = session_caller(&world, &up, None);
    let written = caller
        .message("brisk-copper-moth", Delivery::Wake, "hello", None, None)
        .await
        .unwrap();
    assert_eq!(written.id, "id-1");
    assert_eq!(written.queued, None);
    let sent = sends(&world);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent.iter().all(|line| line.contains(" id-1 ")), "{sent:?}");
}

/// B5: a send not answered twice is held in the session's outbox under its key, and the caller is
/// told it is held and will be sent (not an error that invites a second message under a new id).
#[tokio::test]
async fn a_message_not_answered_twice_is_held_under_its_key_and_said_so() {
    let world = World::new();
    world.seen.lock().unwrap().unanswered_sends = 2;
    let spool = Arc::new(Spool::default());
    let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let caller = session_caller(&world, &up, Some(&spool));
    let written = caller
        .message("brisk-copper-moth", Delivery::Wake, "hello", None, None)
        .await
        .unwrap();
    let queued = written.queued.expect("held");
    assert_eq!((queued.key.as_str(), written.id.as_str()), ("id-1", "id-1"));
    assert_eq!(queued.notice.code, crate::HELD_UNANSWERED);
    assert!(
        queued.notice.text.contains("will be sent"),
        "{}",
        queued.notice.text
    );
    assert_eq!(sends(&world).len(), 2);
    let held = spool.commands.lock().unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].1.key, "id-1");
}

/// B5: where nothing can be held (a person's command), the error names the message id.
#[tokio::test]
async fn a_message_not_answered_twice_and_not_held_fails_naming_its_id() {
    let world = World::new();
    world.seen.lock().unwrap().unanswered_sends = 2;
    let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let caller = session_caller(&world, &up, None);
    let error = caller
        .message("brisk-copper-moth", Delivery::Wake, "hello", None, None)
        .await
        .unwrap_err();
    match error {
        CallError::Call(Called::Unanswered { detail }) => {
            assert!(detail.contains("id-1"), "{detail}");
        }
        other => panic!("{other:?}"),
    }
}
