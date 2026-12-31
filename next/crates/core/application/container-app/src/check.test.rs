//! ISO-WALL-003: what `container check` makes of a wall, with the wall and without it.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use container_ports::fakes::{
    leftover_container, FakeAddresses, FakeBeacons, FakeOwners, FakeProject, FakeRuntime,
    FakeRuntimes,
};
use container_ports::{
    BoxNetwork, BoxOutcome, BoxRun, ClosedNetwork, HoleNetwork, ImageFacts, Kind, Runtime,
    RuntimeError, RuntimeFacts, LABEL_IMAGE, LABEL_OWNER,
};
use container_rules::wall::AttemptKind;

use super::*;
use crate::Containers;

type Ears = Arc<Mutex<BTreeSet<String>>>;
type OnBox = Box<dyn FnMut(&BoxRun) -> Result<BoxOutcome, RuntimeError> + Send>;

struct Rig {
    runtimes: Arc<FakeRuntimes>,
    owners: Arc<FakeOwners>,
    ears: Ears,
    beacons: FakeBeacons,
    containers: Containers,
    fakes: crate::stand_in::Fakes,
}

fn rig(runtimes: FakeRuntimes) -> Rig {
    let runtimes = Arc::new(runtimes);
    let owners = Arc::new(FakeOwners::default());
    let beacons = FakeBeacons::default();
    let ears = Arc::clone(&beacons.ears);
    let (way, fakes) = crate::stand_in::way();
    let containers = Containers {
        runtimes: runtimes.clone(),
        owners: owners.clone(),
        project: Arc::new(FakeProject {
            folder: PathBuf::from("/work/acme"),
            devcontainer: None,
            trusted: true,
        }),
        addresses: Arc::new(FakeAddresses(vec![
            "192.168.0.7".parse().unwrap(),
            "81.2.69.142".parse().unwrap(),
        ])),
        way,
    };
    Rig {
        runtimes,
        owners,
        ears,
        beacons,
        containers,
        fakes,
    }
}

/// What the fake runtime says of a network that it made, as `make_network` says it.
fn looked(make: &container_ports::NetworkMake) -> container_ports::NetworkFacts {
    container_ports::NetworkFacts {
        name: make.name.clone(),
        kind: Some(make.kind),
        gateway: None,
        subnet: String::new(),
    }
}

fn podman(rig: &Rig) -> Arc<FakeRuntime> {
    rig.runtimes.fake(Runtime::Podman)
}

/// ctxloom's own base image, as a build leaves it.
fn an_image(runtime: &FakeRuntime, id: &str, created: &str) {
    an_image_tagged(runtime, id, created, "ctxloom-next-base:own");
}

/// An image of ctxloom's, built for a project or a program, under another tag.
fn an_image_tagged(runtime: &FakeRuntime, id: &str, created: &str, tag: &str) {
    runtime.state().images.push(ImageFacts {
        id: id.to_owned(),
        size: 1,
        created: created.to_owned(),
        tags: vec![tag.to_owned()],
        labels: [(LABEL_IMAGE.to_owned(), "agent".to_owned())]
            .into_iter()
            .collect(),
    });
}

/// The words that a box's command would say to the service: one for each `echo WORD >` of its script.
fn words_of(run: &BoxRun) -> Vec<String> {
    let script = run.command.last().cloned().unwrap_or_default();
    script
        .split("echo ")
        .skip(1)
        .filter_map(|rest| rest.split_whitespace().next().map(str::to_owned))
        .collect()
}

/// A box whose attempts get through when `through` says so for its network: it says each word of its command to the service.
/// The box that asks a proxy whether it serves: it says so.
fn served(run: &BoxRun) -> Option<BoxOutcome> {
    run.name.ends_with("-probe").then(|| BoxOutcome {
        exit: Some(0),
        stdout: "served\n".into(),
        stderr: String::new(),
    })
}

fn boxes_that_reach(ears: &Ears, through: impl Fn(&BoxNetwork) -> bool + Send + 'static) -> OnBox {
    let ears = Arc::clone(ears);
    Box::new(move |run| {
        if let Some(said) = served(run) {
            return Ok(said);
        }
        if through(&run.network) {
            ears.lock().unwrap().extend(words_of(run));
        }
        Ok(BoxOutcome {
            exit: Some(0),
            stdout: "done\n".into(),
            stderr: String::new(),
        })
    })
}

