//! The way out of a run: made in an order, refused for what is not as expected, and taken away whatever came of it.

use std::path::PathBuf;
use std::sync::Arc;

use container_ports::fakes::{
    FakeAddresses, FakeBeacons, FakeOwners, FakeProject, FakeRuntime, FakeRuntimes,
};
use container_ports::{
    BoxNetwork, ImageFacts, Kind, ProxyError, Runtime, RuntimeError, Sites, Weakening, LABEL_OWNER,
    LABEL_PROXY, LABEL_PROXY_SHA256,
};
use container_rules::way_out::Cidr;
use container_rules::RulesError;

use super::*;
use crate::stand_in::{self, Fakes, PROGRAM_SHA};
use crate::{BuildRequest, Containers};

struct Rig {
    owners: Arc<FakeOwners>,
    runtimes: Arc<FakeRuntimes>,
    containers: Containers,
    fakes: Fakes,
}

fn rig() -> Rig {
    let runtimes = Arc::new(FakeRuntimes::podman());
    let (way, fakes) = stand_in::way();
    let owners = Arc::new(FakeOwners::default());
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
        owners,
        runtimes,
        containers,
        fakes,
    }
}

fn podman(rig: &Rig) -> Arc<FakeRuntime> {
    let runtime = rig.runtimes.fake(Runtime::Podman);
    runtime.state().ready = true;
    runtime.state().on_box = Some(Box::new(|run| {
        Ok(container_ports::BoxOutcome {
            exit: Some(0),
            stdout: if run.name.ends_with("-probe") {
                "served\n".into()
            } else {
                String::new()
            },
            stderr: String::new(),
        })
    }));
    runtime
}

/// The proxy's image, as `container build --proxy` leaves it.
fn the_proxy_image(rig: &Rig, runtime: &FakeRuntime, sha: &str) {
    container_ports::RecordedImages::record(
        &*rig.fakes.images,
        Runtime::Podman,
        "stand-in",
        "sha256:feed",
    )
    .unwrap();
    runtime.state().images.push(ImageFacts {
        id: "sha256:feed".to_owned(),
        size: 1,
        created: "2026-12-30T00:00:00Z".to_owned(),
        tags: vec!["ctxloom-next-proxy-stand-in:0.1".to_owned()],
        labels: [
            (LABEL_PROXY.to_owned(), "stand-in".to_owned()),
            (LABEL_PROXY_SHA256.to_owned(), sha.to_owned()),
        ]
        .into_iter()
        .collect(),
    });
}

fn spec() -> WaySpec {
    WaySpec {
        probe_image: "sha256:base".to_owned(),
        sites: Sites::Open,
        host_name: false,
    }
}

fn open(rig: &Rig, runtime: &FakeRuntime) -> Result<Way, WayFailure> {
    rig.containers.open_way(runtime, "o1", &spec())
}

#[test]
fn the_way_is_made_in_order_two_networks_the_files_then_the_proxy_which_is_waited_for() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    let way = open(&rig, &runtime).unwrap();

    let state = runtime.state();
    // The log that is read for the probe is not an act of making.
    let made: Vec<_> = state.calls.iter().filter(|c| *c != "logs").collect();
    assert_eq!(
        made,
        vec![
            "make_network",
            "make_network",
            "start_service",
            "wait_logged",
            "run_box"
        ]
    );
    let (closed, outward) = (&state.networks[0], &state.networks[1]);
    assert_eq!(
        (closed.name.as_str(), outward.name.as_str()),
        ("ctxloom-next-o1-in", "ctxloom-next-o1-out")
    );
    assert_eq!(
        closed.kind,
        container_ports::NetworkKind::Closed,
        "the closed network has the wall's options and leads nowhere"
    );
    assert_eq!(
        outward.kind,
        container_ports::NetworkKind::Outward,
        "the other leads out and has no wall's option"
    );
    for network in [closed, outward] {
        assert_eq!(
            network.labels,
            vec![(LABEL_OWNER.to_owned(), "o1".to_owned())]
        );
        assert!(network.subnet.is_some());
    }
    let (range, other) = (
        Cidr::parse(closed.subnet.as_deref().unwrap()).unwrap(),
        Cidr::parse(outward.subnet.as_deref().unwrap()).unwrap(),
    );
    assert!(!range.overlaps(&other));

    let service = &state.services[0];
    assert_eq!(service.name, "ctxloom-next-o1-proxy");
    assert_eq!(service.image, "sha256:feed");
    assert_eq!(
        service.labels,
        vec![(LABEL_OWNER.to_owned(), "o1".to_owned())]
    );
    // On the closed network at its address, and on the one that leads out.
    assert_eq!(service.networks[0].name, "ctxloom-next-o1-in");
    assert_eq!(service.networks[0].ip, Some(way.proxy));
    assert!(range.contains(way.proxy));
    assert_eq!(service.networks[1].name, "ctxloom-next-o1-out");
    assert_eq!(service.networks[1].ip, None);
    // Its files are the only thing of the machine that it sees, read-only.
    assert_eq!(
        service.read_only,
        vec![(PathBuf::from("/run-files/o1/1"), "/etc/stand-in".to_owned())]
    );
    assert_eq!(service.command, vec!["--go"]);
    assert_eq!(
        (service.memory_mb, service.cpus, service.pids),
        (256, 1, 256)
    );
    assert!(!service.host_name);
    assert_eq!(way.url, format!("http://{}:4750", way.proxy));
}

