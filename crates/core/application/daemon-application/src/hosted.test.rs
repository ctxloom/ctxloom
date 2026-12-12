//! A child the launcher starts and hosts, over the real aggregates and fakes
//! of the engine, its control and its observations (T18): what it is
//! started with, what its observations record, how its turns are fed, and
//! how it ends.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

use agent_feed_port::MessageDelivery as ChildDelivery;
use agent_feed_port::{ChildMessage, FeedError, Queued};
use angzarr_embedded::v1::{event_page, CommandBook, Cover};
use angzarr_embedded::{CommandBookExt, Payload};
use library_application::{AuthSource, DryRun, Previewed, Sourced};
use run_launcher::fakes::{session_cover, TestEdge};
use run_ports::{
    ChildControl, ChildEngine, ChildError, ChildObservation, ChildSpec, Edge, Ended, Engine,
    EngineError, Exit, HomeFile, PrepareRequest, Prepared, StartedChild, TurnCommand, TurnOutcome,
    TurnOutput, TurnRequest,
};
use runs::{RunEvent, TurnDelivery};
use sessions::{Delivery, SessionEvent, SessionRef};

use crate::{
    child_env_field, ChildHomes, ChildPlans, Daemon, Ears, Folds, HostedEngine, Place, Ports,
    Recording,
};

pub(crate) const OWNER: &str = "5f0c7a52-1111-5111-8111-000000000001";
pub(crate) const CHILD: &str = "5f0c7a52-2222-5222-8222-000000000002";
/// The child's resource name: its project's harp (named in `hosting`) and
/// its own.
const CHILD_NAME: &str = "projects/calm-quiet-heron/sessions/kid";
/// The engine the loop's own tests host children on: one no runner hosts, so the loop plans its children.
const ENGINE: &str = "opencode";

/// The engine a test host hosts its children on: [`ENGINE`], one no runner
/// hosts, so the loop plans them; the runner suite's children run on the
/// engine a runner hosts.
fn engine() -> &'static str {
    match crate::hosted_runner::runner_suite() {
        true => "claude-code",
        false => ENGINE,
    }
}

/// What the child's control was asked.
#[derive(Default)]
pub(crate) struct Asked {
    pub(crate) sent: Vec<(String, ChildDelivery)>,
    clears: usize,
    /// Every clear it was handed, the refused ones too.
    clear_attempts: usize,
    /// Its engine refuses a clear, as one whose conversation is gone does.
    clear_refused: bool,
    /// The id of a message its engine refuses to take, as one that fails
    /// partway through a turn's feed does.
    pub(crate) send_refused: Option<String>,
    /// Its engine holds every message it is sent behind a turn in flight,
    /// as one with a turn running does.
    send_held: bool,
    ends: usize,
}

struct Control(Arc<Mutex<Asked>>);

impl agent_feed_port::AgentFeed for Control {
    fn send(
        &self,
        recorded: agent_feed_port::Recorded,
        _: &agent_feed_port::Queueing,
        message: ChildMessage,
        delivery: ChildDelivery,
    ) -> Result<Queued, agent_feed_port::Unsent> {
        let mut asked = self.0.lock().unwrap();
        if asked.send_refused.as_deref() == Some(message.id.as_str()) {
            return Err(agent_feed_port::Unsent {
                error: FeedError::Closed,
                recorded,
            });
        }
        asked.sent.push((message.id, delivery));
        Ok(match asked.send_held {
            true => Queued::Held,
            false => Queued::Written,
        })
    }

    fn clear(
        &self,
        _: agent_feed_port::Recorded,
        _: &agent_feed_port::Clearing,
    ) -> Result<Queued, FeedError> {
        let mut asked = self.0.lock().unwrap();
        asked.clear_attempts += 1;
        if asked.clear_refused {
            return Err(FeedError::Closed);
        }
        asked.clears += 1;
        Ok(Queued::Written)
    }
}

impl ChildControl for Control {
    fn pid(&self) -> u32 {
        4242
    }

    fn interrupt(&self, _: &agent_feed_port::Cause) -> Result<bool, ChildError> {
        Ok(false)
    }

    fn end(
        &self,
        _: std::time::Duration,
        _: Option<&agent_feed_port::Cause>,
    ) -> Result<Ended, ChildError> {
        self.0.lock().unwrap().ends += 1;
        Ok(Ended {
            exit: Exit {
                code: Some(0),
                signal: None,
            },
            undelivered: Vec::new(),
        })
    }
}

/// The child's observations, as a test pushes them: the iterator ends where
/// the queue is empty, and is read again later.
struct Said(Arc<Mutex<VecDeque<ChildObservation>>>);

impl Iterator for Said {
    type Item = ChildObservation;

    fn next(&mut self) -> Option<ChildObservation> {
        self.0.lock().unwrap().pop_front()
    }
}

/// An engine that prepares one file and starts the scripted child.
#[derive(Default)]
pub(crate) struct Scripted {
    pub(crate) asked: Arc<Mutex<Asked>>,
    /// What the latest child started will say: each start has a queue of its
    /// own (a restart's second incarnation hears none of the first's).
    said: Mutex<Arc<Mutex<VecDeque<ChildObservation>>>>,
    started: Mutex<Vec<ChildSpec>>,
    /// The launch each start was handed (T10).
    launches: Mutex<Vec<run_ports::Launch>>,
    /// What each start was handed to start it with, as the launcher names
    /// the program `who`.
    launchers: Mutex<Vec<String>>,
}

impl Engine for Scripted {
    fn name(&self) -> &str {
        engine()
    }

    /// Its settings (the context), a merge into what its home holds of
    /// `state.json` (as claude's into `.claude.json`), and two seeds.
    fn prepare(&self, request: &PrepareRequest) -> Result<Prepared, EngineError> {
        let mut state = request
            .existing
            .get("state.json")
            .cloned()
            .unwrap_or_default();
        state.extend_from_slice(b"+merged");
        let seed = |rel: &str| HomeFile {
            executable: false,
            rel: rel.to_string(),
            bytes: b"seeded".to_vec(),
        };
        let mut files = vec![
            HomeFile {
                executable: false,
                rel: "settings.json".to_string(),
                bytes: request.context.as_bytes().to_vec(),
            },
            HomeFile {
                executable: false,
                rel: "state.json".to_string(),
                bytes: state,
            },
        ];
        if let Some(permissions) = &request.permissions {
            files.push(HomeFile {
                executable: false,
                rel: "permissions.json".to_string(),
                bytes: permissions.as_bytes().to_vec(),
            });
        }
        let denied = &request.surfaces.0.deny_tools;
        if !denied.is_empty() {
            files.push(HomeFile {
                executable: false,
                rel: "denied.txt".to_string(),
                bytes: denied.join(",").into_bytes(),
            });
        }
        Ok(Prepared {
            files,
            copy_in: Vec::new(),
            seeds: vec![seed("model.json"), seed("kept.json")],
            left_out: Vec::new(),
            context_path: format!("{}/CONTEXT.md", request.home),
            workspace_files: Vec::new(),
        })
    }

    fn merges(&self) -> &'static [&'static str] {
        &["state.json"]
    }

    fn drive_turn(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unreachable!("a hosted child takes no turn command")
    }

    fn finish_turn(&self, _: &TurnOutput) -> TurnOutcome {
        unreachable!("a hosted child takes no turn command")
    }

    fn drive_interactive(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unreachable!("a hosted child is no terminal")
    }
}

impl ChildEngine for Scripted {
    fn deliveries(&self) -> &'static [agent_feed_port::MessageDelivery] {
        &[
            agent_feed_port::MessageDelivery::Wake,
            agent_feed_port::MessageDelivery::Steer,
            agent_feed_port::MessageDelivery::Urgent,
            agent_feed_port::MessageDelivery::Interrupt,
        ]
    }
    /// Its spec's environment as it is, under the configured program.
    fn command(&self, spec: &ChildSpec) -> Result<TurnCommand, ChildError> {
        let mut command = TurnCommand::new(ENGINE);
        command.env = spec.env.clone();
        command.cwd = spec.cwd.clone();
        Ok(command)
    }

    fn stdio(&self) -> run_ports::Stdio {
        run_ports::Stdio::StreamJson
    }

    /// The agent's document under the engine's mark for a child, so a test
    /// tells the child's document from the agent's.
    fn permissions_document(
        &self,
        document: Option<&str>,
        denied: &[run_ports::NativeTool],
    ) -> Option<String> {
        Some(child_document_denying(document, denied))
    }

    fn start(
        &self,
        spec: &ChildSpec,
        launch: &run_ports::Launch,
        launcher: &dyn run_ports::RunnerLauncher,
    ) -> Result<StartedChild, ChildError> {
        self.launchers
            .lock()
            .unwrap()
            .push(launcher.find_program(&TurnCommand::new("who")).unwrap());
        self.started.lock().unwrap().push(spec.clone());
        self.launches.lock().unwrap().push(launch.clone());
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        *self.said.lock().unwrap() = Arc::clone(&queue);
        Ok(StartedChild {
            control: Box::new(Control(Arc::clone(&self.asked))),
            observations: Box::new(Said(queue)),
        })
    }
}

/// A plan of the child on its own engine, asking no credential.
struct Plans;

impl ChildPlans for Plans {
    fn output_root(
        &self,
        project_dir: &str,
        _: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        Ok(format!("{project_dir}/the-outputs"))
    }

    fn preview(
        &self,
        engine: &str,
        _agent: &str,
        _: &str,
        _: &BTreeMap<String, String>,
        _trusted: bool,
    ) -> Result<Previewed, String> {
        Ok(Previewed {
            plan: DryRun {
                agent: String::new(),
                workspace: String::new(),
                runtime: String::new(),
                engine: engine.to_string(),
                profiles: Vec::new(),
                fragments: Vec::new(),
                context: "THE-CONTEXT".to_string(),
                tokens: 0,
                prompt: String::new(),
                findings: Vec::new(),
                axes: (String::new(), "host".to_string()),
                model: "opus".to_string(),
                effort: String::new(),
                permissions: None,
                drive: library_application::Drive {
                    auth: Sourced {
                        value: AuthSource::None,
                        layer: "default".to_string(),
                    },
                    // the engine's environment: a rename the launch applies
                    env: vec![run_ports::EnvEntry {
                        variable: "ACME_TOKEN".to_string(),
                        template: run_ports::EnvTemplate::parse("${env:ACME_SOURCE}").unwrap(),
                    }],
                    ..library_application::Drive::default()
                },
                settings: None,
                settings_agent: String::new(),
                surfaces: Default::default(),
                untrusted: Vec::new(),
                dotenv: Default::default(),
            },
            fatal: Vec::new(),
        })
    }

    fn git_user(&self, _: &str, _: &BTreeMap<String, String>) -> Option<run_ports::GitUser> {
        Some(run_ports::GitUser {
            name: "Alice".to_string(),
            email: "alice@example.com".to_string(),
        })
    }
}

/// What the child's LAUNCH records (T6, owner ruling 2026-11-25): its
/// environment (sealed in the event), where its launcher finds its user's
/// settings, its agent and the launcher's program. The owner's `LaunchChild`
/// carries them; the daemon reads them back from the stream at each start.
#[derive(Clone, Default)]
struct Inputs {
    env: BTreeMap<String, String>,
    launcher: BTreeMap<String, String>,
    agent: String,
    program: Option<crate::Program>,
    /// The workspace axis its launch names; empty, none.
    workspace: String,
    /// The runtime axis its launch names; empty, the host.
    runtime: String,
    /// What its launch grants; none: what an owned child is granted.
    grant: Option<sessions::Grant>,
}

impl Inputs {
    /// A launch of the child's environment `env`, its launcher saying
    /// nothing of its user's settings.
    fn of(env: BTreeMap<String, String>) -> Inputs {
        Inputs::with(env, BTreeMap::new())
    }

    /// A launch of `env` whose launcher ran `program`.
    fn programmed(env: BTreeMap<String, String>, program: Option<crate::Program>) -> Inputs {
        Inputs {
            env,
            launcher: BTreeMap::new(),
            agent: String::new(),
            program,
            workspace: String::new(),
            runtime: String::new(),
            grant: None,
        }
    }

    fn with(env: BTreeMap<String, String>, launcher: BTreeMap<String, String>) -> Inputs {
        Inputs {
            env,
            launcher,
            agent: String::new(),
            program: None,
            workspace: String::new(),
            runtime: String::new(),
            grant: None,
        }
    }

    /// The launch for the agent `reviewer`, its environment `SECRET=v`.
    fn reviewing() -> Inputs {
        Inputs {
            env: BTreeMap::from([("SECRET".to_string(), "v".to_string())]),
            agent: "reviewer".to_string(),
            ..Inputs::default()
        }
    }

    /// The launch these inputs describe, as the daemon records it on the
    /// child's own stream at its hand-off: its secrets sealed as a launch
    /// seals them.
    fn launch(&self, child: &str, harp: &str) -> sessions::AgentLaunch {
        use run_ports::Sealing as _;
        let sealed = |name: &String, value: &String| sessions::ChildEnvEntry {
            name: name.clone(),
            sealed: run_ports::TestSealing
                .seal("calm-otter", &child_env_field(name), value.as_bytes())
                .unwrap(),
            plain: String::new(),
        };
        let plain = |name: &String, value: &String| sessions::ChildEnvEntry {
            name: name.clone(),
            sealed: Vec::new(),
            plain: value.clone(),
        };
        let _ = child;
        sessions::AgentLaunch {
            owner: None,
            harp: harp.to_string(),
            engine: engine().to_string(),
            agent: self.agent.clone(),
            prompt: String::new(),
            env: self.env.iter().map(|(n, v)| sealed(n, v)).collect(),
            settings_places: self.launcher.iter().map(|(n, v)| plain(n, v)).collect(),
            client_program: Some(
                self.program
                    .as_ref()
                    .map(|program| sessions::ChildProgram {
                        name: program.name.clone(),
                        directory: program.dir.clone(),
                    })
                    .unwrap_or_default(),
            ),
            title: None,
            runtime: self.axis_runtime(),
            workspace: self.axis_workspace(),
            grant: Some(
                self.grant
                    .clone()
                    .unwrap_or_else(sessions::owned_child_grant),
            ),
        }
    }

    fn axis_runtime(&self) -> String {
        match self.runtime.is_empty() {
            true => "host".to_string(),
            false => self.runtime.clone(),
        }
    }

    fn axis_workspace(&self) -> String {
        match self.workspace.is_empty() {
            true => "none".to_string(),
            false => self.workspace.clone(),
        }
    }

    /// The owner's `LaunchChild` admitting the child.
    fn command(&self, child: &str) -> sessions::LaunchChild {
        sessions::LaunchChild {
            child_project_id: "calm-otter".to_string(),
            child_session: child.to_string(),
            child_root: "/work".to_string(),
            trust: sessions::TargetTrust {
                same_project: true,
                trusted: true,
            },
            delegation_limit: 16,
            requester: None,
            runtime: self.axis_runtime(),
            workspace: self.axis_workspace(),
            harp: String::new(),
            output_dir: String::new(),
        }
    }
}

/// A file of a project's session directories: its project, harp and path.
type HomeKey = (String, String, String);

/// The session locks held, by `<project>/<harp>`, shared by every clone.
type SessionsHeld = Arc<Mutex<BTreeSet<String>>>;

/// Every project's session directories, in memory, shared by every clone,
/// and the session locks held there.
#[derive(Clone, Default)]
struct Homes(Arc<Mutex<BTreeMap<HomeKey, Vec<u8>>>>, SessionsHeld);

/// A session lock [`Homes`] holds: let go when dropped.
struct HeldSession(SessionsHeld, String);