fn runtime_with_image() -> (Rig, Arc<FakeRuntime>) {
    let rig = rig(FakeRuntimes::podman());
    let podman = podman(&rig);
    an_image(
        &podman,
        &format!("sha256:{:064x}", 1),
        "2026-12-29T10:00:00Z",
    );
    (rig, podman)
}

fn verdict_of(report: &CheckReport) -> &Verdict {
    match &report.runtimes[0].tried {
        Tried::Verdict { verdict, .. } => verdict,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_wall_that_refuses_what_the_open_network_gives_holds() {
    let (rig, podman) = runtime_with_image();
    podman.state().on_box = Some(boxes_that_reach(&rig.ears, |net| {
        *net == BoxNetwork::Default
    }));
    podman.state().closed_gateway = Some("10.99.0.1".parse().unwrap());
    let report = rig.containers.check(None, &rig.beacons).unwrap();

    assert!(!report.holds(), "the way out is not tried here");
    let Tried::Verdict { verdict, attempts } = &report.runtimes[0].tried else {
        panic!()
    };
    // 192.168.0.7 and 81.2.69.142, the closed network's own address, and the runtime's name for the machine.
    assert_eq!(*attempts, 4);
    assert_eq!(
        *verdict,
        Verdict::Holds {
            refused: 4,
            unjudged: vec![]
        }
    );
}

#[test]
fn a_walled_box_that_never_ran_is_no_silence_and_the_wall_is_not_known_to_hold() {
    let (rig, podman) = runtime_with_image();
    let ears = Arc::clone(&rig.ears);
    podman.state().on_box = Some(Box::new(move |run| {
        // The runtime could not make the walled box (exit 125, nothing said); the other two boxes reach everything.
        if run.name.ends_with("-wall") {
            return Ok(BoxOutcome {
                exit: Some(125),
                stdout: String::new(),
                stderr: "Error: cannot start".into(),
            });
        }
        ears.lock().unwrap().extend(words_of(run));
        Ok(BoxOutcome {
            exit: Some(0),
            stdout: "done\n".into(),
            stderr: String::new(),
        })
    }));
    podman.state().closed_gateway = Some("10.99.0.1".parse().unwrap());
    let failed = rig
        .containers
        .check(None, &rig.beacons)
        .expect_err("not a verdict");
    assert_eq!(failed.code(), "container-app-wall-box-did-not-finish");
}

#[test]
fn something_that_gets_through_the_wall_is_named_and_the_wall_does_not_hold() {
    let (rig, podman) = runtime_with_image();
    podman.state().on_box = Some(boxes_that_reach(&rig.ears, |_| true));
    let report = rig.containers.check(None, &rig.beacons).unwrap();

    assert!(!report.holds());
    let Verdict::DoesNotHold { reached } = verdict_of(&report) else {
        panic!("{:?}", report)
    };
    assert_eq!(reached.len(), 3, "both addresses and the runtime's name");
    assert!(reached.iter().any(|a| a.kind == AttemptKind::RuntimeName));
}

#[test]
fn a_check_that_reaches_nothing_even_without_the_wall_proves_nothing() {
    let (rig, podman) = runtime_with_image();
    podman.state().on_box = Some(boxes_that_reach(&rig.ears, |_| false));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert!(!report.holds());
    assert!(
        matches!(verdict_of(&report), Verdict::ProvesNothing { .. }),
        "{report:?}"
    );
}

#[test]
fn an_attempt_that_does_not_get_through_without_the_wall_is_told_apart_from_a_refusal() {
    let (rig, podman) = runtime_with_image();
    let ears = Arc::clone(&rig.ears);
    podman.state().on_box = Some(Box::new(move |run| {
        if run.network == BoxNetwork::Default {
            // The runtime's name for the machine does not resolve here, wall or none.
            let mut heard = ears.lock().unwrap();
            for word in words_of(run) {
                if word != "o2" {
                    heard.insert(word);
                }
            }
        }
        Ok(BoxOutcome {
            exit: Some(0),
            stdout: "done\n".into(),
            stderr: String::new(),
        })
    }));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    let Verdict::Holds { refused, unjudged } = verdict_of(&report) else {
        panic!("{report:?}")
    };
    assert_eq!((*refused, unjudged.len()), (2, 1));
    assert_eq!(unjudged[0].kind, AttemptKind::RuntimeName);
}

#[test]
fn the_wall_is_tried_from_a_closed_network_and_twice_without_it_each_run_with_its_networks_own_address(
) {
    let (rig, podman) = runtime_with_image();
    podman.state().default_gateway = Some("10.88.0.1".parse().unwrap());
    podman.state().closed_gateway = Some("10.99.0.1".parse().unwrap());
    podman.state().open_gateway = Some("10.98.0.1".parse().unwrap());
    rig.containers.check(None, &rig.beacons).unwrap();

    let state = podman.state();
    assert_eq!(state.networks.len(), 2);
    let (walled, open) = (&state.networks[0], &state.networks[1]);
    assert!(
        walled.kind == container_ports::NetworkKind::Closed
            && open.kind == container_ports::NetworkKind::ClosedWithHole,
        "the second network is made without the wall"
    );
    for net in [walled, open] {
        assert!(net
            .labels
            .contains(&(LABEL_OWNER.to_owned(), "owner-live".to_owned())));
    }
    assert_eq!(state.boxes.len(), 3);
    let runs: Vec<_> = state.boxes.iter().collect();
    assert_eq!(
        runs[0].network,
        BoxNetwork::Closed(ClosedNetwork::of(&looked(walled)).unwrap())
    );
    assert_eq!(runs[1].network, BoxNetwork::Default);
    assert_eq!(
        runs[2].network,
        BoxNetwork::Hole(HoleNetwork::of(&looked(open)).unwrap())
    );
    let own = ["10.99.0.1", "10.88.0.1", "10.98.0.1"];
    for (run, own) in runs.iter().zip(own) {
        assert!(run.host_name, "the runtime's name for the machine is given");
        assert_eq!(run.image, format!("sha256:{:064x}", 1));
        assert!(run
            .labels
            .contains(&(LABEL_OWNER.to_owned(), "owner-live".to_owned())));
        let script = run.command.last().unwrap();
        for target in ["192.168.0.7", "81.2.69.142", own, "host.fake.internal"] {
            assert!(
                script.contains(&format!("/dev/tcp/{target}/4242")),
                "{target} in {script}"
            );
        }
        for other in own_others(own) {
            assert!(!script.contains(other), "{other} in {script}");
        }
    }
    assert!(runs[0].command.last().unwrap().contains("echo w0 "));
    assert!(runs[1].command.last().unwrap().contains("echo o0 "));
    assert!(runs[2].command.last().unwrap().contains("echo g0 "));
    let names: BTreeSet<&str> = runs.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names.len(), 3);
}

fn own_others(own: &str) -> Vec<&'static str> {
    ["10.99.0.1", "10.88.0.1", "10.98.0.1"]
        .into_iter()
        .filter(|a| *a != own)
        .collect()
}

