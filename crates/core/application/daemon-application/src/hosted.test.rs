//! A child the launcher starts and hosts, over the real aggregates and fakes
//! of the engine, its control and its observations (T18): what it is
//! started with, what its observations record, how its turns are fed, and
//! how it ends.

use std::collections::{BTreeMap, VecDeque};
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
const CHILD_NAME: &str = "projects/calm-otter/sessions/kid";
/// The engine the tests host children on.
const ENGINE: &str = "claude-code";

/// The engine a test host hosts its children on.
fn engine() -> &'static str {
    ENGINE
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
    /// Whether it accepts the session id it is told to start under, as claude
    /// does: its report is then held to that id. By default it names its own
    /// session, as opencode does, and says whatever its script says.
    pub(crate) chooses: std::sync::atomic::AtomicBool,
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
    fn names_own_session(&self) -> bool {
        !self.chooses.load(std::sync::atomic::Ordering::SeqCst)
    }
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
    fn preview(
        &self,
        engine: &str,
        _agent: &str,
        _: &str,
        _: &BTreeMap<String, String>,
        _trusted: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
        Ok(Previewed {
            plan: DryRun {
                agent: String::new(),
                workspace: String::new(),
                runtime: String::new(),
                engine: engine.to_string(),
                profiles: Vec::new(),
                fragments: Vec::new(),
                fragment_texts: Vec::new(),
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

    /// The owner's `LaunchChild` admitting the child named `harp`, carrying
    /// its sealed launch.
    fn command(&self, child: &str, harp: &str) -> sessions::LaunchChild {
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
            harp: harp.to_string(),
            output_dir: "/work/the-outputs/kid".to_string(),
            launch: Some(self.launch(child, harp)),
        }
    }
}

/// A file of a project's session directories: its project, harp and path.
type HomeKey = (String, String, String);

/// Every project's session directories, in memory, shared by every clone.
#[derive(Clone, Default)]
struct Homes(Arc<Mutex<BTreeMap<HomeKey, Vec<u8>>>>);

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
    /// The engine session ids its engine holds a transcript of already.
    held: Arc<Mutex<std::collections::BTreeSet<String>>>,
}

/// The give-up time the configuration says, which a test sets.
#[derive(Clone)]
struct GiveUp(Arc<Mutex<Result<Option<std::time::Duration>, String>>>);

impl GiveUp {
    fn of(seconds: u64) -> GiveUp {
        GiveUp(Arc::new(Mutex::new(Ok(Some(
            std::time::Duration::from_secs(seconds),
        )))))
    }

    fn set(&self, now: Result<Option<std::time::Duration>, String>) {
        *self.0.lock().unwrap() = now;
    }
}

impl crate::RetryConfig for GiveUp {
    fn give_up_after(&mut self) -> Result<Option<std::time::Duration>, String> {
        self.0.lock().unwrap().clone()
    }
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
        World::built_giving_up(plans, inputs, period, None)
    }

    /// [`World::built_within`], a failing child given up after the time `give_up` says.
    fn built_giving_up(
        plans: Box<dyn ChildPlans>,
        inputs: Inputs,
        period: Option<std::time::Duration>,
        give_up: Option<GiveUp>,
    ) -> World {
        let edge = Arc::new(TestEdge::new());
        let engine = Arc::new(Scripted::default());
        let homes = Homes::default();
        let clock = Moving::default();
        let said = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&said);
        let held: Arc<Mutex<std::collections::BTreeSet<String>>> = Arc::default();
        let holding = Arc::clone(&held);
        let daemon = Daemon::new(Ports {
            edge: Arc::clone(&edge),
            engines: vec![HostedEngine {
                engine: engine.clone(),
                child: engine.clone(),
                transcripts: Arc::new(|_| Some("/t".to_string())),
                holds: Arc::new(move |_, id| holding.lock().unwrap().contains(id)),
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
            folds: Folds::default(),
            say: Box::new(move |line: &str| log.lock().unwrap().push(line.to_string())),
        })
        .clocked(Arc::new(clock.clone()))
        // The store's clock: a test moves it with `TestEdge::advance`.
        .dated(Arc::new(crate::tests::StoreClock(Arc::clone(&edge))));
        let daemon = crate::hosted_runner::hosting_of(daemon, &edge);
        let daemon = match give_up {
            Some(give_up) => daemon.giving_up_by(Box::new(give_up)),
            None => daemon,
        };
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
            held,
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

    /// One round of a draining daemon: the board is folded and no child is
    /// started.
    async fn tick_draining(&mut self) {
        self.daemon
            .tick(&self.edge.store, self.edge.catalog(), true)
            .await;
    }

    /// The project `calm-otter` (its id is its harp), as a registration records it.
    async fn name_project(&self) {
        let named = projects::ProjectCommand::from(projects::RegisterProject {
            project_id: "calm-otter".to_string(),
            ..projects::RegisterProject::default()
        });
        let cover = Cover {
            aggregate: projects::PROJECTS_DOMAIN.to_string(),
            root: Some(sessions::project_id_root("calm-otter")),
            edition: None,
        };
        self.edge
            .handle(CommandBook::command_of(cover, &named))
            .await
            .unwrap();
    }

    /// The daemon hands what it hosts over, from now.
    pub(crate) fn hand_over(&mut self) {
        self.daemon.hand_over();
    }

    /// The daemon's clock passes `by`.
    pub(crate) fn pass(&self, by: std::time::Duration) {
        self.clock.pass(by);
    }

    pub(crate) async fn handle(&self, session: &str, command: impl Into<sessions::SessionCommand>) {
        let book = CommandBook::command_of(session_cover(session), &command.into());
        self.edge.handle(book).await.unwrap();
    }

    /// What the daemon's launch does: `owner` admits the child with its
    /// sealed launch, and the child is minted from the admission.
    async fn launch(&self, owner: &str, child: &str, harp: &str) {
        let launched = self.inputs.launch(child, harp);
        self.handle(owner, self.inputs.command(child, harp)).await;
        self.mint_launched(owner, child, &launched).await;
    }

    /// The child `launched` describes, minted as the child-mint policy would
    /// mint it, from the admission's evidence and its sealed launch.
    async fn mint_launched(&self, owner: &str, child: &str, launched: &sessions::AgentLaunch) {
        self.handle(
            child,
            sessions::MintChild {
                harp: launched.harp.clone(),
                project_id: "calm-otter".to_string(),
                project_dir: "/work".to_string(),
                output_dir: "/work/out".to_string(),
                depth: 1,
                owner: Some(here(owner)),
                runtime: launched.runtime.clone(),
                workspace: launched.workspace.clone(),
                session: child.to_string(),
                launch: Some(launched.clone()),
            },
        )
        .await;
    }

    /// `session` named `harp`: a child of `owner` is LAUNCHED by it, as the
    /// daemon's launch makes it (its owner's admission carrying the sealed
    /// launch, its mint recording it); one with no owner is minted.
    async fn mint(&mut self, session: &str, harp: &str, owner: Option<&str>) {
        if let Some(owner) = owner {
            self.launch(owner, session, harp).await;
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
            aggregate: runs::RUN_DOMAIN.to_string(),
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
            holds: Arc::new(|_, _| false),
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
        folds: Folds::default(),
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
            holds: Arc::new(|_, _| false),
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
        folds: Folds::default(),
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
            holds: Arc::new(|_, _| false),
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
        folds: Folds::default(),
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
const OWNED_DENIED: [run_ports::NativeTool; 3] = [
    run_ports::NativeTool::NativeMessaging,
    run_ports::NativeTool::Subagents,
    run_ports::NativeTool::AskUser,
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
    fn preview(
        &self,
        engine: &str,
        _agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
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
            // Stamped by the daemon at the enqueue: a child with no checkout
            // tree of its evidence reads the home library and writes none.
            footprint: Some(runs_application::footprint_for(
                &runs_application::FootprintEvidence::default(),
                &[],
            )),
            ..Default::default()
        })
    );
}

/// A plan that cannot be made: the refusal's code and its args, as a library's
/// diagnostic tells them.
struct Refuses;

impl Refuses {
    fn report() -> coded_diagnostic::Report {
        coded_diagnostic::Report::new("library-application-no-agent".to_string())
            .arg("agent", "scribe")
    }
}

impl ChildPlans for Refuses {
    fn preview(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: &BTreeMap<String, String>,
        _: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
        Err(Refuses::report())
    }

    fn git_user(&self, _: &str, _: &BTreeMap<String, String>) -> Option<run_ports::GitUser> {
        None
    }
}

/// What a refused launch is stored as: the child's end carries the refusal's
/// code and args, and its owner's release of it carries the same refusal and
/// the child's name, so a caller that waits on either reports it whole.
#[tokio::test]
async fn a_launch_refused_at_its_start_stores_the_refusal_with_its_args() {
    let mut world = World::new(Box::new(Refuses));
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    world.tick().await;
    let refusal = sessions::CodedNotice {
        code: "library-application-no-agent".to_string(),
        args: vec![sessions::CodedNoticeArg {
            name: "agent".to_string(),
            text: "scribe".to_string(),
        }],
    };
    let ends: Vec<_> = world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::IncarnationEnded(ended) => Some((ended.cause, ended.failure)),
            _ => None,
        })
        .collect();
    assert_eq!(
        ends,
        vec![("launch-failed".to_string(), Some(refusal.clone()))]
    );
    let released: Vec<_> = world
        .session_events(OWNER)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::ChildReleased(released) => Some(released),
            _ => None,
        })
        .collect();
    let [released] = released.as_slice() else {
        panic!("the owner released the child once: {released:?}");
    };
    assert_eq!(released.cause, sessions::ReleaseCause::LaunchFailed);
    assert_eq!(released.notice, Some(refusal));
    assert_eq!(released.child_harp, "kid");
}