impl Drop for HeldSession {
    fn drop(&mut self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

impl Homes {
    fn key(project_dir: &str, harp: &str, rel: &str) -> HomeKey {
        (project_dir.to_string(), harp.to_string(), rel.to_string())
    }

    fn put(&self, project_dir: &str, harp: &str, rel: &str, bytes: &[u8]) {
        self.0
            .lock()
            .unwrap()
            .insert(Homes::key(project_dir, harp, rel), bytes.to_vec());
    }

    fn text(&self, project_dir: &str, harp: &str, rel: &str) -> Option<String> {
        self.0
            .lock()
            .unwrap()
            .get(&Homes::key(project_dir, harp, rel))
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }
}

/// One project's session directories of [`Homes`].
struct ProjectHomes(Homes, String);

impl run_ports::SessionRecords for ProjectHomes {
    fn dir(&self, harp: &str) -> String {
        format!("/home/u/.ctxloom/projects/{}/sessions/{harp}", self.1)
    }

    fn write(
        &mut self,
        harp: &str,
        rel: &str,
        bytes: &[u8],
    ) -> Result<(), run_ports::RecordsError> {
        self.0.put(&self.1, harp, rel, bytes);
        Ok(())
    }

    fn write_executable(
        &mut self,
        harp: &str,
        rel: &str,
        bytes: &[u8],
    ) -> Result<(), run_ports::RecordsError> {
        self.write(harp, rel, bytes)
    }

    fn append(
        &mut self,
        harp: &str,
        rel: &str,
        bytes: &[u8],
    ) -> Result<(), run_ports::RecordsError> {
        let mut all = self
            .0
            .text(&self.1, harp, rel)
            .unwrap_or_default()
            .into_bytes();
        all.extend_from_slice(bytes);
        self.0.put(&self.1, harp, rel, &all);
        Ok(())
    }

    fn read(&mut self, harp: &str, rel: &str) -> Result<Option<Vec<u8>>, run_ports::RecordsError> {
        Ok(self
            .0
             .0
            .lock()
            .unwrap()
            .get(&Homes::key(&self.1, harp, rel))
            .cloned())
    }

    fn exists(&mut self, harp: &str) -> bool {
        self.0
             .0
            .lock()
            .unwrap()
            .keys()
            .any(|(p, h, _)| *p == self.1 && h == harp)
    }
}

impl ChildHomes for Homes {
    fn records(&self, project_id: &str) -> Box<dyn run_ports::SessionRecords> {
        Box::new(ProjectHomes(self.clone(), project_id.to_string()))
    }

    fn hold_session(&self, project_id: &str, harp: &str) -> Result<run_ports::HeldLock, String> {
        let key = format!("{project_id}/{harp}");
        if !self.1.lock().unwrap().insert(key.clone()) {
            return Err(format!("{key} is held"));
        }
        Ok(run_ports::HeldLock::new(
            format!("/home/u/.ctxloom/projects/{project_id}/locks/{harp}.lock"),
            HeldSession(Arc::clone(&self.1), key),
        ))
    }

    fn leave_session_lock(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// A child's observations, as the launcher hands them to its ears.
type Observations = Box<dyn Iterator<Item = ChildObservation> + Send>;

/// What the ears were told to listen to: a run's observations and what
/// records each.
type Listened = Vec<(String, Observations, Box<dyn Recording>)>;

thread_local! {
    /// The children the daemon of this test thread has its ears on. Each test
    /// runs in a thread of its own, so what is listened to here is its own.
    static LISTENED: std::cell::RefCell<Listened> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Ears that keep each child's observations and its recording, until the
/// test's round hears them ([`hear`]), as the root's pump hears them as they
/// come.
pub(crate) struct Listening;

impl Ears for Listening {
    fn listen(
        &self,
        run: String,
        observations: Box<dyn Iterator<Item = ChildObservation> + Send>,
        recording: Box<dyn Recording>,
    ) {
        LISTENED.with(|listened| listened.borrow_mut().push((run, observations, recording)));
    }
}

/// Hand every observation the children have said so far to its recording.
/// Whether there was one.
pub(crate) async fn hear() -> bool {
    let mut listened = LISTENED.with(|listened| std::mem::take(&mut *listened.borrow_mut()));
    let mut heard = false;
    for (_, observations, recording) in &mut listened {
        for observation in observations.by_ref() {
            heard = true;
            recording.record(observation).await;
        }
    }
    LISTENED.with(|kept| {
        let mut kept = kept.borrow_mut();
        listened.append(&mut kept);
        *kept = listened;
    });
    // A runner's records of what its engine took are written as its outbox
    // drains, like what its engine says.
    crate::hosted_runner::drain().await || heard
}

/// The daemon's lease holder in these tests, its start's id and how long its
/// leases last.
const HOLDER: &str = "daemon:1";
const LEASE_SECONDS: u32 = 30;
/// The daemon started after it was killed.
const NEXT_HOLDER: &str = "daemon:2";

pub(crate) struct World {
    pub(crate) edge: Arc<TestEdge>,
    pub(crate) engine: Arc<Scripted>,
    homes: Homes,
    daemon: Daemon<TestEdge>,
    /// The daemon's clock, which a test moves (OD-54).
    clock: Moving,
    /// What the daemon said in its log.
    said: Arc<Mutex<Vec<String>>>,
    /// What each child launched through [`World::mint`] is launched with.
    inputs: Inputs,
    /// The distill writes the loop made, in order.
    distilled: Arc<Mutex<Vec<daemon_board::DistillDue>>>,
}

/// A clock a test moves by hand: never the time of day.
#[derive(Clone, Default)]
struct Moving(Arc<Mutex<std::time::Duration>>);

impl Moving {
    fn pass(&self, by: std::time::Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl crate::Monotonic for Moving {
    fn now(&self) -> std::time::Duration {
        *self.0.lock().unwrap()
    }
}

impl World {
    fn new(plans: Box<dyn ChildPlans>) -> World {
        World::built(
            plans,
            Inputs::of(BTreeMap::from([
                ("PATH".to_string(), "/usr/bin".to_string()),
                ("SECRET".to_string(), "v".to_string()),
            ])),
        )
    }

    /// A world whose children are launched with `inputs`.
    fn built(plans: Box<dyn ChildPlans>, inputs: Inputs) -> World {
        World::built_within(plans, inputs, None)
    }

    /// [`World::built`], its hand-over's period `period` when one is given.
    fn built_within(
        plans: Box<dyn ChildPlans>,
        inputs: Inputs,
        period: Option<std::time::Duration>,
    ) -> World {
        let edge = Arc::new(TestEdge::new());
        let engine = Arc::new(Scripted::default());
        let homes = Homes::default();
        let clock = Moving::default();
        let said = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&said);
        let distilled = Arc::new(Mutex::new(Vec::new()));
        let daemon = Daemon::new(Ports {
            edge: Arc::clone(&edge),
            engines: vec![HostedEngine {
                engine: engine.clone(),
                child: engine.clone(),
                transcripts: Arc::new(|_| Some("/t".to_string())),
                for_launch: None,
            }],
            plans,
            sealing: Arc::new(run_ports::TestSealing),
            homes: Box::new(homes.clone()),
            ears: Box::new(Listening),
            holder: HOLDER.to_string(),
            lease_seconds: LEASE_SECONDS,
            place: Place {
                home: "/home/u".to_string(),
                program_dir: Some("/opt/ctx".to_string()),
                os: "linux".to_string(),
                user_home: None,
            },
            folds: Folds {
                launches: edge.launches(),
                ..Folds::default()
            },
            say: Box::new(move |line: &str| log.lock().unwrap().push(line.to_string())),
        })
        .clocked(Arc::new(clock.clone()))
        .distilling(Arc::new(Distilled {
            edge: Arc::clone(&edge),
            asked: Arc::clone(&distilled),
        }));
        let daemon = crate::hosted_runner::hosting_of(daemon, &edge);
        let daemon = match period {
            Some(period) => daemon.handing_over_within(period),
            None => daemon,
        };
        World {
            edge,
            engine,
            homes,
            daemon,
            clock,
            said,
            inputs,
            distilled,
        }
    }

    /// One round: what the children said is recorded first, as their pumps
    /// record it as it comes, then the daemon's round. Whether either did
    /// anything.
    pub(crate) async fn tick(&mut self) -> bool {
        let heard = hear().await;
        let mut did = self
            .daemon
            .tick(&self.edge.store, self.edge.catalog(), false)
            .await;
        if heard {
            // What was recorded is on the board a round later, as in the loop.
            did |= self
                .daemon
                .tick(&self.edge.store, self.edge.catalog(), false)
                .await;
        }
        heard || did
    }

    /// The project named `calm-quiet-heron`, as a registration names it.
    async fn name_project(&self) {
        let named = projects::ProjectCommand::from(projects::NameProject {
            project_id: "calm-otter".to_string(),
            harp: "calm-quiet-heron".to_string(),
        });
        let cover = Cover {
            domain: projects::PROJECTS_DOMAIN.to_string(),
            root: Some(sessions::project_id_root("calm-otter")),
            edition: None,
        };
        self.edge
            .handle(CommandBook::command_of(cover, &named))
            .await
            .unwrap();
    }

    pub(crate) async fn handle(&self, session: &str, command: impl Into<sessions::SessionCommand>) {
        let book = CommandBook::command_of(session_cover(session), &command.into());
        self.edge.handle(book).await.unwrap();
    }

    /// The daemon's hand-off: `child`'s own launch recorded on its own
    /// stream, before its owner admits it.
    async fn record_launch(&self, child: &str, launch: sessions::AgentLaunch) {
        let book = sessions::agent_launch_book(child, launch).unwrap();
        self.edge.handle(book).await.unwrap();
    }

    /// What the daemon's launch does: the hand-off records the child's
    /// launch, then `owner` admits the child.
    async fn launch(&self, owner: &str, child: &str, harp: &str) {
        self.record_launch(child, self.inputs.launch(child, harp))
            .await;
        self.handle(owner, self.inputs.command(child)).await;
    }

    /// `session` named `harp`: a child of `owner` is LAUNCHED by it, as the
    /// daemon's launch makes it (its inputs on its own `AgentLaunched`, its
    /// owner's admission, its mint by the launch policy on the next ticks);
    /// one with no owner is minted.
    async fn mint(&mut self, session: &str, harp: &str, owner: Option<&str>) {
        if let Some(owner) = owner {
            self.launch(owner, session, harp).await;
            if crate::hosted_runner::runner_suite() {
                // A runner-hosted child is minted by the child-mint policies,
                // which claim only a harp that is a name (these tests' `kid`
                // is not one): the owner's admission is held as the policies
                // leave it, and the child is minted as they would.
                self.handle(
                    session,
                    sessions::MintSession {
                        harp: harp.to_string(),
                        project_id: "calm-otter".to_string(),
                        project_dir: "/work".to_string(),
                        output_dir: "/work/out".to_string(),
                        engine: engine().to_string(),
                        origin: sessions::Origin::Agent,
                        started_at: None,
                        depth: 1,
                        owner: Some(here(owner)),
                        workspace: String::new(),
                        title: None,
                        runtime: String::new(),
                    },
                )
                .await;
            }
            // The launch policy mints the child on the daemon's next round.
            self.tick().await;
            return;
        }
        self.handle(
            session,
            sessions::MintSession {
                harp: harp.to_string(),
                project_id: "calm-otter".to_string(),
                project_dir: "/work".to_string(),
                output_dir: "/work/out".to_string(),
                engine: engine().to_string(),
                origin: sessions::Origin::Agent,
                started_at: None,
                depth: u32::from(owner.is_some()),
                owner: owner.map(here),
                workspace: String::new(),
                title: None,
                runtime: String::new(),
            },
        )
        .await;
        // A primary is told of its children only while someone watches it.
        self.edge
            .handle(sessions::watch_opened_book(session, "test-watcher").unwrap())
            .await
            .unwrap();
    }

    /// A child of the owner, hosted.
    pub(crate) async fn hosting() -> World {
        let mut world = World::new(Box::new(Plans));
        world.name_project().await;
        world.mint(OWNER, "boss", None).await;
        world.mint(CHILD, "kid", Some(OWNER)).await;
        world.tick().await;
        assert_eq!(world.daemon.hosting(), 1, "hosted");
        world
    }

    pub(crate) fn say(&self, observation: ChildObservation) {
        self.engine
            .said
            .lock()
            .unwrap()
            .lock()
            .unwrap()
            .push_back(observation);
    }

    pub(crate) async fn session_events(&self, session: &str) -> Vec<SessionEvent> {
        events(&self.edge, &session_cover(session))
            .await
            .into_iter()
            .map(|any| SessionEvent::from_any(&any).unwrap())
            .collect()
    }

    pub(crate) async fn run_events(&self) -> Vec<RunEvent> {
        self.events_of_run(1).await
    }

    /// The events of the run of the child's `incarnation`.
    async fn events_of_run(&self, incarnation: u32) -> Vec<RunEvent> {
        let cover = Cover {
            domain: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(CHILD, incarnation)),
            edition: None,
        };
        events(&self.edge, &cover)
            .await
            .into_iter()
            .map(|any| RunEvent::from_any(&any).unwrap())
            .collect()
    }
}

fn here(session: &str) -> SessionRef {
    SessionRef {
        project_id: "calm-otter".to_string(),
        session: session.to_string(),
    }
}

async fn events(edge: &TestEdge, cover: &Cover) -> Vec<angzarr_embedded::Any> {
    edge.events(cover, 0)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|page| match page.body {
            Some(event_page::Body::Event(any)) => Some(any),
            _ => None,
        })
        .collect()
}

/// T18: a child is started on its engine, its session home prepared in its
/// project, with its launcher's environment, ctxloom's home, `PATH` led by the
/// program's directory, and the run's own hook variables; its start is
/// recorded on its run with the pid the spawn gave.
#[tokio::test]
async fn a_child_is_started_with_its_launchers_environment_and_the_runs_hooks() {
    let world = World::hosting().await;
    let started = world.engine.started.lock().unwrap().clone();
    let [spec] = started.as_slice() else {
        panic!("one start: {started:?}");
    };
    assert_eq!(
        spec.home,
        "/home/u/.ctxloom/projects/calm-otter/sessions/kid/home"
    );
    assert_eq!(spec.model, "opus");
    assert_eq!(spec.env.get("SECRET").map(String::as_str), Some("v"));
    assert_eq!(
        spec.env.get("PATH").map(String::as_str),
        Some("/opt/ctx:/usr/bin")
    );
    assert_eq!(
        spec.env
            .get(run_ports::DATA_DIR_VARIABLE)
            .map(String::as_str),
        Some("/home/u")
    );
    // s3-Q3: the one variable is the child's resource name; no harp
    // variable beside it.
    assert!(!spec.env.contains_key("CTXLOOM_SESSION_HARP"));
    assert_eq!(
        spec.env
            .get(run_ports::SESSION_VARIABLE)
            .map(String::as_str),
        Some(CHILD_NAME)
    );
    // Slice 4 U7: its hooks are told its run, and no listener (they find
    // the daemon by its discovery file, with the user bearer).
    assert!(spec.env.contains_key(run_ports::RUN_VARIABLE));
    // R9: its MCP server is told the limit its launch's grant names.
    assert_eq!(
        spec.env
            .get(run_ports::DELEGATION_LIMIT_VARIABLE)
            .map(String::as_str),
        Some("16")
    );
    for name in run_ports::LISTENER_VARIABLES {
        assert!(!spec.env.contains_key(name), "{name}");
    }
    assert_eq!(
        world
            .homes
            .text("calm-otter", "kid", "home/settings.json")
            .as_deref(),
        Some("THE-CONTEXT")
    );
    let started: Vec<u32> = world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::RunnerStartedRecorded(started) => Some(started.pid),
            _ => None,
        })
        .collect();
    assert_eq!(started, [4242], "recorded on the child's own run");
}

/// The spec a child is started with, by a daemon on `os` with the user's
/// home `user_home`, whose launcher sent `path` as its `PATH`.
async fn started_on(os: &str, path: &str, user_home: Option<&str>) -> run_ports::ChildSpec {
    let mut world = World::new(Box::new(Plans));
    world.inputs = Inputs::of(BTreeMap::from([("PATH".to_string(), path.to_string())]));
    world.daemon = Daemon::new(Ports {
        edge: Arc::clone(&world.edge),
        engines: vec![HostedEngine {
            engine: world.engine.clone(),
            child: world.engine.clone(),
            transcripts: Arc::new(|_| None),
            for_launch: None,
        }],
        plans: Box::new(Plans),
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(Homes::default()),
        ears: Box::new(Listening),
        holder: HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u".to_string(),
            program_dir: Some("/opt/ctx".to_string()),
            os: os.to_string(),
            user_home: user_home.map(str::to_string),
        },
        folds: Folds {
            launches: world.edge.launches(),
            ..Folds::default()
        },
        say: Box::new(|_| {}),
    });
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    let started = world.engine.started.lock().unwrap().clone();
    started[0].clone()
}

/// A launcher that sent no `PATH`: the program's directory is the whole of it.
#[tokio::test]
async fn a_child_given_no_path_is_given_the_programs_directory_alone() {
    let spec = started_on("linux", "", None).await;
    assert_eq!(spec.env.get("PATH").map(String::as_str), Some("/opt/ctx"));
    assert_eq!(spec.user_home, None);
}

/// On Windows the program's directory leads the `PATH` joined as Windows
/// joins it, and the user's home the root resolved (`USERPROFILE` there) is
/// the child's, as a value, never its environment's `HOME`.
#[tokio::test]
async fn a_childs_path_is_joined_as_its_platform_joins_it_and_it_is_told_her_home() {
    let spec = started_on("windows", r"C:\Windows", Some(r"C:\Users\her")).await;
    assert_eq!(
        spec.env.get("PATH").map(String::as_str),
        Some(r"/opt/ctx;C:\Windows")
    );
    assert_eq!(spec.user_home.as_deref(), Some(r"C:\Users\her"));
}

/// A finder that finds every program at `/found/<name>`; it starts nothing.
struct Finds;

impl run_ports::RunnerLauncher for Finds {
    fn launch_piped(
        &self,
        _: &run_ports::TurnCommand,
    ) -> Result<run_ports::PipedProcess, run_ports::LaunchFailure> {
        unreachable!("this fake hosts no piped process")
    }

    fn launch(
        &self,
        _: &TurnCommand,
        _: &run_ports::Limits,
    ) -> Result<Box<dyn run_ports::Running>, run_ports::LaunchFailure> {
        unreachable!("a child is started by its engine")
    }

    fn launch_terminal(
        &self,
        _: &TurnCommand,
    ) -> Result<Box<dyn run_ports::Running>, run_ports::LaunchFailure> {
        unreachable!("a child is started by its engine")
    }

    fn find_program(&self, command: &TurnCommand) -> Result<String, run_ports::ProgramNotFound> {
        Ok(format!("/found/{}", command.program))
    }
}

/// T10: a hosted child is made by the one launch: its engine's command with
/// the engine's environment entries applied (never over the HOME and PATH the
/// daemon sets), its program found, and it is started as made.
#[tokio::test]
async fn a_hosted_childs_launch_has_its_program_found_and_its_entries_applied() {
    let mut world = World::new(Box::new(Plans));
    world.inputs = Inputs::of(BTreeMap::from([
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("ACME_SOURCE".to_string(), "acme".to_string()),
    ]));
    world.daemon = Daemon::new(Ports {
        edge: Arc::clone(&world.edge),
        engines: vec![HostedEngine {
            engine: world.engine.clone(),
            child: world.engine.clone(),
            transcripts: Arc::new(|_| None),
            for_launch: None,
        }],
        plans: Box::new(Plans),
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(Homes::default()),
        ears: Box::new(Listening),
        holder: HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u".to_string(),
            program_dir: Some("/opt/ctx".to_string()),
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            launches: world.edge.launches(),
            ..Folds::default()
        },
        say: Box::new(|_| {}),
    })
    .finding(Arc::new(Finds));
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    let launches = world.engine.launches.lock().unwrap().clone();
    let [launch] = launches.as_slice() else {
        panic!("one start: {launches:?}");
    };
    assert_eq!(launch.kind, run_ports::LaunchKind::Child);
    assert_eq!(launch.program, format!("/found/{ENGINE}"));
    assert_eq!(
        launch.env.get("ACME_TOKEN").map(String::as_str),
        Some("acme")
    );
    assert_eq!(
        launch.env.get("PATH").map(String::as_str),
        Some("/opt/ctx:/usr/bin")
    );
    assert_eq!(
        launch.session_home,
        "/home/u/.ctxloom/projects/calm-otter/sessions/kid/home"
    );
    assert_eq!(launch.at.harp, "kid");
}

/// A finder that finds no program on any PATH.
struct FindsNothing;

impl FindsNothing {
    fn missing(program: &str) -> run_ports::ProgramNotFound {
        run_ports::ProgramNotFound {
            program: program.to_string(),
            names: vec![program.to_string()],
            dirs: vec!["/usr/bin".to_string()],
        }
    }
}

impl run_ports::RunnerLauncher for FindsNothing {
    fn launch_piped(
        &self,
        _: &run_ports::TurnCommand,
    ) -> Result<run_ports::PipedProcess, run_ports::LaunchFailure> {
        unreachable!("this fake hosts no piped process")
    }

    fn launch(
        &self,
        _: &TurnCommand,
        _: &run_ports::Limits,
    ) -> Result<Box<dyn run_ports::Running>, run_ports::LaunchFailure> {
        unreachable!("nothing is started")
    }

    fn launch_terminal(
        &self,
        _: &TurnCommand,
    ) -> Result<Box<dyn run_ports::Running>, run_ports::LaunchFailure> {
        unreachable!("nothing is started")
    }

    fn find_program(&self, command: &TurnCommand) -> Result<String, run_ports::ProgramNotFound> {
        Err(Self::missing(&command.program))
    }
}

/// A hosted child whose launch prepares nothing ends its run launch-failed
/// carrying the cause as its code and args, not only as the English detail.
#[tokio::test]
async fn a_hosted_child_that_cannot_be_prepared_ends_its_run_with_the_causes_code_and_args() {
    use coded_diagnostic::Diagnostic;
    let mut world = World::new(Box::new(Plans));
    world.daemon = Daemon::new(Ports {
        edge: Arc::clone(&world.edge),
        engines: vec![HostedEngine {
            engine: world.engine.clone(),
            child: world.engine.clone(),
            transcripts: Arc::new(|_| None),
            for_launch: None,
        }],
        plans: Box::new(Plans),
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(Homes::default()),
        ears: Box::new(Listening),
        holder: HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u".to_string(),
            program_dir: Some("/opt/ctx".to_string()),
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            launches: world.edge.launches(),
            ..Folds::default()
        },
        say: Box::new(|_| {}),
    })
    .finding(Arc::new(FindsNothing));
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    let cause = FindsNothing::missing(ENGINE);
    let ended = world
        .run_events()
        .await
        .into_iter()
        .find_map(|event| match event {
            RunEvent::RunEnded(ended) => Some(ended),
            _ => None,
        })
        .expect("the run ended");
    assert_eq!(ended.cause, runs::EndCause::LaunchFailed);
    assert_eq!(ended.code, cause.code());
    assert!(
        ended
            .args
            .iter()
            .any(|a| a.name == "program" && a.text == ENGINE),
        "{:?}",
        ended.args
    );
}

/// A plan of the child whose agent wrote a permissions document.
struct Permitted;

/// The document `Permitted`'s agent wrote, as it wrote it.
const DOCUMENT: &str = r#"{"defaultMode":"plan","allow":["Bash(ls)"]}"#;

/// What an owned child's grant denies by default.
const OWNED_DENIED: [run_ports::NativeTool; 2] = [
    run_ports::NativeTool::NativeMessaging,
    run_ports::NativeTool::Subagents,
];

/// What [`Scripted`] gives a hosted child of the agent's `document`.
fn child_document(document: Option<&str>) -> String {
    child_document_denying(document, &OWNED_DENIED)
}

/// [`child_document`] for a grant denying `denied`: what an owned child is
/// denied by default is left out of the mark, so the default reads as it
/// always did.
fn child_document_denying(document: Option<&str>, denied: &[run_ports::NativeTool]) -> String {
    let mark = match denied == OWNED_DENIED {
        true => String::new(),
        false => format!("|denied={denied:?}"),
    };
    format!("child:{}{mark}", document.unwrap_or("none"))
}

impl ChildPlans for Permitted {
    fn output_root(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        Plans.output_root(project_dir, env)
    }

    fn preview(
        &self,
        engine: &str,
        _agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, String> {
        let mut previewed = Plans.preview(engine, "", project_dir, env, trusted)?;
        previewed.plan.permissions = Some(DOCUMENT.to_string());
        Ok(previewed)
    }

    fn git_user(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Option<run_ports::GitUser> {
        Plans.git_user(project_dir, env)
    }
}

/// Rulings 133-137 and the owner's ruling of 2026-12-02: a hosted child's
/// session home is prepared with its agent's own permissions document for the
/// engine as the engine gives it to a child (`ChildEngine::permissions_document`,
/// claude's denying its own messaging and subagents), with no document too.
#[tokio::test]
async fn a_hosted_childs_home_is_prepared_with_its_agents_permissions_as_a_childs() {
    let mut world = World::new(Box::new(Permitted));
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "hosted");
    assert_eq!(
        world
            .homes
            .text("calm-otter", "kid", "home/permissions.json"),
        Some(child_document(Some(DOCUMENT)))
    );
    let plain = World::hosting().await;
    assert_eq!(
        plain
            .homes
            .text("calm-otter", "kid", "home/permissions.json"),
        Some(child_document(None)),
        "no document of the agent's: the engine's for a child alone"
    );
}

/// Step 9 (owner ruling 2026-11-17): a hosted child's run journals what it
/// was given, its servers by name (ctxloom's own) and its agent's document as
/// the engine gives it to a child (owner ruling 2026-12-02), in its
/// RunEnqueued.
#[tokio::test]
async fn a_hosted_childs_run_journals_what_it_was_given() {
    let mut world = World::new(Box::new(Permitted));
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    let grant = world
        .run_events()
        .await
        .into_iter()
        .find_map(|event| match event {
            RunEvent::RunEnqueued(enqueued) => Some(enqueued.grant),
            _ => None,
        })
        .expect("the child's run is enqueued");
    assert_eq!(
        grant,
        Some(runs::Grant {
            mcp_servers: vec!["ctxloom".to_string()],
            permissions: child_document(Some(DOCUMENT)),
        })
    );
}

/// A plan of the child whose run agent denies a tool.
struct Surfaced;

impl ChildPlans for Surfaced {
    fn output_root(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        Plans.output_root(project_dir, env)
    }

    fn preview(
        &self,
        engine: &str,
        _agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, String> {
        let mut previewed = Plans.preview(engine, "", project_dir, env, trusted)?;
        previewed.plan.surfaces.deny_tools = vec!["Bash".to_string()];
        Ok(previewed)
    }

    fn git_user(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Option<run_ports::GitUser> {
        Plans.git_user(project_dir, env)
    }
}

/// Merge item 3 (main into the daemon line, 2026-11-13; the owner's "one
/// session-setup path"): a hosted child is set up by the one function every
/// launch is, so its home is prepared with its run agent's surfaces, and its
/// engine is told the live project as CTXLOOM_ROOT.
#[tokio::test]
async fn a_hosted_child_is_set_up_with_its_surfaces_and_told_the_project() {
    let mut world = World::new(Box::new(Surfaced));
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "hosted");
    assert_eq!(
        world
            .homes
            .text("calm-otter", "kid", "home/denied.txt")
            .as_deref(),
        Some("Bash")
    );
    let started = world.engine.started.lock().unwrap().clone();
    let [spec] = started.as_slice() else {
        panic!("one start: {started:?}");
    };
    assert_eq!(
        spec.env.get(run_ports::ROOT_VARIABLE).map(String::as_str),
        Some("/work")
    );
    assert_eq!(spec.cwd.as_deref(), Some("/work"), "no axis: the project");
}

/// T21: each launch's engine is composed for it, from where ITS launcher
/// finds its user's settings (S7), never once for the daemon: the child is
/// prepared and started with the engine so composed.
#[tokio::test]
async fn each_launch_is_composed_from_its_launchers_places() {
    let mut world = World::new(Box::new(Plans));
    let composed = Arc::new(Scripted::default());
    let asked: Arc<Mutex<Vec<BTreeMap<String, String>>>> = Arc::default();
    let for_launch: crate::ForLaunch = {
        let (composed, asked) = (Arc::clone(&composed), Arc::clone(&asked));
        Arc::new(
            move |launcher: &BTreeMap<String, String>, _: Option<&crate::Program>| {
                asked.lock().unwrap().push(launcher.clone());
                let engine: Arc<dyn Engine> = composed.clone();
                let child: Arc<dyn ChildEngine> = composed.clone();
                (engine, child)
            },
        )
    };
    let launcher = BTreeMap::from([(
        "CLAUDE_CONFIG_DIR".to_string(),
        "/home/alice/.claude-work".to_string(),
    )]);
    world.inputs = Inputs::with(
        BTreeMap::from([("PATH".to_string(), "/usr/bin".to_string())]),
        launcher.clone(),
    );
    world.daemon = Daemon::new(Ports {
        edge: Arc::clone(&world.edge),
        engines: vec![HostedEngine {
            engine: world.engine.clone(),
            child: world.engine.clone(),
            transcripts: Arc::new(|_| None),
            for_launch: Some(for_launch),
        }],
        plans: Box::new(Plans),
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(world.homes.clone()),
        ears: Box::new(Listening),
        holder: HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u".to_string(),
            program_dir: None,
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            launches: world.edge.launches(),
            ..Folds::default()
        },
        say: Box::new(|_| {}),
    });
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(*asked.lock().unwrap(), [launcher]);
    assert_eq!(
        composed.started.lock().unwrap().len(),
        1,
        "started composed"
    );
    assert!(
        world.engine.started.lock().unwrap().is_empty(),
        "never the engine composed once"
    );
    let started = composed.started.lock().unwrap().clone();
    assert!(
        !started[0].env.contains_key("CLAUDE_CONFIG_DIR"),
        "where her settings are is never the child's"
    );
}

/// The programs a hosted child's launch was composed with, and the
/// environment it was started in, its hand-off's launcher having run
/// `program` and the daemon's own program being in `/daemon/bin`.
async fn launched_running(
    program: Option<crate::Program>,
) -> (Vec<Option<crate::Program>>, BTreeMap<String, String>) {
    let mut world = World::new(Box::new(Plans));
    let composed = Arc::new(Scripted::default());
    let asked: Arc<Mutex<Vec<Option<crate::Program>>>> = Arc::default();
    let for_launch: crate::ForLaunch = {
        let (composed, asked) = (Arc::clone(&composed), Arc::clone(&asked));
        Arc::new(
            move |_: &BTreeMap<String, String>, program: Option<&crate::Program>| {
                asked.lock().unwrap().push(program.cloned());
                let engine: Arc<dyn Engine> = composed.clone();
                let child: Arc<dyn ChildEngine> = composed.clone();
                (engine, child)
            },
        )
    };
    world.inputs = Inputs::programmed(
        BTreeMap::from([("PATH".to_string(), "/usr/bin".to_string())]),
        program,
    );
    world.daemon = Daemon::new(Ports {
        edge: Arc::clone(&world.edge),
        engines: vec![HostedEngine {
            engine: world.engine.clone(),
            child: world.engine.clone(),
            transcripts: Arc::new(|_| None),
            for_launch: Some(for_launch),
        }],
        plans: Box::new(Plans),
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(world.homes.clone()),
        ears: Box::new(Listening),
        holder: HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u".to_string(),
            program_dir: Some("/daemon/bin".to_string()),
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            launches: world.edge.launches(),
            ..Folds::default()
        },
        say: Box::new(|_| {}),
    });
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    let started = composed.started.lock().unwrap().clone();
    assert_eq!(started.len(), 1, "started composed");
    let asked = asked.lock().unwrap().clone();
    (asked, started[0].env.clone())
}

