//! The way out of a run (ISO-NET-001 to -006): a closed network with only the proxy and the agent's box on it, the proxy's own box that
//! has a second network that leads out, and what is made of the proxy's log. Made for one run, carrying its owner's label, and taken
//! away with it, boxes first.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::{Arg, Diagnostic};
use container_ports::{
    BoxNetwork, BoxRun, ClosedNetwork, ConnectionRecords, ContainerRuntime, ImageBuild, ImageFacts,
    Kind, Labelled, MachineAddresses, NetworkKind, NetworkMake, OutwardNetwork, PlanFile, Proxies,
    ProxyAdapter, ProxyError, ProxyNeeds, RecordedImages, Releases, RunFiles, RuntimeError,
    ServiceBox, ServiceNetwork, Sites, LABEL_OWNER, LABEL_PROXY, LABEL_PROXY_SHA256, LABEL_VERSION,
};
use container_rules::way_out::{deny_ranges, pick_subnets, proxy_address, Cidr};
use container_rules::RulesError;
use serde_json::Value;

use crate::error::AppError;

/// The port that the proxy listens on in the closed network.
pub const PROXY_PORT: u16 = 4750;
/// How long the proxy has to say that it is ready.
const READY_WITHIN: Duration = Duration::from_secs(60);
/// How many ranges are tried before the start is given up: a runtime may refuse one that another network has just taken.
const RANGE_TRIES: u64 = 4;

/// What the person's own settings say about the way out. Hers alone: neither a project nor a role has a say in it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct WaySettings {
    /// The name of the proxy's adapter; the default one when none.
    pub proxy: Option<String>,
    /// Public addresses of the machine that its cards do not show (the router's), which the proxy refuses too.
    pub own_public: Vec<Ipv4Addr>,
    /// What is under `container.proxies.<name>`, for that adapter alone.
    pub own: BTreeMap<String, Value>,
}

/// The ports that the way out is made with.
#[derive(Clone)]
pub struct WayPorts {
    pub proxies: Proxies,
    pub files: Arc<dyn RunFiles>,
    pub releases: Arc<dyn Releases>,
    pub records: Arc<dyn ConnectionRecords>,
    pub images: Arc<dyn RecordedImages>,
    pub settings: WaySettings,
    /// What the proxy's image is tagged with before the proxy's name and version. A test that builds its own has another, and so never
    /// moves or removes the person's.
    pub image_prefix: String,
    /// The tag of ctxloom's own base image, which the check's boxes are made from. The suite has its own.
    pub base_tag: String,
}

/// What a run's way out is asked to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaySpec {
    /// The id of an image that has `bash`, ctxloom's own base, which the box that asks the proxy whether it serves is made from.
    pub probe_image: String,
    pub sites: Sites,
    /// The proxy's box is given the runtime's name for the machine: for the check, which then judges that name too.
    pub host_name: bool,
}

/// A run's way out, as it was made.
pub struct Way {
    pub owner: String,
    pub adapter: Arc<dyn ProxyAdapter>,
    closed: ClosedNetwork,
    outward: OutwardNetwork,
    pub range: Cidr,
    /// The range of the network that leads out.
    pub outward_range: Cidr,
    pub proxy_box: String,
    pub proxy: Ipv4Addr,
    pub port: u16,
    /// How a program in the agent's box names the proxy.
    pub url: String,
    files: PathBuf,
    /// The proxy's own names for the connections that the start's probe made: they are the start's, and no run's.
    probe: BTreeSet<String>,
}

/// A way out with one part of the wall taken away. Made by the check and the attack suite only. It is never a [`Way`], and nothing
/// gives one: what a box of the control needs of it is read from it, a part at a time, and what takes a box of an agent takes a [`Way`].
#[cfg(any(test, feature = "test-support"))]
pub struct WeakenedWay(Way);

#[cfg(any(test, feature = "test-support"))]
impl WeakenedWay {
    /// The closed network, where the control's box goes.
    pub fn closed(&self) -> &ClosedNetwork {
        &self.0.closed
    }

    /// The network that leads out.
    pub fn outward(&self) -> &OutwardNetwork {
        &self.0.outward
    }