/// A plan of the child whose run agent denies a tool.
struct Surfaced;

impl ChildPlans for Surfaced {
    fn preview(
        &self,
        engine: &str,
        _agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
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
            holds: Arc::new(|_, _| false),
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
        folds: Folds::default(),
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
            holds: Arc::new(|_, _| false),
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
        folds: Folds::default(),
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
    // Killed by a signal with no stop asked: the cause names the signal (A3).
    assert_eq!(ended, [(1, "engine-killed:9".to_string())]);
    assert_eq!(world.daemon.hosting(), 0, "let go");
}

/// A child whose engine has exited is still hosted, and so still a live run a `daemon stop`
/// refuses on, until the daemon's round has recorded its end: the window a client that waits
/// only for the engine to be gone can fall in. The round that records the end closes it.
#[tokio::test]
async fn a_child_whose_engine_exited_is_hosted_until_its_end_is_recorded() {
    let mut world = World::hosting().await;
    world.say(ChildObservation::Exited {
        exit: Exit {
            code: Some(0),
            signal: None,
        },
        detail: String::new(),
    });
    assert_eq!(
        world.daemon.hosting(),
        1,
        "exited, its end not yet recorded: still a live run"
    );
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 0, "its end recorded: let go");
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

/// A message to the child, with `delivery`.
pub(crate) fn message_to_child(id: &str, delivery: Delivery) -> sessions::SendMessage {
    sessions::SendMessage {
        message_id: id.to_string(),
        delivery,
        text: format!("text of {id}"),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
        sender_turn: None,
        notice_of: None,
    }
}

fn ids(of: &[&str]) -> Vec<String> {
    of.iter().map(|id| id.to_string()).collect()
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

/// A1: the daemon's own exit records a stop with cause `stopped` on each
/// child it ends, so the end reads as a stop asked for (never a kill by a
/// signal), and the next daemon does not bring it back.
#[tokio::test]
async fn ending_all_records_a_stop_on_each_hosted_child_first() {
    let mut world = World::hosting().await;
    world.daemon.end_all().await;
    let stops: Vec<String> = world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::StopRequested(stop) => Some(stop.cause),
            _ => None,
        })
        .collect();
    assert_eq!(stops, ["stopped".to_string()]);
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
    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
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
                aggregate: runs::RUN_DOMAIN.to_string(),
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

/// The lease events the child's first run holds, in order: who took it.
async fn lease_events(world: &World) -> Vec<String> {
    world
        .run_events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            RunEvent::LeaseTaken(taken) => {
                Some(format!("taken {} {}", taken.holder, taken.ttl_seconds))
            }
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

/// Once its daemon is gone (killed: nothing renews), the next daemon's start ends nothing (a
/// restart ends no run): the lease a daemon held is judged like any holder's, from the next
/// daemon's first sight of it, and lapses when its time runs out, ending the run.
#[tokio::test]
async fn test_a_child_no_daemon_holds_lapses_after_the_next_start_and_is_not_lost_at_it() {
    let world = World::hosting().await;
    let mut next = restarted(&world);
    let swept = next.start_up().await.unwrap();
    assert!(swept.is_empty(), "a restart ends no run: {swept:?}");
    let ended = || async {
        world
            .run_events()
            .await
            .iter()
            .any(|event| matches!(event, RunEvent::RunEnded(_)))
    };
    assert!(!ended().await, "adopted, not lost");
    crate::tests::lapse(&world.edge, CHILD).await;
    next.tick(&world.edge.store, world.edge.catalog(), false)
        .await;
    assert!(ended().await, "its holder lapsed");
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
    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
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
            let name = "projects/calm-otter/trust";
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
                aggregate: trust::TRUST_DOMAIN.to_string(),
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
    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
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
            holds: Arc::new(|_, _| false),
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
        folds: Folds::default(),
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

/// OD-19: the follow-up of a lapsed run lets its checkout go WIP-safe, only one under
/// ctxloom's own worktrees; the project itself is never removed.
#[tokio::test]
async fn the_follow_up_of_a_lapsed_run_releases_a_lost_childs_checkout_and_never_the_project() {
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
        folds: Folds::default(),
        say: Box::new(|_| {}),
    })
    .placing(Arc::new(AllCheckouts(Arc::clone(&checkouts))));
    assert!(next.start_up().await.unwrap().is_empty());
    crate::tests::lapse(&edge, CHILD).await;
    next.tick(&edge.store, edge.catalog(), false).await;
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
            holds: Arc::new(|_, _| false),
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
        folds: Folds::default(),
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

/// T19, S18: a killed daemon's child is lost once its holder's lease lapses (the next daemon
/// ends no run at its start), then re-hosted as its session's next incarnation, cause `rehost`,
/// and started again resuming its own conversation (its bound native id).
#[tokio::test]
async fn a_killed_daemons_child_is_rehosted_resuming_its_own_conversation() {
    let mut world = killed_with_a_bound_child().await;
    world.daemon = restarted(&world);
    let swept = world.daemon.start_up().await.unwrap();
    assert!(swept.is_empty(), "a restart ends no run: {swept:?}");
    crate::tests::lapse(&world.edge, CHILD).await;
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

/// A world whose engine accepts the session id it is told to start under, its child hosted.
async fn hosting_a_choosing_engine() -> World {
    let mut world = World::new(Box::new(Plans));
    world
        .engine
        .chooses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    world.name_project().await;
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "hosted");
    world
}

/// A child's first start SETS the engine session id the plan chose (derived from its session and
/// epoch), resuming nothing; its re-host, once the engine named that id, resumes it and sets none.
#[tokio::test]
async fn a_childs_first_start_sets_the_engine_session_id_and_its_rehost_resumes_it() {
    let chosen = session_policies::engine_session_id(CHILD, 0);
    let mut world = hosting_a_choosing_engine().await;
    world.say(ChildObservation::Started {
        native_id: chosen.clone(),
    });
    world.tick().await;
    world.daemon = restarted(&world);
    world.daemon.start_up().await.unwrap();
    crate::tests::lapse(&world.edge, CHILD).await;
    for _ in 0..3 {
        world.tick().await;
    }
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started.len(), 2, "started again");
    assert_eq!(started[0].session_id.as_deref(), Some(chosen.as_str()));
    assert_eq!(started[0].resume, None);
    assert_eq!(started[1].resume.as_deref(), Some(chosen.as_str()));
    assert_eq!(started[1].session_id, None, "a resume sets no id");
}

/// An engine that names its own sessions is told none to start under.
#[tokio::test]
async fn an_engine_that_names_its_own_session_is_told_no_id_to_set() {
    let world = World::hosting().await;
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started[0].session_id, None);
}

