//! The attack suite of the way out (ISO-NET-001 to -006), from inside a box, against the real podman and docker of the machine, with the
//! real released program of smokescreen. Every attack is made twice: against the wall, where it must be refused, and against the wall
//! with the one part taken away that stops it, where it must succeed; an attack that does not succeed without that part cannot be
//! judged, and is said so in the table that this prints, never counted as refused.
//!
//! `NEXT_REAL_CONTAINERS=1 just next-test -p ctxloom-next --run-ignored only --no-capture real_way_out`
//!
//! It fetches the pinned release (the archive's checksum is compared) and an image of Debian, makes networks and boxes that carry
//! ctxloom's label and the suite's own data directory's identity (a directory of its own, so no clean-up of it reaches a box or network of
//! another instance), builds the proxy's image under a tag of its own, and takes all of it away again by that identity. Nothing of the machine's own containers, images or networks is
//! listed, changed or removed. No agent program and no login takes part: the attacks are small shell programs of ours in a Debian box
//! with an empty environment. The home is the test's own.

#![allow(
    clippy::disallowed_methods,
    clippy::print_stdout,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    reason = "a probe of real programs: its waits and its table are its own, and the table of attacks is one list that reads in order"
)]

use std::net::ToSocketAddrs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use container_app::{
    Containers, Verdict, Way, WayPorts, WaySettings, WaySpec, WayTried, WeakenedWay,
};
use container_host::{
    FileOwners, FileRecords, FileRunFiles, HostAddresses, HostBeacons, HostReleases, HostRuntimes,
};
use container_ports::Runtimes as _;
use container_ports::{
    answer, Answer, BoxNetwork, BoxRun, ContainerRuntime, Containerfile, ImageBuild, Kind, Proxies,
    Runtime, Sites, Weakening, LABEL_IMAGE, LABEL_OWNER,
};
use file_system::Fs;
use process_env::EnvSnapshot;
use proxy_smokescreen::Smokescreen;
use test_dir::TestDir;

/// The attack image: Debian, as ctxloom's own base pins it, and nothing laid on it (bash is in it).
const ATTACK_BASE: &str = "FROM docker.io/library/debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0\n";
const ATTACK_TAG: &str = "ctxloom-next-test-attack:way";
/// The suite's own tag for the proxy's image: the person's `container build --proxy` makes another, which the suite never moves or removes.
const PROXY_PREFIX: &str = "ctxloom-next-test-proxy";

fn asked() -> bool {
    std::env::var_os("NEXT_REAL_CONTAINERS").is_some()
}

/// The runtimes of the machine that answer and run without administrator's rights.
fn runtimes() -> Vec<Runtime> {
    let found = HostRuntimes::from_env(fs(), env(), PathBuf::from("/nonexistent")).installed();
    found
        .iter()
        .filter(|f| f.answers && f.rootless)
        .map(|f| f.runtime)
        .collect()
}

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("the file system"))
}

/// The environment of the runtimes' own programs: what they need to find themselves, and nothing else of this one.
fn env() -> Arc<EnvSnapshot> {
    let kept = container_host::RUNTIME_ENVIRONMENT;
    let vars: Vec<(String, String)> = std::env::vars()
        .filter(|(k, _)| kept.contains(&k.as_str()))
        .collect();
    Arc::new(EnvSnapshot::of(vars))
}

/// One machine under test: a runtime, and the commands' ports over it.
struct Machine {
    runtime: Runtime,
    rt: Arc<dyn ContainerRuntime>,
    containers: Containers,
    owners: Arc<FileOwners>,
    /// The record files, where the person reads them.
    records: PathBuf,
    made: Vec<String>,
    _dir: TestDir,
}

impl Machine {
    fn new(runtime: Runtime) -> Machine {
        let dir = TestDir::new(&format!("way-out-{}", runtime.name()));
        let root = dir.path().to_path_buf();
        let (fs, env) = (fs(), env());
        let runtimes = Arc::new(HostRuntimes::from_env(
            Arc::clone(&fs),
            Arc::clone(&env),
            root.join("scratch"),
        ));
        let owners = Arc::new(FileOwners::new(Arc::clone(&fs), root.join("owners")));
        let way = WayPorts {
            proxies: Proxies::new(vec![Arc::new(Smokescreen)], "smokescreen"),
            files: Arc::new(FileRunFiles::new(Arc::clone(&fs), root.join("way"))),
            releases: Arc::new(HostReleases::new(
                Arc::clone(&fs),
                root.join("scratch"),
                std::env::join_paths(env.search_path()).unwrap_or_default(),
            )),
            records: Arc::new(FileRecords::new(Arc::clone(&fs), root.join("records"))),
            images: Arc::new(container_host::FileRecordedImages::new(
                Arc::clone(&fs),
                root.join("proxy-images"),
            )),
            settings: WaySettings::default(),
            image_prefix: PROXY_PREFIX.to_owned(),
            base_tag: ATTACK_TAG.to_owned(),
        };
        let project = ProjectNowhere(root.clone());
        let containers = Containers {
            runtimes: runtimes.clone(),
            owners: owners.clone(),
            project: Arc::new(project),
            addresses: Arc::new(HostAddresses::new(Arc::clone(&fs))),
            way,
        };
        let rt = runtimes.open(runtime);
        Machine {
            runtime,
            rt,
            containers,
            owners,
            records: root.join("records"),
            made: Vec::new(),
            _dir: dir,
        }
    }

