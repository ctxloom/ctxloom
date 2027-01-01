//! Stand-ins for the ports, for the tests of what is built on them: a runtime that remembers what it was asked and answers as it was
//! told to, a machine with the addresses it is given, and a service whose ears are the test's.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use std::path::Path;
use std::time::Duration;

use crate::{
    AgentBox, AgentPipes, Beacon, Beacons, BoxOutcome, BoxRun, Claim, ContainerRuntime,
    DevcontainerFile, Fetched, ImageBuild, ImageFacts, Kind, Labelled, MachineAddresses,
    NetworkFacts, NetworkMake, Owners, Placed, PlanFile, ProjectFiles, ProxyError, ReleasePin,
    Releases, RunFiles, RunningBox, Runtime, RuntimeError, RuntimeFacts, Runtimes, ServiceBox,
    StreamBox, StreamOutcome,
};

type OnBox = Box<dyn FnMut(&BoxRun) -> Result<BoxOutcome, RuntimeError> + Send>;
type OnStream = Box<
    dyn FnMut(&StreamBox, &mut dyn std::io::Write) -> Result<StreamOutcome, RuntimeError> + Send,
>;

/// What a [`FakeRuntime`] holds, for a test to set and to read.
#[derive(Default)]
pub struct FakeState {
    pub builds: Vec<ImageBuild>,
    pub boxes: Vec<BoxRun>,
    pub networks: Vec<NetworkMake>,
    pub images: Vec<ImageFacts>,
    /// Containers and networks that carry the label, as another command left them.
    pub leftovers: Vec<Labelled>,
    pub removed: Vec<Labelled>,
    /// The names of the containers that are not there now: removed, and not made again.
    pub gone: BTreeSet<String>,
    pub removed_images: Vec<String>,
    /// Every call, in order, as one word: `build`, `run_box`, `make_network`, `remove`, `remove_image`.
    pub calls: Vec<String>,
    /// The words of a refusal of a build, when it is to be refused.
    pub refuse_build: Option<String>,
    /// How a box answers; by default it ends well and says `program 1.2.3`.
    pub on_box: Option<OnBox>,
    /// The runtime's own address in the closed network it makes, and in its default network.
    pub closed_gateway: Option<Ipv4Addr>,
    /// The same, in a network that was made without the wall.
    pub open_gateway: Option<Ipv4Addr>,
    pub default_gateway: Option<Ipv4Addr>,
    /// The services that were started.
    pub services: Vec<ServiceBox>,
    /// What each box has said, by its name.
    pub logs: BTreeMap<String, String>,
    /// Whether a box says what it is waited for to say.
    pub ready: bool,
    /// The agents' boxes that were started, in order.
    pub agents: Vec<AgentBox>,
    /// The runtime cannot hold a limit on memory.
    pub cannot_limit_memory: bool,
    /// Whether the runtime says of the next agent's box that a program of it was ended for want of memory.
    pub agent_out_of_memory: bool,
    /// What an agent's box says on its two outputs and how it ends, for the next one that is started: stdout, stderr, exit code.
    pub agent_says: (String, String, Option<i32>),
    /// What the agents' boxes were given on their input, by the box's name.
    pub agent_input: BTreeMap<String, Arc<Mutex<Vec<u8>>>>,
    /// The names of the services that have ended on their own (the test says which), as a proxy that dies does.
    pub stopped: BTreeSet<String>,
    /// The names of the boxes that were ended at once.
    pub killed: Vec<String>,
    /// What a box says when another box runs: (the end of the running box's name, the box that says it, the line it adds to its log).
    pub said_when_run: Vec<(String, String, String)>,
    /// The stream boxes that were run, in order.
    pub streams: Vec<StreamBox>,
    /// How a stream box answers: what it writes into the sink and how it ends. By default it says nothing and ends well.
    pub on_stream: Option<OnStream>,
    /// The ranges that the runtime's networks have.
    pub subnets: Vec<String>,
    /// The words of a refusal to make a network that has a range, one for each make that is to be refused, in order: the way a runtime
    /// refuses a range that another network has.
    pub refuse_networks: Vec<String>,
    /// The words of the refusal with which the runtime cannot say whether a box runs or has ended (its socket is out of reach): the
    /// looks and the waits fail with it, as they do on a real runtime that cannot answer.
    pub cannot_say: Option<String>,
    /// The words of a refusal with which the runtime cannot end a box (`kill`), which then runs on.
    pub refuse_kill: Option<String>,
    /// The words with which the start of the next agent's box fails after the runtime made it: as a `start` that ran into its time does,
    /// the box may run all the same.
    pub refuse_start: Option<String>,
    /// The names of boxes that run although their start failed.
    pub running_after_failed_start: BTreeSet<String>,
}