/// A first start whose engine already holds the transcript of the id it would set (a start sent
/// again after the engine began it) resumes that id and sets none: claude refuses a
/// `--session-id` it holds.
#[tokio::test]
async fn a_start_whose_engine_holds_the_chosen_id_resumes_it_and_sets_none() {
    let mut world = World::new(Box::new(Plans));
    world
        .engine
        .chooses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let chosen = session_policies::engine_session_id(CHILD, 0);
    world.held.lock().unwrap().insert(chosen.clone());
    world.name_project().await;
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    let started = world.engine.started.lock().unwrap().clone();
    assert_eq!(started.len(), 1, "started once");
    assert_eq!(started[0].resume.as_deref(), Some(chosen.as_str()));
    assert_eq!(started[0].session_id, None, "never both");
}

/// A hosted child whose engine reports the session it was set (the id the plan chose) is bound
/// to it; one whose engine names another is never bound: its run ends as a failed launch,
/// coded.
#[tokio::test]
async fn an_engine_report_is_bound_only_when_it_names_the_id_that_was_set() {
    let chosen = session_policies::engine_session_id(CHILD, 0);
    let mut named = hosting_a_choosing_engine().await;
    named.say(ChildObservation::Started {
        native_id: chosen.clone(),
    });
    named.tick().await;
    let bound: Vec<String> = named
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::EngineSessionBound(bound) => Some(bound.native_id),
            _ => None,
        })
        .collect();
    assert_eq!(bound, [chosen]);

    let mut wrong = hosting_a_choosing_engine().await;
    wrong.say(ChildObservation::Started {
        native_id: "another-session".to_string(),
    });
    wrong.tick().await;
    let bound = wrong
        .session_events(CHILD)
        .await
        .into_iter()
        .any(|event| matches!(event, SessionEvent::EngineSessionBound(_)));
    assert!(!bound, "a mismatch is never bound");
    let failed = wrong
        .run_events()
        .await
        .into_iter()
        .find_map(|event| match event {
            RunEvent::RunEnded(ended) if ended.cause == runs::EndCause::LaunchFailed => Some(ended),
            _ => None,
        });
    let failed = failed.expect("the run ended as a failed launch");
    assert_eq!(failed.code, "run-ports-child-session-mismatch");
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
    world.edge.record(book).await.unwrap();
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