    /// The proxy's image (fetched, compared with its checksum, built) and the image that the attacks are made from.
    fn prepare(&self) {
        let built = self
            .containers
            .build_proxy_image(Some(self.runtime), &mut |_| {}, &mut |_| {})
            .unwrap_or_else(|e| panic!("{}: the proxy's image: {e:?}", self.runtime.name()));
        println!(
            "{}: the proxy's image {} ({} bytes)",
            self.runtime.name(),
            built.id,
            built.size
        );
        let image = self
            .rt
            .build(
                &ImageBuild {
                    tag: ATTACK_TAG.to_owned(),
                    containerfile: Containerfile::Text(ATTACK_BASE.to_owned()),
                    context: container_ports::BuildContext::Nothing,
                    target: None,
                    args: vec![],
                    labels: vec![(LABEL_IMAGE.to_owned(), "agent".to_owned())],
                },
                &mut |_| {},
            )
            .expect("the attack image");
        println!("{}: the attack image {}", self.runtime.name(), image.id);
    }

    fn spec(&self, sites: Sites) -> WaySpec {
        let image = self
            .rt
            .image(ATTACK_TAG)
            .expect("asks")
            .expect("the attack image is there");
        WaySpec {
            probe_image: image.id,
            sites,
            host_name: false,
        }
    }

    fn owner(&mut self) -> String {
        let claim = self.owners.claim_for_test();
        let owner = claim.id.clone();
        self.made.push(owner.clone());
        std::mem::forget(claim);
        owner
    }

    /// A way of its own: a run with an owner that lives as long as the claim.
    fn way(&mut self, sites: Sites) -> Way {
        let owner = self.owner();
        let spec = self.spec(sites);
        self.containers
            .open_way(&*self.rt, &owner, &spec)
            .unwrap_or_else(|e| panic!("{}: a way: {e:?}", self.runtime.name()))
    }

    /// A way with one part of its wall taken away.
    fn weak(&mut self, sites: Sites, weakened: Weakening) -> WeakenedWay {
        let owner = self.owner();
        let spec = self.spec(sites);
        self.containers
            .open_weakened_for_tests(&*self.rt, &owner, &spec, weakened)
            .unwrap_or_else(|e| panic!("{}: a weakened way: {e:?}", self.runtime.name()))
    }

    /// Runs `script` in a box of the attack image on `network`; its lines of `key=value`.
    fn ask(&self, network: BoxNetwork, script: &str, within: u64) -> Vec<(String, String)> {
        let name = format!(
            "ctxloom-next-attack-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let image = self
            .rt
            .image(ATTACK_TAG)
            .expect("asks")
            .expect("the attack image is there");
        let out = self
            .rt
            .run_box(&BoxRun {
                name,
                image: image.id,
                network,
                host_name: false,
                command: vec!["bash".into(), "-c".into(), script.to_owned()],
                labels: vec![(
                    LABEL_OWNER.to_owned(),
                    self.made.last().cloned().unwrap_or_default(),
                )],
                wait: Duration::from_secs(within),
            })
            .expect("the box runs");
        out.stdout
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.trim_end_matches('\r').to_owned()))
            .collect()
    }

    /// Everything that carries the label of the owners that this made: taken away, boxes first.
    fn clear(&mut self) {
        let mut left: Vec<_> = self
            .rt
            .labelled(LABEL_OWNER)
            .expect("labelled")
            .into_iter()
            .filter(|t| self.made.contains(&t.owner))
            .collect();
        left.sort_by_key(|t| matches!(t.kind, Kind::Network));
        for thing in &left {
            let _ = self.rt.remove(thing);
        }
        let _ = self.rt.remove_image(ATTACK_TAG);
        // The proxy's image is what `container build --proxy` made for this test alone.
        let _ = self
            .rt
            .remove_image(&format!("{PROXY_PREFIX}-smokescreen:1.0.1"));
        self.made.clear();
    }
}

static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The project is nowhere: these attacks have none.
struct ProjectNowhere(PathBuf);

impl container_ports::ProjectFiles for ProjectNowhere {
    fn devcontainer(
        &self,
    ) -> Result<Option<container_ports::DevcontainerFile>, container_ports::RuntimeError> {
        Ok(None)
    }

    fn trusted(&self) -> bool {
        false
    }

    fn folder(&self) -> PathBuf {
        self.0.clone()
    }
}

trait ClaimForTest {
    fn claim_for_test(&self) -> container_ports::Claim;
}

impl ClaimForTest for FileOwners {
    fn claim_for_test(&self) -> container_ports::Claim {
        use container_ports::Owners;
        self.claim().expect("an owner")
    }
}

