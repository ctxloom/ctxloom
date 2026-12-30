//! Stand-ins for the ports, for the tests of what is built on them: a runtime that remembers what it was asked and answers as it was
//! told to, a machine with the addresses it is given, and a service whose ears are the test's.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::{
    Beacon, Beacons, BoxOutcome, BoxRun, Claim, ContainerRuntime, DevcontainerFile, ImageBuild,
    ImageFacts, Kind, Labelled, MachineAddresses, NetworkFacts, NetworkMake, Owners, ProjectFiles,
    Runtime, RuntimeError, RuntimeFacts, Runtimes,
};

type OnBox = Box<dyn FnMut(&BoxRun) -> Result<BoxOutcome, RuntimeError> + Send>;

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
    pub removed_images: Vec<String>,
    /// Every call, in order, as one word: `build`, `run_box`, `make_network`, `remove`, `remove_image`.
    pub calls: Vec<String>,
    /// The words of a refusal of a build, when it is to be refused.
    pub refuse_build: Option<String>,
    /// How a box answers; by default it ends well and says `claude 1.2.3`.
    pub on_box: Option<OnBox>,
    /// The runtime's own address in the closed network it makes, and in its default network.
    pub closed_gateway: Option<Ipv4Addr>,
    /// The same, in a network that was made without the wall.
    pub open_gateway: Option<Ipv4Addr>,
    pub default_gateway: Option<Ipv4Addr>,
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
        match state.on_box.as_mut() {
            Some(on_box) => on_box(run),
            None => Ok(BoxOutcome {
                exit: Some(0),
                stdout: "claude 1.2.3\n".into(),
                stderr: String::new(),
            }),
        }
    }

    fn make_network(&self, make: &NetworkMake) -> Result<NetworkFacts, RuntimeError> {
        let mut state = self.state();
        state.calls.push("make_network".into());
        state.networks.push(make.clone());
        let gateway = match make.walled {
            true => state.closed_gateway,
            false => state.open_gateway,
        };
        Ok(NetworkFacts {
            gateway,
            subnet: "10.99.0.0/24".into(),
        })
    }

    fn default_network(&self) -> Result<NetworkFacts, RuntimeError> {
        Ok(NetworkFacts {
            gateway: self.state().default_gateway,
            subnet: "10.88.0.0/16".into(),
        })
    }

    fn labelled(&self, _label: &str) -> Result<Vec<Labelled>, RuntimeError> {
        Ok(self.state().leftovers.clone())
    }

    fn remove(&self, thing: &Labelled) -> Result<(), RuntimeError> {
        let mut state = self.state();
        state.calls.push("remove".into());
        state.removed.push(thing.clone());
        state.leftovers.retain(|left| left != thing);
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
}

impl Owners for FakeOwners {
    fn claim(&self) -> Result<Claim, RuntimeError> {
        Ok(Claim::new("owner-live".into(), Box::new(())))
    }

    fn is_gone(&self, owner: &str) -> bool {
        self.gone.lock().expect("a fake").contains(owner)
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

/// A service whose ears are shared with the test, which says what was heard.
#[derive(Clone, Default)]
pub struct FakeBeacons {
    pub ears: Arc<Mutex<BTreeSet<String>>>,
}

struct FakeBeacon(Arc<Mutex<BTreeSet<String>>>);

impl Beacon for FakeBeacon {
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