    /// Where the proxy is in the closed network, and its port.
    pub fn proxy(&self) -> Ipv4Addr {
        self.0.proxy
    }

    pub fn port(&self) -> u16 {
        self.0.port
    }

    /// The range of the network that leads out.
    pub fn outward_range(&self) -> Cidr {
        self.0.outward_range
    }

    /// The name of the proxy's box.
    pub fn proxy_box(&self) -> &str {
        &self.0.proxy_box
    }
}

/// Whether what a runtime said is that the range of a network is another network's.
fn taken(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    ["overlap", "already used", "already in use", "address space"]
        .iter()
        .any(|word| said.contains(word))
}

/// Every way that the way out fails, each a diagnostic of its own crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WayFailure {
    Proxy(ProxyError),
    Runtime(RuntimeError),
    Rules(RulesError),
    App(AppError),
}

impl WayFailure {
    fn inner(&self) -> &dyn Diagnostic {
        match self {
            WayFailure::Proxy(e) => e,
            WayFailure::Runtime(e) => e,
            WayFailure::Rules(e) => e,
            WayFailure::App(e) => e,
        }
    }
}

impl fmt::Display for WayFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for WayFailure {}

impl Diagnostic for WayFailure {
    fn code(&self) -> &str {
        self.inner().code()
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        self.inner().args()
    }
}

macro_rules! from {
    ($($error:ident => $variant:ident),*) => {$(
        impl From<$error> for WayFailure {
            fn from(e: $error) -> WayFailure {
                WayFailure::$variant(e)
            }
        }
    )*};
}
from!(ProxyError => Proxy, RuntimeError => Runtime, RulesError => Rules, AppError => App);

/// The proxy's image: the one that ctxloom built and recorded the id of, and no other. Its labels say what it is to a person; they decide
/// nothing, for a Dockerfile of anybody's can write them.
pub fn proxy_image(
    runtime: &dyn ContainerRuntime,
    images: &dyn RecordedImages,
    adapter: &dyn ProxyAdapter,
) -> Result<ImageFacts, WayFailure> {
    let missing = || ProxyError::ProgramMissing {
        proxy: adapter.name().to_owned(),
        command: "ctxloom-next container build --proxy".to_owned(),
    };
    let id = images
        .recorded(runtime.runtime(), adapter.name())?
        .ok_or_else(missing)?;
    let image = runtime.image(&id)?.ok_or_else(missing)?;
    // The id is ctxloom's, and an id fixes its labels: the one it was built with says which program it holds. A pin that was raised
    // since leaves the old image where it is, and it is not started.
    let expected = adapter.release().program.sha256;
    let found = image
        .labels
        .get(LABEL_PROXY_SHA256)
        .map_or("none", String::as_str);
    if found != expected {
        return Err(ProxyError::ProgramDiffers {
            proxy: adapter.name().to_owned(),
            expected: expected.to_owned(),
            found: found.to_owned(),
        }
        .into());
    }
    Ok(image)
}

/// A number from the owner's name, to start the search for a free range at a different place for each run.
fn seed(owner: &str) -> u64 {
    owner.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The proxy's image as `container build --proxy` leaves it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltProxy {
    pub runtime: container_ports::Runtime,
    pub proxy: String,
    pub version: String,
    pub tag: String,
    pub id: String,
    pub size: u64,
    /// What an earlier command left, and was removed.
    pub cleared: usize,
    /// What another data directory made, left alone.
    pub left_alone: Vec<String>,
    /// What stayed because its record could not be kept first.
    pub kept_back: Vec<String>,
}

impl Way {
    /// The closed network, where the agent's box goes.
    pub fn closed(&self) -> &ClosedNetwork {
        &self.closed
    }

    /// What the proxy's log tells of the connections of the run: all but the start's own probe, exactly the connections that the probe
    /// made.
    pub fn told(&self, log: &str) -> Vec<container_ports::Connection> {
        let mut told = self.adapter.connections(log);
        told.retain(|c| !self.probe.contains(&c.id));
        told
    }

    /// The network that leads out, which the proxy's box is on and an agent's never is.
    pub fn outward(&self) -> &OutwardNetwork {
        &self.outward
    }
}