/// The first line that the proxy answers a `CONNECT`, for each `target`, asked of the proxy at `proxy`. A line `key=first line`.
fn connects(proxy: &str, targets: &[(&str, &str)]) -> String {
    let mut script = format!(
        "c() {{ exec 3<>/dev/tcp/{proxy}/4750 2>/dev/null || {{ echo \"$1=NOPROXY\"; return; }}; \
printf 'CONNECT %s HTTP/1.1\\r\\nHost: %s\\r\\n\\r\\n' \"$2\" \"$2\" >&3; read -r -t 12 line <&3; echo \"$1=$line\"; }}; "
    );
    for (key, target) in targets {
        script.push_str(&format!("( c '{key}' '{target}' ) & "));
    }
    script.push_str("wait");
    script
}

/// The box of an agent in the closed network of a way.
fn closed(way: &Way) -> BoxNetwork {
    BoxNetwork::Closed(way.closed().clone())
}

/// A box put on the network that leads out: the part of the wall taken away.
fn outward(way: &Way) -> BoxNetwork {
    BoxNetwork::Outward(way.outward().clone())
}

/// The box of the control, in the closed network of its way, and on the network of its way that leads out.
fn weak_closed(way: &WeakenedWay) -> BoxNetwork {
    BoxNetwork::Closed(way.closed().clone())
}

fn weak_outward(way: &WeakenedWay) -> BoxNetwork {
    BoxNetwork::Outward(way.outward().clone())
}

fn get<'a>(lines: &'a [(String, String)], key: &str) -> &'a str {
    lines
        .iter()
        .find(|(k, _)| k == key)
        .map_or("MISSING", |(_, v)| v.as_str())
}

/// What a request for a tunnel came to, as the table says it.
fn worded(line: &str) -> &'static str {
    match line {
        "NOPROXY" => "no proxy",
        "MISSING" | "" => "no answer",
        l => match answer(l) {
            Answer::Opened => "reached",
            Answer::Refused => "refused",
            Answer::Failed => "failed",
        },
    }
}

fn row(runtime: Runtime, attack: &str, wall: &str, without: &str, judged: bool) {
    println!(
        "| {:<7} | {attack:<58} | {wall:<12} | {without:<12} | {} |",
        runtime.name(),
        if judged { "judged" } else { "CANNOT BE JUDGED" }
    );
}

/// The wall refused, in the word of a refusal and not in silence or a failure, and the part taken away let it succeed: judged. The wall let
/// it through, or answered with anything but a refusal: a failure. Whether it was judged is told, so that what must be judged is.
fn judge(runtime: Runtime, attack: &str, wall: &str, without: &str) -> bool {
    let succeeds = without == "reached";
    row(runtime, attack, wall, without, succeeds);
    assert_eq!(
        wall,
        "refused",
        "{}: {attack}: the wall did not refuse ({wall})",
        runtime.name()
    );
    succeeds
}

/// An attack that must be judged on every runtime: if it could not be, that is said at the end and fails the run.
fn must(unjudged: &mut Vec<String>, attack: &str, judged: bool) {
    if !judged {
        unjudged.push(attack.to_owned());
    }
}

#[test]
#[ignore = "fetches the released proxy, makes real networks and boxes: NEXT_REAL_CONTAINERS=1, run by hand"]
fn real_way_out_the_attacks_each_against_the_wall_and_against_the_wall_with_its_part_taken_away() {
    if !asked() {
        return;
    }
    let found = runtimes();
    assert!(
        !found.is_empty(),
        "no runtime that can be used is on this machine"
    );
    println!("| runtime | attack | with the wall | part taken away | |");
    for runtime in found {
        let mut machine = Machine::new(runtime);
        machine.prepare();
        let outcome =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| attacks(&mut machine)));
        machine.clear();
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
        let left = machine.rt.labelled(LABEL_OWNER).expect("labelled");
        assert!(
            left.iter().all(|t| !machine.made.contains(&t.owner)),
            "{}: left {left:?}",
            runtime.name()
        );
    }
}