/// Owner, 2026-11-18: a hosted child runs its LAUNCHER's program, not the
/// daemon's: its engine is composed calling it (its hooks, its statusline)
/// and its engine's PATH leads with the launcher's directory.
#[tokio::test]
async fn a_hosted_child_runs_its_launchers_program() {
    let program = crate::Program {
        name: "ctxloom-dev".to_string(),
        dir: "/opt/client/bin".to_string(),
    };
    let (asked, env) = launched_running(Some(program.clone())).await;
    assert_eq!(asked, [Some(program)]);
    assert_eq!(env["PATH"], "/opt/client/bin:/usr/bin");
}

/// A launcher that named no program leaves the daemon's own: its directory
/// leads the child's PATH.
#[tokio::test]
async fn a_hosted_child_whose_launcher_named_no_program_runs_the_daemons() {
    let (asked, env) = launched_running(None).await;
    assert_eq!(asked, [None]);
    assert_eq!(env["PATH"], "/daemon/bin:/usr/bin");
}

/// What the child says is recorded as its run's facts: its engine's session
/// bound (its transcript where the engine keeps them), and its exit, which
/// ends its run and its incarnation and lets it go. A round that heard
/// something did something; one that heard nothing and had nothing to do
/// did not.
#[tokio::test]
async fn what_a_child_says_is_recorded_and_its_exit_ends_it() {
    let mut world = World::hosting().await;
    assert!(!world.tick().await, "nothing heard, nothing to do");
    world.say(ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    assert!(world.tick().await, "heard");
    let bound: Vec<(String, String)> = world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::EngineSessionBound(bound) => {
                Some((bound.native_id, bound.transcript_path))
            }
            _ => None,
        })
        .collect();
    assert_eq!(bound, [("n1".to_string(), "/t/n1.jsonl".to_string())]);
    world.say(ChildObservation::Exited {
        exit: Exit {
            code: None,
            signal: Some(9),
        },
        detail: String::new(),
    });
    world.tick().await;
    let exited: Vec<(runs::EndCause, Option<i32>)> = world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::RunEnded(ended) => Some((ended.cause, ended.exit_code)),
            _ => None,
        })
        .collect();
    // Killed by a signal: no code of its own, recorded as -1.
    assert_eq!(exited, [(runs::EndCause::RunnerExit, Some(-1))]);
    let ended: Vec<(u32, String)> = world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(ended) => Some((ended.incarnation, ended.cause)),
            _ => None,
        })
        .collect();
    assert_eq!(ended, [(1, "runner-exit".to_string())]);
    assert_eq!(world.daemon.hosting(), 0, "let go");
}

/// Owner 2026-11-15 (clears captured, typed): a child's clear is in its
/// run's record (what the engine did is the run's), and the bind of the
/// conversation after it in its session's; a clear that names no
/// conversation records neither.
#[tokio::test]
async fn a_childs_clear_is_recorded_before_the_bind_of_its_new_conversation() {
    let mut world = World::hosting().await;
    world.say(ChildObservation::Cleared {
        native_id: Some("n2".to_string()),
    });
    world.say(ChildObservation::Cleared { native_id: None });
    world.tick().await;
    let cleared: Vec<String> = world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::ConversationCleared(cleared) => Some(format!(
                "clear {} {}",
                cleared.native_session, cleared.trigger
            )),
            _ => None,
        })
        .collect();
    assert_eq!(cleared, ["clear n2 clear"]);
    let bound: Vec<String> = world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::EngineSessionBound(bound) => Some(format!("bind {}", bound.native_id)),
            _ => None,
        })
        .collect();
    assert_eq!(bound, ["bind n2"]);
}

/// A turn queued on the hosted run is fed to its child once: the message that
/// starts it with its own delivery, the rest joined to it as steers.
#[tokio::test]
async fn a_queued_turn_is_fed_its_first_message_then_the_rest_joined() {
    let mut world = World::hosting().await;
    let send = |id: &str, delivery| sessions::SendMessage {
        message_id: id.to_string(),
        delivery,
        text: format!("text of {id}"),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
    };
    world.handle(CHILD, send("m-wake", Delivery::Wake)).await;
    world.handle(CHILD, send("m-steer", Delivery::Steer)).await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        world.engine.asked.lock().unwrap().sent,
        [
            ("m-wake".to_string(), ChildDelivery::Wake),
            ("m-steer".to_string(), ChildDelivery::Steer),
        ]
    );
}

/// Rule 6, R2 (owner rulings 2026-12-04): a feed that fails on the second of
/// three messages resumes at the second on the next round; the first, which
/// the child took, is not sent to its LLM again. The failed send is forced
/// (the engine refuses `m2` for three rounds), never timed.
#[tokio::test]
async fn a_partial_feed_resumes_from_the_first_unsent_message() {
    let mut world = World::hosting().await;
    let send = |id: &str, delivery| sessions::SendMessage {
        message_id: id.to_string(),
        delivery,
        text: format!("text of {id}"),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
    };
    world.engine.asked.lock().unwrap().send_refused = Some("m2".to_string());
    world.handle(CHILD, send("m1", Delivery::Wake)).await;
    world.handle(CHILD, send("m2", Delivery::Steer)).await;
    world.handle(CHILD, send("m3", Delivery::Steer)).await;
    for _ in 0..4 {
        world.tick().await;
    }
    world.engine.asked.lock().unwrap().send_refused = None;
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        world.engine.asked.lock().unwrap().sent,
        [
            ("m1".to_string(), ChildDelivery::Wake),
            ("m2".to_string(), ChildDelivery::Steer),
            ("m3".to_string(), ChildDelivery::Steer),
        ]
    );
}

/// A message to the child, with `delivery`.
pub(crate) fn message_to_child(id: &str, delivery: Delivery) -> sessions::SendMessage {
    sessions::SendMessage {
        message_id: id.to_string(),
        delivery,
        text: format!("text of {id}"),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
    }
}

/// The sequences of the `TurnQueued` pages of the child's first run.
pub(crate) async fn queued_turns(world: &World) -> Vec<u64> {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(CHILD, 1)),
        edition: None,
    };
    world
        .edge
        .events(&cover, 0)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|page| match page.body {
            Some(event_page::Body::Event(any))
                if matches!(RunEvent::from_any(&any), Ok(RunEvent::TurnQueued(_))) =>
            {
                Some(page.sequence)
            }
            _ => None,
        })
        .collect()
}

/// What the child's first run recorded fed: each record's turn and ids.
async fn fed_records(world: &World) -> Vec<(u64, Vec<String>)> {
    fed_records_of(world, 1).await
}

/// What the child's first run recorded fed once its runner's outbox drained:
/// under a runner the runner records what its engine took, as it drains;
/// hosted by the daemon, what [`fed_records`] reads.
async fn fed_records_drained(world: &World) -> Vec<(u64, Vec<String>)> {
    crate::hosted_runner::drain().await;
    fed_records(world).await
}

/// What the child's run of `incarnation` recorded fed.
async fn fed_records_of(world: &World, incarnation: u32) -> Vec<(u64, Vec<String>)> {
    world
        .events_of_run(incarnation)
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::TurnFed(fed) => Some((fed.turn, fed.message_ids)),
            _ => None,
        })
        .collect()
}

fn ids(of: &[&str]) -> Vec<String> {
    of.iter().map(|id| id.to_string()).collect()
}

/// The turn the delivery policy would queue for `message_ids` (a wake), as a
/// process that queued it and died before it fed would leave it: recorded
/// under the policy's own key, never fed.
async fn queued_and_never_fed(world: &World, trigger: &str, message_ids: &[&str]) {
    queued_and_never_fed_on(world, 1, trigger, message_ids).await;
}

/// [`queued_and_never_fed`] on the child's run of `incarnation`.
async fn queued_and_never_fed_on(
    world: &World,
    incarnation: u32,
    trigger: &str,
    message_ids: &[&str],
) {
    let queue = runs::QueueTurn {
        session: String::new(),
        prompt_ref: String::new(),
        resume: true,
        message_ids: ids(message_ids),
        delivery: TurnDelivery::Wake,
        requester: None,
    };
    world
        .edge
        .handle(sessions::keyed_book(
            session_policies::run_cover(CHILD, incarnation),
            &queue,
            &format!("send:{trigger}"),
        ))
        .await
        .unwrap();
}

/// Rule 6 (owner redesign 2026-12-05): a turn is fed in the round its queueing
/// is recorded, and its fed record follows the feed.
#[tokio::test]
async fn a_turn_is_fed_in_the_round_its_queueing_is_recorded() {
    let mut world = World::hosting().await;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    world.tick().await;
    assert_eq!(
        world.engine.asked.lock().unwrap().sent,
        [("m1".to_string(), ChildDelivery::Wake)]
    );
    let queued = queued_turns(&world).await;
    assert_eq!(
        fed_records_drained(&world).await,
        [(queued[0], ids(&["m1"]))]
    );
}

/// A resent QueueTurn is a DUPLICATE and feeds nothing again: the turn was
/// recorded (and fed) by the first.
#[tokio::test]
async fn a_duplicate_queue_turn_feeds_nothing_twice() {
    let mut world = World::hosting().await;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    world.tick().await;
    let queue = runs::QueueTurn {
        session: String::new(),
        prompt_ref: String::new(),
        resume: true,
        message_ids: ids(&["m1"]),
        delivery: TurnDelivery::Wake,
        requester: None,
    };
    let key = "send:m1";
    let again = session_policies::Sent {
        key: key.to_string(),
        project_id: "calm-otter".to_string(),
        book: sessions::keyed_book(session_policies::run_cover(CHILD, 1), &queue, key),
    };
    let at = session_policies::RunAt {
        session: CHILD.to_string(),
        incarnation: 1,
    };
    let message = pending_messages::PendingMessage {
        message_id: "m1".to_string(),
        delivery: Delivery::Wake,
        text: "text of m1".to_string(),
        sender: None,
        in_reply_to: None,
    };
    world.daemon.deliver(&at, &again, &[message]).await;
    assert_eq!(world.engine.asked.lock().unwrap().sent.len(), 1, "fed once");
    assert_eq!(
        fed_records_drained(&world).await.len(),
        1,
        "recorded fed once"
    );
}

/// A turn recorded and not fed (its process died between the two) is fed on a
/// later round, from the buffer, and recorded fed.
#[tokio::test]
async fn a_turn_recorded_but_not_fed_is_fed_on_a_later_round() {
    let mut world = World::hosting().await;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    queued_and_never_fed(&world, "m1", &["m1"]).await;
    assert!(world.engine.asked.lock().unwrap().sent.is_empty());
    for _ in 0..2 {
        world.tick().await;
    }
    assert_eq!(
        world.engine.asked.lock().unwrap().sent,
        [("m1".to_string(), ChildDelivery::Wake)]
    );
    let queued = queued_turns(&world).await;
    assert_eq!(fed_records(&world).await, [(queued[0], ids(&["m1"]))]);
    for _ in 0..2 {
        world.tick().await;
    }
    assert_eq!(
        world.engine.asked.lock().unwrap().sent.len(),
        1,
        "fed once, not again once recorded"
    );
}

/// A turn that starts and ends before the board folded its queueing records
/// its start and end all the same: the run resolves the turn's number.
#[tokio::test]
async fn a_fast_turns_start_and_end_are_recorded_before_the_board_folds_its_queueing() {
    let world = World::hosting().await;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    queued_and_never_fed(&world, "m1", &["m1"]).await;
    world.say(ChildObservation::TurnStarted {
        message_ids: ids(&["m1"]),
    });
    world.say(answered(&["m1"]));
    assert!(hear().await);
    let queued = queued_turns(&world).await;
    let recorded: Vec<(&str, u64)> = world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::TurnStartedRecorded(started) => Some(("started", started.turn)),
            RunEvent::TurnCompletedRecorded(done) => Some(("completed", done.turn)),
            _ => None,
        })
        .collect();
    assert_eq!(recorded, [("started", queued[0]), ("completed", queued[0])]);
}

/// R2 with the buffer: a feed that stops at the second of three records the
/// prefix it fed, and the rest, fed later, is recorded as its own range.
#[tokio::test]
async fn a_partial_feed_records_the_prefix_it_fed_and_later_the_rest() {
    let mut world = World::hosting().await;
    world.engine.asked.lock().unwrap().send_refused = Some("m2".to_string());
    for (id, delivery) in [
        ("m1", Delivery::Wake),
        ("m2", Delivery::Steer),
        ("m3", Delivery::Steer),
    ] {
        world.handle(CHILD, message_to_child(id, delivery)).await;
    }
    for _ in 0..3 {
        world.tick().await;
    }
    let queued = queued_turns(&world).await;
    assert_eq!(fed_records(&world).await, [(queued[0], ids(&["m1"]))]);
    world.engine.asked.lock().unwrap().send_refused = None;
    for _ in 0..3 {
        world.tick().await;
    }
    // The daemon records the rest it fed as one range; a runner records
    // each message its engine took on its own.
    let rest = if crate::hosted_runner::under_runner() {
        vec![(queued[0], ids(&["m2"])), (queued[0], ids(&["m3"]))]
    } else {
        vec![(queued[0], ids(&["m2", "m3"]))]
    };
    assert_eq!(
        fed_records(&world).await,
        [vec![(queued[0], ids(&["m1"]))], rest].concat()
    );
    assert_eq!(
        world.engine.asked.lock().unwrap().sent,
        [
            ("m1".to_string(), ChildDelivery::Wake),
            ("m2".to_string(), ChildDelivery::Steer),
            ("m3".to_string(), ChildDelivery::Steer),
        ]
    );
}

/// A turn the run recorded before a drain began is fed while it drains: it is
/// recorded, and the child is owed it. What is delivered now is held but for
/// the drain's own guidance; a message sent after the drain began is not given
/// a turn.
#[tokio::test]
async fn a_draining_daemon_still_feeds_a_turn_already_recorded() {
    let mut world = World::hosting().await;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    queued_and_never_fed(&world, "m1", &["m1"]).await;
    world.daemon.hand_over();
    world
        .handle(CHILD, message_to_child("m-late", Delivery::Wake))
        .await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        world.engine.asked.lock().unwrap().sent,
        [
            ("m1".to_string(), ChildDelivery::Wake),
            (guidance_id(), ChildDelivery::Steer),
        ],
        "the recorded turn, then the drain's guidance; never m-late"
    );
}

/// Rule 6 (owner redesign 2026-12-05): a run that ended with a turn recorded
/// and never fed (its daemon died between the two) gives its messages back,
/// and the next incarnation is handed them.
#[tokio::test]
async fn an_ended_runs_unfed_messages_are_delivered_to_the_next_run() {
    let mut world = killed_with_a_bound_child().await;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    queued_and_never_fed(&world, "m1", &["m1"]).await;
    // Recorded after the upgrade: the migration of earlier history has run.
    mark_migrated(&world).await;
    world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    for _ in 0..5 {
        world.tick().await;
    }
    assert_eq!(
        world.engine.asked.lock().unwrap().sent,
        [("m1".to_string(), ChildDelivery::Wake)],
        "handed to the second incarnation, once"
    );
    let second: Vec<Vec<String>> = world
        .events_of_run(2)
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::TurnQueued(queued) => Some(queued.message_ids),
            _ => None,
        })
        .collect();
    assert_eq!(second, [ids(&["m1"])]);
}

/// How many times the feed-buffer migration was recorded applied.
async fn migrations_applied(world: &World) -> usize {
    let cover = Cover {
        domain: store_migrations::STORE_MIGRATION_DOMAIN.to_string(),
        root: Some(store_migrations::store_migration_root(
            store_migrations::FEED_BUFFER_MIGRATION,
        )),
        edition: None,
    };
    events(&world.edge, &cover).await.len()
}

/// A store with pre-upgrade history: the child's first run queued the turn of
/// `m1` and its daemon died before feeding it, and no daemon since has
/// started (so no migration ran).
async fn pre_upgrade_history() -> World {
    let world = killed_with_a_bound_child().await;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    queued_and_never_fed(&world, "m1", &["m1"]).await;
    world
}

/// The feed-buffer migration recorded applied, as an earlier start left it:
/// what is recorded after it is no history.
async fn mark_migrated(world: &World) {
    let name = store_migrations::FEED_BUFFER_MIGRATION;
    let cover = Cover {
        domain: store_migrations::STORE_MIGRATION_DOMAIN.to_string(),
        root: Some(store_migrations::store_migration_root(name)),
        edition: None,
    };
    let applied = store_migrations::RecordMigrationApplied {
        name: name.to_string(),
    };
    world
        .edge
        .handle(sessions::fact_book(
            cover,
            &applied,
            &store_migrations::store_migration_key(name),
        ))
        .await
        .unwrap();
}

async fn start_up(world: &mut World) {
    world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
}

/// One-time migration (owner 2026-12-05): a turn recorded before the buffer
/// existed was fed, or lost, by the daemon that recorded it: the first start
/// records it fed, so the buffer does not hand it to the child, and records the
/// marker.
#[tokio::test]
async fn the_migration_records_a_historical_turn_fed_and_nothing_historical_is_fed() {
    let mut world = pre_upgrade_history().await;
    let queued = queued_turns(&world).await;
    start_up(&mut world).await;
    assert_eq!(fed_records(&world).await, [(queued[0], ids(&["m1"]))]);
    assert_eq!(migrations_applied(&world).await, 1, "the marker");
    for _ in 0..5 {
        world.tick().await;
    }
    assert!(
        world.engine.asked.lock().unwrap().sent.is_empty(),
        "nothing historical is fed"
    );
    let second: Vec<RunEvent> = world.events_of_run(2).await;
    assert!(
        !second.iter().any(|e| matches!(e, RunEvent::TurnQueued(_))),
        "nothing historical is delivered to the next run"
    );
}

/// A turn recorded on a run that had already ended is as historical as any: its
/// fed record is accepted on the ended run, so its messages are not given back
/// to the next one.
#[tokio::test]
async fn the_migration_records_the_turn_of_an_ended_run_fed_too() {
    let mut world = pre_upgrade_history().await;
    let queued = queued_turns(&world).await;
    world
        .edge
        .handle(sessions::fact_book(
            session_policies::run_cover(CHILD, 1),
            &runs::RecordRunExited {
                code: 0,
                signal: 0,
                diagnosis: Default::default(),
            },
            "exit:history",
        ))
        .await
        .unwrap();
    start_up(&mut world).await;
    assert_eq!(fed_records(&world).await, [(queued[0], ids(&["m1"]))]);
    assert_eq!(migrations_applied(&world).await, 1);
}

/// The migration runs once: a start after it does nothing, and a turn recorded
/// after the marker and never fed (a crash) is fed, to the next incarnation,
/// as the buffer does.
#[test]
fn a_second_start_migrates_nothing_and_a_crash_recovery_turn_after_the_marker_is_fed() {
    on_a_big_stack(
        a_second_start_migrates_nothing_and_a_crash_recovery_turn_after_the_marker_is_fed_body,
    );
}

async fn a_second_start_migrates_nothing_and_a_crash_recovery_turn_after_the_marker_is_fed_body() {
    let mut world = pre_upgrade_history().await;
    start_up(&mut world).await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        world.daemon.hosting(),
        1,
        "the second incarnation is hosted"
    );
    assert!(world.engine.asked.lock().unwrap().sent.is_empty());
    world
        .handle(CHILD, message_to_child("m2", Delivery::Wake))
        .await;
    queued_and_never_fed_on(&world, 2, "m2", &["m2"]).await;
    world.daemon = restarted(&world);
    start_up(&mut world).await;
    assert_eq!(migrations_applied(&world).await, 1, "recorded once");
    assert!(
        fed_records_of(&world, 2).await.is_empty(),
        "the second start recorded nothing fed"
    );
    for _ in 0..5 {
        world.tick().await;
    }
    assert_eq!(
        world.engine.asked.lock().unwrap().sent,
        [("m2".to_string(), ChildDelivery::Wake)],
        "the recovery turn is fed, once, and nothing historical"
    );
}

/// A message's delivery as the child takes it: one to one.
#[test]
fn a_messages_delivery_is_the_childs_one_to_one() {
    use crate::daemon::child_delivery;
    for (message, child) in [
        (Delivery::Wake, ChildDelivery::Wake),
        (Delivery::Steer, ChildDelivery::Steer),
        (Delivery::Urgent, ChildDelivery::Urgent),
        (Delivery::Interrupt, ChildDelivery::Interrupt),
    ] {
        assert_eq!(child_delivery(message), child);
    }
}

/// One session-setup path (owner, 2026-11-12): a hosted child's home is set
/// up by the same code as every other session's: what its engine merges into
/// is read back and merged, each seed is written once (one there is left as
/// it is), and, in a session home, the user's git identity is its
/// `.gitconfig`.
#[tokio::test]
async fn a_hosted_childs_home_is_set_up_as_every_sessions_is() {
    let mut world = World::new(Box::new(Plans));
    world
        .homes
        .put("calm-otter", "kid", "home/state.json", b"old");
    world
        .homes
        .put("calm-otter", "kid", "home/kept.json", b"hers");
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "hosted");
    let text = |rel: &str| world.homes.text("calm-otter", "kid", rel);
    assert_eq!(text("home/state.json").as_deref(), Some("old+merged"));
    assert_eq!(text("home/model.json").as_deref(), Some("seeded"));
    assert_eq!(
        text("home/kept.json").as_deref(),
        Some("hers"),
        "left as it is"
    );
    let git = text("home/.gitconfig").expect("the git identity is seeded");
    assert!(
        git.contains("Alice") && git.contains("alice@example.com"),
        "{git}"
    );
}

