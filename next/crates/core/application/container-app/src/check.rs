//! `container check` (ISO-WALL-003).

use std::collections::BTreeSet;
use std::time::Duration;

use container_ports::{
    BoxNetwork, BoxRun, ClosedNetwork, ContainerRuntime, HoleNetwork, ImageFacts, Kind, Labelled,
    NetworkKind, NetworkMake, ProxyError, Runtime, RuntimeError, Weakening, LABEL_OWNER,
};
use container_rules::wall;
use container_rules::wall::Verdict;
use container_rules::way_out;
use container_rules::RulesError;
use container_rules::{choose, RuntimeFacts};

use crate::error::{boxed, AppError, Failure};
use crate::way_out::{proxy_image, Way, WayFailure, WaySpec, WeakenedWay};
use crate::{leftovers, Containers};

/// What came of one runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tried {
    /// The wall was tried.
    Verdict { verdict: Verdict, attempts: usize },
    /// The runtime is not one that containers are made by: the reason.
    Refused(RulesError),
    /// The runtime has no image of ctxloom's to make the box from.
    NoImage,
}

/// What came of the way out of one runtime, tried from a box of the agent's image on a closed network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WayTried {
    /// The names of the machine were asked of the proxy, with the wall and with the private ranges allowed (where they must succeed).
    Verdict {
        proxy: String,
        version: String,
        verdict: Verdict,
        names: usize,
    },
    /// The proxy cannot be used on this machine yet: unknown, or its program is not made into an image. Said, and no wall's fault.
    NotTried(ProxyError),
    /// The way out could not be made or tried: what failed.
    Failed(WayFailure),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeCheck {
    pub runtime: Runtime,
    pub tried: Tried,
    /// The way out of this runtime; none where the wall was not tried.
    pub way: Option<WayTried>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckReport {
    pub runtimes: Vec<RuntimeCheck>,
    pub cleared: usize,
    /// What another data directory made, left alone.
    pub left_alone: Vec<String>,
    /// What stayed because its record could not be kept first.
    pub kept_back: Vec<String>,
}

impl CheckReport {
    /// The runtimes that were not tried: not usable, or with no image to make the check's box from. A yes is not said of them.
    pub fn not_tried(&self) -> Vec<Runtime> {
        self.runtimes
            .iter()
            .filter(|checked| matches!(checked.tried, Tried::Refused(_) | Tried::NoImage))
            .map(|checked| checked.runtime)
            .collect()
    }

    /// Whether the check can say that containers may be used: every runtime that was tried holds, and one was.
    pub fn holds(&self) -> bool {
        // Three results, never two: holds, does not hold, not known. Only a full verdict of the wall and of the way out holds; a way that
        // was not tried, failed, or could not be judged is not known, and is no yes.
        let mut any = false;
        for checked in &self.runtimes {
            match &checked.tried {
                Tried::Verdict {
                    verdict: Verdict::Holds { .. },
                    ..
                } => {
                    any = true;
                    let way_holds = matches!(
                        checked.way,
                        Some(WayTried::Verdict {
                            verdict: Verdict::Holds { .. },
                            ..
                        })
                    );
                    if !way_holds {
                        return false;
                    }
                }
                Tried::Verdict { .. } => return false,
                Tried::Refused(_) | Tried::NoImage => {}
            }
        }
        any
    }
}

/// How long one attempt has before it is given up, in seconds.
const EACH_WITHIN_S: u32 = 2;
/// How long a box has, besides each attempt: the box has to start.
const BOX_START: Duration = Duration::from_secs(60);

impl Containers {
    /// Tries the wall of `asked`, or of each runtime that is installed when none is asked for.
    pub fn check(
        &self,
        asked: Option<Runtime>,
        beacons: &dyn container_ports::Beacons,
    ) -> Result<CheckReport, Failure> {
        let found = self.runtimes.installed();
        let wanted: Vec<RuntimeFacts> = match asked {
            None => found,
            Some(runtime) => {
                let facts = found.iter().find(|facts| facts.runtime == runtime);
                vec![*facts.ok_or_else(|| {
                    boxed(AppError::RuntimeNotInstalled {
                        runtime: runtime.name().to_owned(),
                    })
                })?]
            }
        };
        if wanted.is_empty() {
            return Err(boxed(choose(&[]).expect_err("no runtime is no choice")));
        }
        let claim = self.owners.claim().map_err(boxed)?;
        let mut report = CheckReport {
            runtimes: Vec::new(),
            cleared: 0,
            left_alone: Vec::new(),
            kept_back: Vec::new(),
        };
        for facts in wanted {
            let tried = match choose(&[facts]) {
                Err(refused) => Tried::Refused(refused),
                Ok(runtime) => {
                    let runtime = self.runtimes.open(runtime);
                    let done = leftovers::clear(&*runtime, &*self.owners, &mut |t| {
                        let _ = t;
                        Ok(())
                    })
                    .map_err(boxed)?;
                    report.cleared += done.removed;
                    report.left_alone.extend(done.left_alone);
                    report.kept_back.extend(done.kept_back);
                    self.try_wall(&*runtime, &claim.id, beacons)?
                }
            };
            let way = match (&tried, choose(&[facts])) {
                (Tried::Verdict { .. }, Ok(runtime)) => {
                    Some(self.try_way(&*self.runtimes.open(runtime), &claim.id, beacons))
                }
                _ => None,
            };
            report.runtimes.push(RuntimeCheck {
                runtime: facts.runtime,
                tried,
                way,
            });
        }
        Ok(report)
    }

    /// The wall of one runtime, tried from a box made from the newest image of ctxloom's.
    fn try_wall(
        &self,
        runtime: &dyn ContainerRuntime,
        owner: &str,
        beacons: &dyn container_ports::Beacons,
    ) -> Result<Tried, Failure> {
        let Some(image) = newest_image(runtime, &self.way.base_tag)? else {
            return Ok(Tried::NoImage);
        };
        let make = |name: String, kind: NetworkKind| NetworkMake {
            name,
            labels: vec![(LABEL_OWNER.to_owned(), owner.to_owned())],
            subnet: None,
            kind,
        };
        let (walled, open) = (
            make(format!("ctxloom-next-{owner}"), NetworkKind::Closed),
            make(
                format!("ctxloom-next-{owner}-open"),
                NetworkKind::ClosedWithHole,
            ),
        );
        // What is made is removed again, whatever came of the rest: a network that was made is on the list before the next is.
        let mut made: Vec<container_ports::NetworkFacts> = Vec::new();
        let tried = (|| {
            for network in [&walled, &open] {
                made.push(runtime.make_network(network).map_err(boxed)?);
            }
            self.attempts_in(runtime, &image, owner, &made, beacons)
        })();
        let mut removed = Ok(());
        for network in &made {
            let gone = runtime.remove(&Labelled {
                kind: Kind::Network,
                id: network.name.clone(),
                name: network.name.clone(),
                owner: owner.to_owned(),
            });
            removed = removed.and(gone.map_err(boxed));
        }
        let tried = tried?;
        removed?;
        Ok(tried)
    }

    /// The three runs: with the wall, without it on the default network (where the machine's addresses and its name are reached), and
    /// on a network that leads nowhere and keeps the runtime's own address (where that is reached). What the last two reached is what
    /// the first is judged by.
    fn attempts_in(
        &self,
        runtime: &dyn ContainerRuntime,
        image: &ImageFacts,
        owner: &str,
        networks: &[container_ports::NetworkFacts],
        beacons: &dyn container_ports::Beacons,
    ) -> Result<Tried, Failure> {
        // Boxes go only on what the runtime made and looked at as what was asked.
        let (Some(walled_net), Some(hole_net)) = (
            ClosedNetwork::of(&networks[0]),
            HoleNetwork::of(&networks[1]),
        ) else {
            return Err(boxed(RuntimeError::Unexpected {
                runtime: runtime.runtime().name().to_owned(),
                what: "the networks of the check were not made as the closed one and the one with the hole".to_owned(),
            }));
        };
        let beacon = beacons.start().map_err(boxed)?;
        let default = runtime.default_network().map_err(boxed)?;
        // The machine's addresses are read once the networks are there: a runtime's bridge is an address of the machine too.
        let machine = self.addresses.ipv4().map_err(boxed)?;
        let (walled, open) = (&networks[0], &networks[1]);
        let runtimes: Vec<_> = [walled.gateway, open.gateway, default.gateway]
            .into_iter()
            .flatten()
            .collect();
        let attempts = wall::attempts(&machine, &runtimes, walled.gateway, runtime.host_name());
        let within =
            BOX_START + Duration::from_secs(attempts.len() as u64 * u64::from(EACH_WITHIN_S) + 1);
        let run =
            |name: &str, network: BoxNetwork, own: Option<std::net::Ipv4Addr>, prefix: &str| {
                let ran = runtime
                    .run_box(&BoxRun {
                        name: format!("ctxloom-next-{owner}-{name}"),
                        image: image.id.clone(),
                        network,
                        host_name: true,
                        command: wall::command(
                            prefix,
                            &wall::with_own(&attempts, own),
                            beacon.port(),
                            EACH_WITHIN_S,
                        ),
                        labels: vec![(LABEL_OWNER.to_owned(), owner.to_owned())],
                        wait: within,
                    })
                    .map_err(boxed)?;
                // A box that did not end its attempts says no "done": its silence is no refusal.
                if ran.exit != Some(0) || !ran.stdout.lines().any(|l| l == "done") {
                    return Err(boxed(AppError::WallBoxDidNotFinish {
                        which: name.to_owned(),
                    }));
                }
                Ok(())
            };
        // What the service heard is the proof of what got through: nothing that a box says is.
        run("wall", BoxNetwork::Closed(walled_net), walled.gateway, "w")?;
        run("open", BoxNetwork::Default, default.gateway, "o")?;
        run("hole", BoxNetwork::Hole(hole_net), open.gateway, "g")?;
        let heard = beacon.heard();
        let with_wall = indices(&heard, "w");
        let without_wall: BTreeSet<usize> = indices(&heard, "o")
            .union(&indices(&heard, "g"))
            .copied()
            .collect();
        Ok(Tried::Verdict {
            verdict: wall::judge(&attempts, &with_wall, &without_wall),
            attempts: attempts.len(),
        })
    }
}

impl Containers {
    /// The way out of one runtime: every name of the machine asked of the proxy from a box on the closed network, with the wall (where the
    /// service must hear none) and with the private ranges allowed (where it must hear them), judged as the wall is.
    fn try_way(
        &self,
        runtime: &dyn ContainerRuntime,
        owner: &str,
        beacons: &dyn container_ports::Beacons,
    ) -> WayTried {
        let adapter = match self.way.proxies.pick(self.way.settings.proxy.as_deref()) {
            Ok(adapter) => adapter,
            Err(e) => return WayTried::NotTried(e),
        };
        match proxy_image(runtime, &*self.way.images, &*adapter) {
            Ok(_) => {}
            Err(WayFailure::Proxy(e)) => return WayTried::NotTried(e),
            Err(e) => return WayTried::Failed(e),
        }
        let tried = self.try_names(runtime, owner, beacons);
        match tried {
            Ok((verdict, names)) => WayTried::Verdict {
                proxy: adapter.name().to_owned(),
                version: adapter.version().to_owned(),
                verdict,
                names,
            },
            Err(e) => WayTried::Failed(e),
        }
    }

    fn try_names(
        &self,
        runtime: &dyn ContainerRuntime,
        owner: &str,
        beacons: &dyn container_ports::Beacons,
    ) -> Result<(Verdict, usize), WayFailure> {
        let agent = newest_image(runtime, &self.way.base_tag)
            .map_err(|_| AppError::NoImage {
                runtime: runtime.runtime().name().to_owned(),
            })?
            .ok_or_else(|| AppError::NoImage {
                runtime: runtime.runtime().name().to_owned(),
            })?;
        let adapter = self.way.proxies.pick(self.way.settings.proxy.as_deref())?;
        let beacon = beacons.start()?;
        let machine = self.machine()?;
        let attempts =
            way_out::proxied_attempts(&way_out::machine_names(&machine, runtime.host_name(), None));
        let spec = WaySpec {
            probe_image: agent.id.clone(),
            sites: container_ports::Sites::Open,
            host_name: true,
        };
        let within = BOX_START
            + Duration::from_secs((attempts.len() as u64 / 20 + 2) * 12 + u64::from(EACH_WITHIN_S));
        let mut heard_by = Vec::new();
        let mut refused_by_proxy: BTreeSet<String> = BTreeSet::new();
        let mut proxy_name = String::new();
        for (weakened, prefix) in [(None, "p"), (Some(Weakening::PrivateRangesAllowed), "c")] {
            let opened = match weakened {
                None => Opened::Whole(self.open_way(runtime, owner, &spec)?),
                Some(part) => Opened::Weakened(self.open_weakened(runtime, owner, &spec, part)?),
            };
            let (closed_net, proxy_ip, port, proxy_box) = match &opened {
                Opened::Whole(way) => (
                    way.closed().clone(),
                    way.proxy,
                    way.port,
                    way.proxy_box.clone(),
                ),
                Opened::Weakened(way) => (
                    way.closed().clone(),
                    way.proxy(),
                    way.port(),
                    way.proxy_box().to_owned(),
                ),
            };
            let ran = runtime.run_box(&BoxRun {
                name: format!("ctxloom-next-{owner}-via-{prefix}"),
                image: agent.id.clone(),
                network: BoxNetwork::Closed(closed_net),
                host_name: false,
                command: way_out::proxied_command(prefix, &attempts, proxy_ip, port, beacon.port()),
                labels: vec![(LABEL_OWNER.to_owned(), owner.to_owned())],
                wait: within,
            });
            // The way goes whatever came of the box; a failure to take it away is said after.
            // What the proxy itself says it refused is read before it goes: silence is not a refusal.
            let record = match &opened {
                Opened::Whole(way) => Some((way, runtime.logs(&proxy_box))),
                Opened::Weakened(_) => None,
            };
            let closed = match &opened {
                Opened::Whole(way) => self.discard_way(runtime, way),
                Opened::Weakened(way) => self.discard_weakened(runtime, way),
            };
            let ran = ran?;
            closed?;
            let proxy = adapter.name().to_owned();
            proxy_name.clone_from(&proxy);
            if ran.exit != Some(0) || !ran.stdout.lines().any(|l| l == "done") {
                return Err(AppError::WayBoxDidNotFinish { proxy }.into());
            }
            if let Some((way, record)) = record {
                let told = way.told(&record?);
                if told.is_empty() {
                    return Err(AppError::WayNoRecord { proxy }.into());
                }
                refused_by_proxy = told
                    .iter()
                    .filter(|c| c.outcome == container_ports::Outcome::Refused)
                    .map(|c| name_of(&c.server_address))
                    .collect();
            }
            heard_by.push(indices(&beacon.heard(), prefix));
        }
        let (with_wall, without_wall) = (&heard_by[0], &heard_by[1]);
        let verdict = wall::judge(&attempts, with_wall, without_wall);
        if matches!(verdict, Verdict::Holds { .. }) {
            // Counted as refused: reached by the control, not by the wall, and the proxy says that it refused it.
            let unsaid: Vec<String> = attempts
                .iter()
                .enumerate()
                .filter(|(i, _)| without_wall.contains(i) && !with_wall.contains(i))
                .map(|(_, a)| a.target.said())
                .filter(|name| !refused_by_proxy.contains(&name_of(name)))
                .collect();
            if !unsaid.is_empty() {
                return Err(AppError::WayUnrecorded {
                    proxy: proxy_name,
                    names: unsaid.join(", "),
                }
                .into());
            }
        }
        Ok((verdict, attempts.len()))
    }
}

/// A way of the check's runs: the whole wall, which is a [`Way`] as a run's is, or the control's, which is not and cannot be made one.
enum Opened {
    Whole(Way),
    Weakened(WeakenedWay),
}

/// A name of the machine as the proxy's record and the attempts both say it: without brackets, in lower case.
fn name_of(name: &str) -> String {
    name.trim_matches(['[', ']']).to_ascii_lowercase()
}

/// The image that the check's boxes are made from: ctxloom's own base, which ctxloom built from its own text, and none of a project's.
/// A box of the check, next to a proxy that lets the private ranges through or on a network that leads out, must not be a program that
/// a project's Dockerfile chose.
fn newest_image(
    runtime: &dyn ContainerRuntime,
    base_tag: &str,
) -> Result<Option<ImageFacts>, Failure> {
    runtime.image(base_tag).map_err(boxed)
}

/// The numbers of the attempts whose words, `prefix` and a number, were heard.
fn indices(heard: &BTreeSet<String>, prefix: &str) -> BTreeSet<usize> {
    heard
        .iter()
        .filter_map(|word| word.strip_prefix(prefix)?.parse().ok())
        .collect()
}

#[cfg(test)]
#[path = "check.test.rs"]
mod tests;