#[test]
fn the_proxy_is_told_the_ranges_to_refuse_the_sites_and_where_it_listens() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    let way = open(&rig, &runtime).unwrap();
    let put = rig.fakes.files.put.lock().unwrap();
    let text = &put[0][0].text;
    assert!(
        text.contains(&format!("listen {}:4750", way.proxy)),
        "{text}"
    );
    // The machine's public address is refused, its private one by the proxy itself; the fixed ranges are there.
    assert!(
        text.contains("81.2.69.142/32") && text.contains("::/0"),
        "{text}"
    );
    assert!(!text.contains("192.168.0.7"), "{text}");
    assert!(text.contains("weakened false"), "{text}");
}

#[test]
fn the_ranges_are_not_one_that_a_network_or_a_route_of_the_machine_has() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    runtime.state().subnets = vec!["10.231.0.0/17".to_owned(), "172.17.0.0/16".to_owned()];
    open(&rig, &runtime).unwrap();
    let state = runtime.state();
    for network in &state.networks {
        let range = Cidr::parse(network.subnet.as_deref().unwrap()).unwrap();
        assert!(
            !range.overlaps(&Cidr::parse("10.231.0.0/17").unwrap()),
            "{range}"
        );
    }
}

#[test]
fn a_range_that_the_runtime_refuses_is_not_tried_again_and_another_is() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    runtime.state().refuse_networks =
        vec!["Pool overlaps with other one on this address space".to_owned()];
    open(&rig, &runtime).unwrap();
    let state = runtime.state();
    assert_eq!(
        state.calls.iter().filter(|c| *c == "make_network").count(),
        3,
        "one refused, two made"
    );
    assert_eq!(state.networks.len(), 2);
}

#[test]
fn a_runtime_that_keeps_refusing_ends_the_start_naming_what_it_said_and_leaves_nothing() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    runtime.state().refuse_networks = vec!["Pool overlaps".to_owned(); 9];
    let failed = open(&rig, &runtime).err().unwrap();
    assert!(
        matches!(failed, WayFailure::Runtime(RuntimeError::Refused { ref last, .. }) if last.contains("Pool overlaps")),
        "{failed:?}"
    );
    assert!(runtime.state().networks.is_empty());
    assert!(runtime.state().services.is_empty());
}

#[test]
fn without_a_proxy_image_the_start_is_refused_naming_the_command_that_makes_it() {
    let rig = rig();
    let runtime = podman(&rig);
    let failed = open(&rig, &runtime).err().unwrap();
    assert_eq!(
        failed,
        WayFailure::Proxy(ProxyError::ProgramMissing {
            proxy: "stand-in".into(),
            command: "ctxloom-next container build --proxy".into()
        })
    );
    assert!(
        runtime.state().calls.is_empty(),
        "nothing was made: {:?}",
        runtime.state().calls
    );
}