/// The daemon exiting ends every child it hosts.
#[tokio::test]
async fn ending_all_ends_each_hosted_child() {
    let mut world = World::hosting().await;
    world.daemon.end_all().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1);
}

/// K2's compensation: a launched child that cannot be planned, on its first
/// incarnation, is a launch its owner is told failed.
#[tokio::test]
async fn an_owner_is_told_its_childs_launch_failed() {
    struct Failing;
    impl ChildPlans for Failing {
        fn output_root(
            &self,
            project_dir: &str,
            env: &BTreeMap<String, String>,
        ) -> Result<String, String> {
            Plans.output_root(project_dir, env)
        }

        fn preview(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &BTreeMap<String, String>,
            _: bool,
        ) -> Result<Previewed, String> {
            Err("library-application-no-agent".to_string())
        }

        fn git_user(&self, _: &str, _: &BTreeMap<String, String>) -> Option<run_ports::GitUser> {
            None
        }
    }
    let mut world = World::new(Box::new(Failing));
    world.mint(OWNER, "boss", None).await;
    world.launch(OWNER, CHILD, "kid").await;
    for _ in 0..3 {
        world.tick().await;
    }
    let failed = world
        .session_events(OWNER)
        .await
        .into_iter()
        .any(|event| matches!(event, SessionEvent::ChildLaunchFailed(_)));
    assert!(failed, "{:?}", world.session_events(OWNER).await);
}

/// GetDaemon (slice 2 step 5): the runs it hosts, each by its session and
/// its run.
#[tokio::test]
async fn the_hosted_runs_are_named_by_session_and_run() {
    let world = World::hosting().await;
    assert_eq!(
        world.daemon.hosted_runs(),
        [(CHILD.to_string(), daemon_board::run_text(CHILD, 1))]
    );
}

/// M9: a child the daemon hosts is its own live run, whatever its locks
/// probe: it is never swept as another process's whose owner is gone.
#[tokio::test]
async fn a_hosted_child_is_live_and_never_swept_as_another_processs() {
    let mut world = World::new(Box::new(Plans));
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "hosted");
    assert_eq!(world.daemon.live_run_count(), 1);
    assert_eq!(world.daemon.hosting(), 1, "still hosted");
}

// ---- the launch's inputs for the child's life (slice 4 U3, T6)

/// `Plans`, recording the agent each plan was asked for.
#[derive(Clone, Default)]
struct ForAgent(Arc<Mutex<Vec<String>>>);

impl ChildPlans for ForAgent {
    fn output_root(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        Plans.output_root(project_dir, env)
    }

    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, String> {
        self.0.lock().unwrap().push(agent.to_string());
        Plans.preview(engine, agent, project_dir, env, trusted)
    }

    fn git_user(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Option<run_ports::GitUser> {
        Plans.git_user(project_dir, env)
    }
}

/// A world whose child `kid` is launched for the agent `reviewer`, hosted.
async fn hosting_from(plans: &ForAgent) -> World {
    hosting_from_within(plans, None).await
}

/// [`hosting_from`], its hand-over's period `period` when one is given.
async fn hosting_from_within(plans: &ForAgent, period: Option<std::time::Duration>) -> World {
    let mut world = World::built_within(Box::new(plans.clone()), Inputs::reviewing(), period);
    world.name_project().await;
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "hosted");
    world
}

/// T6: a child's start READS what its launch recorded (a start after a daemon
/// restart reads it again); the child is planned for the agent the launch
/// names, and started with the environment it was launched with.
#[tokio::test]
async fn a_childs_start_reads_its_launch_from_the_record() {
    let plans = ForAgent::default();
    let world = hosting_from(&plans).await;
    assert_eq!(*plans.0.lock().unwrap(), ["reviewer".to_string()]);
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(
        started[0].env.get("SECRET").map(String::as_str),
        Some("v"),
        "started with what it was launched with"
    );
}

/// Step 9 (S19's `session stop`, OD-57): a hosted child whose run is asked to
/// stop has its engine ended, once; its exit ends its incarnation `stopped`;
/// the child stays open, its hand-off kept for its next run.
#[tokio::test]
async fn a_hosted_childs_run_asked_to_stop_is_ended_and_the_child_stays_open() {
    let plans = ForAgent::default();
    let mut world = hosting_from(&plans).await;
    world
        .edge
        .handle(CommandBook::command_of(
            Cover {
                domain: runs::RUN_DOMAIN.to_string(),
                root: Some(runs::run_root(CHILD, 1)),
                edition: None,
            },
            &runs::RunCommand::from(runs::RequestStop {
                reason: "stop".to_string(),
                requester: None,
                cause: String::new(),
            }),
        ))
        .await
        .unwrap();
    world.tick().await;
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "ended once");
    world.say(ChildObservation::Exited {
        exit: Exit {
            code: Some(0),
            signal: None,
        },
        detail: String::new(),
    });
    world.tick().await;
    let ended: Vec<(u32, String)> = world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(ended) => Some((ended.incarnation, ended.cause)),
            _ => None,
        })
        .collect();
    assert_eq!(ended, [(1, "stopped".to_string())]);
    assert!(
        !world
            .session_events(CHILD)
            .await
            .iter()
            .any(|event| matches!(event, SessionEvent::SessionClosed(_))),
        "the child stays open"
    );
}

// ---------------------------------------------------------------- U6

/// The lease events the child's first run holds, in order: who took it, and
/// when it was let go.
async fn lease_events(world: &World) -> Vec<String> {
    world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::LeaseTaken(taken) => {
                Some(format!("taken {} {}", taken.holder, taken.ttl_seconds))
            }
            RunEvent::LeaseReleased(_) => Some("released".to_string()),
            _ => None,
        })
        .collect()
}

/// A hosted child's run is held by its daemon's lease from its enqueue, and
/// the daemon records no renewal of it, however long it hosts the run: the
/// lease it holds is no lapse's to end, and the daemon needs no proof of
/// itself.
#[tokio::test]
async fn test_a_hosted_childs_lease_is_the_daemons_and_never_renewed() {
    let mut world = World::hosting().await;
    assert_eq!(
        lease_events(&world).await,
        [format!("taken {HOLDER} {LEASE_SECONDS}")]
    );
    let cadence = run_ports::renew_every(LEASE_SECONDS);
    for _ in 0..4 {
        world.clock.pass(cadence);
        world.tick().await;
    }
    assert_eq!(
        lease_events(&world).await,
        [format!("taken {HOLDER} {LEASE_SECONDS}")]
    );
    assert!(
        !world
            .run_events()
            .await
            .iter()
            .any(|event| matches!(event, RunEvent::RunEnded(_))),
        "the hosted child's run is not ended"
    );
}

/// Once its daemon is gone (killed: nothing renews), the next daemon's start
/// holds `daemon.lock`, so the lease a daemon held is no one's: the run is
/// lost and ended at once.
#[tokio::test]
async fn test_a_child_no_daemon_holds_is_lost_at_the_next_start() {
    let world = World::hosting().await;
    let mut next = restarted(&world);
    let swept = next
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    assert_eq!(swept.len(), 1, "a child no one holds is lost");
    assert!(world
        .run_events()
        .await
        .iter()
        .any(|event| matches!(event, RunEvent::RunEnded(_))));
}

/// U6: its session's lock is let go once it exits; one another holds keeps
/// it from starting at all (nothing enqueued), tried again later.
#[tokio::test]
async fn a_childs_session_lock_is_let_go_at_its_exit_and_one_held_elsewhere_starts_nothing() {
    let mut world = World::hosting().await;
    world.say(ChildObservation::Exited {
        exit: Exit {
            code: Some(0),
            signal: None,
        },
        detail: String::new(),
    });
    world.tick().await;
    assert!(world.homes.1.lock().unwrap().is_empty(), "let go");

    let mut world = World::new(Box::new(Plans));
    world.name_project().await;
    world
        .homes
        .1
        .lock()
        .unwrap()
        .insert("calm-otter/kid".to_string());
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 0, "not started");
    assert!(world.run_events().await.is_empty(), "nothing enqueued");
    world.homes.1.lock().unwrap().clear();
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "started once it could be had");
}

/// The checkout a `worktree` child's workspaces make.
const CHECKOUT: &str = "/home/u/.ctxloom/projects/calm-otter/worktrees/kid/dev";

/// A project's workspaces: a checkout for each request, each removal
/// answered `removal`, and what each was asked.
struct Checkouts {
    asked: Mutex<Vec<String>>,
    removal: isolation_ports::Removal,
    /// The environment each workspace was asked in (none: the daemon's).
    envs: Mutex<Vec<Option<BTreeMap<String, String>>>>,
}

impl isolation_ports::Workspaces for Checkouts {
    fn prepare(
        &self,
        request: &isolation_ports::Request,
    ) -> Result<isolation_ports::Checkout, isolation_ports::Failure> {
        self.asked.lock().unwrap().push(format!(
            "prepare {} {} {}",
            request.project_dir, request.work_dir, request.agent
        ));
        Ok(isolation_ports::Checkout {
            path: CHECKOUT.to_string(),
            branch: "ctxloom/kid/dev".to_string(),
            repo_dir: "/work".to_string(),
            reused: false,
        })
    }

    fn session_known(&self, _: &str) -> Result<bool, isolation_ports::Failure> {
        Ok(true)
    }

    fn scratch(
        &self,
        _: Option<&str>,
    ) -> Result<Vec<isolation_ports::Scratch>, isolation_ports::Failure> {
        Ok(Vec::new())
    }

    fn place_files(
        &self,
        _: &str,
        _: &[isolation_ports::PlacedFile],
    ) -> Result<(), isolation_ports::Failure> {
        Ok(())
    }

    fn remove_files(&self, checkout: &str, _: &[String]) {
        self.asked
            .lock()
            .unwrap()
            .push(format!("remove-files {checkout}"));
    }

    fn inspect(&self, path: &str) -> isolation_ports::Standing {
        isolation_ports::Standing::Unresolved(path.to_string())
    }

    fn remove(&self, repo_dir: &str, path: &str) -> isolation_ports::Removal {
        self.asked
            .lock()
            .unwrap()
            .push(format!("remove {repo_dir} {path}"));
        self.removal.clone()
    }
}

/// The workspaces of every project: the one [`Checkouts`].
struct AllCheckouts(Arc<Checkouts>);

impl crate::ChildWorkspaces for AllCheckouts {
    fn of(
        &self,
        _: &str,
        _: &str,
        env: Option<&BTreeMap<String, String>>,
    ) -> Arc<dyn isolation_ports::Workspaces + Send + Sync> {
        self.0.envs.lock().unwrap().push(env.cloned());
        Arc::clone(&self.0) as Arc<dyn isolation_ports::Workspaces + Send + Sync>
    }
}

/// A plan of the child that records whether its project was trusted.
struct TrustSeen(Arc<Mutex<Vec<bool>>>);

impl ChildPlans for TrustSeen {
    fn output_root(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        Plans.output_root(project_dir, env)
    }

    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, String> {
        self.0.lock().unwrap().push(trusted);
        Plans.preview(engine, agent, project_dir, env, trusted)
    }

    fn git_user(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Option<run_ports::GitUser> {
        Plans.git_user(project_dir, env)
    }
}

/// Step 8 U2 (ruling 142): a hosted child is planned with its project's
/// trust as the daemon's index has it, so a trusted project's own settings
/// apply to it and an untrusted one's are held back.
#[tokio::test]
async fn a_hosted_child_is_planned_with_its_projects_trust() {
    for grant in [false, true] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut world = World::new(Box::new(TrustSeen(Arc::clone(&seen))));
        world.name_project().await;
        if grant {
            let name = "projects/calm-quiet-heron/trust";
            let granted = trust::GrantTrust {
                name: name.to_string(),
                project_id: "calm-otter".to_string(),
                etag: "e".to_string(),
                current_etag: "e".to_string(),
                actor: trust::Actor {
                    user: "alice".to_string(),
                },
            };
            let cover = Cover {
                domain: trust::TRUST_DOMAIN.to_string(),
                root: Some(trust::trust_root(name)),
                edition: None,
            };
            world
                .edge
                .handle(sessions::keyed_book(cover, &granted, "grant"))
                .await
                .unwrap();
        }
        world.mint(OWNER, "boss", None).await;
        world.mint(CHILD, "kid", Some(OWNER)).await;
        world.tick().await;
        assert_eq!(world.daemon.hosting(), 1, "hosted");
        assert_eq!(*seen.lock().unwrap(), [grant]);
    }
}

/// A plan of the child whose agent `dev` works in a worktree.
struct WorktreePlans;

impl ChildPlans for WorktreePlans {
    fn output_root(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        Plans.output_root(project_dir, env)
    }

    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, String> {
        let mut previewed = Plans.preview(engine, agent, project_dir, env, trusted)?;
        previewed.plan.axes.0 = "worktree".to_string();
        previewed.plan.agent = "dev".to_string();
        Ok(previewed)
    }

    fn git_user(&self, _: &str, _: &BTreeMap<String, String>) -> Option<run_ports::GitUser> {
        None
    }
}

/// A world whose child's agent works in a worktree, each removal of its
/// checkout answered `removal`, the child launched by its owner (its axis
/// recorded at its mint) and hosted.
async fn in_a_worktree(removal: isolation_ports::Removal) -> (World, Arc<Checkouts>, Log) {
    let checkouts = Arc::new(Checkouts {
        asked: Mutex::default(),
        removal,
        envs: Mutex::default(),
    });
    let mut world = World::new(Box::new(WorktreePlans));
    let said: Log = Arc::default();
    let log = Arc::clone(&said);
    world.inputs = Inputs {
        workspace: "worktree".to_string(),
        ..Inputs::of(BTreeMap::from([(
            "SSH_AUTH_SOCK".to_string(),
            "/run/her-agent".to_string(),
        )]))
    };
    world.daemon = Daemon::new(Ports {
        edge: Arc::clone(&world.edge),
        engines: vec![HostedEngine {
            engine: world.engine.clone(),
            child: world.engine.clone(),
            transcripts: Arc::new(|_| None),
            for_launch: None,
        }],
        plans: Box::new(WorktreePlans),
        // Her launcher's environment holds her ssh agent.
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(world.homes.clone()),
        ears: Box::new(Listening),
        holder: HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u/.ctxloom".to_string(),
            program_dir: None,
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            launches: world.edge.launches(),
            ..Folds::default()
        },
        say: Box::new(move |line: &str| log.lock().unwrap().push(line.to_string())),
    })
    .placing(Arc::new(AllCheckouts(Arc::clone(&checkouts))));
    world.name_project().await;
    world.mint(OWNER, "boss", None).await;
    world.launch(OWNER, CHILD, "kid").await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        world.daemon.hosting(),
        1,
        "hosted: {:?}",
        said.lock().unwrap()
    );
    (world, checkouts, said)
}

/// What the daemon logged.
type Log = Arc<Mutex<Vec<String>>>;

/// The defect of 2026-11-18: a hosted child's checkout is asked of its
/// project's workspaces in the environment its LAUNCHER sent, so its git sees
/// her `GIT_*` and `SSH_AUTH_SOCK`, never the daemon's own alone.
#[tokio::test]
async fn a_childs_checkout_is_asked_in_its_launchers_environment() {
    let (_world, checkouts, _) = in_a_worktree(isolation_ports::Removal::Removed).await;
    let envs = checkouts.envs.lock().unwrap().clone();
    assert!(!envs.is_empty(), "its workspaces were asked");
    assert!(
        envs.iter().all(|env| env
            .as_ref()
            .and_then(|env| env.get("SSH_AUTH_SOCK"))
            .is_some_and(|sock| sock == "/run/her-agent")),
        "{envs:?}"
    );
}

/// s4-Q11: a hosted child follows its agent's `workspace`: its axis is
/// recorded at its mint, it is placed in a checkout of its session's own
/// (under ctxloom's home), started there, and its start records the
/// checkout as where it works.
#[tokio::test]
async fn a_worktree_agents_child_is_minted_on_its_axis_and_works_in_its_checkout() {
    let (world, checkouts, _) = in_a_worktree(isolation_ports::Removal::Removed).await;
    let minted: Vec<String> = world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::SessionMinted(minted) => Some(minted.workspace),
            _ => None,
        })
        .collect();
    assert_eq!(minted, ["worktree".to_string()]);
    assert_eq!(
        checkouts
            .asked
            .lock()
            .unwrap()
            .first()
            .map(|asked| asked.replace('\\', "/"))
            .as_deref(),
        Some("prepare /work /home/u/.ctxloom/projects/calm-otter/worktrees/kid dev")
    );
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started[0].cwd.as_deref(), Some(CHECKOUT));
    let workspaces: Vec<String> = world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::RunnerStartedRecorded(started) => Some(started.workspace),
            _ => None,
        })
        .collect();
    assert_eq!(workspaces, [CHECKOUT]);
}

/// s4-Q11: at its exit its checkout is let go WIP-safe through the port: the
/// files the launch placed taken out, then the port's removal (never
/// forced); a checkout holding work is left, and said with its branch.
#[tokio::test]
async fn a_childs_checkout_holding_work_is_kept_at_its_close_and_said() {
    let (mut world, checkouts, said) = in_a_worktree(isolation_ports::Removal::Left(
        "it has uncommitted changes; left in place to preserve WIP".to_string(),
    ))
    .await;
    world.say(ChildObservation::Exited {
        exit: Exit {
            code: Some(0),
            signal: None,
        },
        detail: String::new(),
    });
    world.tick().await;
    let asked = checkouts.asked.lock().unwrap().clone();
    assert_eq!(
        &asked[1..],
        [
            format!("remove-files {CHECKOUT}"),
            format!("remove /work {CHECKOUT}")
        ]
    );
    let said = said.lock().unwrap().join("\n");
    assert!(
        said.contains(&format!(
            "kid: its checkout {CHECKOUT} (branch ctxloom/kid/dev) left: it has uncommitted changes"
        )),
        "{said}"
    );
}

/// OD-19: the start's sweep lets a lost run's checkout go WIP-safe, only one
/// under ctxloom's own worktrees; the project itself is never removed.
#[tokio::test]
async fn the_starts_sweep_releases_a_lost_childs_checkout_and_never_the_project() {
    let (world, checkouts, said) = in_a_worktree(isolation_ports::Removal::Removed).await;
    let World { edge, homes, .. } = world;
    drop(homes);
    // The daemon is killed: a new one starts over the same store, whose lease
    // the child's run holds no longer.
    let mut next = Daemon::new(Ports {
        edge: Arc::clone(&edge),
        engines: Vec::new(),
        plans: Box::new(WorktreePlans),
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(Homes::default()),
        ears: Box::new(Listening),
        holder: NEXT_HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u/.ctxloom".to_string(),
            program_dir: None,
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            launches: edge.launches(),
            ..Folds::default()
        },
        say: Box::new(|_| {}),
    })
    .placing(Arc::new(AllCheckouts(Arc::clone(&checkouts))));
    let swept = next.start_up(&edge.store, edge.catalog()).await.unwrap();
    assert_eq!(
        swept.iter().map(|s| s.released.clone()).collect::<Vec<_>>(),
        [run_launcher::Released::Removed(CHECKOUT.to_string())]
    );
    assert_eq!(
        checkouts.asked.lock().unwrap().last().map(String::as_str),
        Some(format!("remove /work {CHECKOUT}").as_str())
    );
    let _ = said;
}

/// A daemon started over `world`'s store, engine and session homes, after
/// the world's own was killed.
fn restarted(world: &World) -> Daemon<TestEdge> {
    restarted_on(world, Box::new(Plans))
}

/// [`restarted`], planning children with `plans`.
fn restarted_on(world: &World, plans: Box<dyn ChildPlans>) -> Daemon<TestEdge> {
    // The killed daemon's children are heard by no one now.
    LISTENED.with(|listened| listened.borrow_mut().clear());
    Daemon::new(Ports {
        edge: Arc::clone(&world.edge),
        engines: vec![HostedEngine {
            engine: world.engine.clone(),
            child: world.engine.clone(),
            transcripts: Arc::new(|_| None),
            for_launch: None,
        }],
        plans,
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(world.homes.clone()),
        ears: Box::new(Listening),
        holder: NEXT_HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u/.ctxloom".to_string(),
            program_dir: None,
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            launches: world.edge.launches(),
            ..Folds::default()
        },
        say: Box::new(|_| {}),
    })
}

/// A hosted child bound to its engine's session `n1`, then its daemon
/// killed (dropped: its locks let go).
async fn killed_with_a_bound_child() -> World {
    let mut world = World::hosting().await;
    world.say(ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    world.tick().await;
    world.daemon = restarted(&world);
    world
}

/// The incarnations `CHILD` was owed, with their reasons.
async fn owed(world: &World) -> Vec<(u32, String)> {
    world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationOwed(owed) => Some((owed.incarnation, owed.reason)),
            _ => None,
        })
        .collect()
}

/// T19, S18: a killed daemon's child is swept (its run lost) by the next
/// start, then re-hosted as its session's next incarnation, cause `rehost`,
/// and started again resuming its own conversation (its bound native id).
#[tokio::test]
async fn a_killed_daemons_child_is_rehosted_resuming_its_own_conversation() {
    let mut world = killed_with_a_bound_child().await;
    world.daemon = restarted(&world);
    let swept = world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    assert_eq!(swept.len(), 1, "the lost run is swept");
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        owed(&world).await,
        [(1, "first".to_string()), (2, "rehost".to_string())]
    );
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started.len(), 2, "started again");
    assert_eq!(started[0].resume, None, "its first start resumed nothing");
    assert_eq!(
        started[1].resume.as_deref(),
        Some("n1"),
        "its own conversation"
    );
    assert_eq!(world.daemon.hosting(), 1);
}

/// A clear asked of `CHILD`, as its owner's `child_clear` asks it.
pub(crate) async fn ask_clear(world: &World, clear_id: &str) {
    world
        .handle(
            CHILD,
            sessions::ClearChild {
                clear_id: clear_id.to_string(),
                requester: None,
            },
        )
        .await;
}

