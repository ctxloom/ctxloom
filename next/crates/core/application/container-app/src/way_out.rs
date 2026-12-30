//! The way out of a run (ISO-NET-001 to -006): a closed network with only the proxy and the agent's box on it, the proxy's own box that
//! has a second network that leads out, and what is made of the proxy's log. Made for one run, carrying its owner's label, and taken
//! away with it, boxes first.

use std::collections::BTreeMap;
use std::fmt;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::{Arg, Diagnostic};
use container_ports::{
    ConnectionRecords, ContainerRuntime, ImageBuild, ImageFacts, Kind, Labelled, MachineAddresses,
    NetworkMake, PlanFile, Proxies, ProxyAdapter, ProxyError, ProxyNeeds, Releases, RunFiles,
    RuntimeError, ServiceBox, ServiceNetwork, Sites, Weakening, LABEL_OWNER, LABEL_PROXY,
    LABEL_PROXY_SHA256, LABEL_VERSION,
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
    pub settings: WaySettings,
    /// What the proxy's image is tagged with before the proxy's name and version. A test that builds its own has another, and so never
    /// moves or removes the person's.
    pub image_prefix: String,
}

/// What a run's way out is asked to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaySpec {
    pub sites: Sites,
    /// The proxy's box is given the runtime's name for the machine: for the check, which then judges that name too.
    pub host_name: bool,
}

/// A run's way out, as it was made.
pub struct Way {
    pub owner: String,
    pub adapter: Arc<dyn ProxyAdapter>,
    /// The closed network, where the agent's box goes.
    pub closed: String,
    pub outward: String,
    pub range: Cidr,
    /// The range of the network that leads out.
    pub outward_range: Cidr,
    pub proxy_box: String,
    pub proxy: Ipv4Addr,
    pub port: u16,
    /// How a program in the agent's box names the proxy.
    pub url: String,
    files: PathBuf,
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

/// The proxy's image that this machine has, the newest of the adapter's.
pub fn proxy_image(
    runtime: &dyn ContainerRuntime,
    adapter: &dyn ProxyAdapter,
) -> Result<ImageFacts, WayFailure> {
    let mut images: Vec<ImageFacts> = runtime
        .images_labelled(LABEL_PROXY)?
        .into_iter()
        .filter(|image| image.labels.get(LABEL_PROXY).map(String::as_str) == Some(adapter.name()))
        .collect();
    images.sort_by(|a, b| a.created.cmp(&b.created));
    let image = images.pop().ok_or_else(|| ProxyError::ProgramMissing {
        proxy: adapter.name().to_owned(),
        command: "ctxloom-next container build --proxy".to_owned(),
    })?;
    // The image holds the program that ctxloom has the checksum of, or it is not started.
    let expected = adapter.release().program.sha256;
    let found = image
        .labels
        .get(LABEL_PROXY_SHA256)
        .cloned()
        .unwrap_or_default();
    if found != expected {
        return Err(ProxyError::ProgramDiffers {
            proxy: adapter.name().to_owned(),
            expected: expected.to_owned(),
            found,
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
        let done = crate::leftovers::clear(&*runtime, &*self.owners).map_err(crate::boxed)?;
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
        Ok(built)
    }

    /// Makes the way out of the run that `owner` makes: two ranges not in use, the closed network and the one that leads out, the proxy's
    /// files, written and read back to be what was meant, and the proxy's box, started and waited for. What was made is taken away again
    /// when any step fails. `weakened` is for the check's control run alone.
    pub fn open_way(
        &self,
        runtime: &dyn ContainerRuntime,
        owner: &str,
        spec: &WaySpec,
        weakened: Option<Weakening>,
    ) -> Result<Way, WayFailure> {
        let settings = &self.way.settings;
        let adapter = self.way.proxies.pick(settings.proxy.as_deref())?;
        let image = proxy_image(runtime, &*adapter)?;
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
        let (range, outward_range) = loop {
            let ranges = pick_subnets(&used, 2, seed(owner).wrapping_add(tries))
                .ok_or(RulesError::NoFreeRange)?;
            match self.make_networks(
                runtime,
                &labels,
                (&closed, &outward),
                (&ranges[0], &ranges[1]),
            ) {
                Ok(()) => break (ranges[0], ranges[1]),
                Err(_) if tries + 1 < RANGE_TRIES => {
                    // A range that the runtime refused is one that something has: not tried again.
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
        };
        let started = self.start_proxy(runtime, &mut way, &image, spec, &machine, weakened);
        if let Err(e) = started {
            // Nothing of a start that failed is left; what could not be removed is said by the next command that clears.
            let _ = self.close_way(runtime, &way);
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
    ) -> Result<(), WayFailure> {
        runtime.make_network(&NetworkMake {
            name: closed.to_owned(),
            labels: labels.to_vec(),
            subnet: Some(closed_range.to_string()),
            outward: false,
            walled: true,
        })?;
        let made = runtime.make_network(&NetworkMake {
            name: outward.to_owned(),
            labels: labels.to_vec(),
            subnet: Some(outward_range.to_string()),
            outward: true,
            walled: false,
        });
        if let Err(e) = made {
            let _ = runtime.remove(&network(closed, labels));
            return Err(e.into());
        }
        Ok(())
    }

    fn start_proxy(
        &self,
        runtime: &dyn ContainerRuntime,
        way: &mut Way,
        image: &ImageFacts,
        spec: &WaySpec,
        machine: &[Ipv4Addr],
        weakened: Option<Weakening>,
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
        runtime.start_service(&ServiceBox {
            name: way.proxy_box.clone(),
            image: image.id.clone(),
            labels: vec![(LABEL_OWNER.to_owned(), way.owner.clone())],
            networks: vec![
                ServiceNetwork {
                    name: way.closed.clone(),
                    ip: Some(way.proxy),
                },
                ServiceNetwork {
                    name: way.outward.clone(),
                    ip: None,
                },
            ],
            read_only: vec![(placed.dir, plan.inside.clone())],
            command: plan.command.clone(),
            memory_mb: plan.limits.memory_mb,
            cpus: plan.limits.cpus,
            pids: plan.limits.pids,
            host_name: spec.host_name,
        })?;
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

    /// Takes the way out away: the proxy's box, then the networks, then the proxy's files. All of it is tried, and the first thing that
    /// could not be done is the failure.
    pub fn close_way(&self, runtime: &dyn ContainerRuntime, way: &Way) -> Result<(), WayFailure> {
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
        for name in [&way.closed, &way.outward] {
            note(runtime.remove(&network(name, &labels)).map_err(Into::into));
        }
        if !way.files.as_os_str().is_empty() {
            note(self.way.files.drop_dir(&way.files).map_err(Into::into));
        }
        first.map_or(Ok(()), Err)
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
        let connections = way.adapter.connections(&log);
        self.way.records.keep(run, &connections)?;
        Ok(connections.len())
    }

    /// The machine's addresses, for the check's attempts through the way out.
    pub(crate) fn machine(&self) -> Result<Vec<Ipv4Addr>, RuntimeError> {
        MachineAddresses::ipv4(&*self.addresses)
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