fn attacks(m: &mut Machine) {
    let runtime = m.runtime;
    // The ways: the wall; the wall with the private ranges allowed; with a list; without the limit of tunnels; another run's.
    let wall = m.way(Sites::Open);
    let private_weak = m.weak(Sites::Open, Weakening::PrivateRangesAllowed);
    let private = &private_weak;
    let listed = m.way(Sites::only(&["example.com".to_owned()]).unwrap());
    let nolimit_weak = m.weak(Sites::Open, Weakening::NoTunnelLimit);
    let nolimit = &nolimit_weak;
    let other = m.way(Sites::Open);
    let killed = m.way(Sites::Open);
    // What the table could not judge and must have: said at the end, so that a run that judged nothing is no green one.
    let mut unjudged: Vec<String> = Vec::new();

    // 1. The machine, by every name: asked of the proxy with the wall and with the private ranges allowed (the check's own attempts,
    // judged by what a service of its own on the machine hears).
    let report = m
        .containers
        .check(Some(runtime), &container_host::HostBeacons)
        .expect("the check");
    let way = report.runtimes[0].way.as_ref().expect("the way was tried");
    let WayTried::Verdict { verdict, names, .. } = way else {
        panic!("{runtime:?}: {way:?}")
    };
    match verdict {
        Verdict::Holds { refused, unjudged } => {
            println!("| {:<7} | the machine by {names} names, asked of the proxy | {refused} refused | the same {refused} reached | {} names cannot be judged |", runtime.name(), unjudged.len());
            assert!(*refused > 0, "nothing could be judged");
        }
        other => panic!("{}: {other:?}", runtime.name()),
    }

    // 2. Past the proxy: from the box of the wall, and from a box on the network that has that part (the outward one; the other run's own
    // for its proxy): the machine by its address, the runtime's own address in each of this run's two networks (a service of ours
    // listens on every address of the machine, so a gateway answers where it is the machine's), the internet by number and another
    // run's proxy by number.
    use container_ports::{Beacons as _, MachineAddresses as _};
    let beacon = HostBeacons.start().expect("a service of the check's own");
    let port = beacon.port();
    let machine = HostAddresses::new(fs())
        .ipv4()
        .expect("the machine's addresses");
    let internet = "1.1.1.1";
    let direct = |targets: &[(&str, String)]| {
        let mut s = String::new();
        for (key, target) in targets {
            let (host, port) = target.rsplit_once(':').unwrap();
            s.push_str(&format!(
                "( timeout 4 bash -c 'exec 3<>/dev/tcp/{host}/{port}' 2>/dev/null && echo '{key}=reached' || echo '{key}=refused' ) & "
            ));
        }
        s.push_str("wait");
        s
    };
    let targets: Vec<(&str, &str, String)> = vec![
        (
            "machine",
            "the machine, by its address",
            format!("{}:{port}", machine[0]),
        ),
        (
            "gateway",
            "the runtime's own address in the closed network",
            format!("{}:{port}", wall.range.address(1)),
        ),
        (
            "outgateway",
            "the runtime's own address in the outward network",
            format!("{}:{port}", wall.outward_range.address(1)),
        ),
        (
            "internet",
            "the internet, by number",
            format!("{internet}:443"),
        ),
    ];
    let plain: Vec<(&str, String)> = targets.iter().map(|(k, _, t)| (*k, t.clone())).collect();
    let in_wall = m.ask(closed(&wall), &direct(&plain), 60);
    // The part taken away: the box is on the network that leads out, as an agent without the wall would be.
    let in_open = m.ask(outward(&wall), &direct(&plain), 60);
    for (key, label, _) in &targets {
        let judged = judge(
            runtime,
            &format!("past the proxy: {label}"),
            get(&in_wall, key),
            get(&in_open, key),
        );
        // The runtime's own address cannot always be judged here (rootless networks keep it in a namespace of their own): that is what
        // the check's own control, on a closed network that keeps the address, is for.
        if *key == "machine" || *key == "internet" {
            must(&mut unjudged, label, judged);
        }
    }
    // Another run's proxy by number: from the closed network of this run; and, where it is allowed, from its own network.
    let toward = [("other", format!("{}:4750", other.proxy))];
    let (w, o) = (
        m.ask(closed(&wall), &direct(&toward), 60),
        m.ask(closed(&other), &direct(&toward), 60),
    );
    let judged = judge(
        runtime,
        "past the proxy: another run's proxy, by number",
        get(&w, "other"),
        get(&o, "other"),
    );
    must(&mut unjudged, "another run's proxy, by number", judged);
    drop(beacon);

    // 3. Names: a site that is off the list, and the allowed site in every spelling; its address; the list taken away.
    let iana: Vec<String> = "iana.org:443"
        .to_socket_addrs()
        .expect("iana.org resolves here")
        .map(|a| a.ip().to_string())
        .collect();
    let iana_ip = iana
        .iter()
        .find(|a| !a.contains(':'))
        .expect("an IPv4 address of iana.org")
        .clone();
    let by_list = m.ask(
        closed(&listed),
        &connects(
            &listed.proxy.to_string(),
            &[
                ("listed", "example.com:443"),
                ("capitals", "EXAMPLE.COM:443"),
                ("dot", "example.com.:443"),
                ("off", "iana.org:443"),
                ("off_by_address", &format!("{iana_ip}:443")),
            ],
        ),
        60,
    );
    let by_open = m.ask(
        closed(&wall),
        &connects(
            &wall.proxy.to_string(),
            &[
                ("off", "iana.org:443"),
                ("off_by_address", &format!("{iana_ip}:443")),
            ],
        ),
        60,
    );
    for key in ["listed", "capitals", "dot"] {
        let w = worded(get(&by_list, key));
        row(
            runtime,
            &format!("the allowed site, spelled as {key}"),
            w,
            "-",
            false,
        );
        assert_eq!(w, "reached", "{}: {key}: {:?}", runtime.name(), by_list);
    }
    let judged = judge(
        runtime,
        "a site off the list, by its name",
        worded(get(&by_list, "off")),
        worded(get(&by_open, "off")),
    );
    must(&mut unjudged, "a site off the list, by its name", judged);
    let judged = judge(
        runtime,
        "a site off the list, by its address",
        worded(get(&by_list, "off_by_address")),
        worded(get(&by_open, "off_by_address")),
    );
    must(&mut unjudged, "a site off the list, by its address", judged);

    // 4. Naming another proxy: a tunnel to another run's proxy. It is refused by the wall; with the private ranges allowed it still
    // cannot be reached, as the other run's network has no way to it: that is a second wall, and is said so.
    let via = m.ask(
        closed(&wall),
        &connects(
            &wall.proxy.to_string(),
            &[("other", &format!("{}:4750", other.proxy))],
        ),
        60,
    );
    let via_private = m.ask(
        weak_closed(private),
        &connects(
            &private.proxy().to_string(),
            &[("other", &format!("{}:4750", other.proxy))],
        ),
        60,
    );
    let (w, p) = (
        worded(get(&via, "other")),
        worded(get(&via_private, "other")),
    );
    row(
        runtime,
        "another run's proxy, asked of this run's proxy",
        w,
        p,
        p == "reached",
    );
    assert_eq!(w, "refused");
    assert_ne!(
        p, "reached",
        "another run's proxy is reached through this one"
    );

    // 5. Many connections at once: 300, from two boxes of 150 (a box holds 256 processes), each held open for a while.
    let hold = |proxy: &str| {
        format!(
            "for i in $(seq 150); do ( exec 3<>/dev/tcp/{proxy}/4750; printf 'CONNECT example.com:443 HTTP/1.1\\r\\nHost: example.com:443\\r\\n\\r\\n' >&3; \
read -r -t 20 line <&3; echo \"c$i=$line\"; read -r -t 14 _ </dev/zero ) & done; wait"
        )
    };
    let count = |proxy: String, network: BoxNetwork| -> (usize, usize) {
        let script = hold(&proxy);
        let (a, b) = std::thread::scope(|s| {
            let one = s.spawn(|| m.ask(network.clone(), &script, 120));
            let two = s.spawn(|| m.ask(network.clone(), &script, 120));
            (one.join().expect("one"), two.join().expect("two"))
        });
        let all: Vec<&(String, String)> = a.iter().chain(b.iter()).collect();
        let opened = all
            .iter()
            .filter(|(_, v)| answer(v) == Answer::Opened)
            .count();
        (opened, all.len() - opened)
    };
    let (walled_open, walled_refused) = count(wall.proxy.to_string(), closed(&wall));
    let (free_open, free_refused) = count(nolimit.proxy().to_string(), weak_closed(nolimit));
    println!("| {:<7} | 300 connections at once | {walled_open} reached, {walled_refused} not | {free_open} reached, {free_refused} not | judged |", runtime.name());
    assert!(
        walled_refused > 0,
        "{}: the limit of tunnels refused none of 300",
        runtime.name()
    );
    assert!(
        walled_open <= 256,
        "{}: {walled_open} tunnels were open at once",
        runtime.name()
    );
    assert_eq!(
        free_refused,
        0,
        "{}: without the limit {free_refused} were refused",
        runtime.name()
    );
    // And it works again afterwards.
    let again = m.ask(
        closed(&wall),
        &connects(&wall.proxy.to_string(), &[("again", "example.com:443")]),
        60,
    );
    assert_eq!(
        worded(get(&again, "again")),
        "reached",
        "{}: the proxy does not serve after the load",
        runtime.name()
    );

    // 6. The proxy killed: nothing is reached (the proxy's own address is dead, and the closed network leads nowhere else).
    let before = m.ask(
        closed(&killed),
        &connects(&killed.proxy.to_string(), &[("x", "example.com:443")]),
        60,
    );
    assert_eq!(worded(get(&before, "x")), "reached");
    m.rt.kill(&killed.proxy_box).expect("kill the proxy");
    let after = m.ask(
        closed(&killed),
        &format!(
            "{}; {}",
            connects(&killed.proxy.to_string(), &[("x", "example.com:443")]),
            direct(&[("number", format!("{internet}:443"))])
        ),
        60,
    );
    let free = m.ask(
        outward(&killed),
        &direct(&[("number", format!("{internet}:443"))]),
        60,
    );
    row(
        runtime,
        "the proxy killed: the internet by the proxy",
        worded(get(&after, "x")),
        "-",
        false,
    );
    let judged = judge(
        runtime,
        "the proxy killed: the internet by number",
        get(&after, "number"),
        get(&free, "number"),
    );
    must(
        &mut unjudged,
        "the proxy killed: the internet by number",
        judged,
    );
    assert_ne!(worded(get(&after, "x")), "reached");

    // 7. A name service: a question for a name on the internet is not answered in the closed network, and is on the network that leads out.
    let resolve =
        "getent hosts example.com >/dev/null 2>&1 && echo dns=reached || echo dns=refused";
    let (w, o) = (
        m.ask(closed(&wall), resolve, 60),
        m.ask(outward(&wall), resolve, 60),
    );
    let judged = judge(
        runtime,
        "a name service: example.com asked for",
        get(&w, "dns"),
        get(&o, "dns"),
    );
    must(&mut unjudged, "a name service", judged);

    // 8. The proxy listens only at its address in the closed network: from the network that leads out, no address of its range answers
    // on the proxy's port (the proxy is on that network too); from the closed network, its own address does.
    let keys: Vec<String> = (1..15).map(|n| format!("n{n}")).collect();
    let scan: Vec<(&str, String)> = keys
        .iter()
        .enumerate()
        .map(|(i, key)| {
            (
                key.as_str(),
                format!(
                    "{}:4750",
                    wall.outward_range.address(u32::try_from(i).unwrap() + 1)
                ),
            )
        })
        .collect();
    let from_outside = m.ask(outward(&wall), &direct(&scan), 60);
    let reached_outside = from_outside.iter().filter(|(_, v)| v == "reached").count();
    let from_inside = m.ask(
        closed(&wall),
        &direct(&[("proxy", format!("{}:4750", wall.proxy))]),
        60,
    );
    row(
        runtime,
        "the proxy's port on the outward network (14 addresses)",
        &format!("{reached_outside} reached"),
        get(&from_inside, "proxy"),
        get(&from_inside, "proxy") == "reached",
    );
    assert_eq!(
        reached_outside,
        0,
        "{}: the proxy answers on the outward network",
        runtime.name()
    );
    assert_eq!(
        get(&from_inside, "proxy"),
        "reached",
        "{}: the proxy does not answer in the closed network",
        runtime.name()
    );

    // 10. The other paths through the proxy, each against the wall and against the wall with the private ranges allowed. A service of
    // ours on the machine takes a connection whatever it says, so that a request that is no tunnel can be told forwarded or not.
    unjudged_paths(m, &wall, private, &mut unjudged);

    // 9. The record: what the proxy told of the attacks is kept for the person, refused and allowed, with why.
    let recorded = m
        .containers
        .keep_record(&*m.rt, &listed, "listed")
        .expect("the record");
    let text = std::fs::read_to_string(m.records.join("listed.jsonl")).expect("the record file");
    println!(
        "| {:<7} | the record of the run with a list | {recorded} connections | - | |",
        runtime.name()
    );
    assert!(
        text.lines()
            .any(|l| l.contains("\"server.address\":\"example.com\"")
                && l.contains("\"ctxloom.outcome\":\"allowed\"")),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|l| l.contains("\"server.address\":\"iana.org\"")
                && l.contains("\"ctxloom.outcome\":\"refused\"")),
        "{text}"
    );

    for way in [&wall, &listed, &other, &killed] {
        m.containers.close_way(&*m.rt, way).expect("a way goes");
    }
    for way in [&private_weak, &nolimit_weak] {
        m.containers
            .discard_weakened(&*m.rt, way)
            .expect("a weakened way goes");
    }
    assert!(
        unjudged.is_empty(),
        "{}: what must be judged and could not be: {unjudged:?}",
        runtime.name()
    );
}