/// Rule 6, R1 (owner rulings 2026-12-04, Q-R2, Q-R5): a clear its child's
/// last incarnation took is not handed again when the daemon restarts and
/// rehosts the child resuming its conversation; the clear is gone from the
/// context it cleared, and a second one would clear what the task put there.
#[tokio::test]
async fn a_rehosted_child_is_not_cleared_again_for_a_clear_its_last_incarnation_took() {
    let mut world = World::hosting().await;
    world.say(ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    world.tick().await;
    ask_clear(&world, "c1").await;
    for _ in 0..2 {
        world.tick().await;
    }
    assert_eq!(world.engine.asked.lock().unwrap().clears, 1, "handed once");
    world.daemon = restarted(&world);
    world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    for _ in 0..4 {
        world.tick().await;
    }
    assert_eq!(world.engine.started.lock().unwrap().len(), 2, "rehosted");
    assert_eq!(
        world.engine.asked.lock().unwrap().clears,
        1,
        "the rehosted child is not cleared again"
    );
}

/// Rule 6, R1: a clear whose `ClearHanded` the coordinator answers DUPLICATE
/// (it was handed, in a life the board has not folded the record of yet) is
/// given no token, so no clear reaches the engine. Forced: the record is made
/// before the request, so the board owes the clear that the stream says was
/// handed.
#[tokio::test]
async fn a_clear_already_handed_gives_no_token_and_reaches_no_engine() {
    let mut world = World::hosting().await;
    let fact = sessions::RecordClearHanded {
        clear_id: "c1".to_string(),
    };
    let book = sessions::fact_book(
        session_cover(CHILD),
        &fact,
        &sessions::clear_handed_key(CHILD, "c1"),
    );
    world.edge.handle(book).await.unwrap();
    ask_clear(&world, "c1").await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        world.engine.asked.lock().unwrap().clear_attempts,
        0,
        "no clear reached the engine"
    );
}

/// Rule 6, R1: the clear is recorded BEFORE it is handed, so one the engine
/// refuses is lost, never handed again by a later round.
#[tokio::test]
async fn a_clear_the_engine_refused_is_not_handed_again() {
    let mut world = World::hosting().await;
    world.engine.asked.lock().unwrap().clear_refused = true;
    ask_clear(&world, "c1").await;
    for _ in 0..4 {
        world.tick().await;
    }
    assert_eq!(world.engine.asked.lock().unwrap().clear_attempts, 1);
}

/// How an edge answers the one fact it is told to answer wrongly.
#[derive(Clone, Copy)]
enum Flaw {
    /// Committed, then a projector failed.
    Projection,
    /// Committed, then a policy step down the chain failed.
    Downstream,
    /// Refused at the originating stream: nothing committed.
    Kernel,
}

/// An edge over `TestEdge` that answers the fact keyed `key` with `flaw` the
/// first time it is asked (committing it first, for the failures that follow
/// a commit); every other book, and a repeat, goes straight through.
struct Flawed {
    inner: Arc<TestEdge>,
    key: String,
    flaw: Flaw,
    spent: Mutex<bool>,
}

impl Flawed {
    fn keyed(book: &CommandBook) -> Option<&str> {
        match book.page.as_ref()?.body.as_ref()? {
            angzarr_embedded::v1::command_page::Body::Fact(fact) => {
                Some(fact.origin.as_ref()?.external_id.as_str())
            }
            _ => None,
        }
    }
}

impl Edge for Flawed {
    async fn serve(
        &self,
        book: CommandBook,
        arrival: run_ports::Arrival,
    ) -> Result<angzarr_embedded::Answered, run_ports::Unserved> {
        self.inner.serve(book, arrival).await
    }

    async fn handle(
        &self,
        book: CommandBook,
    ) -> Result<angzarr_embedded::Answered, angzarr_embedded::Failure<angzarr_embedded::Rejected>>
    {
        use angzarr_embedded::{Failure, KernelError, StepError};
        let aimed = Flawed::keyed(&book) == Some(self.key.as_str());
        if !aimed || std::mem::replace(&mut *self.spent.lock().unwrap(), true) {
            return self.inner.handle(book).await;
        }
        if matches!(self.flaw, Flaw::Kernel) {
            return Err(Failure::Kernel(KernelError::ChainTooDeep { limit: 8 }));
        }
        let answered = self.inner.handle(book).await?;
        Err(match self.flaw {
            Flaw::Projection => Failure::Projection {
                committed: answered.events.into_iter().collect(),
                failures: Vec::new(),
                dead_letters: Vec::new(),
            },
            Flaw::Downstream => Failure::Downstream {
                path: Vec::new(),
                error: StepError::Kernel(KernelError::ChainTooDeep { limit: 8 }),
                dead_letters: Vec::new(),
            },
            Flaw::Kernel => unreachable!("answered above"),
        })
    }

    async fn events(
        &self,
        cover: &Cover,
        from: u64,
    ) -> Result<Vec<angzarr_embedded::v1::EventPage>, angzarr_embedded::StoreError> {
        self.inner.events(cover, from).await
    }

    async fn head(
        &self,
        cover: &angzarr_embedded::v1::Cover,
    ) -> Result<u64, angzarr_embedded::StoreError> {
        self.inner.head(cover).await
    }
}

/// The clears its engine took when a hosted child is cleared by a daemon
/// whose edge answers the clear's `ClearHanded` with `flaw` the first time.
async fn clears_through(flaw: Flaw) -> usize {
    let mut world = World::hosting().await;
    world.say(ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    world.tick().await;
    // The daemon that hosted it is gone; the one that hosts it next reaches
    // the record through the flawed edge.
    world.daemon = restarted(&world);
    let edge = Arc::new(Flawed {
        inner: Arc::clone(&world.edge),
        key: sessions::clear_handed_key(CHILD, "c1"),
        flaw,
        spent: Mutex::new(false),
    });
    let mut daemon = flawed_daemon(&world, edge);
    daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    for _ in 0..4 {
        hear().await;
        daemon
            .tick(&world.edge.store, world.edge.catalog(), false)
            .await;
    }
    ask_clear(&world, "c1").await;
    for _ in 0..6 {
        hear().await;
        daemon
            .tick(&world.edge.store, world.edge.catalog(), false)
            .await;
    }
    let clears = world.engine.asked.lock().unwrap().clears;
    clears
}

/// [`restarted`], over `edge`.
fn flawed_daemon(world: &World, edge: Arc<Flawed>) -> Daemon<Flawed> {
    LISTENED.with(|listened| listened.borrow_mut().clear());
    Daemon::new(Ports {
        edge,
        engines: vec![HostedEngine {
            engine: world.engine.clone(),
            child: world.engine.clone(),
            transcripts: Arc::new(|_| None),
            for_launch: None,
        }],
        plans: Box::new(Plans),
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(world.homes.clone()),
        ears: Box::new(Listening),
        holder: NEXT_HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u/.ctxloom".to_string(),
            program_dir: None,
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            launches: world.edge.launches(),
            ..Folds::default()
        },
        say: Box::new(|_| {}),
    })
}

/// Rule 6, R1: the clear's `ClearHanded` COMMITTED and only something after the
/// commit failed (a projector, a policy step): that is the first recording, so
/// the clear is handed, once. A retry of it is answered DUPLICATE and would
/// hand nothing, so the clear must not be left for one.
#[tokio::test]
async fn a_clear_whose_record_committed_before_a_projector_failed_is_handed_once() {
    assert_eq!(clears_through(Flaw::Projection).await, 1);
}

/// Rule 6, R1: when only a policy step after the clear's committed record
/// failed, the clear is still handed once, since the retry is answered
/// DUPLICATE.
#[tokio::test]
async fn a_clear_whose_record_committed_before_a_policy_step_failed_is_handed_once() {
    assert_eq!(clears_through(Flaw::Downstream).await, 1);
}

/// A failure that committed nothing is retried, and the retry is the first
/// recording: handed once, by the retry.
#[tokio::test]
async fn a_clear_whose_record_was_not_committed_is_handed_once_by_the_retry() {
    assert_eq!(clears_through(Flaw::Kernel).await, 1);
}

/// S47: a child re-hosted 60 times in the hour before its loss is not
/// re-hosted again: it stays ended, and its owner is told it ended.
#[tokio::test]
async fn a_child_past_its_rehost_budget_stays_ended_and_its_owner_is_told() {
    past_the_rehost_budget(true).await;
}

/// The notice is the daemon's own: an owner nobody watches at that instant
/// (its watcher reopens a moment after the daemon starts) is still told, the
/// notice recorded without a wake for its next prompt to deliver.
#[tokio::test]
async fn a_child_past_its_rehost_budget_tells_an_owner_nobody_watches() {
    past_the_rehost_budget(false).await;
}

async fn past_the_rehost_budget(owner_watched: bool) {
    let mut world = killed_with_a_bound_child().await;
    let facts = runs_application::Facts::new(Arc::clone(&world.edge));
    for n in 1..=60 {
        facts.incarnation_ended(CHILD, n, "orphaned").await.unwrap();
        world
            .handle(
                CHILD,
                sessions::RehostSession {
                    cause: String::new(),
                    runtime: String::new(),
                },
            )
            .await;
    }
    facts
        .incarnation_ended(CHILD, 61, "orphaned")
        .await
        .unwrap();
    world.daemon = restarted(&world);
    world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    // A daemon's start closes the watches the last one held; the owner's
    // is opened again, as its client's would be.
    if owner_watched {
        world
            .edge
            .handle(sessions::watch_opened_book(OWNER, "test-watcher-after-start").unwrap())
            .await
            .unwrap();
    }
    for _ in 0..3 {
        world.tick().await;
    }
    let owed = owed(&world).await;
    assert_eq!(owed.last(), Some(&(61, "rehost".to_string())), "no 62nd");
    assert_eq!(
        world.engine.started.lock().unwrap().len(),
        1,
        "not started again"
    );
    let told: Vec<(String, String)> = world
        .session_events(OWNER)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::MessageSent(sent) => Some((sent.message_id, sent.text)),
            _ => None,
        })
        .collect();
    let notice = told
        .iter()
        .find(|(id, _)| id == &format!("notice:{CHILD}:61:rehost-budget"))
        .unwrap_or_else(|| panic!("the owner was told: {told:?}"));
    assert!(notice.1.starts_with("child kid ended"), "{}", notice.1);
}

/// A hosted child's turn is in flight from its queue until its end.
#[tokio::test]
async fn a_hosted_childs_turn_is_in_flight_until_it_ends() {
    let mut world = World::hosting().await;
    assert!(!world.daemon.in_flight(), "no turn yet");
    world
        .handle(
            CHILD,
            sessions::SendMessage {
                message_id: "m-1".to_string(),
                delivery: Delivery::Wake,
                text: "go".to_string(),
                requester: None,
                in_reply_to: None,
                record_unwakeable: false,
            },
        )
        .await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert!(world.daemon.in_flight(), "its turn is in flight");
}

// ---------------------------------------------------------------- the drain (s4-Q4)

/// The incarnations `session` ended, with their causes.
async fn ended(world: &World, session: &str) -> Vec<(u32, String)> {
    world
        .session_events(session)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(ended) => Some((ended.incarnation, ended.cause)),
            _ => None,
        })
        .collect()
}

/// A hosted child bound to its engine's session `n1`, with no turn in
/// flight.
async fn idle_bound_child() -> World {
    let mut world = hosting_from(&ForAgent::default()).await;
    world.say(ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    world.tick().await;
    assert!(!world.daemon.in_flight(), "idle");
    world
}

/// The child's exit, as its engine says it.
fn exited() -> ChildObservation {
    ChildObservation::Exited {
        exit: Exit {
            code: Some(0),
            signal: None,
        },
        detail: String::new(),
    }
}

/// A wake to the child.
fn wake(id: &str) -> sessions::SendMessage {
    sessions::SendMessage {
        message_id: id.to_string(),
        delivery: Delivery::Wake,
        text: format!("text of {id}"),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
    }
}

/// OD-54: a daemon handing over ends an idle child at once;
/// at its exit its incarnation ends `drained` (not `runner-exit`), its
/// hand-off is KEPT for the daemon that re-hosts it, and, hosting nothing
/// more, it may exit.
#[tokio::test]
async fn a_draining_daemon_ends_an_idle_child_at_once_keeping_its_launch() {
    let mut world = idle_bound_child().await;
    world.daemon.hand_over();
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "ended at once");
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "ended once");
    world.say(exited());
    world.tick().await;
    assert_eq!(ended(&world, CHILD).await, [(1, "drained".to_string())]);
    assert_eq!(world.daemon.hosting(), 0, "it hosts nothing more");
}

/// The drain's guidance's id to the child's first run (OD-54).
fn guidance_id() -> String {
    format!("drain:{CHILD}:1")
}

/// A hosted child bound to its engine's session `n1` whose turn for `m-1`
/// is in flight.
async fn busy_child(world: &mut World) {
    world.say(ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    world.tick().await;
    world.handle(CHILD, wake("m-1")).await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert!(world.daemon.in_flight(), "its turn is in flight");
}

/// The turn that carried `ids` ended, answered.
fn answered(ids: &[&str]) -> ChildObservation {
    ChildObservation::TurnEnded {
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        outcome: TurnOutcome::Answered {
            answer: "done".to_string(),
            native_id: Some("n1".to_string()),
        },
    }
}

/// The messages sent to the child: their ids, deliveries and texts.
async fn messages_sent(world: &World) -> Vec<(String, Delivery, String)> {
    world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::MessageSent(sent) => Some((sent.message_id, sent.delivery, sent.text)),
            _ => None,
        })
        .collect()
}

/// OD-54 (1): a busy child is STEERED with the approved guidance, the
/// session's own steer delivered as any is, joining the turn in flight; it is
/// ended once that turn, which carries the guidance, ends, and only then.
#[tokio::test]
async fn a_draining_daemon_steers_a_busy_child_and_ends_it_once_its_guidance_turn_ends() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.daemon.hand_over();
    for _ in 0..3 {
        world.tick().await;
    }
    let guidance = (
        guidance_id(),
        Delivery::Steer,
        session_policies::DRAIN_GUIDANCE.to_string(),
    );
    assert!(
        messages_sent(&world).await.contains(&guidance),
        "the guidance is the child's own steer"
    );
    assert!(
        world
            .engine
            .asked
            .lock()
            .unwrap()
            .sent
            .contains(&(guidance_id(), ChildDelivery::Steer)),
        "handed to the child as a steer, joining its turn"
    );
    assert_eq!(world.engine.asked.lock().unwrap().ends, 0, "not cut");
    for _ in 0..2 {
        world.tick().await;
    }
    assert_eq!(
        world.engine.asked.lock().unwrap().ends,
        0,
        "the guidance joined the turn in flight, which has not ended"
    );
    // A wake sent meanwhile is the next daemon's: never a turn here.
    world.handle(CHILD, wake("m-late")).await;
    world.say(answered(&["m-1", &guidance_id()]));
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "at its end");
    let late = world.run_events().await.into_iter().any(|event| {
        matches!(event, RunEvent::TurnQueued(queued)
            if queued.message_ids.contains(&"m-late".to_string()))
    });
    assert!(!late, "the late wake stays pending");
    world.say(exited());
    world.tick().await;
    assert_eq!(ended(&world, CHILD).await, [(1, "drained".to_string())]);
}

/// OD-54 (1): an idle child is ended at once, given no guidance.
#[tokio::test]
async fn a_draining_daemon_gives_an_idle_child_no_guidance() {
    let mut world = idle_bound_child().await;
    world.daemon.hand_over();
    for _ in 0..2 {
        world.tick().await;
    }
    assert!(
        !messages_sent(&world)
            .await
            .iter()
            .any(|(id, ..)| id.starts_with("drain:")),
        "no guidance"
    );
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1);
}

/// OD-54: a busy child whose turn ends before its guidance is delivered is
/// given the guidance first (its turn, as a wake to an idle child), and only
/// then ended, so no guidance is left pending for the next daemon.
#[tokio::test]
async fn a_child_idle_before_its_guidance_was_delivered_is_given_it_before_it_is_ended() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.daemon.hand_over();
    world.tick().await;
    world.say(answered(&["m-1"]));
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(world.engine.asked.lock().unwrap().ends, 0, "not yet");
    assert!(
        world
            .engine
            .asked
            .lock()
            .unwrap()
            .sent
            .iter()
            .any(|(id, _)| *id == guidance_id()),
        "the guidance given"
    );
    world.say(answered(&[&guidance_id()]));
    for _ in 0..2 {
        world.tick().await;
    }
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1);
}

/// OD-54 (2): the hand-over's period is five minutes, a named constant.
#[test]
fn the_hand_over_period_is_five_minutes() {
    assert_eq!(
        daemon_api_contract::HAND_OVER_PERIOD,
        std::time::Duration::from_secs(5 * 60)
    );
}

/// OD-54 (2): a child still busy once the hand-over's period has passed on
/// the daemon's clock is handed over automatically: ended once, its turn in
/// flight cut, its incarnation ended `drained`, its hand-off kept; the next
/// daemon re-hosts it on its own conversation.
#[test]
fn a_child_still_busy_after_the_period_is_handed_over_its_turn_cut() {
    on_a_big_stack(a_child_still_busy_after_the_period_is_handed_over_its_turn_cut_body);
}

async fn a_child_still_busy_after_the_period_is_handed_over_its_turn_cut_body() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.daemon.hand_over();
    for _ in 0..3 {
        world.tick().await;
    }
    world
        .clock
        .pass(daemon_api_contract::HAND_OVER_PERIOD - std::time::Duration::from_millis(1));
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 0, "within it");
    world.clock.pass(std::time::Duration::from_millis(1));
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "at its end");
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "once");
    let log = world.said.lock().unwrap().join("\n");
    assert!(
        log.contains("kid: still busy after 5m: its turn in flight cut, handed over"),
        "{log}"
    );
    world.say(exited());
    world.tick().await;
    assert_eq!(ended(&world, CHILD).await, [(1, "drained".to_string())]);
    world.daemon = restarted(&world);
    world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        owed(&world).await,
        [(1, "first".to_string()), (2, "drain".to_string())]
    );
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started[1].resume.as_deref(), Some("n1"));
}

/// OD-54 (2): the period is the daemon's to be given (a test's is short),
/// timed from the hand-over's start, not the daemon's.
#[tokio::test]
async fn the_hand_over_period_is_the_one_given_timed_from_the_hand_over() {
    let period = std::time::Duration::from_secs(2);
    let mut world = hosting_from_within(&ForAgent::default(), Some(period)).await;
    busy_child(&mut world).await;
    world.clock.pass(std::time::Duration::from_secs(60));
    world.daemon.hand_over();
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 0, "timed from now");
    world.clock.pass(period);
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1);
}

/// Owner, 2026-11-15: a timeout changed while the drain runs (the root
/// reads `daemon.drain_timeout` again at each round) is honoured by the
/// drain in progress, still timed from the hand-over's start: shortened, a
/// busy child is handed over at the new period's end; lengthened, it waits.
#[tokio::test]
async fn a_period_changed_during_the_drain_is_the_drains() {
    use std::time::Duration;
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.daemon.hand_over();
    world.tick().await;
    world.clock.pass(Duration::from_secs(10));
    world.daemon.hand_over_within(Duration::from_secs(600));
    world.clock.pass(daemon_api_contract::HAND_OVER_PERIOD);
    world.tick().await;
    assert_eq!(
        world.engine.asked.lock().unwrap().ends,
        0,
        "lengthened: it waits"
    );
    assert_eq!(world.daemon.hand_over_period(), Duration::from_secs(600));
    world.daemon.hand_over_within(Duration::from_secs(30));
    world.tick().await;
    assert_eq!(
        world.engine.asked.lock().unwrap().ends,
        1,
        "shortened: past it"
    );
    let log = world.said.lock().unwrap().join("\n");
    assert!(
        log.contains("kid: still busy after 30s: its turn in flight cut, handed over"),
        "{log}"
    );
}

/// A drain with nothing hosted has nothing to steer: its first round is not
/// busy (it reports busy only for what it did).
#[tokio::test]
async fn a_draining_daemon_hosting_nothing_is_not_busy() {
    let mut world = World::new(Box::new(Plans));
    world.daemon.hand_over();
    assert!(!world.tick().await, "first round of the hand-over");
    assert!(!world.tick().await, "and after it");
}

/// OD-54 (2): the drain warns at once, in the daemon's log: each busy
/// child steered, and when it is handed over at the latest.
#[tokio::test]
async fn a_draining_daemon_warns_at_once_of_each_busy_child() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.daemon.hand_over();
    for _ in 0..3 {
        world.tick().await;
    }
    let warned = "kid: a turn in flight: steered to end it; handed over within 5m, its turn cut";
    let said = world.said.lock().unwrap().clone();
    assert_eq!(
        said.iter().filter(|line| line.as_str() == warned).count(),
        1,
        "warned once: {said:?}"
    );
}

/// s4-Q4: a daemon handing over delivers nothing more: a wake sent to an
/// idle child stays pending (the daemon that re-hosts it delivers it), and
/// the child is ended, not given a turn.
#[tokio::test]
async fn a_draining_daemon_delivers_no_message() {
    let mut world = idle_bound_child().await;
    world.daemon.hand_over();
    world.handle(CHILD, wake("m-late")).await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert!(
        world.engine.asked.lock().unwrap().sent.is_empty(),
        "nothing fed"
    );
    let queued = world
        .run_events()
        .await
        .into_iter()
        .any(|event| matches!(event, RunEvent::TurnQueued(_)));
    assert!(!queued, "no turn queued");
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1);
}

/// s4-Q4, s4-Q5: the daemon after a drain re-hosts the child it handed
/// over as its next incarnation, cause `drain`, resuming its own
/// conversation.
#[tokio::test]
async fn the_next_daemon_rehosts_a_drained_child_resuming_its_conversation() {
    let mut world = idle_bound_child().await;
    world.daemon.hand_over();
    world.tick().await;
    world.say(exited());
    world.tick().await;
    world.daemon = restarted(&world);
    world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        owed(&world).await,
        [(1, "first".to_string()), (2, "drain".to_string())]
    );
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started.len(), 2, "started again");
    assert_eq!(started[1].resume.as_deref(), Some("n1"));
    assert_eq!(world.daemon.hosting(), 1);
}

/// `daemon stop --even-if-live` (the escalation) ends a child as before: its
/// incarnation ends `runner-exit`, and no daemon re-hosts it.
#[tokio::test]
async fn a_child_ended_by_an_escalation_is_not_handed_over() {
    let mut world = idle_bound_child().await;
    world.daemon.end_all().await;
    world.say(exited());
    world.tick().await;
    assert_eq!(ended(&world, CHILD).await, [(1, "runner-exit".to_string())]);
}

/// The one-shot's session and its run root, as text.
const ONE_SHOT_SESSION: &str = "0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b";

/// A one-shot run of the record: its session minted and its run enqueued.
async fn a_hosted_one_shot(world: &mut World) -> String {
    world.mint(ONE_SHOT_SESSION, "quick-fox", None).await;
    runs_application::Enqueuer::new(Arc::clone(&world.edge))
        .enqueue(runs_application::EnqueueRequest {
            session: ONE_SHOT_SESSION.to_string(),
            owner: None,
            harp: String::new(),
            incarnation: 1,
            mode: runs::RunMode::OneShot,
            evidence: runs_application::Evidence::passing(engine()),
            grant: None,
            spec: None,
        })
        .await
        .unwrap();
    world.tick().await;
    uuid::Uuid::from_slice(&runs::run_root(ONE_SHOT_SESSION, 1).value)
        .unwrap()
        .to_string()
}