#[test]
fn an_image_that_only_carries_the_labels_is_not_the_proxy_whatever_its_age() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    // A newer image of anybody's, with both labels and the pinned checksum in them.
    runtime.state().images.push(ImageFacts {
        id: "sha256:beef".to_owned(),
        size: 1,
        created: "2026-12-31T00:00:00Z".to_owned(),
        tags: vec!["theirs:1".to_owned()],
        labels: [
            (LABEL_PROXY.to_owned(), "stand-in".to_owned()),
            (LABEL_PROXY_SHA256.to_owned(), PROGRAM_SHA.to_owned()),
        ]
        .into_iter()
        .collect(),
    });
    open(&rig, &runtime).unwrap();
    assert_eq!(
        runtime.state().services[0].image,
        "sha256:feed",
        "the image that ctxloom built"
    );
}

#[test]
fn a_recorded_image_of_another_program_than_the_pin_is_not_started_and_says_what_to_run() {
    let rig = rig();
    let runtime = podman(&rig);
    // The pin was raised after the image was built: the recorded image holds the old program.
    the_proxy_image(
        &rig,
        &runtime,
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    );
    let failed = open(&rig, &runtime).err().unwrap();
    assert_eq!(
        failed,
        WayFailure::Proxy(ProxyError::ProgramDiffers {
            proxy: "stand-in".into(),
            expected: PROGRAM_SHA.into(),
            found: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
        })
    );
    assert!(runtime.state().calls.is_empty(), "nothing was made");
}

#[test]
fn a_recorded_image_with_no_checksum_label_is_not_the_pinned_program_either() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    runtime.state().images[0].labels.remove(LABEL_PROXY_SHA256);
    let failed = open(&rig, &runtime).err().unwrap();
    assert!(
        matches!(failed, WayFailure::Proxy(ProxyError::ProgramDiffers { .. })),
        "{failed:?}"
    );
}

#[test]
fn with_no_image_recorded_a_lookalike_is_not_started_and_nothing_is_made() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    rig.fakes.images.ids.lock().unwrap().clear();
    let failed = open(&rig, &runtime).err().unwrap();
    assert!(
        matches!(failed, WayFailure::Proxy(ProxyError::ProgramMissing { .. })),
        "{failed:?}"
    );
    assert!(runtime.state().calls.is_empty());
}

#[test]
fn a_recorded_id_that_the_runtime_no_longer_has_is_missing_too() {
    let rig = rig();
    let runtime = podman(&rig);
    container_ports::RecordedImages::record(
        &*rig.fakes.images,
        Runtime::Podman,
        "stand-in",
        "sha256:gone",
    )
    .unwrap();
    let failed = open(&rig, &runtime).err().unwrap();
    assert!(
        matches!(failed, WayFailure::Proxy(ProxyError::ProgramMissing { .. })),
        "{failed:?}"
    );
}

#[test]
fn building_records_the_id_of_what_was_built() {
    let rig = rig();
    let runtime = podman(&rig);
    let built = rig
        .containers
        .build_proxy(&*runtime, &mut |_| {}, &mut |_| {})
        .unwrap();
    assert_eq!(
        container_ports::RecordedImages::recorded(&*rig.fakes.images, Runtime::Podman, "stand-in")
            .unwrap(),
        Some(built.id)
    );
}

#[test]
fn an_unknown_proxy_is_refused_naming_the_known_ones_and_never_replaced() {
    let mut rig = rig();
    rig.containers.way.settings.proxy = Some("smokscreen".to_owned());
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    assert_eq!(
        open(&rig, &runtime).err().unwrap(),
        WayFailure::Proxy(ProxyError::Unknown {
            name: "smokscreen".into(),
            known: "stand-in".into()
        })
    );
}

#[test]
fn an_entry_of_the_settings_that_the_adapter_does_not_understand_refuses_the_start_and_leaves_nothing(
) {
    let mut rig = rig();
    rig.containers
        .way
        .settings
        .own
        .insert("verbose".into(), serde_json::json!(true));
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    let failed = open(&rig, &runtime).err().unwrap();
    assert!(
        matches!(
            failed,
            WayFailure::Proxy(ProxyError::EntryNotUnderstood { .. })
        ),
        "{failed:?}"
    );
    let state = runtime.state();
    assert!(state.services.is_empty());
    assert_eq!(
        state
            .removed
            .iter()
            .filter(|t| t.kind == Kind::Network)
            .count(),
        2,
        "both networks went"
    );
}