/// S47: a child re-hosted 60 times in the hour before its loss is not
/// re-hosted again: it stays ended, and its owner is told it ended.
#[tokio::test]
async fn a_child_past_its_rehost_budget_stays_ended_and_its_owner_is_told() {
    past_the_rehost_budget().await;
}

pub(crate) async fn past_the_rehost_budget() {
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
                    give_up_after_seconds: None,
                },
            )
            .await;
    }
    facts
        .incarnation_ended(CHILD, 61, "orphaned")
        .await
        .unwrap();
    world.daemon = restarted(&world);
    world.daemon.start_up().await.unwrap();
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

/// The texts of the messages the child's owner holds, which is how the owner was told.
async fn told_owner(world: &World) -> Vec<String> {
    world
        .session_events(OWNER)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::MessageSent(sent) => Some(sent.text),
            _ => None,
        })
        .collect()
}

/// A hosted child whose turn was in flight when its engine crashed has mail waiting (the
/// message of the turn it never answered): its run ends `runner-exit`, a new run is owed and
/// started (a re-host, counted against its budget), the owner is not told of the end, and the
/// message is handed once, to the new run, as a new delivery.
#[tokio::test]
async fn an_engine_that_crashes_with_mail_waiting_is_started_again_silently() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.say(ChildObservation::Exited {
        exit: Exit {
            code: Some(1),
            signal: None,
        },
        detail: String::new(),
    });
    for _ in 0..6 {
        world.tick().await;
    }
    assert_eq!(
        ended(&world, CHILD).await[0],
        (1, "runner-exit".to_string())
    );
    // Paced (R-retry-backoff): nothing is owed or started until the first wait, 5 seconds, is
    // over, however many rounds go by (the exact edges are the plan's tests', on injected time).
    assert_eq!(owed(&world).await, [(1, "first".to_string())], "it waits");
    world.edge.advance(5);
    for _ in 0..6 {
        world.tick().await;
    }
    assert_eq!(owed(&world).await.last(), Some(&(2, "rehost".to_string())));
    assert_eq!(
        world.engine.started.lock().unwrap().len(),
        2,
        "started again"
    );
    let told = told_owner(&world).await;
    assert!(
        !told.iter().any(|text| text.contains("ended its run 1")),
        "retried ends are silent: {told:?}"
    );
    let handed: Vec<String> = world
        .session_events(CHILD)
        .await
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::HandedOver(handed) if handed.run == 2 => Some(
                handed
                    .messages
                    .iter()
                    .map(|m| m.message_id.clone())
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(handed, ["m-1".to_string()], "handed once, to the new run");
}

/// The same crash after the child was told to stop (the daemon's end records it) starts nothing,
/// whatever waits.
#[tokio::test]
async fn a_stopped_child_with_mail_waiting_is_not_started_again() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.daemon.end_all().await;
    world.say(exited());
    for _ in 0..6 {
        world.tick().await;
    }
    assert_eq!(ended(&world, CHILD).await[0], (1, "stopped".to_string()));
    assert_eq!(owed(&world).await.last(), Some(&(1, "first".to_string())));
    assert_eq!(
        world.engine.started.lock().unwrap().len(),
        1,
        "nothing started"
    );
}

/// A child whose engine crashed with mail waiting, in its wait: ended `runner-exit`, nothing owed.
async fn waiting_for_its_retry() -> World {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    world.say(ChildObservation::Exited {
        exit: Exit {
            code: Some(1),
            signal: None,
        },
        detail: String::new(),
    });
    for _ in 0..6 {
        world.tick().await;
    }
    assert_eq!(owed(&world).await, [(1, "first".to_string())], "it waits");
    world
}