/// How many `StopRequested` the one-shot's run stream holds, and for what.
async fn one_shot_stops(world: &World) -> Vec<String> {
    use angzarr_embedded::Payload as _;
    use run_ports::Edge as _;
    let run = angzarr_embedded::v1::Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(ONE_SHOT_SESSION, 1)),
        edition: None,
    };
    world
        .edge
        .events(&run, 0)
        .await
        .unwrap()
        .iter()
        .filter_map(|page| match &page.body {
            Some(angzarr_embedded::v1::event_page::Body::Event(any)) => {
                match runs::RunEvent::from_any(any) {
                    Ok(runs::RunEvent::StopRequested(stop)) => Some(stop.reason),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

/// U8c (owner, 2026-11-15): a one-shot a draining daemon hosts is left to
/// run within the hand-over's period, and once the period has passed on
/// the daemon's clock, still running, it is asked to stop as `daemon stop
/// --even-if-live` asks one (SIGTERM, so its caller exits 143): a
/// `RequestStop` on its run's stream, once, said in the log. Its hosting
/// thread follows the stream and stops its engine.
#[tokio::test]
async fn a_one_shot_still_running_after_the_period_is_asked_to_stop() {
    let period = std::time::Duration::from_secs(2);
    let mut world = World::built_within(Box::new(Plans), Inputs::of(BTreeMap::new()), Some(period));
    let run = a_hosted_one_shot(&mut world).await;
    assert_eq!(
        world.daemon.hosted_one_shots(),
        vec![(ONE_SHOT_SESSION.to_string(), run)],
        "the one-shot is hosted: live in the record"
    );
    world.daemon.hand_over();
    world.tick().await;
    world
        .clock
        .pass(period - std::time::Duration::from_millis(1));
    world.tick().await;
    assert!(one_shot_stops(&world).await.is_empty(), "within the period");
    world.clock.pass(std::time::Duration::from_millis(1));
    assert!(world.tick().await, "busy: it asked one to stop");
    assert_eq!(one_shot_stops(&world).await, vec!["SIGTERM".to_string()]);
    world.tick().await;
    assert_eq!(one_shot_stops(&world).await.len(), 1, "once");
    let log = world.said.lock().unwrap().join("\n");
    assert!(
        log.contains("quick-fox: a one-shot still running after 2s: its engine stopped (SIGTERM)"),
        "{log}"
    );
}

/// Each output root's read: its project and the handed `PATH`.
type RootsRead = Arc<Mutex<Vec<(String, Option<String>)>>>;

/// A plan of the child whose projects' output roots are read: each read's
/// project and handed `PATH` recorded; `root` none, the read fails.
struct Outputs {
    asked: RootsRead,
    root: Option<&'static str>,
}

impl ChildPlans for Outputs {
    fn output_root(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        self.asked
            .lock()
            .unwrap()
            .push((project_dir.to_string(), env.get("PATH").cloned()));
        self.root
            .map(str::to_string)
            .ok_or_else(|| "library-application-config-unreadable".to_string())
    }

    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, String> {
        Plans.preview(engine, agent, project_dir, env, trusted)
    }

    fn git_user(&self, _: &str, _: &BTreeMap<String, String>) -> Option<run_ports::GitUser> {
        None
    }
}

/// A world whose owner launched its child into the project `far-heron` at
/// `/far` (trusted), its output roots read by `outputs`, ticked thrice.
async fn launched_across(outputs: Outputs) -> World {
    launched_into(outputs, "far-heron", "/far", false).await
}

/// A world whose owner launched its child into the project `project` at
/// `root` (its own when `same_project`), its output roots read by
/// `outputs`, ticked thrice.
async fn launched_into(outputs: Outputs, project: &str, root: &str, same_project: bool) -> World {
    let mut world = World::new(Box::new(outputs));
    world.name_project().await;
    world.mint(OWNER, "boss", None).await;
    world
        .record_launch(CHILD, world.inputs.launch(CHILD, "kid"))
        .await;
    world
        .handle(
            OWNER,
            sessions::LaunchChild {
                child_project_id: project.to_string(),
                child_root: root.to_string(),
                trust: sessions::TargetTrust {
                    same_project,
                    trusted: true,
                },
                delegation_limit: 1,
                ..world.inputs.command(CHILD)
            },
        )
        .await;
    for _ in 0..3 {
        world.tick().await;
    }
    world
}

/// Step 8 U2b: a child launched into another project keeps its outputs in
/// THAT project's output folder, as its config says, under its own harp:
/// read in its project with the environment its launcher handed.
#[tokio::test]
async fn a_child_in_another_project_keeps_its_outputs_in_its_projects_folder() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let world = launched_across(Outputs {
        asked: Arc::clone(&asked),
        root: Some("/far/notes/"),
    })
    .await;
    let minted: Vec<(String, String)> = world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::SessionMinted(minted) => Some((minted.project_id, minted.output_dir)),
            _ => None,
        })
        .collect();
    assert_eq!(
        minted,
        [("far-heron".to_string(), "/far/notes/kid".to_string())]
    );
    assert_eq!(
        *asked.lock().unwrap(),
        [("/far".to_string(), Some("/usr/bin".to_string()))]
    );
}

/// Owner ruling 2026-11-16: a child of its owner's own project keeps its
/// outputs in its OWN folder, `<output.dir>/<its harp>`, never its owner's
/// (`/work/out`): one rule for every child, as for every session.
#[tokio::test]
async fn a_child_in_its_owners_project_keeps_its_outputs_in_its_own_folder() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let world = launched_into(
        Outputs {
            asked: Arc::clone(&asked),
            root: Some("/work/ctxloom"),
        },
        "calm-otter",
        "/work",
        true,
    )
    .await;
    let minted: Vec<String> = world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::SessionMinted(minted) => Some(minted.output_dir),
            _ => None,
        })
        .collect();
    assert_eq!(minted, ["/work/ctxloom/kid".to_string()]);
    assert_eq!(asked.lock().unwrap().len(), 1, "read in its project once");
    assert_eq!(asked.lock().unwrap()[0].0, "/work");
}

/// Step 8 U2b: a child whose project's output folder cannot be read is not
/// minted: its owner is told the launch failed, and holds it no longer.
#[tokio::test]
async fn a_child_whose_projects_output_folder_cannot_be_read_is_not_launched() {
    let world = launched_across(Outputs {
        asked: Arc::default(),
        root: None,
    })
    .await;
    assert!(
        !world
            .session_events(CHILD)
            .await
            .iter()
            .any(|event| matches!(event, SessionEvent::SessionMinted(_))),
        "not minted"
    );
    let failed = world
        .session_events(OWNER)
        .await
        .into_iter()
        .any(|event| matches!(event, SessionEvent::ChildLaunchFailed(_)));
    assert!(failed, "the owner was told");
    let said = world.said.lock().unwrap().join("\n");
    assert!(
        said.contains("kid: its output folder not read: library-application-config-unreadable"),
        "{said}"
    );
}

/// Step 8 U4: a hosted child's loadout records the agent it was launched for,
/// where its asks read it.
#[tokio::test]
async fn a_hosted_child_records_the_agent_its_launch_names() {
    let plans = ForAgent::default();
    let world = hosting_from(&plans).await;
    assert_eq!(recorded_agent(&world).await, "reviewer");
}

/// The agent the child's recorded loadout names.
async fn recorded_agent(world: &World) -> String {
    world
        .run_events()
        .await
        .into_iter()
        .find_map(|event| match event {
            RunEvent::LoadoutRecorded(recorded) => Some(recorded.loadout.agent),
            _ => None,
        })
        .expect("a recorded loadout")
}

/// The trees a hosted child's loadout was recorded drawing on.
async fn covered_trees(world: &World) -> Vec<String> {
    world
        .run_events()
        .await
        .into_iter()
        .find_map(|event| match event {
            RunEvent::LoadoutRecorded(recorded) => Some(recorded.loadout.trees),
            _ => None,
        })
        .expect("a recorded loadout")
}

/// A first observation of `tree`, a library tree, recorded on the world's edge.
async fn observed(world: &World, tree: &library_tree::TreeName) {
    let fact = library_tree::RecordTreeObserved {
        name: tree.to_string(),
        kind: library_tree::kind_of(&tree.to_string()),
        base_cause: String::new(),
        head_before: "h".to_string(),
        head_after: "h".to_string(),
        tree_after: "t".to_string(),
        changes: Vec::new(),
        dirty_after: Vec::new(),
        baseline: true,
    };
    world
        .edge
        .handle(library_tree::observation_book(tree, &fact))
        .await
        .unwrap();
}

/// A hosted child's loadout covers the library trees it draws on as they stood
/// when it was planned: the home's and its own project's checkouts', never
/// another project's.
#[tokio::test]
async fn a_hosted_childs_loadout_covers_the_home_and_its_projects_trees_only() {
    let mut world = World::new(Box::new(Plans));
    world.name_project().await;
    let checkout = |project: &str| {
        library_tree::TreeName::parse_checkout(&format!(
            "projects/{project}/checkouts/brisk-copper-moth/library"
        ))
        .expect("a checkout's tree")
    };
    observed(
        &world,
        &library_tree::TreeName::home("brisk-copper-moth").unwrap(),
    )
    .await;
    observed(&world, &checkout("calm-quiet-heron")).await;
    observed(&world, &checkout("other-quiet-heron")).await;
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "hosted");
    assert_eq!(
        covered_trees(&world).await,
        [
            "projects/calm-quiet-heron/checkouts/brisk-copper-moth/library",
            library_tree::HOME_TREE,
        ]
    );
}

/// A plan of the child that settles the agent `dev`.
struct DevPlans;

impl ChildPlans for DevPlans {
    fn output_root(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        Plans.output_root(project_dir, env)
    }

    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, String> {
        let mut previewed = Plans.preview(engine, agent, project_dir, env, trusted)?;
        previewed.plan.agent = "dev".to_string();
        Ok(previewed)
    }

    fn git_user(&self, _: &str, _: &BTreeMap<String, String>) -> Option<run_ports::GitUser> {
        None
    }
}

/// With no agent handed, a hosted child's loadout names the agent its plan
/// settled.
#[tokio::test]
async fn a_hosted_child_with_no_handed_agent_records_its_plans() {
    let mut world = World::new(Box::new(DevPlans));
    world.name_project().await;
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(recorded_agent(&world).await, "dev");
}

// ------------------------------------------- a restart (step 10e Stage 2a)
//
// The session decided a restart is owed (`RestartOwed`, from an operator's
// `RequestRestart`); the daemon that hosts the engine waits for the Active to
// Idle edge, ends the engine, and the session's next incarnation (reason
// `restart`) is hosted again resuming the engine's own conversation.

const CHILD_TWO: &str = "5f0c7a52-3333-5333-8333-000000000003";

fn restart_request() -> sessions::RequestRestart {
    sessions::RequestRestart {
        reason: sessions::RestartReason::Operator,
        note: String::new(),
    }
}

/// The `RestartOwed` events `session` holds.
async fn restarts_owed(world: &World, session: &str) -> usize {
    world
        .session_events(session)
        .await
        .iter()
        .filter(|event| matches!(event, SessionEvent::RestartOwed(_)))
        .count()
}

/// Rounds until the daemon has nothing more to do about what it was told.
async fn settle(world: &mut World) {
    for _ in 0..4 {
        world.tick().await;
    }
}

/// The messages the child's control was handed, by id and delivery.
fn handed_to_child(world: &World) -> Vec<(String, ChildDelivery)> {
    world.engine.asked.lock().unwrap().sent.clone()
}

/// Idle, a restart is carried out at once: the engine ended, in a round that
/// says it did something, its incarnation ended `restarted`, the next owed
/// for `restart` and started resuming `n1`.
#[tokio::test]
async fn a_restart_asked_of_an_idle_child_is_carried_out_at_once() {
    let mut world = idle_bound_child().await;
    world.handle(CHILD, restart_request()).await;
    assert!(world.tick().await, "the round that ended it was busy");
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "ended at once");
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "ended once");
    world.say(exited());
    settle(&mut world).await;
    assert_eq!(ended(&world, CHILD).await, [(1, "restarted".to_string())]);
    assert_eq!(
        owed(&world).await,
        [(1, "first".to_string()), (2, "restart".to_string())]
    );
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started.len(), 2, "started again");
    assert_eq!(started[1].resume.as_deref(), Some("n1"), "its conversation");
    assert_eq!(world.daemon.hosting(), 1);
}

/// Active, it is PARKED: the turn in flight is never cut; the restart is
/// carried out at the turn's end.
#[tokio::test]
async fn a_restart_asked_of_a_busy_child_waits_for_its_turn_to_end() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.handle(CHILD, restart_request()).await;
    settle(&mut world).await;
    assert_eq!(
        world.engine.asked.lock().unwrap().ends,
        0,
        "parked, not cut"
    );
    assert_eq!(restarts_owed(&world, CHILD).await, 1);
    world.say(answered(&["m-1"]));
    settle(&mut world).await;
    assert_eq!(
        world.engine.asked.lock().unwrap().ends,
        1,
        "at the turn's end"
    );
    world.say(exited());
    settle(&mut world).await;
    assert_eq!(ended(&world, CHILD).await, [(1, "restarted".to_string())]);
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started.len(), 2);
    assert_eq!(started[1].resume.as_deref(), Some("n1"));
}

/// A destroy of a live session ends its run through the kernel (the reaper's
/// `RecordRunnerLost`) while its engine still runs: the daemon ends the engine
/// it hosts, once, and the incarnation is not ended twice.
#[tokio::test]
async fn a_hosted_child_whose_run_was_ended_under_it_has_its_engine_ended() {
    let mut world = idle_bound_child().await;
    let run = runs::run_root(CHILD, 1);
    runs_application::Facts::new(Arc::clone(&world.edge))
        .runner_lost(&run)
        .await
        .unwrap();
    world.tick().await;
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "ended once");
}

/// Asked twice, or replayed after it was carried out, it restarts once.
#[tokio::test]
async fn a_request_asked_twice_or_replayed_restarts_once() {
    let mut world = idle_bound_child().await;
    let key = format!("restart:{CHILD}:1:operator");
    let keyed = || sessions::keyed_book(session_cover(CHILD), &restart_request(), &key);
    world.edge.handle(keyed()).await.unwrap();
    world.handle(CHILD, restart_request()).await;
    world.tick().await;
    world.say(exited());
    settle(&mut world).await;
    // Replayed once the new incarnation runs.
    world.edge.handle(keyed()).await.unwrap();
    settle(&mut world).await;
    assert_eq!(restarts_owed(&world, CHILD).await, 1, "recorded once");
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "ended once");
    assert_eq!(
        world.engine.started.lock().unwrap().len(),
        2,
        "restarted once"
    );
}

/// The engine exiting with no turn end (a dropped hook, a crash) forces Idle:
/// the restart owed proceeds.
#[tokio::test]
async fn an_engine_exit_without_a_turn_end_lets_a_parked_restart_proceed() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.handle(CHILD, restart_request()).await;
    settle(&mut world).await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 0, "parked");
    world.say(exited());
    settle(&mut world).await;
    assert_eq!(ended(&world, CHILD).await, [(1, "runner-exit".to_string())]);
    assert_eq!(
        owed(&world).await,
        [(1, "first".to_string()), (2, "restart".to_string())]
    );
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started.len(), 2, "started again");
    assert_eq!(started[1].resume.as_deref(), Some("n1"));
}

/// A parked agent does not block another's launch.
#[tokio::test]
async fn a_second_agents_launch_is_not_blocked_while_the_first_is_parked() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.handle(CHILD, restart_request()).await;
    settle(&mut world).await;
    assert_eq!(world.daemon.hosting(), 1);
    world.mint(CHILD_TWO, "kid-two", Some(OWNER)).await;
    settle(&mut world).await;
    assert_eq!(world.daemon.hosting(), 2, "the second is hosted");
    assert_eq!(
        world.engine.asked.lock().unwrap().ends,
        0,
        "the first is parked still"
    );
}

/// While parked: a steer still reaches the turn in flight; a wake waits
/// and starts the resumed session's first turn.
#[tokio::test]
async fn a_parked_child_takes_a_steer_and_holds_a_wake_for_the_resumed_session() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.handle(CHILD, restart_request()).await;
    world
        .handle(
            CHILD,
            sessions::SendMessage {
                message_id: "i-1".to_string(),
                delivery: Delivery::Wake,
                text: "fyi".to_string(),
                requester: None,
                in_reply_to: None,
                record_unwakeable: false,
            },
        )
        .await;
    settle(&mut world).await;
    assert!(
        !handed_to_child(&world).iter().any(|(id, _)| id == "i-1"),
        "the wake waits"
    );
    world
        .handle(
            CHILD,
            sessions::SendMessage {
                message_id: "s-1".to_string(),
                delivery: Delivery::Steer,
                text: "stop".to_string(),
                requester: None,
                in_reply_to: None,
                record_unwakeable: false,
            },
        )
        .await;
    settle(&mut world).await;
    assert!(
        handed_to_child(&world).contains(&("s-1".to_string(), ChildDelivery::Steer)),
        "the steer reaches the turn in flight"
    );
    assert_eq!(world.engine.asked.lock().unwrap().ends, 0, "still parked");
    // The turn ends carrying the steer; the restart is carried out; the wake
    // is still owed and starts the resumed session's turn.
    world.say(answered(&["m-1", "s-1"]));
    settle(&mut world).await;
    world.say(exited());
    settle(&mut world).await;
    assert_eq!(world.daemon.hosting(), 1, "resumed");
    let queued: Vec<Vec<String>> = world
        .events_of_run(2)
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::TurnQueued(queued) => Some(queued.message_ids),
            _ => None,
        })
        .collect();
    assert_eq!(queued, vec![vec!["i-1".to_string()]]);
}

/// A daemon restarted mid-park (its folds start from 0, its hosting lost):
/// the restart owed is in the stream and is honoured exactly once.
#[tokio::test]
async fn a_restart_owed_survives_the_daemon_and_is_honoured_once() {
    let mut world = killed_with_a_bound_child().await;
    world.handle(CHILD, restart_request()).await;
    world.daemon = restarted(&world);
    world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    for _ in 0..4 {
        world.tick().await;
    }
    assert_eq!(
        owed(&world).await,
        [(1, "first".to_string()), (2, "restart".to_string())]
    );
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started.len(), 2, "started again, once");
    assert_eq!(started[1].resume.as_deref(), Some("n1"));
    // A fresh fold of the same stream asks for nothing more.
    world.daemon = restarted(&world);
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(world.engine.started.lock().unwrap().len(), 2, "not again");
}

/// Runs the future `body` makes on a thread and runtime of their own with a stack the size of the daemon's: a run's
/// end is told to its session through the kernel's chain of policy steps, whose futures outgrow a
/// test thread's.
fn on_a_big_stack<F: std::future::Future<Output = ()> + 'static>(body: fn() -> F) {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime")
                .block_on(body());
        })
        .expect("a thread")
        .join()
        .expect("the test body passed");
}

/// The projector is the daemon's: it outlives the engine's exit, and a second
/// restart of the new incarnation is a second restart.
#[test]
fn a_restarted_child_can_be_restarted_again() {
    on_a_big_stack(a_restarted_child_can_be_restarted_again_body);
}

async fn a_restarted_child_can_be_restarted_again_body() {
    let mut world = idle_bound_child().await;
    world.handle(CHILD, restart_request()).await;
    settle(&mut world).await;
    world.say(exited());
    settle(&mut world).await;
    assert_eq!(world.engine.started.lock().unwrap().len(), 2);
    world.say(ChildObservation::Started {
        native_id: "n1".to_string(),
    });
    world.tick().await;
    world.handle(CHILD, restart_request()).await;
    settle(&mut world).await;
    world.say(exited());
    settle(&mut world).await;
    assert_eq!(world.engine.started.lock().unwrap().len(), 3);
    assert_eq!(
        ended(&world, CHILD).await,
        [(1, "restarted".to_string()), (2, "restarted".to_string())]
    );
    assert_eq!(
        owed(&world).await,
        [
            (1, "first".to_string()),
            (2, "restart".to_string()),
            (3, "restart".to_string())
        ]
    );
}

/// A daemon handing over restarts nothing: it ends the idle child to hand it
/// over (`drained`), the restart still owed in its stream for the daemon that
/// re-hosts it, which resumes it for the cause `restart`.
#[tokio::test]
async fn a_draining_daemon_hands_a_child_owed_a_restart_over_and_restarts_none() {
    let mut world = idle_bound_child().await;
    world.handle(CHILD, restart_request()).await;
    world.daemon.hand_over();
    settle(&mut world).await;
    assert_eq!(
        world.engine.asked.lock().unwrap().ends,
        1,
        "ended once, to hand over"
    );
    world.say(exited());
    settle(&mut world).await;
    assert_eq!(ended(&world, CHILD).await, [(1, "drained".to_string())]);
    assert_eq!(
        world.engine.started.lock().unwrap().len(),
        1,
        "not started again"
    );
    world.daemon = restarted(&world);
    world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    settle(&mut world).await;
    assert_eq!(
        owed(&world).await,
        [(1, "first".to_string()), (2, "restart".to_string())]
    );
}

const PRIMARY: &str = "5f0c7a52-4444-5444-8444-000000000004";

/// Only an engine this daemon hosts is ended: a primary (its own terminal
/// session, run by its `ctxloom run` process) owed a restart is not, and no
/// child hosted here is ended in its stead.
#[tokio::test]
async fn a_restart_owed_to_an_engine_this_daemon_does_not_host_ends_no_other() {
    let mut world = idle_bound_child().await;
    world.mint(PRIMARY, "prim", None).await;
    world
        .edge
        .handle(sessions::bind_book(
            session_cover(PRIMARY),
            &sessions::BindEngineSession {
                native_id: "p1".to_string(),
                transcript_path: String::new(),
                engine_version: None,
            },
        ))
        .await
        .unwrap();
    runs_application::Enqueuer::new(Arc::clone(&world.edge))
        .enqueue(runs_application::EnqueueRequest {
            session: PRIMARY.to_string(),
            owner: None,
            harp: String::new(),
            incarnation: 1,
            mode: runs::RunMode::Interactive,
            evidence: runs_application::Evidence::passing(engine()),
            grant: None,
            spec: None,
        })
        .await
        .unwrap();
    runs_application::Facts::new(Arc::clone(&world.edge))
        .record(
            &runs_application::Identity {
                run: runs::run_root(PRIMARY, 1),
                session: angzarr_embedded::v1::Uuid::from_bytes(
                    *uuid::Uuid::parse_str(PRIMARY).unwrap().as_bytes(),
                ),
                incarnation: 1,
                harp: "prim".to_string(),
                depth: 0,
            },
            runs_application::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                runtime: "host".to_string(),
                workspace: "/work".to_string(),
                pid: 7,
            }),
        )
        .await
        .unwrap();
    world.handle(PRIMARY, restart_request()).await;
    assert_eq!(
        restarts_owed(&world, PRIMARY).await,
        1,
        "the session owes it"
    );
    settle(&mut world).await;
    assert_eq!(
        world.engine.asked.lock().unwrap().ends,
        0,
        "nothing ended here"
    );
    assert_eq!(world.daemon.hosting(), 1);
}