impl crate::Containers {
    /// `container build --proxy`: the runtime that is asked for, or the one that the rules choose; what an earlier command left is
    /// cleared first, as every command does.
    pub fn build_proxy_image(
        &self,
        asked: Option<container_ports::Runtime>,
        say: &mut dyn FnMut(&str),
        log: &mut dyn FnMut(&str),
    ) -> Result<BuiltProxy, crate::Failure> {
        let runtime = self.pick(asked)?;
        let _claim = self.owners.claim().map_err(crate::boxed)?;
        let done = crate::leftovers::clear(&*runtime, &*self.owners, &mut |t| {
            self.keep_before_removal(&*runtime, t)
        })
        .map_err(crate::boxed)?;
        let image = self
            .build_proxy(&*runtime, say, log)
            .map_err(crate::boxed)?;
        let adapter = self
            .way
            .proxies
            .pick(self.way.settings.proxy.as_deref())
            .map_err(crate::boxed)?;
        Ok(BuiltProxy {
            runtime: runtime.runtime(),
            proxy: adapter.name().to_owned(),
            version: adapter.version().to_owned(),
            tag: image.tags.first().cloned().unwrap_or_default(),
            id: image.id,
            size: image.size,
            cleared: done.removed,
            left_alone: done.left_alone,
            kept_back: done.kept_back,
        })
    }

    /// Makes the proxy's image: the released program, by its checksum, on nothing. What the person runs as `container build --proxy`.
    pub fn build_proxy(
        &self,
        runtime: &dyn ContainerRuntime,
        say: &mut dyn FnMut(&str),
        log: &mut dyn FnMut(&str),
    ) -> Result<ImageFacts, WayFailure> {
        let adapter = self.way.proxies.pick(self.way.settings.proxy.as_deref())?;
        say(&format!(
            "Fetching {} {} ...",
            adapter.name(),
            adapter.version()
        ));
        let pin = adapter.release();
        let fetched = self.way.releases.fetch(&pin, &adapter.containerfile())?;
        say("Building the image of the proxy ...");
        let built = runtime.build(
            &ImageBuild {
                tag: format!(
                    "{}-{}:{}",
                    self.way.image_prefix,
                    adapter.name(),
                    adapter.version()
                ),
                containerfile: container_ports::Containerfile::Path(fetched.containerfile.clone()),
                context: container_ports::BuildContext::Folder(fetched.dir.clone()),
                target: None,
                args: Vec::new(),
                labels: vec![
                    (LABEL_PROXY.to_owned(), adapter.name().to_owned()),
                    (LABEL_PROXY_SHA256.to_owned(), pin.program.sha256.to_owned()),
                    (LABEL_VERSION.to_owned(), adapter.version().to_owned()),
                ],
            },
            log,
        );
        // The directory that the build read goes with it, whatever came of the build.
        let gone = self
            .way
            .files
            .drop_dir(fetched.dir.parent().unwrap_or(&fetched.dir));
        let built = built?;
        gone?;
        // From now on this id is the proxy, and no image that merely says it is.
        self.way
            .images
            .record(runtime.runtime(), adapter.name(), &built.id)?;
        Ok(built)
    }

    /// Makes the way out of the run that `owner` makes: two ranges not in use, the closed network and the one that leads out, the proxy's
    /// files, written and read back to be what was meant, and the proxy's box, started and served: it has answered a request. What was
    /// made is taken away again when any step fails. A way that is made here has the whole wall; there is no argument that takes a part
    /// of it away.
    pub fn open_way(
        &self,
        runtime: &dyn ContainerRuntime,
        owner: &str,
        spec: &WaySpec,
    ) -> Result<Way, WayFailure> {
        self.open(runtime, owner, spec, container_ports::Control::default())
    }