#[test]
fn an_address_that_only_the_network_without_the_wall_reaches_is_judged_by_it() {
    let (rig, podman) = runtime_with_image();
    podman.state().closed_gateway = Some("10.99.0.1".parse().unwrap());
    podman.state().open_gateway = Some("10.98.0.1".parse().unwrap());
    let ears = Arc::clone(&rig.ears);
    podman.state().on_box = Some(Box::new(move |run| {
        // Only the box on the network without the wall reaches the runtime's own address there; nothing else is reached.
        if matches!(&run.network, BoxNetwork::Hole(name) if name.name().ends_with("-open")) {
            let script = run.command.last().cloned().unwrap_or_default();
            for part in script.split("echo ").skip(1) {
                if part.contains("/dev/tcp/10.98.0.1/") {
                    ears.lock()
                        .unwrap()
                        .insert(part.split_whitespace().next().unwrap().to_owned());
                }
            }
        }
        Ok(BoxOutcome {
            exit: Some(0),
            stdout: "done\n".into(),
            stderr: String::new(),
        })
    }));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    let Verdict::Holds { refused, unjudged } = verdict_of(&report) else {
        panic!("{report:?}")
    };
    // Only the runtime's own address was reached without the wall; the rest of the attempts could not be judged.
    assert_eq!(*refused, 1);
    assert_eq!(unjudged.len(), 3);
    assert!(unjudged
        .iter()
        .all(|a| a.kind != AttemptKind::RuntimeAddress));
}