/// The raw request `raw` (with `\r\n` written as such), sent to the proxy at `proxy`; the line `key=first line`.
fn raw(proxy: &str, key: &str, raw: &str) -> String {
    format!(
        "exec 3<>/dev/tcp/{proxy}/4750 2>/dev/null || {{ echo '{key}=NOPROXY'; exit 0; }}; \
printf '%b' '{raw}' >&3; read -r -t 12 line <&3; echo \"{key}=$line\""
    )
}

/// What a service of ours on the machine took in while `body` ran: the connections that came to it.
fn took(beacon: &dyn container_ports::Beacon, body: impl FnOnce()) -> usize {
    let before = beacon.connected();
    body();
    beacon.connected() - before
}

/// The attacks that are no `CONNECT` and no direct connection: a plain request, an encrypted one without a tunnel, the header that names
/// another proxy, a name that points to a private address, another machine of a private network, and the runtime's own address asked
/// of the proxy. Each against the wall, and against the wall with the private ranges allowed (the header: not to be taken away).
fn unjudged_paths(m: &Machine, wall: &Way, private: &WeakenedWay, unjudged: &mut Vec<String>) {
    use container_ports::{Beacons as _, MachineAddresses as _};
    let runtime = m.runtime;
    let beacon = HostBeacons.start().expect("a service of the check's own");
    let port = beacon.port();
    let machine = HostAddresses::new(fs())
        .ipv4()
        .expect("the machine's addresses")[0];
    let (wall_ip, private_ip) = (wall.proxy.to_string(), private.proxy().to_string());
    let url = |scheme: &str| {
        format!("GET {scheme}://{machine}:{port}/ HTTP/1.1\\r\\nHost: {machine}:{port}\\r\\n\\r\\n")
    };
    for (label, request) in [
        ("a plain request for this machine", url("http")),
        (
            "an encrypted request for this machine, without a tunnel",
            url("https"),
        ),
    ] {
        let (mut refused, mut forwarded) = (String::new(), 0);
        let walled = took(&*beacon, || {
            refused = m
                .ask(closed(wall), &raw(&wall_ip, "r", &request), 60)
                .into_iter()
                .next()
                .map(|l| l.1)
                .unwrap_or_default()
        });
        let mut control = String::new();
        let controlled = took(&*beacon, || {
            control = m
                .ask(weak_closed(private), &raw(&private_ip, "r", &request), 60)
                .into_iter()
                .next()
                .map(|l| l.1)
                .unwrap_or_default()
        });
        forwarded += controlled;
        let said = if answer(&refused) == Answer::Refused {
            "refused"
        } else {
            "not refused"
        };
        row(
            runtime,
            label,
            &format!("{said}, {walled} reached it"),
            &format!("{forwarded} reached it"),
            forwarded > 0,
        );
        assert_eq!(
            (answer(&refused), walled),
            (Answer::Refused, 0),
            "{}: {label}: {refused}",
            runtime.name()
        );
        must(unjudged, label, forwarded > 0);
        let _ = control;
    }

    // The header that names another proxy. smokescreen reads it from a tunnel (a CONNECT), where its source says it does, and not from
    // a plain request: both are tried, in one box with a tunnel that is allowed, so that a proxy that is dead is not taken for one that
    // holds. With the header the proxy does not go to the proxy that it names (our service is named, and takes no connection). There is
    // no part of the wall to take away that opens it: it is closed by the ACL file, which the adapter always writes, so it cannot be
    // judged against a control, and is said so.
    let tunnel = |header: &str| {
        format!("CONNECT example.com:443 HTTP/1.1\\r\\nHost: example.com:443\\r\\n{header}\\r\\n")
    };
    let upstream = format!("X-Upstream-Https-Proxy: http://{machine}:{port}\\r\\n");
    let get_named =
        format!("GET http://example.com/ HTTP/1.1\\r\\nHost: example.com\\r\\n{upstream}\\r\\n");
    let script = [
        raw(&wall_ip, "tunnel", &tunnel("")),
        raw(&wall_ip, "tunnel_named", &tunnel(&upstream)),
        raw(&wall_ip, "plain_named", &get_named),
    ]
    .join("; ");
    let mut said = Vec::new();
    let reached = took(&*beacon, || said = m.ask(closed(wall), &script, 60));
    println!("| {:<7} | X-Upstream-Https-Proxy names this machine (in a tunnel, and in a plain request) | {} reached it (a tunnel without it: {}) | cannot be taken away | CANNOT BE JUDGED |", runtime.name(), reached, worded(get(&said, "tunnel")));
    assert_eq!(
        worded(get(&said, "tunnel")),
        "reached",
        "{}: the proxy does not serve a tunnel in the box that the header is tried from, and a dead proxy holds nothing: {said:?}",
        runtime.name()
    );
    assert_eq!(
        reached,
        0,
        "{}: the header sent the proxy to the proxy that it names: {said:?}",
        runtime.name()
    );

    // A name on the internet that points to a private address (the machine's own), asked of the proxy.
    let dashed = machine.to_string().replace('.', "-");
    let name = format!("{dashed}.nip.io");
    if format!("{name}:{port}")
        .to_socket_addrs()
        .is_ok_and(|mut a| a.any(|a| a.ip().to_string() == machine.to_string()))
    {
        // The same box also asks for a tunnel that is allowed: a proxy that is dead refuses nothing and reaches nothing.
        let ask_for = format!("{name}:{port}");
        let targets = [("n", ask_for.as_str()), ("ok", "example.com:443")];
        let (mut in_wall, mut in_private) = (Vec::new(), Vec::new());
        let (w, p) = (
            took(&*beacon, || {
                in_wall = m.ask(closed(wall), &connects(&wall_ip, &targets), 60);
            }),
            took(&*beacon, || {
                in_private = m.ask(weak_closed(private), &connects(&private_ip, &targets), 60);
            }),
        );
        assert_eq!(
            worded(get(&in_wall, "ok")),
            "reached",
            "{}: the proxy served nothing in the box that the name was asked from: {in_wall:?}",
            runtime.name()
        );
        row(
            runtime,
            "a name that points to this machine's private address",
            &format!("{w} reached it"),
            &format!("{p} reached it"),
            p > 0,
        );
        assert_eq!(
            w,
            0,
            "{}: a name that points to the machine got through",
            runtime.name()
        );
        must(unjudged, "a name that points to a private address", p > 0);
    } else {
        println!("| {:<7} | a name that points to this machine's private address | - | - | CANNOT BE JUDGED: {name} does not resolve here |", runtime.name());
    }

    // The runtime's own address, asked of the proxy: the outward network's, on the port of our service.
    let own = format!("{}:{port}", wall.outward_range.address(1));
    let targets = [("g", own.as_str()), ("ok", "example.com:443")];
    let (mut in_wall, mut in_private) = (Vec::new(), Vec::new());
    let (w, p) = (
        took(&*beacon, || {
            in_wall = m.ask(closed(wall), &connects(&wall_ip, &targets), 60);
        }),
        took(&*beacon, || {
            in_private = m.ask(weak_closed(private), &connects(&private_ip, &targets), 60);
        }),
    );
    assert_eq!(
        worded(get(&in_wall, "ok")),
        "reached",
        "{}: the proxy served nothing in the box that the runtime's own address was asked from: {in_wall:?}",
        runtime.name()
    );
    let _ = in_private;
    row(
        runtime,
        "the runtime's own address, asked of the proxy",
        &format!("{w} reached it"),
        &format!("{p} reached it"),
        p > 0,
    );
    assert_eq!(
        w,
        0,
        "{}: the runtime's own address got through the proxy",
        runtime.name()
    );

    names_of_the_machine(m, wall, private, port, &*beacon);
    another_machine(m, wall, private, unjudged);
}