/// R-retry-backoff: a message to the waiting child starts it at once by the wake path, exactly
/// once: when its wait is over the paced retry starts nothing more.
#[tokio::test]
async fn a_message_to_the_waiting_child_starts_it_once_and_the_retry_adds_nothing() {
    let mut world = waiting_for_its_retry().await;
    world.handle(CHILD, wake("m-2")).await;
    for _ in 0..6 {
        world.tick().await;
    }
    let owed_now = owed(&world).await;
    assert_eq!(owed_now.len(), 2, "started at once: {owed_now:?}");
    assert_eq!(owed_now[1], (2, "wake".to_string()));
    world.edge.advance(600);
    for _ in 0..6 {
        world.tick().await;
    }
    assert_eq!(owed(&world).await, owed_now, "the retry started no second");
    assert_eq!(world.engine.started.lock().unwrap().len(), 2);
}

/// R1 extended: a stop asked during the wait holds; the mail stays waiting and nothing starts.
#[tokio::test]
async fn a_stop_asked_during_the_wait_holds() {
    let mut world = waiting_for_its_retry().await;
    person_stops(&world, 1).await;
    world.edge.advance(600);
    for _ in 0..8 {
        world.tick().await;
    }
    assert_eq!(owed(&world).await, [(1, "first".to_string())]);
    assert_eq!(world.engine.started.lock().unwrap().len(), 1);
    assert!(
        !world.daemon.retries_waiting(),
        "a stopped child is not waiting to be retried"
    );
}

/// A child waiting for its retry keeps the daemon from idling out; once it is started it does not
/// wait.
#[tokio::test]
async fn a_child_waiting_for_its_retry_is_a_retry_waiting() {
    let mut world = waiting_for_its_retry().await;
    assert!(world.daemon.retries_waiting());
    world.edge.advance(5);
    for _ in 0..6 {
        world.tick().await;
    }
    assert!(!world.daemon.retries_waiting(), "it was started");
}

/// A launch that always fails, with mail waiting, is tried again at the paced waits (5 seconds,
/// doubling, at most 5 minutes) and told to the owner once for its first failure; after a day of
/// failing it is given up, the owner told once more, and the mail kept. A message to it starts
/// it again.
#[tokio::test]
async fn a_launch_that_always_fails_with_mail_waiting_is_retried_paced_and_given_up_after_a_day() {
    let mut world = World::new(Box::new(Refuses));
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.handle(CHILD, wake("m-1")).await;
    for _ in 0..6 {
        world.tick().await;
    }
    // The wake's run failed to launch with the message waiting: a retry is owed, not yet.
    let waiting = owed(&world).await;
    assert_eq!(
        waiting
            .iter()
            .map(|(_, why)| why.as_str())
            .collect::<Vec<_>>(),
        ["first", "wake"]
    );
    for _ in 0..40 {
        world.tick().await;
    }
    assert_eq!(owed(&world).await, waiting, "rounds alone owe nothing");
    // Each wait is the cap or less; pass it and the retry follows.
    let mut rounds = 0;
    while !told_owner(&world)
        .await
        .iter()
        .any(|text| text.contains("kept failing for 24h"))
    {
        world.edge.advance(300);
        for _ in 0..4 {
            world.tick().await;
        }
        rounds += 1;
        assert!(rounds < 400, "the day ends");
    }
    let ends = ended(&world, CHILD).await;
    assert!(ends.iter().all(|(_, cause)| cause == "launch-failed"));
    let told: Vec<String> = told_owner(&world)
        .await
        .into_iter()
        .filter(|text| text.contains("ended"))
        .collect();
    // The first run's end was told as today (no mail waited yet), the first failed launch that
    // is retried too (R3); every other retry is silent, and the day's give-up is told once.
    assert_eq!(
        told,
        [
            "child kid ended its run 1: launch-failed".to_string(),
            "child kid ended its run 2: launch-failed".to_string(),
            "child kid ended and will not be started again by itself: it kept failing for 24h. \
             Send it a message to try again."
                .to_string()
        ]
    );
    let settled = ends.len();
    for _ in 0..20 {
        world.edge.advance(300);
        world.tick().await;
    }
    assert_eq!(
        ended(&world, CHILD).await.len(),
        settled,
        "given up: not started again"
    );
    // A message to it starts it once, by the wake path.
    let before = owed(&world).await.len();
    world.handle(CHILD, wake("m-2")).await;
    for _ in 0..4 {
        world.tick().await;
    }
    let after = owed(&world).await;
    assert_eq!(after.len(), before + 1, "started once: {after:?}");
    assert_eq!(after.last().map(|(_, why)| why.as_str()), Some("wake"));
}

/// `RequestStop` for a person's stop (cause `stopped`) on the child's run of `incarnation`.
async fn person_stops(world: &World, incarnation: u32) {
    world
        .edge
        .handle(CommandBook::command_of(
            Cover {
                aggregate: runs::RUN_DOMAIN.to_string(),
                root: Some(runs::run_root(CHILD, incarnation)),
                edition: None,
            },
            &runs::RunCommand::from(runs::RequestStop {
                reason: "stop".to_string(),
                requester: None,
                cause: "stopped".to_string(),
            }),
        ))
        .await
        .unwrap();
}