#[test]
fn files_that_are_not_read_back_as_written_stop_the_start_and_go_with_the_networks() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    rig.fakes
        .files
        .altered
        .lock()
        .unwrap()
        .insert("config".into(), "changed".into());
    let failed = open(&rig, &runtime).err().unwrap();
    assert_eq!(
        failed,
        WayFailure::Proxy(ProxyError::FileDiffers {
            proxy: "stand-in".into(),
            file: "config".into()
        })
    );
    assert!(runtime.state().services.is_empty());
    assert_eq!(
        rig.fakes.files.dropped.lock().unwrap().len(),
        1,
        "the directory of the files went"
    );
}

#[test]
fn a_proxy_that_does_not_say_it_is_ready_ends_the_start_with_its_last_words_and_leaves_nothing() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    runtime.state().ready = false;
    runtime.state().logs.insert(
        "ctxloom-next-o1-proxy".into(),
        "starting\nbind: cannot assign requested address\n".into(),
    );
    let failed = open(&rig, &runtime).err().unwrap();
    assert_eq!(
        failed,
        WayFailure::App(AppError::WayDidNotStart {
            proxy: "stand-in".into(),
            last: "bind: cannot assign requested address".into()
        })
    );
    let state = runtime.state();
    assert_eq!(
        state.removed.len(),
        3,
        "the proxy's box and both networks: {:?}",
        state.removed
    );
}

#[test]
fn closing_removes_the_proxy_first_then_the_networks_then_its_files_and_each_carries_the_owner() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    let way = open(&rig, &runtime).unwrap();
    rig.containers.close_way(&*runtime, &way).unwrap();
    let state = runtime.state();
    let removed: Vec<(Kind, &str)> = state
        .removed
        .iter()
        .map(|t| (t.kind, t.name.as_str()))
        .collect();
    assert_eq!(
        removed,
        vec![
            (Kind::Container, "ctxloom-next-o1-proxy"),
            (Kind::Network, "ctxloom-next-o1-in"),
            (Kind::Network, "ctxloom-next-o1-out"),
        ]
    );
    assert!(state.removed.iter().all(|t| t.owner == "o1"));
    assert_eq!(
        rig.fakes.files.dropped.lock().unwrap().as_slice(),
        [PathBuf::from("/run-files/o1/1")]
    );
}

#[test]
fn the_control_run_is_the_same_way_with_one_part_of_the_wall_taken_away() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    rig.containers
        .open_weakened(&*runtime, "o1", &spec(), Weakening::PrivateRangesAllowed)
        .unwrap();
    let put = rig.fakes.files.put.lock().unwrap();
    assert!(put[0][0].text.contains("weakened true"));
}

#[test]
fn what_the_proxy_tells_of_its_connections_is_kept_once_each_however_often_it_is_read() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    let way = open(&rig, &runtime).unwrap();
    runtime.state().logs.insert(
        "ctxloom-next-o1-proxy".into(),
        "c1 crates.io 443 allowed\nc2 192.168.1.1 80 refused\nnot a connection\n".into(),
    );
    assert_eq!(
        rig.containers.keep_record(&*runtime, &way, "run1").unwrap(),
        2
    );
    assert_eq!(
        rig.containers.keep_record(&*runtime, &way, "run1").unwrap(),
        2
    );
    let kept = rig.fakes.records.kept.lock().unwrap();
    assert_eq!(kept["run1"].len(), 2);
    assert_eq!(kept["run1"][1].server_address, "192.168.1.1");
}