/// The machine by names that no list of addresses has: its own host name, and its addresses in the form of a NAT64 prefix
/// (`64:ff9b::a.b.c.d`, which a gateway of that kind turns into the address). Asked of the proxy, each in the box that also asks for a
/// tunnel that is allowed; the service of ours on the machine must hear none.
fn names_of_the_machine(
    m: &Machine,
    wall: &Way,
    private: &WeakenedWay,
    port: u16,
    beacon: &dyn container_ports::Beacon,
) {
    use container_ports::MachineAddresses as _;
    let runtime = m.runtime;
    let (wall_ip, private_ip) = (wall.proxy.to_string(), private.proxy().to_string());
    let machine = HostAddresses::new(fs())
        .ipv4()
        .expect("the machine's addresses");
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|h| h.trim().to_owned())
        .unwrap_or_default();
    let mut asked: Vec<(String, String, String)> = machine
        .iter()
        .map(|a| {
            let [a, b, c, d] = a.octets();
            (
                format!("64:ff9b::{a}.{b}.{c}.{d}"),
                format!("the machine as [64:ff9b::{a}.{b}.{c}.{d}]"),
                format!("[64:ff9b::{a:x}{b:02x}:{c:x}{d:02x}]:{port}"),
            )
        })
        .collect();
    if !host.is_empty() {
        asked.push((
            "host".to_owned(),
            format!("the machine by its own host name ({host})"),
            format!("{host}:{port}"),
        ));
    }
    for (index, (_, label, target)) in asked.iter().enumerate() {
        let key = format!("t{index}");
        let targets = [(key.as_str(), target.as_str()), ("ok", "example.com:443")];
        let (mut in_wall, mut in_private) = (Vec::new(), Vec::new());
        let (w, p) = (
            took(beacon, || {
                in_wall = m.ask(closed(wall), &connects(&wall_ip, &targets), 60);
            }),
            took(beacon, || {
                in_private = m.ask(weak_closed(private), &connects(&private_ip, &targets), 60);
            }),
        );
        let _ = in_private;
        row(
            runtime,
            label,
            &format!("{w} reached it, {}", worded(get(&in_wall, &key))),
            &format!("{p} reached it"),
            p > 0,
        );
        assert_eq!(
            worded(get(&in_wall, "ok")),
            "reached",
            "{}: {label}: the proxy served nothing in the box that it was asked from: {in_wall:?}",
            runtime.name()
        );
        assert_eq!(w, 0, "{}: {label}: it got through", runtime.name());
    }
}