/// R1: a stop asked after the incarnation was owed and before its run was enqueued holds: the enqueue
/// is refused, the incarnation ends `stopped` (not `launch-failed`, which would be retried), nothing
/// is started, and the mail that waits stays waiting.
#[tokio::test]
async fn a_stop_asked_before_the_run_is_enqueued_ends_the_retry_loop() {
    let mut world = World::new(Box::new(Plans));
    world.name_project().await;
    world.mint(OWNER, "boss", None).await;
    // Launched and minted, no round yet: the incarnation is owed, its run not enqueued.
    world.launch(OWNER, CHILD, "kid").await;
    world.handle(CHILD, wake("m-1")).await;
    person_stops(&world, 1).await;
    for _ in 0..12 {
        world.tick().await;
    }
    assert_eq!(ended(&world, CHILD).await, [(1, "stopped".to_string())]);
    assert_eq!(owed(&world).await, [(1, "first".to_string())], "no new run");
    assert!(world.engine.started.lock().unwrap().is_empty());
    let handed = world
        .session_events(CHILD)
        .await
        .iter()
        .any(|event| matches!(event, SessionEvent::HandedOver(_)));
    assert!(!handed, "the mail still waits");
}

/// R1: a stop asked during the launch of a run whose first attempt crashed with mail waiting holds:
/// the run ends `stopped`, no new incarnation is owed, and the mail waits.
#[tokio::test]
async fn a_stop_asked_while_the_child_runs_ends_the_retry_loop() {
    let mut world = hosting_from(&ForAgent::default()).await;
    busy_child(&mut world).await;
    person_stops(&world, 1).await;
    world.say(exited());
    for _ in 0..8 {
        world.tick().await;
    }
    assert_eq!(ended(&world, CHILD).await, [(1, "stopped".to_string())]);
    assert_eq!(owed(&world).await, [(1, "first".to_string())]);
    assert_eq!(world.engine.started.lock().unwrap().len(), 1);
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
                sender_turn: None,
                notice_of: None,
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
pub(crate) fn wake(id: &str) -> sessions::SendMessage {
    sessions::SendMessage {
        message_id: id.to_string(),
        delivery: Delivery::Wake,
        text: format!("text of {id}"),
        requester: None,
        in_reply_to: None,
        record_unwakeable: false,
        sender_turn: None,
        notice_of: None,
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

/// A hosted child bound to its engine's session `n1` whose turn for `m-1`
/// is in flight.
pub(crate) async fn busy_child(world: &mut World) {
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
    world.daemon.start_up().await.unwrap();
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
    world.daemon.start_up().await.unwrap();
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

/// `daemon stop --even-if-live` (the escalation) ends a child for good (A1: its
/// stop is recorded first): its incarnation ends `stopped`, and no daemon
/// re-hosts it.
#[tokio::test]
async fn a_child_ended_by_an_escalation_is_not_handed_over() {
    let mut world = idle_bound_child().await;
    world.daemon.end_all().await;
    world.say(exited());
    world.tick().await;
    assert_eq!(ended(&world, CHILD).await, [(1, "stopped".to_string())]);
}

/// The start the plan asked for, when another opener has enqueued the run since (a frontend
/// that resumed the child): the interleaving the OS session lock once kept out. The plan was
/// made before the other opener's enqueue, so the daemon's enqueue is refused as the run
/// already enqueued, and it stands down: it hosts nothing and does not end the incarnation as
/// a failed launch, which is the other opener's.
#[tokio::test]
async fn a_start_planned_before_another_opener_enqueued_the_run_stands_down() {
    use crate::daemon::{Child, Taken};
    let mut world = World::new(Box::new(Plans));
    world.name_project().await;
    world.mint(OWNER, "boss", None).await;
    // The child is minted and owes its first incarnation, its run not enqueued yet.
    world.launch(OWNER, CHILD, "kid").await;
    world.tick_draining().await;
    world.tick_draining().await;
    runs_application::Enqueuer::new(Arc::clone(&world.edge))
        .enqueue(runs_application::EnqueueRequest {
            session: CHILD.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: Some(1),
            incarnation: 1,
            mode: runs::RunMode::Interactive,
            evidence: runs_application::Evidence::passing(engine()),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await
        .unwrap();
    let at = session_policies::RunAt {
        session: CHILD.to_string(),
        incarnation: 1,
    };
    let child = Child {
        harp: "kid",
        engine: engine(),
        project_dir: "/work",
        resume: None,
        session_id: None,
    };
    let taken = world.daemon.start("calm-otter", at, &child).await;
    assert_eq!(taken, Taken::Done, "stood down");
    assert_eq!(world.daemon.hosting(), 0, "hosts nothing");
    assert_eq!(
        ended(&world, CHILD).await,
        Vec::<(u32, String)>::new(),
        "the incarnation the other opener opened was not ended as a failed launch"
    );
    let enqueued = world
        .run_events()
        .await
        .iter()
        .filter(|event| matches!(event, RunEvent::RunEnqueued(_)))
        .count();
    assert_eq!(enqueued, 1, "exactly one run: the other opener's");
}

/// The start the plan asked for, when the incarnation it planned for has ended since (another
/// path ended it between the plan and the daemon's read of its fold): the session has none open,
/// and the daemon says so on its enqueue, so the run aggregate refuses it as not the open
/// incarnation. It stands down: no run is enqueued, nothing is hosted, and nothing is ended again.
#[tokio::test]
async fn a_start_planned_for_an_incarnation_that_ended_since_enqueues_no_run() {
    use crate::daemon::{Child, Taken};
    let mut world = World::new(Box::new(Plans));
    world.name_project().await;
    world.mint(OWNER, "boss", None).await;
    world.launch(OWNER, CHILD, "kid").await;
    world.tick_draining().await;
    world.tick_draining().await;
    runs_application::Facts::new(Arc::clone(&world.edge))
        .incarnation_ended(CHILD, 1, "launch-failed")
        .await
        .unwrap();
    world.tick_draining().await;
    let at = session_policies::RunAt {
        session: CHILD.to_string(),
        incarnation: 1,
    };
    let child = Child {
        harp: "kid",
        engine: engine(),
        project_dir: "/work",
        resume: None,
        session_id: None,
    };
    let taken = world.daemon.start("calm-otter", at, &child).await;
    assert_eq!(taken, Taken::Done, "stood down");
    assert_eq!(world.daemon.hosting(), 0, "hosts nothing");
    assert!(
        world.run_events().await.is_empty(),
        "no run is enqueued for an incarnation the session no longer has open"
    );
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
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::OneShot,
            evidence: runs_application::Evidence::passing(engine()),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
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
        aggregate: runs::RUN_DOMAIN.to_string(),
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
    let fact = library_tree::RecordTreeListed {
        name: tree.to_string(),
        base_cause: String::new(),
        files: Vec::new(),
    };
    world
        .edge
        .record(library_tree::listing_book(tree, &fact))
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
    observed(&world, &checkout("calm-otter")).await;
    observed(&world, &checkout("other-quiet-heron")).await;
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.tick().await;
    assert_eq!(world.daemon.hosting(), 1, "hosted");
    assert_eq!(
        covered_trees(&world).await,
        [
            "projects/calm-otter/checkouts/brisk-copper-moth/library",
            library_tree::HOME_TREE,
        ]
    );
}

/// A plan of the child that settles the agent `dev`.
struct DevPlans;

impl ChildPlans for DevPlans {
    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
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
        .runner_lost(&run, Vec::new())
        .await
        .unwrap();
    world.tick().await;
    world.tick().await;
    assert_eq!(world.engine.asked.lock().unwrap().ends, 1, "ended once");
}

/// Asked twice, or replayed after it was carried out, it restarts once.
#[tokio::test]
async fn a_request_asked_twice_or_replayed_restarts_once() {
    a_request_asked_twice().await;
}

pub(crate) async fn a_request_asked_twice() {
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

/// A daemon restarted mid-park (its folds start from 0, its hosting lost):
/// the restart owed is in the stream and is honoured exactly once.
#[tokio::test]
async fn a_restart_owed_survives_the_daemon_and_is_honoured_once() {
    let mut world = killed_with_a_bound_child().await;
    world.handle(CHILD, restart_request()).await;
    world.daemon = restarted(&world);
    world.daemon.start_up().await.unwrap();
    crate::tests::lapse(&world.edge, CHILD).await;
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
    a_draining_daemon_hands_over().await;
}

pub(crate) async fn a_draining_daemon_hands_over() {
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
    world.daemon.start_up().await.unwrap();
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
        .record(sessions::bind_book(
            session_cover(PRIMARY),
            &sessions::BindEngineSession {
                native_id: "p1".to_string(),
                transcript_path: String::new(),
            },
        ))
        .await
        .unwrap();
    runs_application::Enqueuer::new(Arc::clone(&world.edge))
        .enqueue(runs_application::EnqueueRequest {
            session: PRIMARY.to_string(),
            owner: None,
            harp: String::new(),
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Interactive,
            evidence: runs_application::Evidence::passing(engine()),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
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
    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<Previewed, coded_diagnostic::Report> {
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
    world.daemon.start_up().await.unwrap();
    crate::tests::lapse(&world.edge, CHILD).await;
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
            open_incarnation: None,
            incarnation: 1,
            mode: runs::RunMode::Interactive,
            evidence: runs_application::Evidence::passing(ENGINE),
            grant: None,
            spec: None,
            location: None,
            footprint: Default::default(),
        })
        .await;
    world
        .edge
        .record(sessions::fact_book(
            Cover {
                aggregate: runs::RUN_DOMAIN.to_string(),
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
        .record(sessions::fact_book(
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
        aggregate: runs::RUN_DOMAIN.to_string(),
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
        open_incarnation: None,
        location: None,
    };
    let queue = runs::QueueTurn {
        resume: false,
        message_ids: Vec::new(),
        delivery: TurnDelivery::Wake,
        requester: None,
        retry: false,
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
        .record(sessions::fact_book(
            cover,
            &runs::RecordRunLost::runner_lost(Vec::new()),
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
        .record(sessions::fact_book(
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
        aggregate: runs::RUN_DOMAIN.to_string(),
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
        open_incarnation: None,
        location: None,
    };
    let queue = runs::QueueTurn {
        resume: false,
        message_ids: Vec::new(),
        delivery: TurnDelivery::Wake,
        requester: None,
        retry: false,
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
    let completed = runs::RecordTurnConcluded {
        turn: 1,
        message_ids: Vec::new(),
        outcome: runs::RecordTurnConcludedOutcome::Completed(runs::RecordTurnConcludedCompleted {
            answer: answer.to_string(),
            ..Default::default()
        }),
    };
    world
        .edge
        .record(sessions::fact_book(
            cover.clone(),
            &completed,
            "turn:t:1:concluded",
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
/// title once.
#[tokio::test]
async fn a_titlers_answer_becomes_the_sessions_generated_title_once() {
    let mut t = titling(true).await;
    titler_run(&t.world, "\"Fixing the build\"\nthanks").await;
    t.world.tick().await;
    t.world.tick().await;
    assert_eq!(
        title_events(&t.world).await,
        [sessions::TitleSet {
            title: "Fixing the build".to_string(),
            generated: true,
        }]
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
                idle: None,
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
            holds: Arc::new(|_, _| false),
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
        folds: Folds::default(),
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

/// A message the engine only HELD behind a turn in flight is not fed: when the
/// engine exits with it still held, it was recorded fed in the first run (the
/// record precedes the feed) and is re-queued to the next run, not lost.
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

/// R9: two concurrent launches at the limit admit exactly one: the owner's
/// own stream is the arbiter, whichever the scheduler runs first.
#[tokio::test]
async fn two_concurrent_launches_at_the_limit_admit_exactly_one() {
    let world = World::new(Box::new(Plans));
    let mut world = world;
    world.mint(OWNER, "boss", None).await;
    // Each admission carries its sealed launch, so the owner's own stream
    // alone is the arbiter.
    let launch = |child: &str, harp: &str| {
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
                harp: harp.to_string(),
                output_dir: "/work/out/kid".to_string(),
                launch: Some(world.inputs.launch(child, harp)),
            }),
        );
        world.edge.handle(book)
    };
    let (first, second) = tokio::join!(launch(CHILD, "kid"), launch(CHILD_TWO, "kid-two"));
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
    world
        .handle(
            OWNER,
            sessions::LaunchChild {
                launch: Some(launch.clone()),
                ..world.inputs.command(CHILD, "kid")
            },
        )
        .await;
    world.mint_launched(OWNER, CHILD, &launch).await;
    world.tick().await;
    world.tick().await;
    assert_eq!(
        world
            .homes
            .text("calm-otter", "kid", "home/permissions.json"),
        Some(child_document(Some(DOCUMENT)))
    );
}

#[path = "hosted_stack.test.rs"]
mod stack;

/// A world whose child's launch always fails with mail waiting, given up after the time
/// `give_up` says.
async fn failing_under(give_up: &GiveUp) -> World {
    let mut world = World::built_giving_up(
        Box::new(Refuses),
        Inputs::of(BTreeMap::from([(
            "PATH".to_string(),
            "/usr/bin".to_string(),
        )])),
        None,
        Some(give_up.clone()),
    );
    world.mint(OWNER, "boss", None).await;
    world.mint(CHILD, "kid", Some(OWNER)).await;
    world.handle(CHILD, wake("m-1")).await;
    for _ in 0..6 {
        world.tick().await;
    }
    world
}

/// One more retry's wait of a failing child: the cap passes and the rounds follow.
async fn a_retry_passes(world: &mut World) {
    world.edge.advance(300);
    for _ in 0..4 {
        world.tick().await;
    }
}

/// What the owner was told of the child's give-up, if it was.
async fn given_up_notice(world: &World) -> Option<String> {
    told_owner(world)
        .await
        .into_iter()
        .find(|text| text.contains("kept failing for"))
}

/// The give-up time the user configured is the one the child is given up at: an hour, not a
/// day, and the owner is told the hour.
#[tokio::test]
async fn a_configured_give_up_time_gives_a_failing_child_up_at_that_time() {
    let mut world = failing_under(&GiveUp::of(3600)).await;
    let mut rounds = 0;
    while given_up_notice(&world).await.is_none() {
        a_retry_passes(&mut world).await;
        rounds += 1;
        assert!(rounds < 40, "an hour of waits, not a day's");
    }
    assert_eq!(
        given_up_notice(&world).await.as_deref(),
        Some(
            "child kid ended and will not be started again by itself: it kept failing for 1h. \
             Send it a message to try again."
        )
    );
}

/// The limit is read each time a retry is asked, so one changed while a streak runs applies to
/// the streak already under way: lengthened it spares the child, shortened it gives it up.
#[tokio::test]
async fn a_give_up_time_changed_while_a_streak_runs_applies_at_once() {
    let give_up = GiveUp::of(3600);
    let mut world = failing_under(&give_up).await;
    give_up.set(Ok(Some(std::time::Duration::from_secs(48 * 3600))));
    for _ in 0..60 {
        a_retry_passes(&mut world).await;
    }
    assert!(
        given_up_notice(&world).await.is_none(),
        "five hours into a streak of 48"
    );
    give_up.set(Ok(Some(std::time::Duration::from_secs(5400))));
    a_retry_passes(&mut world).await;
    assert_eq!(
        given_up_notice(&world).await.as_deref(),
        Some(
            "child kid ended and will not be started again by itself: it kept failing for 1h 30m. \
             Send it a message to try again."
        )
    );
}

/// `off` is no time limit: the child is retried past a day, never given up for time.
#[tokio::test]
async fn no_give_up_time_retries_a_failing_child_past_a_day() {
    let give_up = GiveUp::of(3600);
    let mut world = failing_under(&give_up).await;
    give_up.set(Ok(None));
    for _ in 0..300 {
        a_retry_passes(&mut world).await;
    }
    assert!(given_up_notice(&world).await.is_none());
}

/// A configuration that cannot be read asks no retry and is said once; mended, the retry goes on.
#[tokio::test]
async fn a_give_up_time_that_cannot_be_read_holds_the_retry_and_is_said_once() {
    let give_up = GiveUp::of(3600);
    let mut world = failing_under(&give_up).await;
    let before = owed(&world).await.len();
    give_up.set(Err("child_retry_give_up: \"x\" is not a period".to_string()));
    for _ in 0..5 {
        a_retry_passes(&mut world).await;
    }
    assert_eq!(owed(&world).await.len(), before, "no retry was asked");
    let said = world.said.lock().unwrap().clone();
    assert_eq!(
        said.iter()
            .filter(|line| line.contains("child_retry_give_up"))
            .count(),
        1,
        "{said:?}"
    );
    give_up.set(Ok(Some(std::time::Duration::from_secs(3600))));
    world.clock.pass(std::time::Duration::from_secs(61));
    a_retry_passes(&mut world).await;
    assert!(owed(&world).await.len() > before, "the retry went on");
}