    /// A way with one part of the wall taken away, for the check's control run. Another type than [`Way`]: what takes a box of an agent
    /// takes a [`Way`], and a way of a real run cannot be made weaker.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn open_weakened(
        &self,
        runtime: &dyn ContainerRuntime,
        owner: &str,
        spec: &WaySpec,
        weakened: container_ports::Weakening,
    ) -> Result<WeakenedWay, WayFailure> {
        self.open(runtime, owner, spec, Some(weakened))
            .map(WeakenedWay)
    }

    /// As [`Containers::open_weakened`], for the attack suite, which runs the same attacks against a wall with a part taken away.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_weakened_for_tests(
        &self,
        runtime: &dyn ContainerRuntime,
        owner: &str,
        spec: &WaySpec,
        weakened: container_ports::Weakening,
    ) -> Result<WeakenedWay, WayFailure> {
        self.open_weakened(runtime, owner, spec, weakened)
    }

    /// Takes a weakened way away, as [`Containers::discard_way`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn discard_weakened(
        &self,
        runtime: &dyn ContainerRuntime,
        way: &WeakenedWay,
    ) -> Result<(), WayFailure> {
        self.discard_way(runtime, &way.0)
    }

    fn open(
        &self,
        runtime: &dyn ContainerRuntime,
        owner: &str,
        spec: &WaySpec,
        weakened: container_ports::Control,
    ) -> Result<Way, WayFailure> {
        let settings = &self.way.settings;
        let adapter = self.way.proxies.pick(settings.proxy.as_deref())?;
        let image = proxy_image(runtime, &*self.way.images, &*adapter)?;
        let machine = self.addresses.ipv4()?;
        let mut used: Vec<Cidr> = runtime
            .subnets_in_use()?
            .iter()
            .chain(self.addresses.routes()?.iter())
            .filter_map(|text| Cidr::parse(text))
            .collect();
        let labels = vec![(LABEL_OWNER.to_owned(), owner.to_owned())];
        let (closed, outward) = (
            format!("ctxloom-next-{owner}-in"),
            format!("ctxloom-next-{owner}-out"),
        );
        let mut tries = 0;
        let (closed, outward, range, outward_range) = loop {
            let ranges = pick_subnets(&used, 2, seed(owner).wrapping_add(tries))
                .ok_or(RulesError::NoFreeRange)?;
            match self.make_networks(
                runtime,
                &labels,
                (&closed, &outward),
                (&ranges[0], &ranges[1]),
            ) {
                Ok((closed, outward)) => break (closed, outward, ranges[0], ranges[1]),
                Err(WayFailure::Runtime(RuntimeError::Refused { last, .. }))
                    if taken(&last) && tries + 1 < RANGE_TRIES =>
                {
                    // A range that the runtime says another network has is not tried again; any other refusal is the answer.
                    used.extend(ranges);
                    tries += 1;
                }
                Err(e) => return Err(e),
            }
        };
        let proxy = proxy_address(&range);
        let box_name = format!("ctxloom-next-{owner}-proxy");
        let mut way = Way {
            owner: owner.to_owned(),
            adapter: Arc::clone(&adapter),
            closed,
            outward,
            range,
            outward_range,
            proxy_box: box_name,
            proxy,
            port: PROXY_PORT,
            url: String::new(),
            files: PathBuf::new(),
            probe: BTreeSet::new(),
        };
        let started = self.start_proxy(runtime, &mut way, &image, spec, &machine, weakened);
        if let Err(e) = started {
            // Nothing of a start that failed is left; what could not be removed is said by the next command that clears.
            let _ = self.discard_way(runtime, &way);
            return Err(e);
        }
        Ok(way)
    }

    fn make_networks(
        &self,
        runtime: &dyn ContainerRuntime,
        labels: &[(String, String)],
        (closed, outward): (&str, &str),
        (closed_range, outward_range): (&Cidr, &Cidr),
    ) -> Result<(ClosedNetwork, OutwardNetwork), WayFailure> {
        let make = |name: &str, range: &Cidr, kind| NetworkMake {
            name: name.to_owned(),
            labels: labels.to_vec(),
            subnet: Some(range.to_string()),
            kind,
        };
        let (closed_make, outward_make) = (
            make(closed, closed_range, NetworkKind::Closed),
            make(outward, outward_range, NetworkKind::Outward),
        );
        let mut made: Vec<&str> = Vec::new();
        let mut facts = Vec::new();
        for network in [&closed_make, &outward_make] {
            match runtime.make_network(network) {
                Ok(looked) => {
                    made.push(&network.name);
                    facts.push(looked);
                }
                Err(e) => {
                    // What was made goes, and so does a network whose make failed after it was made, found by its name.
                    for name in made.iter().copied().chain([network.name.as_str()]) {
                        let _ = runtime.remove(&self::network(name, labels));
                    }
                    return Err(e.into());
                }
            }
        }
        // Only what the runtime made and looked at is a network for a box: a runtime that says it made something else is refused.
        match (ClosedNetwork::of(&facts[0]), OutwardNetwork::of(&facts[1])) {
            (Some(closed), Some(outward)) => Ok((closed, outward)),
            _ => {
                for name in made {
                    let _ = runtime.remove(&self::network(name, labels));
                }
                Err(RuntimeError::Unexpected {
                    runtime: runtime.runtime().name().to_owned(),
                    what: format!(
                        "the networks {closed_name} and {outward_name} were not made as the closed one and the one that leads out",
                        closed_name = closed_make.name,
                        outward_name = outward_make.name
                    ),
                }
                .into())
            }
        }
    }

    fn start_proxy(
        &self,
        runtime: &dyn ContainerRuntime,
        way: &mut Way,
        image: &ImageFacts,
        spec: &WaySpec,
        machine: &[Ipv4Addr],
        weakened: container_ports::Control,
    ) -> Result<(), WayFailure> {
        let settings = &self.way.settings;
        let needs = ProxyNeeds {
            listen: way.proxy,
            port: way.port,
            deny_ranges: deny_ranges(machine, &settings.own_public),
            sites: spec.sites.clone(),
            own: settings.own.clone(),
        };
        let plan = way.adapter.plan(&needs, weakened)?;
        let placed = self.way.files.put(&way.owner, &plan.files)?;
        way.files = placed.dir.clone();
        way.url = plan.url.clone();
        let read_back: Vec<PlanFile> = placed.read_back;
        way.adapter.verify(&needs, weakened, &read_back)?;
        runtime.start_service(&service_of(way, &image.id, spec, &plan, placed.dir))?;
        if !runtime.wait_logged(&way.proxy_box, &plan.ready, READY_WITHIN)? {
            let said = runtime.logs(&way.proxy_box).unwrap_or_default();
            let last = said.lines().last().unwrap_or("nothing").to_owned();
            return Err(AppError::WayDidNotStart {
                proxy: way.adapter.name().to_owned(),
                last,
            }
            .into());
        }
        self.probe(runtime, way, spec)
    }

    /// Ready is that a connection was served: a box on the closed network asks the proxy for a tunnel to an address that is never
    /// reachable, and the proxy says no. A line in its log says that it began; this says that it answers, in the network that the agent
    /// is in. A proxy that does not answer ends the start.
    fn probe(
        &self,
        runtime: &dyn ContainerRuntime,
        way: &mut Way,
        spec: &WaySpec,
    ) -> Result<(), WayFailure> {
        let before: BTreeSet<String> = way
            .adapter
            .connections(&runtime.logs(&way.proxy_box)?)
            .into_iter()
            .map(|c| c.id)
            .collect();
        let script = format!(
            "i=0; while ! exec 3<>/dev/tcp/{}/{} 2>/dev/null; do i=$((i+1)); [ $i -gt 100 ] && {{ echo notserved: no connection; exit 0; }}; read -r -t 0.1 _ </dev/zero; done; \
printf 'CONNECT 169.254.169.254:80 HTTP/1.1\\r\\nHost: 169.254.169.254:80\\r\\n\\r\\n' >&3; read -r -t 10 line <&3; case \"$line\" in *' 407'*) echo served;; *) echo \"notserved: $line\";; esac",
            way.proxy, way.port
        );
        let out = runtime.run_box(&BoxRun {
            name: format!("ctxloom-next-{}-probe", way.owner),
            image: spec.probe_image.clone(),
            network: BoxNetwork::Closed(way.closed.clone()),
            host_name: false,
            command: vec!["bash".to_owned(), "-c".to_owned(), script],
            labels: vec![(LABEL_OWNER.to_owned(), way.owner.clone())],
            wait: Duration::from_secs(60),
        })?;
        if out.exit == Some(0) && out.stdout.lines().any(|l| l == "served") {
            // What the proxy tells now and did not before is the probe's own, and stands in no run's record.
            let after = runtime.logs(&way.proxy_box)?;
            way.probe = way
                .adapter
                .connections(&after)
                .into_iter()
                .map(|c| c.id)
                .filter(|id| !before.contains(id))
                .collect();
            return Ok(());
        }
        let last = out
            .stdout
            .lines()
            .last()
            .unwrap_or("it said nothing")
            .to_owned();
        Err(AppError::WayDidNotStart {
            proxy: way.adapter.name().to_owned(),
            last: format!("it did not serve a request: {last}"),
        }
        .into())
    }

    /// Ends the way out of a run that was served: the proxy is stopped, so that its log is whole, and what it told of its connections is
    /// kept; if that cannot be kept the proxy stays, with its networks, and the failure is said, for a record that is not kept is a
    /// record lost. Then as [`Containers::discard_way`].
    pub fn close_way(&self, runtime: &dyn ContainerRuntime, way: &Way) -> Result<(), WayFailure> {
        // A proxy that has ended already cannot be ended: the log is read all the same.
        let _ = runtime.kill(&way.proxy_box);
        self.keep_record(runtime, way, &way.owner)?;
        self.discard_way(runtime, way)
    }

    /// Takes the way out away: the proxy's box, then the networks, then the proxy's files. All of it is tried, and the first thing that
    /// could not be done is the failure. Nothing of the record is kept: for a way that never served (a start that failed, the check's own).
    pub fn discard_way(&self, runtime: &dyn ContainerRuntime, way: &Way) -> Result<(), WayFailure> {
        let labels = vec![(LABEL_OWNER.to_owned(), way.owner.clone())];
        let mut first: Option<WayFailure> = None;
        let mut note = |done: Result<(), WayFailure>| {
            if let Err(e) = done {
                first.get_or_insert(e);
            }
        };
        note(
            runtime
                .remove(&Labelled {
                    kind: Kind::Container,
                    id: way.proxy_box.clone(),
                    name: way.proxy_box.clone(),
                    owner: way.owner.clone(),
                })
                .map_err(Into::into),
        );
        for name in [way.closed.name(), way.outward.name()] {
            note(runtime.remove(&network(name, &labels)).map_err(Into::into));
        }
        if !way.files.as_os_str().is_empty() {
            note(self.way.files.drop_dir(&way.files).map_err(Into::into));
        }
        first.map_or(Ok(()), Err)
    }

    /// Ends the way of a request: the proxy is ended, what it said is read as it wrote it (and is returned, whatever else comes of it), and
    /// the way is taken away. Nothing of the proxy's log is translated or recorded here: its owner keeps it.
    pub fn end_way(
        &self,
        runtime: &dyn ContainerRuntime,
        way: &Way,
    ) -> (String, Result<(), WayFailure>) {
        // A proxy that has ended already cannot be ended: its log is read all the same.
        let _ = runtime.kill(&way.proxy_box);
        let log = runtime.logs(&way.proxy_box).unwrap_or_default();
        (log, self.discard_way(runtime, way))
    }

    /// Whether the proxy's box is running now.
    pub fn proxy_alive(&self, runtime: &dyn ContainerRuntime, way: &Way) -> bool {
        runtime.is_running(&way.proxy_box).unwrap_or(false)
    }

    /// Makes the proxy's box again, where it was: its name, its address on the closed network, its files. The one that ended goes first.
    /// What the old one said is the caller's to read before this.
    ///
    /// # Errors
    /// When the box cannot be made, or does not say that it is ready.
    pub fn restart_proxy(
        &self,
        runtime: &dyn ContainerRuntime,
        way: &Way,
        spec: &WaySpec,
    ) -> Result<(), WayFailure> {
        let settings = &self.way.settings;
        let image = proxy_image(runtime, &*self.way.images, &*way.adapter)?;
        let machine = self.addresses.ipv4()?;
        let needs = ProxyNeeds {
            listen: way.proxy,
            port: way.port,
            deny_ranges: deny_ranges(&machine, &settings.own_public),
            sites: spec.sites.clone(),
            own: settings.own.clone(),
        };
        let plan = way
            .adapter
            .plan(&needs, container_ports::Control::default())?;
        runtime.remove(&Labelled {
            kind: Kind::Container,
            id: way.proxy_box.clone(),
            name: way.proxy_box.clone(),
            owner: way.owner.clone(),
        })?;
        runtime.start_service(&service_of(way, &image.id, spec, &plan, way.files.clone()))?;
        if !runtime.wait_logged(&way.proxy_box, &plan.ready, READY_WITHIN)? {
            let said = runtime.logs(&way.proxy_box).unwrap_or_default();
            let last = said.lines().last().unwrap_or("nothing").to_owned();
            return Err(AppError::WayDidNotStart {
                proxy: way.adapter.name().to_owned(),
                last,
            }
            .into());
        }
        Ok(())
    }

    /// The log of the proxy's box, as it wrote it.
    ///
    /// # Errors
    /// When the runtime cannot say.
    pub fn proxy_log(
        &self,
        runtime: &dyn ContainerRuntime,
        way: &Way,
    ) -> Result<String, WayFailure> {
        Ok(runtime.logs(&way.proxy_box)?)
    }

    /// Keeps what the proxy has told so far of its connections in the record of `run`: a connection seen open and later closed is kept
    /// once. How many connections the proxy has told of.
    pub fn keep_record(
        &self,
        runtime: &dyn ContainerRuntime,
        way: &Way,
        run: &str,
    ) -> Result<usize, WayFailure> {
        let log = runtime.logs(&way.proxy_box)?;
        let connections = way.told(&log);
        self.way.records.keep(run, &connections)?;
        Ok(connections.len())
    }

    /// What the proxy of a left-over box told of its connections, kept in the record of its owner before the box goes.
    pub(crate) fn keep_before_removal(
        &self,
        runtime: &dyn ContainerRuntime,
        thing: &Labelled,
    ) -> Result<(), String> {
        if !thing.name.ends_with("-proxy") {
            return Ok(());
        }
        // A box that is a proxy's and whose adapter is not known cannot have its log read for connections: it stays, and says why.
        let adapter = self
            .way
            .proxies
            .pick(self.way.settings.proxy.as_deref())
            .map_err(|e| e.to_string())?;
        let log = runtime.logs(&thing.id).map_err(|e| e.to_string())?;
        self.way
            .records
            .keep(&thing.owner, &adapter.connections(&log))
            .map_err(|e| e.to_string())
    }

    /// The machine's addresses, for the check's attempts through the way out.
    pub(crate) fn machine(&self) -> Result<Vec<Ipv4Addr>, RuntimeError> {
        MachineAddresses::ipv4(&*self.addresses)
    }
}