pub struct FakeRuntime {
    runtime: Runtime,
    state: Mutex<FakeState>,
}

impl FakeRuntime {
    pub fn new(runtime: Runtime) -> FakeRuntime {
        FakeRuntime {
            runtime,
            state: Mutex::new(FakeState::default()),
        }
    }

    pub fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().expect("a fake that no test panicked in")
    }
}

fn id_of(n: usize) -> String {
    format!("sha256:{n:064x}")
}

impl ContainerRuntime for FakeRuntime {
    fn runtime(&self) -> Runtime {
        self.runtime
    }

    fn host_name(&self) -> &'static str {
        "host.fake.internal"
    }

    fn build(
        &self,
        build: &ImageBuild,
        log: &mut dyn FnMut(&str),
    ) -> Result<ImageFacts, RuntimeError> {
        let mut state = self.state();
        state.calls.push("build".into());
        if let Some(why) = state.refuse_build.clone() {
            return Err(RuntimeError::Refused {
                runtime: self.runtime.name().into(),
                asked: "build the image".into(),
                last: why,
            });
        }
        log(&format!("STEP: build {}", build.tag));
        state.builds.push(build.clone());
        let facts = ImageFacts {
            id: id_of(state.builds.len()),
            size: 1_000_000 * state.builds.len() as u64,
            created: format!("2026-12-29T10:00:{:02}Z", state.builds.len()),
            tags: vec![build.tag.clone()],
            labels: build.labels.iter().cloned().collect::<BTreeMap<_, _>>(),
        };
        state
            .images
            .retain(|image| !image.tags.contains(&build.tag));
        state.images.push(facts.clone());
        Ok(facts)
    }

    fn image(&self, reference: &str) -> Result<Option<ImageFacts>, RuntimeError> {
        Ok(self
            .state()
            .images
            .iter()
            .find(|image| image.id == reference || image.tags.iter().any(|t| t == reference))
            .cloned())
    }

    fn images_labelled(&self, label: &str) -> Result<Vec<ImageFacts>, RuntimeError> {
        Ok(self
            .state()
            .images
            .iter()
            .filter(|image| image.labels.contains_key(label))
            .cloned()
            .collect())
    }

    fn remove_image(&self, reference: &str) -> Result<(), RuntimeError> {
        let mut state = self.state();
        state.calls.push("remove_image".into());
        state.removed_images.push(reference.to_owned());
        state
            .images
            .retain(|image| !image.tags.iter().any(|t| t == reference) && image.id != reference);
        Ok(())
    }

    fn run_box(&self, run: &BoxRun) -> Result<BoxOutcome, RuntimeError> {
        let mut state = self.state();
        state.calls.push("run_box".into());
        state.boxes.push(run.clone());
        let said: Vec<_> = state
            .said_when_run
            .iter()
            .filter(|(suffix, ..)| run.name.ends_with(suffix.as_str()))
            .cloned()
            .collect();
        for (_, speaker, line) in said {
            state
                .logs
                .entry(speaker)
                .or_default()
                .push_str(&format!("{line}\n"));
        }
        match state.on_box.as_mut() {
            Some(on_box) => on_box(run),
            None => Ok(BoxOutcome {
                exit: Some(0),
                // The version of a program, and the "done" that a box of the check ends with.
                stdout: "program 1.2.3\ndone\n".into(),
                stderr: String::new(),
            }),
        }
    }

    fn start_agent(
        &self,
        agent: &AgentBox,
    ) -> Result<(Arc<dyn RunningBox>, AgentPipes), RuntimeError> {
        let mut state = self.state();
        state.calls.push("start_agent".into());
        state.agents.push(agent.clone());
        if let Some(last) = state.refuse_start.clone() {
            state.running_after_failed_start.insert(agent.name.clone());
            return Err(RuntimeError::Refused {
                runtime: self.runtime.name().into(),
                asked: "start a box".into(),
                last,
            });
        }
        let (said, complained, exit) = state.agent_says.clone();
        let input = Arc::new(Mutex::new(Vec::new()));
        state
            .agent_input
            .insert(agent.name.clone(), Arc::clone(&input));
        Ok((
            Arc::new(FakeBox {
                name: agent.name.clone(),
                exit,
                out_of_memory: state.agent_out_of_memory,
            }),
            AgentPipes {
                stdin: Box::new(Taken(input)),
                stdout: Box::new(std::io::Cursor::new(said.into_bytes())),
                stderr: Box::new(std::io::Cursor::new(complained.into_bytes())),
            },
        ))
    }

    fn can_limit_memory(&self) -> bool {
        !self.state().cannot_limit_memory
    }

    fn run_stream(
        &self,
        run: &StreamBox,
        sink: &mut dyn std::io::Write,
    ) -> Result<StreamOutcome, RuntimeError> {
        let mut state = self.state();
        state.calls.push("run_stream".into());
        state.streams.push(run.clone());
        match state.on_stream.as_mut() {
            Some(on_stream) => on_stream(run, sink),
            None => Ok(StreamOutcome {
                exit: Some(0),
                stderr: String::new(),
                bytes: 0,
                cut: None,
            }),
        }
    }

    fn make_network(&self, make: &NetworkMake) -> Result<NetworkFacts, RuntimeError> {
        let mut state = self.state();
        state.calls.push("make_network".into());
        if make.subnet.is_some() && !state.refuse_networks.is_empty() {
            let last = state.refuse_networks.remove(0);
            return Err(RuntimeError::Refused {
                runtime: self.runtime.name().into(),
                asked: "make a network".into(),
                last,
            });
        }
        state.networks.push(make.clone());
        let gateway = match make.kind {
            crate::NetworkKind::Closed => state.closed_gateway,
            crate::NetworkKind::ClosedWithHole | crate::NetworkKind::Outward => state.open_gateway,
        };
        Ok(NetworkFacts {
            name: make.name.clone(),
            kind: Some(make.kind),
            gateway,
            subnet: make.subnet.clone().unwrap_or_else(|| "10.99.0.0/24".into()),
        })
    }

    fn default_network(&self) -> Result<NetworkFacts, RuntimeError> {
        Ok(NetworkFacts {
            name: "default".into(),
            kind: None,
            gateway: self.state().default_gateway,
            subnet: "10.88.0.0/16".into(),
        })
    }

    fn start_service(&self, service: &ServiceBox) -> Result<(), RuntimeError> {
        let mut state = self.state();
        state.calls.push("start_service".into());
        // A name that is made again is a box again, whatever one of that name was before.
        state.gone.remove(&service.name);
        state.stopped.remove(&service.name);
        state.services.push(service.clone());
        Ok(())
    }

    fn wait_logged(
        &self,
        _name: &str,
        _mark: &str,
        _within: Duration,
    ) -> Result<bool, RuntimeError> {
        let mut state = self.state();
        state.calls.push("wait_logged".into());
        Ok(state.ready)
    }

    fn logs(&self, name: &str) -> Result<String, RuntimeError> {
        let mut state = self.state();
        state.calls.push("logs".into());
        // A box that was removed has no log: the runtime says there is no such box.
        if state.gone.contains(name) {
            return Err(RuntimeError::Refused {
                runtime: self.runtime.name().into(),
                asked: "read what a box said".into(),
                last: format!("no such container: {name}"),
            });
        }
        Ok(state.logs.get(name).cloned().unwrap_or_default())
    }

    fn is_running(&self, name: &str) -> Result<bool, RuntimeError> {
        let state = self.state();
        if let Some(last) = state.cannot_say.clone() {
            return Err(RuntimeError::Refused {
                runtime: self.runtime.name().into(),
                asked: "look at a box".into(),
                last,
            });
        }
        Ok((state.services.iter().any(|s| s.name == name)
            || state.running_after_failed_start.contains(name))
            && !state.stopped.contains(name)
            && !state.gone.contains(name))
    }

    fn wait_ended(&self, name: &str, within: Duration) -> Result<bool, RuntimeError> {
        if !self.is_running(name)? {
            return Ok(true);
        }
        // A box that runs is waited for a little only: a test does not wait for the time that was asked.
        std::thread::sleep(within.min(Duration::from_millis(5)));
        Ok(false)
    }

    fn kill(&self, name: &str) -> Result<(), RuntimeError> {
        let mut state = self.state();
        state.calls.push("kill".into());
        state.killed.push(name.to_owned());
        if let Some(last) = state.refuse_kill.clone() {
            return Err(RuntimeError::Refused {
                runtime: self.runtime.name().into(),
                asked: "end a box".into(),
                last,
            });
        }
        state.stopped.insert(name.to_owned());
        Ok(())
    }

    fn subnets_in_use(&self) -> Result<Vec<String>, RuntimeError> {
        Ok(self.state().subnets.clone())
    }

    fn labelled(&self, _label: &str) -> Result<Vec<Labelled>, RuntimeError> {
        Ok(self.state().leftovers.clone())
    }

    fn remove(&self, thing: &Labelled) -> Result<(), RuntimeError> {
        let mut state = self.state();
        state.calls.push("remove".into());
        state.removed.push(thing.clone());
        if thing.kind == Kind::Container {
            state.gone.insert(thing.id.clone());
            state.gone.insert(thing.name.clone());
        }
        state.leftovers.retain(|left| left != thing);
        Ok(())
    }
}