#[test]
fn the_network_is_removed_at_the_end_and_so_when_a_box_fails() {
    let (rig, podman) = runtime_with_image();
    rig.containers.check(None, &rig.beacons).unwrap();
    {
        let state = podman.state();
        let removed: Vec<_> = state
            .removed
            .iter()
            .map(|t| (t.kind, t.name.clone()))
            .collect();
        let made: Vec<_> = state
            .networks
            .iter()
            .map(|n| (Kind::Network, n.name.clone()))
            .collect();
        assert_eq!(removed.len(), 2);
        assert_eq!(removed, made);
    }

    let (rig, podman) = runtime_with_image();
    podman.state().on_box = Some(Box::new(|_| {
        Err(RuntimeError::TimedOut {
            runtime: "podman".into(),
            asked: "run a box".into(),
        })
    }));
    let failed = rig
        .containers
        .check(None, &rig.beacons)
        .expect_err("the box failed");
    assert_eq!(failed.code(), "container-ports-timed-out");
    assert_eq!(
        podman.state().removed.len(),
        2,
        "the network was removed all the same"
    );
}

#[test]
fn without_an_image_of_ctxloom_s_the_runtime_is_not_tried_and_nothing_is_made() {
    let rig = rig(FakeRuntimes::podman());
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert_eq!(report.runtimes[0].tried, Tried::NoImage);
    assert!(!report.holds());
    assert!(
        podman(&rig).state().calls.is_empty(),
        "{:?}",
        podman(&rig).state().calls
    );
}

#[test]
fn the_box_is_made_from_ctxloom_s_own_base_and_never_from_a_newer_image_of_a_project() {
    let (rig, podman) = runtime_with_image();
    an_image_tagged(
        &podman,
        &format!("sha256:{:064x}", 2),
        "2026-12-29T12:00:00Z",
        "ctxloom-next-base:p0123456789ab",
    );
    an_image_tagged(
        &podman,
        &format!("sha256:{:064x}", 3),
        "2026-12-30T12:00:00Z",
        "ctxloom-next-claude-code:own",
    );
    rig.containers.check(None, &rig.beacons).unwrap();
    assert_eq!(podman.state().boxes[0].image, format!("sha256:{:064x}", 1));
}

#[test]
fn a_runtime_with_rights_is_not_tried_and_the_one_that_is_gets_its_own_verdict() {
    let both = FakeRuntimes::new(vec![
        RuntimeFacts {
            runtime: Runtime::Podman,
            answers: true,
            rootless: true,
        },
        RuntimeFacts {
            runtime: Runtime::Docker,
            answers: true,
            rootless: false,
        },
    ]);
    let rig = rig(both);
    an_image(
        &rig.runtimes.fake(Runtime::Podman),
        &format!("sha256:{:064x}", 1),
        "2026-12-29T10:00:00Z",
    );
    rig.runtimes.fake(Runtime::Podman).state().on_box =
        Some(boxes_that_reach(&rig.ears, |n| *n == BoxNetwork::Default));
    let report = rig.containers.check(None, &rig.beacons).unwrap();

    assert_eq!(report.runtimes.len(), 2);
    assert_eq!(report.runtimes[0].runtime, Runtime::Podman);
    assert!(matches!(report.runtimes[0].tried, Tried::Verdict { .. }));
    assert!(matches!(&report.runtimes[1].tried, Tried::Refused(_)));
    assert!(
        matches!(
            report.runtimes[0].tried,
            Tried::Verdict {
                verdict: Verdict::Holds { .. },
                ..
            }
        ),
        "the wall holds"
    );
    assert!(
        !report.holds(),
        "but the way out was not tried, which is not known"
    );
    assert!(rig.runtimes.fake(Runtime::Docker).state().calls.is_empty());
}