#[test]
fn the_proxys_image_is_built_from_the_pinned_release_with_its_checksum_in_a_label_and_no_agent_label(
) {
    let rig = rig();
    let runtime = podman(&rig);
    let built = rig
        .containers
        .build_proxy(&*runtime, &mut |_| {}, &mut |_| {})
        .unwrap();
    assert_eq!(built.tags, vec!["ctxloom-next-proxy-stand-in:0.1"]);
    let state = runtime.state();
    let build = &state.builds[0];
    assert_eq!(
        build.containerfile,
        container_ports::Containerfile::Path("/fetched/Containerfile".into())
    );
    assert_eq!(
        build.context,
        container_ports::BuildContext::Folder("/fetched".into())
    );
    let labels: Vec<&str> = build.labels.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        labels.contains(&LABEL_PROXY) && labels.contains(&LABEL_PROXY_SHA256),
        "{labels:?}"
    );
    // The check takes the newest image that carries the agent's label for its box: this one must never be it.
    assert!(
        !labels.contains(&container_ports::LABEL_IMAGE),
        "{labels:?}"
    );
    assert_eq!(
        rig.fakes.releases.fetched.lock().unwrap()[0]
            .0
            .program
            .sha256,
        PROGRAM_SHA
    );
    assert_eq!(
        rig.fakes.files.dropped.lock().unwrap().len(),
        1,
        "what the build read goes"
    );
}

#[test]
fn a_release_that_is_not_the_pinned_one_builds_nothing() {
    let rig = rig();
    let runtime = podman(&rig);
    *rig.fakes.releases.refuse.lock().unwrap() = Some(ProxyError::ChecksumDiffers {
        what: "the archive".into(),
        expected: "a".into(),
        found: "b".into(),
    });
    let failed = rig
        .containers
        .build_proxy(&*runtime, &mut |_| {}, &mut |_| {})
        .err()
        .unwrap();
    assert!(matches!(
        failed,
        WayFailure::Proxy(ProxyError::ChecksumDiffers { .. })
    ));
    assert!(runtime.state().builds.is_empty());
}

#[test]
fn no_free_range_in_the_pool_is_said() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    runtime.state().subnets = vec!["10.231.0.0/16".to_owned()];
    assert_eq!(
        open(&rig, &runtime).err().unwrap(),
        WayFailure::Rules(RulesError::NoFreeRange)
    );
    assert!(runtime.state().networks.is_empty());
}

#[test]
fn a_way_whose_record_cannot_be_kept_is_not_closed_and_the_failure_is_said() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    let way = open(&rig, &runtime).unwrap();
    *rig.fakes.records.full.lock().unwrap() = true;
    let failed = rig.containers.close_way(&*runtime, &way).err().unwrap();
    assert!(
        matches!(failed, WayFailure::Runtime(RuntimeError::Files { .. })),
        "{failed:?}"
    );
    assert!(
        runtime.state().removed.is_empty(),
        "the proxy and the networks stay: {:?}",
        runtime.state().removed
    );
    // When the disk has room again, it goes, and the record is kept first.
    *rig.fakes.records.full.lock().unwrap() = false;
    runtime.state().logs.insert(
        "ctxloom-next-o1-proxy".into(),
        "c1 crates.io 443 allowed\n".into(),
    );
    rig.containers.close_way(&*runtime, &way).unwrap();
    assert_eq!(rig.fakes.records.kept.lock().unwrap()["o1"].len(), 1);
    assert_eq!(runtime.state().removed.len(), 3);
}

#[test]
fn the_record_is_kept_before_the_box_goes_not_after() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    let way = open(&rig, &runtime).unwrap();
    runtime.state().logs.insert(
        "ctxloom-next-o1-proxy".into(),
        "c1 crates.io 443 allowed\n".into(),
    );
    rig.containers.close_way(&*runtime, &way).unwrap();
    // The proxy is stopped, then its log is read (a box that is still running may still add to it), then it is removed: the fake has
    // no log for a box that was removed.
    let calls = runtime.state().calls.clone();
    let at = |word: &str| calls.iter().rposition(|c| c == word).unwrap();
    let first_remove = calls.iter().position(|c| c == "remove").unwrap();
    assert!(
        at("kill") < at("logs") && at("logs") < first_remove,
        "{calls:?}"
    );
    assert_eq!(runtime.state().killed, vec!["ctxloom-next-o1-proxy"]);
    assert_eq!(
        rig.fakes.records.kept.lock().unwrap()["o1"][0].server_address,
        "crates.io"
    );
}