// P3 (owner ruling 2026-11-25, "record the decision's outputs"): a hosted
// child's enqueue records what its plan decided, so a start (and any process
// that reads the stream) launches from the record, never from live config.
// RED: `RunEnqueued.spec` is not filled.

/// The spec the child's run was enqueued with.
async fn spec_of(world: &World, incarnation: u32) -> runs::LaunchSpec {
    world
        .events_of_run(incarnation)
        .await
        .into_iter()
        .find_map(|event| match event {
            RunEvent::RunEnqueued(enqueued) => enqueued.spec,
            _ => None,
        })
        .unwrap_or_else(|| panic!("run {incarnation} was enqueued with no launch spec"))
}

/// A hosted child's run enqueue records what its plan decided: model, context,
/// git identity and its environment by name with each value sealed, never in
/// the clear.
#[tokio::test]
async fn a_hosted_childs_enqueue_records_what_its_plan_decided() {
    let world = World::hosting().await;
    let spec = spec_of(&world, 1).await;
    assert_eq!(spec.model, "opus");
    assert_eq!(spec.context, "THE-CONTEXT");
    assert_eq!(
        spec.git_user,
        runs::GitIdentity {
            name: "Alice".to_string(),
            email: "alice@example.com".to_string(),
        }
    );
    // The environment is recorded by NAME, each value sealed: no value of
    // the hand-off (`SECRET=v`) rides the event in the clear.
    let names: Vec<&str> = spec.env.iter().map(|e| e.name.as_str()).collect();
    assert!(names.contains(&"SECRET"), "{names:?}");
    for entry in &spec.env {
        assert_ne!(entry.value.sealed, b"v".to_vec(), "{} is plain", entry.name);
    }
}

// T21 kept: a re-host is a NEW enqueue, planned then, and recorded: the
// first incarnation's record keeps what it launched with, the second's says
// what the config said when it was enqueued. Nothing re-plans between an
// enqueue and its start, so a start never differs from its record.
struct Remodelled(String);

impl ChildPlans for Remodelled {
    fn output_root(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        Plans.output_root(project_dir, env)
    }

    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, String> {
        let mut previewed = Plans.preview(engine, agent, project_dir, env, trusted)?;
        previewed.plan.model = self.0.clone();
        Ok(previewed)
    }

    fn git_user(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Option<run_ports::GitUser> {
        Plans.git_user(project_dir, env)
    }
}

/// A re-host after a config edit records its own plan on the new incarnation's
/// run, and the first incarnation's recorded plan is left as it launched.
#[tokio::test]
async fn a_rehost_after_a_config_edit_records_its_own_plan_and_leaves_the_first() {
    let mut world = killed_with_a_bound_child().await;
    world.daemon = restarted_on(&world, Box::new(Remodelled("sonnet".to_string())));
    world
        .daemon
        .start_up(&world.edge.store, world.edge.catalog())
        .await
        .unwrap();
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(
        spec_of(&world, 1).await.model,
        "opus",
        "what it launched with"
    );
    assert_eq!(spec_of(&world, 2).await.model, "sonnet", "the new plan's");
}

/// The distill write as the root makes it, in its record alone: what it was
/// asked is kept, and its outcome (a written one) recorded on the run.
struct Distilled {
    edge: Arc<TestEdge>,
    asked: Arc<Mutex<Vec<daemon_board::DistillDue>>>,
}

impl crate::Distilling for Distilled {
    fn write(&self, due: daemon_board::DistillDue) -> run_ports::BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let root = uuid::Uuid::parse_str(&due.run).map_err(|e| e.to_string())?;
            let cover = Cover {
                domain: runs::RUN_DOMAIN.to_string(),
                root: Some(angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes())),
                edition: None,
            };
            let key = format!("distill:{}", due.run);
            self.asked.lock().unwrap().push(due);
            let fact = runs::RecordDistillWritten {
                end: Vec::new(),
                notices: Vec::new(),
            };
            self.edge
                .handle(sessions::fact_book(cover, &fact, &key))
                .await
                .map(|_| ())
                .map_err(|e| format!("{e:?}"))
        })
    }
}

const DISTILLER: &str = "5f0c7a52-4444-5444-8444-000000000004";

/// A distill run's stream: enqueued with its purpose, one turn queued, and
/// (when `answer` is given) completed with that answer.
async fn distill_run(world: &World, answer: Option<&str>) -> Cover {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(DISTILLER, 1)),
        edition: None,
    };
    let enqueue = runs::EnqueueRun {
        face: None,
        session: DISTILLER.to_string(),
        incarnation: 1,
        mode: runs::RunMode::Structured,
        prompt_given: true,
        engine: engine().to_string(),
        drivable_engines: vec![engine().to_string()],
        credential: runs::CredentialEvidence::default(),
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: Some(runs::LaunchSpec {
            distill: Some(runs::DistillPurpose {
                reference: "projects/calm-quiet-heron/bundles/demo/fragments/x".to_string(),
                kind: "fragment".to_string(),
                digest: "d1".to_string(),
                etag: "3".to_string(),
                cwd: "/work".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        }),
        session_runtime: String::new(),
        harp: String::new(),
        owner: None,
    };
    let queue = runs::QueueTurn {
        session: String::new(),
        prompt_ref: String::new(),
        resume: false,
        message_ids: Vec::new(),
        delivery: TurnDelivery::Wake,
        requester: None,
    };
    for command in [
        runs::RunCommand::from(enqueue),
        runs::RunCommand::from(queue),
    ] {
        world
            .edge
            .handle(CommandBook::command_of(cover.clone(), &command))
            .await
            .unwrap();
    }
    if let Some(answer) = answer {
        let completed = runs::RecordTurnCompleted {
            turn: 1,
            answer: answer.to_string(),
            ..Default::default()
        };
        world
            .edge
            .handle(sessions::fact_book(
                cover.clone(),
                &completed,
                "turn:d:1:completed",
            ))
            .await
            .unwrap();
    }
    cover
}

/// Owner 2026-11-28: the loop writes a distill run once its answer is
/// recorded, and what it came to is recorded on the run's stream; a run with
/// no answer yet is not due, and one written is never written again.
#[tokio::test]
async fn a_distill_runs_recorded_answer_is_written_once_and_its_outcome_recorded() {
    let mut world = World::new(Box::new(Plans));
    let unanswered = distill_run(&world, None).await;
    world.tick().await;
    assert!(world.distilled.lock().unwrap().is_empty(), "no answer yet");
    let completed = runs::RecordTurnCompleted {
        turn: 1,
        answer: "SHORT".to_string(),
        ..Default::default()
    };
    world
        .edge
        .handle(sessions::fact_book(
            unanswered.clone(),
            &completed,
            "turn:d:1:completed",
        ))
        .await
        .unwrap();
    world.tick().await;
    {
        let asked = world.distilled.lock().unwrap();
        let [due] = asked.as_slice() else {
            panic!("one write asked: {asked:?}");
        };
        assert_eq!(due.answer, "SHORT");
        assert_eq!(due.purpose.digest, "d1");
        assert_eq!(due.purpose.etag, "3");
    }
    let recorded: Vec<RunEvent> = events(&world.edge, &unanswered)
        .await
        .iter()
        .map(|any| RunEvent::from_any(any).unwrap())
        .collect();
    assert!(
        recorded
            .iter()
            .any(|event| matches!(event, RunEvent::DistillWritten(_))),
        "its outcome is on the run's stream: {recorded:?}"
    );
    world.tick().await;
    assert_eq!(world.distilled.lock().unwrap().len(), 1, "written once");
}

// ------------------------------------------------------------ generated titles

const PERSON: &str = "5f0c7a52-5555-5555-8555-000000000005";
const TITLER: &str = "5f0c7a52-6666-5666-8666-000000000006";

/// What the root's titler hosting answers for a session owed a title.
#[derive(Clone)]
enum Reply {
    /// Host a one-shot that depends on `inputs`.
    Host { inputs: String },
    /// Refuse the launch, as a failure of this kind on these inputs.
    Declined {
        kind: sessions::TitleFailureKind,
        inputs: String,
    },
    /// Nothing is hosted for it.
    Skip,
}

/// What hosts a titler as the root does, in its record alone: what it was
/// asked about is kept, with the hand-off it was given, and it answers as
/// `reply` says.
struct Titling {
    asked: Arc<Mutex<Vec<(daemon_board::TitleOwed, crate::ChildInputs)>>>,
    reply: Arc<Mutex<Reply>>,
}

impl crate::TitleHosting for Titling {
    fn host_request(
        &self,
        owed: &daemon_board::TitleOwed,
        handed: &crate::ChildInputs,
    ) -> crate::TitleHost {
        self.asked
            .lock()
            .unwrap()
            .push((owed.clone(), handed.clone()));
        match self.reply.lock().unwrap().clone() {
            Reply::Host { inputs } => crate::TitleHost::Host {
                request: Box::new(crate::HostRequest {
                    env: handed.env.clone(),
                    request: run_control::OneShot {
                        run: client_args::RunRequest {
                            prompt: owed.prompt.clone(),
                            ..Default::default()
                        },
                        titling: Some(runs::TitlePurpose {
                            session: owed.session.clone(),
                            project_id: owed.project_id.clone(),
                            retitle: owed.retitle.clone(),
                            attempt: owed.attempt,
                            inputs: inputs.clone(),
                        }),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                inputs,
            },
            Reply::Declined { kind, inputs } => {
                crate::TitleHost::Declined(session_policies::TitleFailure {
                    reason: "runs-no-credential".to_string(),
                    kind,
                    inputs,
                })
            }
            Reply::Skip => crate::TitleHost::Skip,
        }
    }
}

/// A host that keeps each one-shot it is asked to host.
struct Hosted(Arc<Mutex<Vec<crate::HostRequest>>>);

impl crate::OneShotHost for Hosted {
    fn host(
        &self,
        request: crate::HostRequest,
        _: crate::Told,
    ) -> Option<std::thread::JoinHandle<()>> {
        self.0.lock().unwrap().push(request);
        None
    }
}

/// A host whose one-shot runs on a thread held until the test releases it.
struct Held(Arc<std::sync::atomic::AtomicBool>);

impl crate::OneShotHost for Held {
    fn host(&self, _: crate::HostRequest, _: crate::Told) -> Option<std::thread::JoinHandle<()>> {
        let release = Arc::clone(&self.0);
        std::thread::Builder::new()
            .spawn(move || {
                while !release.load(std::sync::atomic::Ordering::SeqCst) {
                    std::thread::yield_now();
                }
            })
            .ok()
    }
}

/// What a daemon hosts is its children and its one-shots together: one of
/// each is two, and a one-shot let go leaves the child.
#[tokio::test]
async fn a_daemon_hosts_its_children_and_its_one_shots_together() {
    let mut world = World::hosting().await;
    let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let one_shots = Arc::new(crate::OneShots::new(Box::new(Held(Arc::clone(&release)))));
    world.daemon = world.daemon.hosting_one_shots(Arc::clone(&one_shots));
    assert_eq!(world.daemon.hosting(), 1, "the child alone");
    one_shots.start(
        agent_feed_port::Recorded::applied(agent_feed_port::Gate::OneShotHanded, true).unwrap(),
        crate::HostRequest::default(),
    );
    assert_eq!(world.daemon.hosting(), 2, "the child and the one-shot");
    release.store(true, std::sync::atomic::Ordering::SeqCst);
    for thread in one_shots.take_threads() {
        thread.join().unwrap();
    }
    assert_eq!(world.daemon.hosting(), 1, "the one-shot let go");
}

struct Titles {
    world: World,
    asked: Arc<Mutex<Vec<(daemon_board::TitleOwed, crate::ChildInputs)>>>,
    hosted: Arc<Mutex<Vec<crate::HostRequest>>>,
    reply: Arc<Mutex<Reply>>,
}

/// A world whose daemon hosts titlers through `Titling`, and a person's
/// session in it, minted and not yet prompted.
async fn titling(declared: bool) -> Titles {
    let reply = if declared {
        Reply::Host {
            inputs: "agent=small".to_string(),
        }
    } else {
        Reply::Skip
    };
    titling_as(reply).await
}

/// A world whose titler hosting answers `reply`.
async fn titling_as(reply: Reply) -> Titles {
    let mut world = World::new(Box::new(Plans));
    world.name_project().await;
    let reply = Arc::new(Mutex::new(reply));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let hosted = Arc::new(Mutex::new(Vec::new()));
    let daemon = world.daemon;
    world.daemon = daemon
        .titling(Arc::new(Titling {
            asked: Arc::clone(&asked),
            reply: Arc::clone(&reply),
        }))
        .hosting_one_shots(Arc::new(crate::OneShots::new(Box::new(Hosted(
            Arc::clone(&hosted),
        )))));
    world
        .handle(
            PERSON,
            sessions::MintSession {
                harp: "amber-swift-owl".to_string(),
                project_id: "calm-otter".to_string(),
                project_dir: "/work".to_string(),
                output_dir: "/work/out".to_string(),
                engine: engine().to_string(),
                origin: sessions::Origin::Session,
                started_at: None,
                depth: 0,
                owner: None,
                workspace: String::new(),
                title: None,
                runtime: String::new(),
            },
        )
        .await;
    Titles {
        world,
        asked,
        hosted,
        reply,
    }
}

async fn prompt_the_person(world: &World, prompt: &str) {
    let fact = runs::RecordPromptSubmitted {
        prompt_id: "p1".to_string(),
        prompt: prompt.to_string(),
        extra: Default::default(),
    };
    // What the engine's hooks observed is the run's: the person's first run
    // is enqueued (a second prompt finds it so), and the prompt told on it.
    let _ = runs_application::Enqueuer::new(Arc::clone(&world.edge))
        .enqueue(runs_application::EnqueueRequest {
            session: PERSON.to_string(),
            owner: None,
            harp: String::new(),
            incarnation: 1,
            mode: runs::RunMode::Interactive,
            evidence: runs_application::Evidence::passing(ENGINE),
            grant: None,
            spec: None,
        })
        .await;
    world
        .edge
        .handle(sessions::fact_book(
            Cover {
                domain: runs::RUN_DOMAIN.to_string(),
                root: Some(runs::run_root(PERSON, 1)),
                edition: None,
            },
            &fact,
            "prompt:p1",
        ))
        .await
        .unwrap();
}

/// A live untitled session with a prompt is owed a titler, hosted once.
#[tokio::test]
async fn an_untitled_session_with_a_prompt_has_its_titler_hosted_once() {
    let mut t = titling(true).await;
    t.world.tick().await;
    assert!(t.hosted.lock().unwrap().is_empty(), "no prompt yet");
    prompt_the_person(&t.world, "fix the build").await;
    t.world.tick().await;
    t.world.tick().await;
    t.world.tick().await;
    let hosted = t.hosted.lock().unwrap();
    let [one] = hosted.as_slice() else {
        panic!("one titler hosted: {}", hosted.len());
    };
    assert_eq!(one.request.run.prompt, "fix the build");
    assert_eq!(t.asked.lock().unwrap().len(), 1, "asked once");
}

/// No titler agent declared: nothing is hosted, and the session keeps its
/// literal title.
#[tokio::test]
async fn a_project_that_declares_no_titler_hosts_none() {
    let mut t = titling(false).await;
    prompt_the_person(&t.world, "fix the build").await;
    t.world.tick().await;
    t.world.tick().await;
    assert!(t.hosted.lock().unwrap().is_empty());
}

/// A session no launch recorded (a primary a person started) hands the titler
/// nothing: its environment is empty, never the daemon's own.
#[tokio::test]
async fn a_primary_sessions_titler_is_given_no_hand_off() {
    let mut t = titling(true).await;
    prompt_the_person(&t.world, "fix the build").await;
    t.world.tick().await;
    t.world.tick().await;
    let asked = t.asked.lock().unwrap();
    let (owed, handed) = &asked[0];
    assert_eq!(owed.attempt, 1);
    assert!(
        handed.env.is_empty() && handed.launcher.is_empty(),
        "{handed:?}"
    );
    let hosted = t.hosted.lock().unwrap();
    assert!(hosted[0].env.is_empty());
}

async fn title_failures(world: &World) -> Vec<sessions::TitleFailed> {
    world
        .session_events(PERSON)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::TitleFailed(failed) => Some(failed),
            _ => None,
        })
        .collect()
}

/// What `PERSON`'s stream holds of titler launches handed (D28).
async fn title_handed(world: &World) -> Vec<sessions::OneShotHanded> {
    world
        .session_events(PERSON)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::OneShotHanded(handed) => Some(handed),
            _ => None,
        })
        .collect()
}

/// D28 (owner ruling 2026-12-05): the launch is recorded before it is made,
/// once for the attempt, so a resend (a restart that replays) launches nothing.
#[tokio::test]
async fn a_titler_launch_is_recorded_handed_before_it_is_made_once() {
    let mut t = titling(true).await;
    prompt_the_person(&t.world, "fix the build").await;
    for _ in 0..4 {
        t.world.tick().await;
    }
    assert_eq!(
        title_handed(&t.world).await,
        [sessions::OneShotHanded {
            retitle: String::new(),
            attempt: 1,
        }]
    );
    assert_eq!(t.hosted.lock().unwrap().len(), 1, "launched once");
}

/// A DUPLICATE launches nothing: the attempt was handed in a life this one
/// replays, and the board this daemon reads has not folded the record yet.
#[tokio::test]
async fn a_titler_attempt_already_handed_launches_nothing() {
    let mut t = titling(true).await;
    prompt_the_person(&t.world, "fix the build").await;
    t.world
        .edge
        .handle(sessions::fact_book(
            session_cover(PERSON),
            &sessions::RecordOneShotHanded {
                retitle: String::new(),
                attempt: 1,
            },
            &sessions::title_run_key(PERSON, "", 1),
        ))
        .await
        .unwrap();
    for _ in 0..4 {
        t.world.tick().await;
    }
    assert!(t.hosted.lock().unwrap().is_empty(), "nothing launched");
}

/// A titler run for `PERSON`'s attempt `attempt`, enqueued, its turn queued,
/// and its owner lost with no answer recorded: the daemon died after the
/// engine answered and before the answer was.
async fn lost_titler_run(world: &World, attempt: u32) {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(TITLER, 1)),
        edition: None,
    };
    let enqueue = runs::EnqueueRun {
        face: None,
        session: TITLER.to_string(),
        incarnation: 1,
        mode: runs::RunMode::Structured,
        prompt_given: true,
        engine: engine().to_string(),
        drivable_engines: vec![engine().to_string()],
        credential: runs::CredentialEvidence::default(),
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: Some(runs::LaunchSpec {
            title: Some(runs::TitlePurpose {
                session: PERSON.to_string(),
                project_id: "calm-otter".to_string(),
                retitle: String::new(),
                attempt,
                inputs: String::new(),
            }),
            ..Default::default()
        }),
        session_runtime: String::new(),
        harp: String::new(),
        owner: None,
    };
    let queue = runs::QueueTurn {
        session: String::new(),
        prompt_ref: String::new(),
        resume: false,
        message_ids: Vec::new(),
        delivery: TurnDelivery::Wake,
        requester: None,
    };
    for command in [
        runs::RunCommand::from(enqueue),
        runs::RunCommand::from(queue),
    ] {
        world
            .edge
            .handle(CommandBook::command_of(cover.clone(), &command))
            .await
            .unwrap();
    }
    world
        .edge
        .handle(sessions::fact_book(
            cover,
            &runs::RecordRunnerLost::default(),
            "runner-lost:t",
        ))
        .await
        .unwrap();
}

/// The daemon dies between a one-shot's answer and its record: the launch was
/// recorded, the answer was not. No second launch is made (it would be a second
/// paid LLM call); the lost run is a failed attempt, retried under the backoff.
#[tokio::test]
async fn a_titler_lost_between_its_answer_and_its_record_is_not_launched_again() {
    let mut t = titling(true).await;
    prompt_the_person(&t.world, "fix the build").await;
    t.world
        .edge
        .handle(sessions::fact_book(
            session_cover(PERSON),
            &sessions::RecordOneShotHanded {
                retitle: String::new(),
                attempt: 1,
            },
            &sessions::title_run_key(PERSON, "", 1),
        ))
        .await
        .unwrap();
    lost_titler_run(&t.world, 1).await;
    for _ in 0..6 {
        t.world.tick().await;
    }
    assert!(t.hosted.lock().unwrap().is_empty(), "no second launch");
    let failed = title_failures(&t.world).await;
    let [one] = failed.as_slice() else {
        panic!("one failed attempt: {failed:?}");
    };
    assert_eq!(
        (one.attempt, one.kind, one.reason.as_str()),
        (1, sessions::TitleFailureKind::Retryable, "title-run-lost")
    );
}

/// The daemon died between the record and the launch: handed, and no run was
/// enqueued. A daemon at its start counts it a failed attempt.
#[tokio::test]
async fn a_titler_handed_and_never_enqueued_is_a_failed_attempt_at_the_next_start() {
    let mut t = titling(true).await;
    prompt_the_person(&t.world, "fix the build").await;
    t.world
        .edge
        .handle(sessions::fact_book(
            session_cover(PERSON),
            &sessions::RecordOneShotHanded {
                retitle: String::new(),
                attempt: 1,
            },
            &sessions::title_run_key(PERSON, "", 1),
        ))
        .await
        .unwrap();
    t.world
        .daemon
        .start_up(&t.world.edge.store, t.world.edge.catalog())
        .await
        .unwrap();
    for _ in 0..4 {
        t.world.tick().await;
    }
    assert!(t.hosted.lock().unwrap().is_empty());
    let failed = title_failures(&t.world).await;
    let [one] = failed.as_slice() else {
        panic!("one failed attempt: {failed:?}");
    };
    assert_eq!(
        (one.attempt, one.kind, one.reason.as_str()),
        (
            1,
            sessions::TitleFailureKind::Retryable,
            "title-launch-lost"
        )
    );
}

/// A launch the root refuses is recorded on the session as the failure its
/// kind says, once for the attempt, and nothing is hosted.
#[tokio::test]
async fn a_titler_launch_the_root_declines_is_recorded_as_a_failure_of_its_kind() {
    let mut t = titling_as(Reply::Declined {
        kind: sessions::TitleFailureKind::NeedsChange,
        inputs: "agent=small".to_string(),
    })
    .await;
    prompt_the_person(&t.world, "fix the build").await;
    for _ in 0..4 {
        t.world.tick().await;
    }
    assert!(t.hosted.lock().unwrap().is_empty());
    let failed = title_failures(&t.world).await;
    let [one] = failed.as_slice() else {
        panic!("one failure: {failed:?}");
    };
    assert_eq!(
        (
            one.attempt,
            one.kind,
            one.inputs.as_str(),
            one.reason.as_str()
        ),
        (
            1,
            sessions::TitleFailureKind::NeedsChange,
            "agent=small",
            "runs-no-credential"
        )
    );
}