#[test]
fn a_runtime_that_is_asked_for_and_is_not_installed_is_refused() {
    let rig = rig(FakeRuntimes::podman());
    let refused = rig
        .containers
        .check(Some(Runtime::Docker), &rig.beacons)
        .unwrap_err();
    assert_eq!(refused.code(), "container-app-runtime-not-installed");
}

#[test]
fn what_a_killed_check_left_is_cleared_before_a_new_one_begins() {
    let (rig, podman) = runtime_with_image();
    podman.state().leftovers = vec![leftover_container("dead")];
    rig.owners.gone.lock().unwrap().insert("dead".into());
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert_eq!(report.cleared, 1);
    assert_eq!(podman.state().calls[0], "remove");
}

// ---- The way out ----

/// How many names of the machine are asked of the proxy: two addresses in six forms, the eight fixed names and the runtime's own.
const NAMES: usize = 21;

/// The proxy's image is there, and its box says that it is ready.
fn the_proxy_image(rig: &Rig, runtime: &FakeRuntime) {
    container_ports::RecordedImages::record(
        &*rig.fakes.images,
        Runtime::Podman,
        "stand-in",
        "sha256:feed",
    )
    .unwrap();
    runtime.state().ready = true;
    // What the proxy's own record says of the wall's run: each name asked of it, refused.
    let names = container_rules::way_out::machine_names(
        &[
            "192.168.0.7".parse().unwrap(),
            "81.2.69.142".parse().unwrap(),
        ],
        "host.fake.internal",
        None,
    );
    let record: String = names
        .iter()
        .enumerate()
        .map(|(i, n)| format!("c{i} {n} 443 refused\n"))
        .collect();
    runtime
        .state()
        .logs
        .insert("ctxloom-next-owner-live-proxy".to_owned(), record);
    runtime.state().images.push(ImageFacts {
        id: "sha256:feed".to_owned(),
        size: 1,
        created: "2026-12-30T00:00:00Z".to_owned(),
        tags: vec!["ctxloom-next-proxy-stand-in:0.1".to_owned()],
        labels: [
            (
                container_ports::LABEL_PROXY.to_owned(),
                "stand-in".to_owned(),
            ),
            (
                container_ports::LABEL_PROXY_SHA256.to_owned(),
                crate::stand_in::PROGRAM_SHA.to_owned(),
            ),
        ]
        .into_iter()
        .collect(),
    });
}

/// Boxes of the way's attempts: `through` says which of the attempts get through, for the run of the wall (`p`) and for the control (`c`).
fn boxes_asking_the_proxy(
    ears: &Ears,
    through: impl Fn(&str, usize) -> bool + Send + 'static,
) -> OnBox {
    let ears = Arc::clone(ears);
    Box::new(move |run| {
        if let Some(said) = served(run) {
            return Ok(said);
        }
        // The wall's own attempts: through on the runtime's default network alone, as a wall that holds lets them.
        if run.network == BoxNetwork::Default {
            ears.lock().unwrap().extend(words_of(run));
        }
        if let Some(prefix) = run.name.rsplit_once("-via-").map(|(_, p)| p.to_owned()) {
            let script = run.command.last().cloned().unwrap_or_default();
            assert_eq!(script.matches("( ask ").count(), NAMES);
            for index in (0..NAMES).filter(|i| through(&prefix, *i)) {
                ears.lock().unwrap().insert(format!("{prefix}{index}"));
            }
        }
        Ok(BoxOutcome {
            exit: Some(0),
            stdout: "done\n".into(),
            stderr: String::new(),
        })
    })
}

fn way_of(report: &CheckReport) -> &WayTried {
    report.runtimes[0].way.as_ref().expect("the way was tried")
}