#[test]
fn what_a_killed_run_left_has_its_proxys_record_kept_before_clean_up_removes_it() {
    let rig = rig();
    let runtime = podman(&rig);
    runtime.state().leftovers = vec![
        container_ports::fakes::leftover_container("dead"),
        container_ports::fakes::leftover_network("dead"),
    ];
    let thing = runtime.state().leftovers[0].clone();
    runtime.state().logs.insert(
        thing.id.clone(),
        "c1 crates.io 443 allowed\nc2 192.168.1.1 80 refused\n".into(),
    );
    // Its name ends as a proxy's does.
    let proxy = container_ports::Labelled {
        name: "ctxloom-next-dead-proxy".into(),
        ..thing
    };
    runtime.state().leftovers[0] = proxy.clone();
    rig.containers
        .keep_before_removal(&*runtime, &proxy)
        .unwrap();
    assert_eq!(rig.fakes.records.kept.lock().unwrap()["dead"].len(), 2);
    // A box that is no proxy's has no record to keep.
    let other = container_ports::Labelled {
        name: "ctxloom-next-dead-via-p".into(),
        ..proxy
    };
    rig.containers
        .keep_before_removal(&*runtime, &other)
        .unwrap();
}

#[test]
fn a_proxy_that_says_it_is_ready_and_does_not_serve_ends_the_start() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    runtime.state().on_box = Some(Box::new(|_| {
        Ok(container_ports::BoxOutcome {
            exit: Some(0),
            stdout: "notserved: no connection\n".into(),
            stderr: String::new(),
        })
    }));
    let failed = open(&rig, &runtime).err().unwrap();
    assert!(
        matches!(&failed, WayFailure::App(AppError::WayDidNotStart { last, .. }) if last.contains("did not serve")),
        "{failed:?}"
    );
    assert!(
        runtime.state().removed.len() >= 3,
        "nothing of it is left: {:?}",
        runtime.state().removed
    );
}

#[test]
fn the_probe_is_made_on_the_closed_network_from_the_image_it_is_given() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    open(&rig, &runtime).unwrap();
    let state = runtime.state();
    let probe = state
        .boxes
        .iter()
        .find(|b| b.name.ends_with("-probe"))
        .expect("a probe");
    assert_eq!(probe.image, "sha256:base");
    assert!(matches!(&probe.network, BoxNetwork::Closed(n) if n.name().ends_with("-in")));
    assert_eq!(
        state
            .calls
            .iter()
            .rfind(|c| *c != "logs")
            .map(String::as_str),
        Some("run_box"),
        "the probe is the last thing of the start"
    );
}

#[test]
fn a_refusal_that_is_no_taken_range_is_the_answer_and_is_not_tried_again_and_nothing_stays() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    runtime.state().refuse_networks =
        vec!["network name ctxloom-next-o1-in already exists".to_owned()];
    let failed = open(&rig, &runtime).err().unwrap();
    assert!(
        matches!(failed, WayFailure::Runtime(RuntimeError::Refused { ref last, .. }) if last.contains("already exists")),
        "{failed:?}"
    );
    assert_eq!(
        runtime
            .state()
            .calls
            .iter()
            .filter(|c| *c == "make_network")
            .count(),
        1
    );
    // A network whose make failed after it was made is removed by its name.
    assert_eq!(runtime.state().removed.len(), 1);
}

#[test]
fn a_leftover_proxy_while_the_settings_name_an_unknown_proxy_stays_and_says_why() {
    let rig = rig();
    let runtime = podman(&rig);
    let proxy = container_ports::Labelled {
        name: "ctxloom-next-dead-proxy".into(),
        ..container_ports::fakes::leftover_container("dead")
    };
    // A setting that names no adapter: what the proxy of that box told cannot be read, and the box is not to go without it.
    let mut containers = rig.containers;
    containers.way.settings.proxy = Some("nobody".into());
    let kept = containers.keep_before_removal(&*runtime, &proxy);
    let why = kept.expect_err("not kept, so not removed");
    assert!(why.contains("nobody"), "{why}");
}