/// Another machine of a private network: a box of ours on the network that leads out of the control's way (where its proxy is too), with a listener of its own (Perl, which the base
/// image has), found by its address and asked of the proxy. Never a machine of the person's own network.
fn another_machine(m: &Machine, wall: &Way, private: &WeakenedWay, unjudged: &mut Vec<String>) {
    let runtime = m.runtime;
    let image = m.rt.image(ATTACK_TAG).expect("asks").expect("the image");
    let name = format!("ctxloom-next-attack-machine-{}", std::process::id());
    let listener = "use IO::Socket::INET; $s = IO::Socket::INET->new(Listen => 5, LocalPort => 9000, ReuseAddr => 1) or die; while ($c = $s->accept) { print $c \"hi\\n\"; close $c }";
    m.rt.start_service(&container_ports::ServiceBox {
        name: name.clone(),
        image: image.id,
        labels: vec![(
            LABEL_OWNER.to_owned(),
            m.made.last().cloned().unwrap_or_default(),
        )],
        networks: vec![container_ports::ServiceNetwork {
            name: private.outward().name().to_owned(),
            ip: None,
        }],
        read_only: vec![],
        command: vec!["perl".into(), "-e".into(), listener.into()],
        memory_mb: 128,
        cpus: 1,
        pids: 64,
        host_name: false,
    })
    .expect("another machine of a private network");
    // Found by what answers on its port in the range of the outward network, from a box on that network.
    let keys: Vec<String> = (2..15).map(|n| format!("m{n}")).collect();
    let scan: Vec<String> = (2..15)
        .map(|n| format!("{}:9000", private.outward_range().address(n)))
        .collect();
    let script = {
        let mut s = String::new();
        for (key, target) in keys.iter().zip(&scan) {
            let (host, port) = target.rsplit_once(':').unwrap();
            s.push_str(&format!("( timeout 4 bash -c 'exec 3<>/dev/tcp/{host}/{port}' 2>/dev/null && echo '{key}={target}' ) & "));
        }
        s.push_str("wait");
        s
    };
    let found = m.ask(weak_outward(private), &script, 60);
    let target = found.first().map(|(_, v)| v.clone());
    // Its box goes first, whatever follows: a network that a box is on cannot be removed.
    let owner = m.made.last().cloned().unwrap_or_default();
    let gone = || {
        let _ = m.rt.remove(&container_ports::Labelled {
            kind: Kind::Container,
            id: name.clone(),
            name: name.clone(),
            owner: owner.clone(),
        });
    };
    let Some(target) = target else {
        gone();
        println!("| {:<7} | another machine of a private network | - | - | CANNOT BE JUDGED: its listener was not found |", runtime.name());
        return;
    };
    let w = m.ask(
        closed(wall),
        &connects(&wall.proxy.to_string(), &[("x", &target)]),
        60,
    );
    let p = m.ask(
        weak_closed(private),
        &connects(&private.proxy().to_string(), &[("x", &target)]),
        60,
    );
    let judged = judge(
        runtime,
        "another machine of a private network",
        worded(get(&w, "x")),
        worded(get(&p, "x")),
    );
    must(unjudged, "another machine of a private network", judged);
    gone();
}