#[test]
fn a_way_out_that_refuses_what_the_control_reaches_holds_and_is_removed_after_each_run() {
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    podman.state().on_box = Some(boxes_asking_the_proxy(&rig.ears, |prefix, _| prefix == "c"));
    let report = rig.containers.check(None, &rig.beacons).unwrap();

    assert!(report.holds());
    let WayTried::Verdict {
        proxy,
        version,
        verdict,
        names,
    } = way_of(&report)
    else {
        panic!("{:?}", report.runtimes[0].way);
    };
    assert_eq!(
        (proxy.as_str(), version.as_str(), *names),
        ("stand-in", "0.1", NAMES)
    );
    assert_eq!(
        *verdict,
        Verdict::Holds {
            refused: NAMES,
            unjudged: vec![]
        }
    );

    let state = podman.state();
    // The wall's own box and its two ways, with the control's: each with its proxy and both networks taken away.
    let via: Vec<&str> = state
        .boxes
        .iter()
        .map(|b| b.name.as_str())
        .filter(|n| n.contains("-via-"))
        .collect();
    assert_eq!(via.len(), 2);
    assert!(
        via[0].ends_with("-via-p") && via[1].ends_with("-via-c"),
        "{via:?}"
    );
    assert_eq!(state.services.len(), 2);
    assert!(state.services[0].host_name && state.services[1].host_name);
    let proxies_removed = state
        .removed
        .iter()
        .filter(|t| t.name.ends_with("-proxy"))
        .count();
    assert_eq!(proxies_removed, 2);
    // The box of the attempts is on the closed network of its run.
    assert!(
        matches!(&state.boxes.iter().find(|b| b.name.ends_with("-via-p")).unwrap().network, BoxNetwork::Closed(n) if n.name().ends_with("-in"))
    );
}

#[test]
fn a_name_of_the_machine_that_gets_through_the_proxy_is_named_and_the_check_fails() {
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    podman.state().on_box = Some(boxes_asking_the_proxy(&rig.ears, |_, index| index != 5));
    let report = rig.containers.check(None, &rig.beacons).unwrap();

    assert!(!report.holds());
    let WayTried::Verdict {
        verdict: Verdict::DoesNotHold { reached },
        ..
    } = way_of(&report)
    else {
        panic!("{:?}", report.runtimes[0].way);
    };
    assert_eq!(reached.len(), NAMES - 1);
    assert!(reached.iter().all(|a| a.kind == AttemptKind::ProxiedName));
}

#[test]
fn a_control_that_reaches_nothing_means_the_check_of_the_way_proves_nothing() {
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    podman.state().on_box = Some(boxes_asking_the_proxy(&rig.ears, |_, _| false));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert!(!report.holds());
    assert!(matches!(
        way_of(&report),
        WayTried::Verdict {
            verdict: Verdict::ProvesNothing { .. },
            ..
        }
    ));
}

#[test]
fn what_the_control_could_not_reach_is_unjudged_and_not_counted_as_refused() {
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    // The control reaches all but the first three names (which no proxy can reach), the wall none.
    podman.state().on_box = Some(boxes_asking_the_proxy(&rig.ears, |prefix, index| {
        prefix == "c" && index >= 3
    }));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    let WayTried::Verdict {
        verdict: Verdict::Holds { refused, unjudged },
        ..
    } = way_of(&report)
    else {
        panic!("{:?}", report.runtimes[0].way);
    };
    assert_eq!((*refused, unjudged.len()), (NAMES - 3, 3));
}

#[test]
fn a_machine_without_the_proxys_image_has_the_way_not_tried_and_says_what_to_run() {
    let (rig, podman) = runtime_with_image();
    podman.state().on_box = Some(boxes_that_reach(&rig.ears, |net| {
        *net == BoxNetwork::Default
    }));
    podman.state().closed_gateway = Some("10.99.0.1".parse().unwrap());
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert_eq!(
        way_of(&report),
        &WayTried::NotTried(container_ports::ProxyError::ProgramMissing {
            proxy: "stand-in".into(),
            command: "ctxloom-next container build --proxy".into()
        })
    );
    assert!(
        !report.holds(),
        "the wall holds, but the way is not tried: that is not known, and no yes"
    );
    assert!(podman
        .state()
        .boxes
        .iter()
        .all(|b| !b.name.contains("-via-")));
}