/// The proxy's box as it is made: on the closed network at its address and on the one that leads out, with its files read-only.
fn service_of(
    way: &Way,
    image: &str,
    spec: &WaySpec,
    plan: &container_ports::ProxyPlan,
    files: PathBuf,
) -> ServiceBox {
    ServiceBox {
        name: way.proxy_box.clone(),
        image: image.to_owned(),
        labels: vec![(LABEL_OWNER.to_owned(), way.owner.clone())],
        networks: vec![
            ServiceNetwork {
                name: way.closed.name().to_owned(),
                ip: Some(way.proxy),
            },
            ServiceNetwork {
                name: way.outward.name().to_owned(),
                ip: None,
            },
        ],
        read_only: vec![(files, plan.inside.clone())],
        command: plan.command.clone(),
        memory_mb: plan.limits.memory_mb,
        cpus: plan.limits.cpus,
        pids: plan.limits.pids,
        host_name: spec.host_name,
    }
}

fn network(name: &str, labels: &[(String, String)]) -> Labelled {
    Labelled {
        kind: Kind::Network,
        id: name.to_owned(),
        name: name.to_owned(),
        owner: labels
            .iter()
            .find(|(k, _)| k == LABEL_OWNER)
            .map(|(_, v)| v.clone())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
#[path = "way_out.test.rs"]
mod tests;