/// A needs-change failure waits for what it depended on to change: the same
/// inputs host nothing and record nothing; different ones host the next attempt.
#[tokio::test]
async fn a_needs_change_failure_is_tried_again_only_when_its_inputs_change() {
    let mut t = titling_as(Reply::Declined {
        kind: sessions::TitleFailureKind::NeedsChange,
        inputs: "agent=small".to_string(),
    })
    .await;
    prompt_the_person(&t.world, "fix the build").await;
    for _ in 0..4 {
        t.world.tick().await;
    }
    assert_eq!(title_failures(&t.world).await.len(), 1);
    for _ in 0..4 {
        t.world.tick().await;
    }
    assert_eq!(
        title_failures(&t.world).await.len(),
        1,
        "unchanged: not again"
    );
    assert!(t.hosted.lock().unwrap().is_empty());
    *t.reply.lock().unwrap() = Reply::Host {
        inputs: "agent=other".to_string(),
    };
    for _ in 0..4 {
        t.world.tick().await;
    }
    let hosted = t.hosted.lock().unwrap();
    let [one] = hosted.as_slice() else {
        panic!("the second attempt hosted: {}", hosted.len());
    };
    assert_eq!(one.request.titling.as_ref().unwrap().attempt, 2);
}

/// The titler run's stream: enqueued for `PERSON`'s title, one turn queued,
/// and completed with `answer`.
async fn titler_run(world: &World, answer: &str) -> Cover {
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(TITLER, 1)),
        edition: None,
    };
    let enqueue = runs::EnqueueRun {
        face: None,
        session: TITLER.to_string(),
        incarnation: 1,
        mode: runs::RunMode::Structured,
        prompt_given: true,
        engine: engine().to_string(),
        drivable_engines: vec![engine().to_string()],
        credential: runs::CredentialEvidence::default(),
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: Some(runs::LaunchSpec {
            title: Some(runs::TitlePurpose {
                session: PERSON.to_string(),
                project_id: "calm-otter".to_string(),
                retitle: String::new(),
                attempt: 1,
                inputs: String::new(),
            }),
            ..Default::default()
        }),
        session_runtime: String::new(),
        harp: String::new(),
        owner: None,
    };
    let queue = runs::QueueTurn {
        session: String::new(),
        prompt_ref: String::new(),
        resume: false,
        message_ids: Vec::new(),
        delivery: TurnDelivery::Wake,
        requester: None,
    };
    for command in [
        runs::RunCommand::from(enqueue),
        runs::RunCommand::from(queue),
    ] {
        world
            .edge
            .handle(CommandBook::command_of(cover.clone(), &command))
            .await
            .unwrap();
    }
    let completed = runs::RecordTurnCompleted {
        turn: 1,
        answer: answer.to_string(),
        ..Default::default()
    };
    world
        .edge
        .handle(sessions::fact_book(
            cover.clone(),
            &completed,
            "turn:t:1:completed",
        ))
        .await
        .unwrap();
    cover
}

async fn title_events(world: &World) -> Vec<sessions::TitleSet> {
    world
        .session_events(PERSON)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::TitleSet(set) => Some(set),
            _ => None,
        })
        .collect()
}

/// The answer is offered to its session, which records it as a generated
/// title once, and the run records it was dealt with.
#[tokio::test]
async fn a_titlers_answer_becomes_the_sessions_generated_title_once() {
    let mut t = titling(true).await;
    let run = titler_run(&t.world, "\"Fixing the build\"\nthanks").await;
    t.world.tick().await;
    t.world.tick().await;
    assert_eq!(
        title_events(&t.world).await,
        [sessions::TitleSet {
            title: "Fixing the build".to_string(),
            generated: true,
        }]
    );
    let recorded: Vec<RunEvent> = events(&t.world.edge, &run)
        .await
        .iter()
        .map(|any| RunEvent::from_any(any).unwrap())
        .collect();
    assert!(
        recorded
            .iter()
            .any(|event| matches!(event, RunEvent::TitleWritten(w) if w.applied)),
        "{recorded:?}"
    );
    t.world.tick().await;
    assert_eq!(title_events(&t.world).await.len(), 1, "once");
}

/// An earlier rename wins: the session decides, and records nothing of the
/// suggestion.
#[tokio::test]
async fn a_suggested_title_loses_to_an_earlier_rename() {
    let mut t = titling(true).await;
    t.world
        .handle(
            PERSON,
            sessions::SetSessionTitle {
                title: "mine".to_string(),
                requester: None,
            },
        )
        .await;
    titler_run(&t.world, "Theirs").await;
    t.world.tick().await;
    t.world.tick().await;
    let titles = title_events(&t.world).await;
    assert_eq!(titles.len(), 1, "{titles:?}");
    assert!(!titles[0].generated);
}

// ------------------------------------------------- a close cuts a turn

/// The child's owner, as its mint names it.
async fn owner_of_child(world: &World) -> SessionRef {
    world
        .session_events(CHILD)
        .await
        .into_iter()
        .find_map(|event| match event {
            SessionEvent::SessionMinted(minted) => minted.owner,
            _ => None,
        })
        .expect("the child is minted for its owner")
}

/// The notices told to the owner of the child: their texts, in order.
pub(crate) async fn owner_notices(world: &World) -> Vec<String> {
    world
        .session_events(OWNER)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::MessageSent(sent)
                if sent.message_id.starts_with(session_policies::NOTICE_PREFIX) =>
            {
                Some(sent.text)
            }
            _ => None,
        })
        .collect()
}

/// A busy child closed by `requester` (none: the user): its turn is cut by
/// the close's end of its engine, and then it exits. Its incarnation's end.
async fn close_mid_turn(world: &mut World, requester: Option<SessionRef>) -> Vec<(u32, String)> {
    busy_child(world).await;
    world
        .handle(
            CHILD,
            sessions::CloseSession {
                cause: "done".to_string(),
                requester,
            },
        )
        .await;
    for _ in 0..3 {
        world.tick().await;
    }
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "ended once");
    // The close's end cuts the turn in flight, as the engine reports it,
    // then the engine exits.
    world.say(ChildObservation::TurnEnded {
        message_ids: vec!["m-1".to_string()],
        outcome: TurnOutcome::Cut {
            native_id: Some("n1".to_string()),
            output: "[Request interrupted by user]".to_string(),
            exited: false,
        },
    });
    world.say(exited());
    for _ in 0..3 {
        world.tick().await;
    }
    ended(world, CHILD).await
}

/// Owner 2026-12-02: an owner that closes its own child mid-turn is told
/// nothing of it: not the turn the close cut, not the run's end. Its run ends
/// `closed`.
#[tokio::test]
async fn a_child_its_owner_closed_mid_turn_tells_its_owner_nothing() {
    let mut world = hosting_from(&ForAgent::default()).await;
    let owner = owner_of_child(&world).await;
    let ended = close_mid_turn(&mut world, Some(owner)).await;
    assert_eq!(ended, [(1, "closed".to_string())]);
    assert_eq!(owner_notices(&world).await, Vec::<String>::new());
}

/// Owner 2026-12-02: a child the user closed mid-turn is told to its owner
/// once, as the run's end `closed`; the turn the close cut is no failure.
#[tokio::test]
async fn a_child_the_user_closed_mid_turn_is_told_to_its_owner_once() {
    let mut world = hosting_from(&ForAgent::default()).await;
    let ended = close_mid_turn(&mut world, None).await;
    assert_eq!(ended, [(1, "closed".to_string())]);
    assert_eq!(
        owner_notices(&world).await,
        ["child kid ended its run 1: closed"]
    );
}

/// Starts every child the container way: it names a program by where the
/// container finds it.
struct Contains;

impl run_ports::RunnerLauncher for Contains {
    fn launch_piped(
        &self,
        _: &run_ports::TurnCommand,
    ) -> Result<run_ports::PipedProcess, run_ports::LaunchFailure> {
        unreachable!("this fake hosts no piped process")
    }

    fn launch(
        &self,
        _: &TurnCommand,
        _: &run_ports::Limits,
    ) -> Result<Box<dyn run_ports::Running>, run_ports::LaunchFailure> {
        unreachable!("a child is started by its engine")
    }

    fn launch_terminal(
        &self,
        _: &TurnCommand,
    ) -> Result<Box<dyn run_ports::Running>, run_ports::LaunchFailure> {
        unreachable!("a child is started by its engine")
    }

    fn find_program(&self, command: &TurnCommand) -> Result<String, run_ports::ProgramNotFound> {
        Ok(format!("/contained/{}", command.program))
    }
}

/// A daemon that finds programs on the host and, when `contained` is given,
/// starts container children through it, hosting a child launched on
/// `runtime`; the launchers its engine was handed.
async fn hosting_in(runtime: &str, contained: Option<Arc<dyn run_ports::RunnerLauncher>>) -> World {
    let mut world = World::new(Box::new(Plans));
    world.inputs = Inputs {
        runtime: runtime.to_string(),
        ..Inputs::default()
    };
    let daemon = Daemon::new(Ports {
        edge: Arc::clone(&world.edge),
        engines: vec![HostedEngine {
            engine: world.engine.clone(),
            child: world.engine.clone(),
            transcripts: Arc::new(|_| None),
            for_launch: None,
        }],
        plans: Box::new(Plans),
        sealing: Arc::new(run_ports::TestSealing),
        homes: Box::new(Homes::default()),
        ears: Box::new(Listening),
        holder: HOLDER.to_string(),
        lease_seconds: LEASE_SECONDS,
        place: Place {
            home: "/home/u".to_string(),
            program_dir: Some("/opt/ctx".to_string()),
            os: "linux".to_string(),
            user_home: None,
        },
        folds: Folds {
            launches: world.edge.launches(),
            ..Folds::default()
        },
        say: Box::new(|_| {}),
    })
    .finding(Arc::new(Finds));
    world.daemon = match contained {
        Some(contained) => daemon.containing(contained),
        None => daemon,
    };
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    world
}

/// A child whose session runs on a container runtime is started through the
/// container launcher.
#[tokio::test]
async fn a_child_on_a_container_runtime_is_started_through_the_container_launcher() {
    let world = hosting_in("container-rootless", Some(Arc::new(Contains))).await;
    assert_eq!(
        *world.engine.launchers.lock().unwrap(),
        ["/contained/who".to_string()]
    );
}

/// A child on the host runtime is started through the host launcher even when a
/// container launcher is available.
#[tokio::test]
async fn a_child_on_the_host_is_started_through_the_host_launcher_whatever_is_contained() {
    let world = hosting_in("host", Some(Arc::new(Contains))).await;
    assert_eq!(
        *world.engine.launchers.lock().unwrap(),
        ["/found/who".to_string()]
    );
}

/// A container-runtime child with no container launcher is not started at all,
/// rather than falling back to the host.
#[tokio::test]
async fn a_child_on_a_container_runtime_is_never_started_on_the_host() {
    let world = hosting_in("container-rootless", None).await;
    assert!(world.engine.launchers.lock().unwrap().is_empty());
    assert!(world.engine.started.lock().unwrap().is_empty());
}

/// A message the first run queued and never fed is given back when that run
/// ends, and the next run of the same daemon process carries it: "was it
/// delivered" is the projection's answer, not a process-local note that
/// outlives the run.
#[tokio::test]
async fn a_message_given_back_by_an_ended_run_is_queued_again_to_the_next_run() {
    let mut world = idle_bound_child().await;
    world.engine.asked.lock().unwrap().send_refused = Some("m1".to_string());
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    world.tick().await;
    world.handle(CHILD, restart_request()).await;
    world.engine.asked.lock().unwrap().send_refused = None;
    world.say(exited());
    world
        .handle(CHILD, message_to_child("w2", Delivery::Wake))
        .await;
    settle(&mut world).await;
    let queued: Vec<Vec<String>> = world
        .events_of_run(2)
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::TurnQueued(queued) => Some(queued.message_ids),
            _ => None,
        })
        .collect();
    assert_eq!(queued, vec![ids(&["m1", "w2"])]);
}

/// A message the engine only HELD behind a turn in flight is not fed: when the
/// engine exits with it still held, it is given back to the next run, never
/// recorded fed and lost.
#[tokio::test]
async fn a_message_held_by_an_engine_that_exits_is_queued_again_to_the_next_run() {
    let mut world = idle_bound_child().await;
    world.engine.asked.lock().unwrap().send_held = true;
    world
        .handle(CHILD, message_to_child("m1", Delivery::Wake))
        .await;
    world.tick().await;
    world.handle(CHILD, restart_request()).await;
    world.engine.asked.lock().unwrap().send_held = false;
    world.say(exited());
    settle(&mut world).await;
    let queued: Vec<Vec<String>> = world
        .events_of_run(2)
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::TurnQueued(queued) => Some(queued.message_ids),
            _ => None,
        })
        .collect();
    assert_eq!(queued, vec![ids(&["m1"])]);
}

// ---------------------------------------------------- the agent-launch migration

/// A legacy `ChildLaunched` for `CHILD` named `kid`, as the old daemon wrote it
/// on its owner's stream.
fn legacy_child_launched() -> sessions::ChildLaunched {
    sessions::ChildLaunched {
        child: Some(here(CHILD)),
        child_root: "/work".to_string(),
        harp: "kid".to_string(),
        engine: engine().to_string(),
        depth: 1,
        prompt: "port the parser".to_string(),
        agent: "reviewer".to_string(),
        env: vec![sessions::ChildEnvEntry {
            name: "SECRET".to_string(),
            sealed: b"sealed".to_vec(),
            plain: String::new(),
        }],
        runtime: "host".to_string(),
        workspace: "none".to_string(),
        ..Default::default()
    }
}

/// Plant `launched` on `OWNER`'s stream as the bytes an old daemon wrote.
async fn plant_legacy_launch(world: &World, launched: &sessions::ChildLaunched) {
    use angzarr_embedded::markup::DomainMessage as _;
    use angzarr_embedded::{EventStore, StreamRef, Write};
    let cover = session_cover(OWNER);
    let head = events(&world.edge, &cover).await.len() as u64;
    let page = angzarr_embedded::v1::EventPage {
        sequence: head,
        body: Some(angzarr_embedded::v1::event_page::Body::Event(
            angzarr_embedded::Any::from_msg(&launched.to_wire()).unwrap(),
        )),
        meta: None,
    };
    world
        .edge
        .store
        .write(Write::append(
            &cover.domain,
            StreamRef::try_from(&cover).unwrap(),
            head,
            &[page],
        ))
        .await
        .unwrap();
}

/// A store recorded the old way: the owner holds `CHILD` by a legacy
/// `ChildLaunched`, and `CHILD` is minted for it with no launch of its own.
async fn legacy_store() -> World {
    let mut world = World::new(Box::new(Plans));
    world.mint(OWNER, "boss", None).await;
    plant_legacy_launch(&world, &legacy_child_launched()).await;
    world
        .handle(
            CHILD,
            sessions::MintSession {
                harp: "kid".to_string(),
                project_id: "calm-otter".to_string(),
                project_dir: "/work".to_string(),
                output_dir: "/work/out".to_string(),
                engine: engine().to_string(),
                origin: sessions::Origin::Agent,
                started_at: None,
                depth: 1,
                owner: Some(here(OWNER)),
                workspace: String::new(),
                title: None,
                runtime: String::new(),
            },
        )
        .await;
    world
}

async fn own_launches(world: &World, child: &str) -> Vec<sessions::AgentLaunch> {
    world
        .session_events(child)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::AgentLaunched(launched) => launched.launch,
            _ => None,
        })
        .collect()
}

async fn launch_migrations_applied(world: &World) -> usize {
    let cover = Cover {
        domain: store_migrations::STORE_MIGRATION_DOMAIN.to_string(),
        root: Some(store_migrations::store_migration_root(
            store_migrations::AGENT_LAUNCH_MIGRATION,
        )),
        edition: None,
    };
    events(&world.edge, &cover).await.len()
}

/// R9: the first start of a daemon over a store recorded the old way records
/// each child's launch on its OWN stream, from the legacy record its owner
/// holds: the same inputs, launched by its owner.
#[tokio::test]
async fn the_migration_records_a_legacy_childs_launch_on_its_own_stream() {
    let mut world = legacy_store().await;
    assert!(own_launches(&world, CHILD).await.is_empty());
    start_up(&mut world).await;
    let [launch] = own_launches(&world, CHILD)
        .await
        .try_into()
        .unwrap_or_else(|got: Vec<_>| panic!("one launch, got {got:?}"));
    assert_eq!(launch.owner, Some(here(OWNER)));
    assert_eq!(launch.harp, "kid");
    assert_eq!(launch.agent, "reviewer");
    assert_eq!(launch.prompt, "port the parser");
    assert_eq!(launch.env.len(), 1);
    assert_eq!(launch_migrations_applied(&world).await, 1, "the marker");
}

/// R9: the migration run twice records once: a second start finds the marker,
/// and the keyed fact answers a resend DUPLICATE besides.
#[tokio::test]
async fn the_migration_run_twice_records_once() {
    let mut world = legacy_store().await;
    start_up(&mut world).await;
    world.daemon = restarted(&world);
    start_up(&mut world).await;
    assert_eq!(own_launches(&world, CHILD).await.len(), 1);
    assert_eq!(launch_migrations_applied(&world).await, 1);
}

/// R9: a child that already holds its own launch is left alone, so a store
/// that is part new, part old migrates only the old part.
#[tokio::test]
async fn the_migration_leaves_a_child_with_its_own_launch_alone() {
    let mut world = legacy_store().await;
    world
        .record_launch(
            CHILD,
            sessions::AgentLaunch {
                harp: "kid".to_string(),
                agent: "recorded-by-the-hand-off".to_string(),
                ..sessions::AgentLaunch::default()
            },
        )
        .await;
    start_up(&mut world).await;
    let launches = own_launches(&world, CHILD).await;
    assert_eq!(launches.len(), 1);
    assert_eq!(launches[0].agent, "recorded-by-the-hand-off");
}

/// R9: a launch whose child was never minted and is held no more (the launch
/// failed) leaves no record on a stream that never was a session.
#[tokio::test]
async fn the_migration_records_nothing_for_a_launch_that_failed() {
    let mut world = World::new(Box::new(Plans));
    world.mint(OWNER, "boss", None).await;
    plant_legacy_launch(&world, &legacy_child_launched()).await;
    world
        .edge
        .handle(sessions::fact_book(
            session_cover(OWNER),
            &sessions::RecordChildLaunchFailed {
                child: Some(here(CHILD)),
                reason: "sessions-launch-refused".to_string(),
            },
            "launch-failed:test",
        ))
        .await
        .unwrap();
    start_up(&mut world).await;
    assert!(own_launches(&world, CHILD).await.is_empty());
}

/// R9: two concurrent launches at the limit admit exactly one: the owner's
/// own stream is the arbiter, whichever the scheduler runs first.
#[tokio::test]
async fn two_concurrent_launches_at_the_limit_admit_exactly_one() {
    let world = World::new(Box::new(Plans));
    let mut world = world;
    world.mint(OWNER, "boss", None).await;
    let launch = |child: &str| {
        let book = CommandBook::command_of(
            session_cover(OWNER),
            &sessions::SessionCommand::from(sessions::LaunchChild {
                child_project_id: "calm-otter".to_string(),
                child_session: child.to_string(),
                child_root: "/work".to_string(),
                trust: sessions::TargetTrust {
                    same_project: true,
                    trusted: true,
                },
                delegation_limit: 1,
                requester: None,
                runtime: "host".to_string(),
                workspace: "none".to_string(),
                harp: String::new(),
                output_dir: String::new(),
            }),
        );
        world.edge.handle(book)
    };
    let (first, second) = tokio::join!(launch(CHILD), launch(CHILD_TWO));
    assert_eq!(
        [first.is_ok(), second.is_ok()]
            .iter()
            .filter(|ok| **ok)
            .count(),
        1,
        "{first:?} / {second:?}"
    );
    let admitted = world
        .session_events(OWNER)
        .await
        .into_iter()
        .filter(|event| matches!(event, SessionEvent::ChildAdmitted(_)))
        .count();
    assert_eq!(admitted, 1);
}

/// R9: what a hosted child's engine denies it is what its LAUNCH's grant says:
/// a child launched with a grant denying nothing is given its agent's document
/// as the engine has it, not the denials every child used to get.
#[tokio::test]
async fn a_hosted_child_is_denied_what_its_grant_denies() {
    let mut world = World::new(Box::new(Permitted));
    world.inputs.grant = Some(sessions::Grant {
        delegation_limit: 16,
        native_denied: vec![],
    });
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "hosted");
    assert_eq!(
        world
            .homes
            .text("calm-otter", "kid", "home/permissions.json"),
        Some(child_document_denying(Some(DOCUMENT), &[]))
    );
}

/// R9: a child whose launch recorded no grant (a store recorded the old way)
/// is granted what an owned child always was.
#[tokio::test]
async fn a_hosted_child_whose_launch_names_no_grant_is_denied_as_an_owned_child_is() {
    let mut world = World::new(Box::new(Permitted));
    world.mint(OWNER, "boss", None).await;
    let mut launch = world.inputs.launch(CHILD, "kid");
    launch.grant = None;
    launch.owner = Some(here(OWNER));
    world.record_launch(CHILD, launch).await;
    world.handle(OWNER, world.inputs.command(CHILD)).await;
    world.tick().await;
    world.tick().await;
    assert_eq!(
        world
            .homes
            .text("calm-otter", "kid", "home/permissions.json"),
        Some(child_document(Some(DOCUMENT)))
    );
}

/// R9: a child not yet minted has its environment opened with the key of the
/// project ITS admission names, never another child's of the same owner.
#[tokio::test]
async fn an_unminted_childs_inputs_are_opened_for_the_project_its_own_admission_names() {
    let mut world = World::new(Box::new(Plans));
    world.mint(OWNER, "boss", None).await;
    for (child, harp, project) in [
        (CHILD, "kid", "far-heron"),
        (CHILD_TWO, "kid-two", "near-owl"),
    ] {
        world
            .record_launch(child, world.inputs.launch(child, harp))
            .await;
        world
            .handle(
                OWNER,
                sessions::LaunchChild {
                    child_project_id: project.to_string(),
                    trust: sessions::TargetTrust {
                        same_project: false,
                        trusted: true,
                    },
                    ..world.inputs.command(child)
                },
            )
            .await;
    }
    start_up(&mut world).await;
    for (child, project) in [(CHILD, "far-heron"), (CHILD_TWO, "near-owl")] {
        let read = world.daemon.child_inputs(child, Some(OWNER)).unwrap();
        assert_eq!(read.project, project, "{child}");
    }
    let none = world.daemon.child_inputs(CHILD_TWO, None).unwrap();
    assert_eq!(none.project, "", "no owner named, none minted: no project");
}