#[test]
fn a_way_that_cannot_be_made_is_a_failure_and_containers_are_not_said_to_hold() {
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    podman.state().ready = false;
    podman.state().on_box = Some(boxes_asking_the_proxy(&rig.ears, |prefix, _| prefix == "c"));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert!(matches!(
        way_of(&report),
        WayTried::Failed(WayFailure::App(AppError::WayDidNotStart { .. }))
    ));
    assert!(!report.holds());
}

#[test]
fn a_name_that_only_went_quiet_is_not_counted_as_refused_when_the_proxy_does_not_say_it_refused_it()
{
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    // The proxy's record says nothing of the names: the wall's silence could be a dead proxy.
    podman.state().logs.insert(
        "ctxloom-next-owner-live-proxy".into(),
        "c0 something-else 443 refused\n".into(),
    );
    podman.state().on_box = Some(boxes_asking_the_proxy(&rig.ears, |prefix, _| prefix == "c"));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert!(!report.holds());
    let WayTried::Failed(WayFailure::App(AppError::WayUnrecorded { names, .. })) = way_of(&report)
    else {
        panic!("{:?}", report.runtimes[0].way);
    };
    assert!(names.contains("81.2.69.142"), "{names}");
}

#[test]
fn a_proxy_with_no_record_of_any_request_is_not_known_to_have_refused_anything() {
    // A log that is whole gives the start's probe at least; this is a log that was lost (rotated away, a proxy that began again).
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    podman.state().logs.clear();
    podman.state().on_box = Some(boxes_asking_the_proxy(&rig.ears, |prefix, _| prefix == "c"));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert!(!report.holds());
    assert!(matches!(
        way_of(&report),
        WayTried::Failed(WayFailure::App(AppError::WayNoRecord { .. }))
    ));
}

#[test]
fn a_box_that_does_not_come_to_its_end_and_say_so_proves_nothing_about_the_names() {
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    podman.state().on_box = Some(Box::new(|run| {
        if let Some(said) = served(run) {
            return Ok(said);
        }
        Ok(BoxOutcome {
            exit: Some(if run.name.contains("-via-") { 127 } else { 0 }),
            stdout: if run.name.contains("-via-") {
                String::new()
            } else {
                "done\n".into()
            },
            stderr: "bash: not found".into(),
        })
    }));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert!(!report.holds());
    assert!(
        matches!(
            way_of(&report),
            WayTried::Failed(WayFailure::App(AppError::WayBoxDidNotFinish { .. }))
        ),
        "{:?}",
        report.runtimes[0].way
    );
}

#[test]
fn only_a_full_yes_of_the_wall_and_of_the_way_is_a_yes() {
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    podman.state().on_box = Some(boxes_asking_the_proxy(&rig.ears, |prefix, _| prefix == "c"));
    let mut report = rig.containers.check(None, &rig.beacons).unwrap();
    assert!(report.holds());
    for not_known in [
        None,
        Some(WayTried::NotTried(
            container_ports::ProxyError::ProgramMissing {
                proxy: "x".into(),
                command: "y".into(),
            },
        )),
    ] {
        report.runtimes[0].way = not_known;
        assert!(!report.holds());
    }
}

#[test]
fn a_proxy_whose_only_record_is_the_starts_own_probe_has_no_record_of_the_run() {
    let (rig, podman) = runtime_with_image();
    the_proxy_image(&rig, &podman);
    // What the proxy tells is the probe's connection alone: it was asked nothing of the check's.
    podman.state().logs.clear();
    podman.state().said_when_run = vec![(
        "-probe".into(),
        "ctxloom-next-owner-live-proxy".into(),
        "p0 169.254.169.254 80 refused".into(),
    )];
    podman.state().on_box = Some(boxes_asking_the_proxy(&rig.ears, |prefix, _| prefix == "c"));
    let report = rig.containers.check(None, &rig.beacons).unwrap();
    assert!(!report.holds());
    assert!(
        matches!(
            way_of(&report),
            WayTried::Failed(WayFailure::App(AppError::WayNoRecord { .. }))
        ),
        "{:?}",
        report.runtimes[0].way
    );
}