/// A box of the fake: it has said what it was told to and ends with the exit code it was given.
struct FakeBox {
    name: String,
    exit: Option<i32>,
    out_of_memory: bool,
}

impl RunningBox for FakeBox {
    fn name(&self) -> &str {
        &self.name
    }

    fn pid(&self) -> u32 {
        std::process::id()
    }

    fn wait(&self) -> Result<Option<i32>, RuntimeError> {
        Ok(self.exit)
    }

    fn try_wait(&self) -> Result<Option<Option<i32>>, RuntimeError> {
        Ok(Some(self.exit))
    }

    fn out_of_memory(&self) -> bool {
        self.out_of_memory
    }
}

/// The input of a fake box: what is written to it is kept for the test to read.
struct Taken(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Taken {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("a fake").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Runtimes that are installed, and the fake that drives each.
pub struct FakeRuntimes {
    facts: Vec<RuntimeFacts>,
    driven: BTreeMap<Runtime, Arc<FakeRuntime>>,
}

impl FakeRuntimes {
    pub fn new(facts: Vec<RuntimeFacts>) -> FakeRuntimes {
        let driven = Runtime::PREFERENCE
            .iter()
            .map(|runtime| (*runtime, Arc::new(FakeRuntime::new(*runtime))))
            .collect();
        FakeRuntimes { facts, driven }
    }

    /// Podman alone, which answers and has no rights.
    pub fn podman() -> FakeRuntimes {
        FakeRuntimes::new(vec![RuntimeFacts {
            runtime: Runtime::Podman,
            answers: true,
            rootless: true,
        }])
    }

    pub fn fake(&self, runtime: Runtime) -> Arc<FakeRuntime> {
        Arc::clone(&self.driven[&runtime])
    }
}

impl Runtimes for FakeRuntimes {
    fn installed(&self) -> Vec<RuntimeFacts> {
        self.facts.clone()
    }

    fn open(&self, runtime: Runtime) -> Arc<dyn ContainerRuntime> {
        self.fake(runtime)
    }
}

/// Owners that are gone when the test says so.
#[derive(Default)]
pub struct FakeOwners {
    pub gone: Mutex<BTreeSet<String>>,
    /// Owners that another data directory made.
    pub foreign: Mutex<BTreeSet<String>>,
}

impl Owners for FakeOwners {
    fn claim(&self) -> Result<Claim, RuntimeError> {
        Ok(Claim::new("owner-live".into(), Box::new(())))
    }

    fn is_gone(&self, owner: &str) -> bool {
        self.gone.lock().expect("a fake").contains(owner)
    }

    fn mine(&self, owner: &str) -> bool {
        !self.foreign.lock().expect("a fake").contains(owner)
    }
}

pub struct FakeProject {
    pub folder: PathBuf,
    pub devcontainer: Option<DevcontainerFile>,
    pub trusted: bool,
}

impl ProjectFiles for FakeProject {
    fn devcontainer(&self) -> Result<Option<DevcontainerFile>, RuntimeError> {
        Ok(self.devcontainer.clone())
    }

    fn trusted(&self) -> bool {
        self.trusted
    }

    fn folder(&self) -> PathBuf {
        self.folder.clone()
    }
}

pub struct FakeAddresses(pub Vec<Ipv4Addr>);

impl MachineAddresses for FakeAddresses {
    fn ipv4(&self) -> Result<Vec<Ipv4Addr>, RuntimeError> {
        Ok(self.0.clone())
    }
}

/// Files that are kept in memory: what was put is what is read back, unless the test says another.
#[derive(Default)]
pub struct FakeRunFiles {
    pub put: Mutex<Vec<Vec<PlanFile>>>,
    /// Files that are read back as another text, by name.
    pub altered: Mutex<BTreeMap<String, String>>,
    pub dropped: Mutex<Vec<PathBuf>>,
}

impl RunFiles for FakeRunFiles {
    fn put(&self, owner: &str, files: &[PlanFile]) -> Result<Placed, RuntimeError> {
        let mut put = self.put.lock().expect("a fake");
        put.push(files.to_vec());
        let altered = self.altered.lock().expect("a fake");
        let read_back = files
            .iter()
            .map(|file| PlanFile {
                name: file.name.clone(),
                text: altered
                    .get(&file.name)
                    .cloned()
                    .unwrap_or_else(|| file.text.clone()),
            })
            .collect();
        Ok(Placed {
            dir: PathBuf::from(format!("/run-files/{owner}/{}", put.len())),
            read_back,
        })
    }

    fn drop_dir(&self, dir: &Path) -> Result<(), RuntimeError> {
        self.dropped.lock().expect("a fake").push(dir.to_path_buf());
        Ok(())
    }
}

/// A release that is "fetched" without a network: the pin that was asked for is kept, and a refusal when the test says so.
#[derive(Default)]
pub struct FakeReleases {
    pub fetched: Mutex<Vec<(ReleasePin, String)>>,
    pub refuse: Mutex<Option<ProxyError>>,
}

impl Releases for FakeReleases {
    fn fetch(&self, pin: &ReleasePin, containerfile: &str) -> Result<Fetched, ProxyError> {
        if let Some(why) = self.refuse.lock().expect("a fake").clone() {
            return Err(why);
        }
        self.fetched
            .lock()
            .expect("a fake")
            .push((*pin, containerfile.to_owned()));
        Ok(Fetched {
            dir: PathBuf::from("/fetched"),
            containerfile: PathBuf::from("/fetched/Containerfile"),
        })
    }
}

/// The ids that were recorded, in memory.
#[derive(Default)]
pub struct FakeRecordedImages {
    pub ids: Mutex<BTreeMap<(Runtime, String), String>>,
}

impl crate::RecordedImages for FakeRecordedImages {
    fn record(&self, runtime: Runtime, proxy: &str, id: &str) -> Result<(), RuntimeError> {
        self.ids
            .lock()
            .expect("a fake")
            .insert((runtime, proxy.to_owned()), id.to_owned());
        Ok(())
    }

    fn recorded(&self, runtime: Runtime, proxy: &str) -> Result<Option<String>, RuntimeError> {
        Ok(self
            .ids
            .lock()
            .expect("a fake")
            .get(&(runtime, proxy.to_owned()))
            .cloned())
    }
}

/// A service whose ears are shared with the test, which says what was heard.
#[derive(Clone, Default)]
pub struct FakeBeacons {
    pub ears: Arc<Mutex<BTreeSet<String>>>,
}

struct FakeBeacon(Arc<Mutex<BTreeSet<String>>>);

impl Beacon for FakeBeacon {
    fn connected(&self) -> usize {
        self.0.lock().expect("a fake").len()
    }

    fn port(&self) -> u16 {
        4242
    }

    fn heard(&self) -> BTreeSet<String> {
        self.0.lock().expect("a fake").clone()
    }
}

impl Beacons for FakeBeacons {
    fn start(&self) -> Result<Box<dyn Beacon>, RuntimeError> {
        Ok(Box::new(FakeBeacon(Arc::clone(&self.ears))))
    }
}

/// A leftover container, as a command that was killed leaves one.
pub fn leftover_container(owner: &str) -> Labelled {
    Labelled {
        kind: Kind::Container,
        id: format!("c-{owner}"),
        name: format!("ctxloom-next-{owner}"),
        owner: owner.to_owned(),
    }
}

/// A leftover network.
pub fn leftover_network(owner: &str) -> Labelled {
    Labelled {
        kind: Kind::Network,
        id: format!("n-{owner}"),
        name: format!("ctxloom-next-{owner}"),
        owner: owner.to_owned(),
    }
}