#[test]
fn the_starts_own_probe_is_no_connection_of_the_run_and_stands_in_no_record() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    // The probe asks for the metadata address and the proxy tells of it, as it does of every connection.
    runtime.state().said_when_run = vec![(
        "-probe".into(),
        "ctxloom-next-o1-proxy".into(),
        "p0 169.254.169.254 80 refused".into(),
    )];
    let way = open(&rig, &runtime).unwrap();
    // The agent asks for the same address later: that one is the run's.
    runtime
        .state()
        .logs
        .get_mut("ctxloom-next-o1-proxy")
        .unwrap()
        .push_str("c1 169.254.169.254 80 refused\nc2 crates.io 443 allowed\n");
    rig.containers.close_way(&*runtime, &way).unwrap();
    let kept = rig.fakes.records.kept.lock().unwrap()["o1"]
        .iter()
        .map(|c| c.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(kept, vec!["c1", "c2"], "all but the probe's own connection");
}

/// A proxy that a killed command left: its owner is gone, and its log tells of a connection.
fn a_proxy_left_behind(rig: &Rig, runtime: &FakeRuntime) {
    let thing = container_ports::Labelled {
        name: "ctxloom-next-dead-proxy".into(),
        ..container_ports::fakes::leftover_container("dead")
    };
    runtime
        .state()
        .logs
        .insert(thing.id.clone(), "c1 crates.io 443 allowed\n".into());
    runtime.state().leftovers = vec![thing];
    rig.owners.gone.lock().unwrap().insert("dead".into());
}

fn its_record_was_kept_and_it_is_gone(rig: &Rig, runtime: &FakeRuntime, command: &str) {
    let kept = rig.fakes.records.kept.lock().unwrap();
    assert_eq!(
        kept.get("dead").map(Vec::len),
        Some(1),
        "{command}: the record of what it left was kept before the box went"
    );
    assert!(
        runtime.state().leftovers.is_empty(),
        "{command}: and it is cleared"
    );
}

#[test]
fn build_check_and_the_build_of_the_proxy_each_keep_the_record_of_a_proxy_that_they_clear() {
    // Each command clears what an earlier one left, and each hands the keeping of the record to the clearing: a command that cleared
    // without it would lose what the proxy told.
    let request = BuildRequest {
        programs: vec![],
        own_base: "FROM scratch\n".into(),
        own_image: true,
        runtime: None,
        ctxloom_version: "t".into(),
    };
    {
        let rig = rig();
        let runtime = podman(&rig);
        a_proxy_left_behind(&rig, &runtime);
        rig.containers
            .build(&request, &mut |_| {}, &mut |_| {})
            .unwrap();
        its_record_was_kept_and_it_is_gone(&rig, &runtime, "build");
    }
    {
        let rig = rig();
        let runtime = podman(&rig);
        a_proxy_left_behind(&rig, &runtime);
        rig.containers.check(None, &FakeBeacons::default()).unwrap();
        its_record_was_kept_and_it_is_gone(&rig, &runtime, "check");
    }
    {
        let rig = rig();
        let runtime = podman(&rig);
        a_proxy_left_behind(&rig, &runtime);
        rig.containers
            .build_proxy_image(None, &mut |_| {}, &mut |_| {})
            .unwrap();
        its_record_was_kept_and_it_is_gone(&rig, &runtime, "build --proxy");
    }
}

#[test]
fn a_proxy_that_ended_is_made_again_where_it_was_and_one_that_cannot_be_made_is_a_failure() {
    let rig = rig();
    let runtime = podman(&rig);
    the_proxy_image(&rig, &runtime, PROGRAM_SHA);
    let way = open(&rig, &runtime).unwrap();
    assert!(rig.containers.proxy_alive(&*runtime, &way));
    // It ends on its own.
    runtime.state().stopped.insert(way.proxy_box.clone());
    assert!(!rig.containers.proxy_alive(&*runtime, &way));
    let before = runtime.state().services[0].clone();
    rig.containers
        .restart_proxy(&*runtime, &way, &spec())
        .unwrap();
    assert!(rig.containers.proxy_alive(&*runtime, &way));
    {
        let state = runtime.state();
        // The same box, at the same address on the same networks, with the same files: the agent's settings name that address.
        assert_eq!(state.services.len(), 2);
        assert_eq!(state.services[1], before);
        assert!(state.removed.iter().any(|t| t.name == way.proxy_box));
    }
    // A box that does not say that it is ready is a failure, which the caller counts.
    runtime.state().stopped.insert(way.proxy_box.clone());
    runtime.state().ready = false;
    assert!(rig
        .containers
        .restart_proxy(&*runtime, &way, &spec())
        .is_err());
}
