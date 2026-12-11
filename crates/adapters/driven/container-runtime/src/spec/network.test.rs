//! The network value of an agent's spec: the host loopback ports a container
//! may reach. The default is no forward at all; a listed port renders as one
//! pasta `-T` and nothing else is ever forwarded.

use coded_diagnostic::Diagnostic;
use isolation_ports::{Chosen, LayerMounts, MountPlan, ProjectMaps, Protected};

use super::*;
use crate::spec::{AgentSpec, Cli, ContainerSpec, Flavour, Ids, Ownership, SpecRefusal, Why};

const DAEMON_PORT: u16 = 42657;

fn plan() -> MountPlan {
    MountPlan::default()
}

fn spec_with(
    cli: Cli,
    ownership: Ownership,
    network: Network,
) -> Result<ContainerSpec, SpecRefusal> {
    ContainerSpec::agent(AgentSpec {
        cli,
        ownership,
        user: Ids {
            uid: 1000,
            gid: 1000,
        },
        selinux_enforcing: false,
        name: "ctxloom-amber-owl".to_string(),
        run: "run1".to_string(),
        session: "sess1".to_string(),
        home: "/h/.ctxloom".to_string(),
        image: "ctxloom-agent:latest".to_string(),
        workdir: "/w/p".to_string(),
        program: "opencode".to_string(),
        args: vec![],
        env: vec![],
        literal_env: vec![],
        plan: plan(),
        cover: None,
        interactive: true,
        tty: false,
        network,
        daemon_ports: vec![DAEMON_PORT],
    })
}

fn podman(network: Network) -> ContainerSpec {
    spec_with(Cli::Podman, Ownership::Rootless, network).expect("a spec")
}

fn ports(list: &[u16]) -> Network {
    Network::host_ports(list.to_vec())
}

fn chosen() -> Chosen {
    Chosen {
        maps: ProjectMaps::empty(),
        layers: LayerMounts::empty(),
    }
}

fn argv_text(spec: &ContainerSpec) -> String {
    spec.argv(Flavour::Linux).as_slice().join(" ")
}

fn judged(spec: &ContainerSpec) -> Result<(), crate::spec::Violation> {
    spec.validate(&chosen(), &Protected::empty())
}

fn judged_argv(spec: &ContainerSpec, argv: &[&str]) -> Result<(), crate::spec::Violation> {
    let argv: Vec<String> = argv.iter().map(ToString::to_string).collect();
    spec.validate_argv(&argv, &chosen(), &Protected::empty())
}

/// The default network on rootless podman names the pasta mode explicitly and forwards no
/// ports.
#[test]
fn test_default_network_on_rootless_podman_states_pasta_with_no_forward() {
    let text = argv_text(&podman(Network::default()));
    assert!(text.contains("--network pasta "), "{text}");
    assert!(!text.contains("-T"), "{text}");
}

/// The default network on docker renders no network flag.
#[test]
fn test_docker_default_network_renders_no_network_flag() {
    let spec = spec_with(Cli::Docker, Ownership::Rootless, Network::default()).expect("a spec");
    assert!(!argv_text(&spec).contains("--network"));
}

/// A rootless podman argv with its network flag removed is refused, since the mode must be
/// stated.
#[test]
fn test_rootless_podman_argv_without_its_network_mode_is_refused() {
    let spec = podman(Network::default());
    let mut argv: Vec<String> = spec.argv(Flavour::Linux).as_slice().to_vec();
    let at = argv.iter().position(|w| w == "--network").expect("flag");
    argv.drain(at..at + 2);
    let found = spec
        .validate_argv(&argv, &chosen(), &Protected::empty())
        .expect_err("refused");
    assert_eq!(found.why, Why::NetworkNotThePlans);
}

/// slirp4netns in place of the planned network mode is refused, naming it.
#[test]
fn test_slirp4netns_is_refused_in_place_of_the_stated_mode() {
    let spec = podman(Network::default());
    let found = judged_argv(&spec, &["create", "--network", "slirp4netns"]).expect_err("refused");
    assert_eq!(found.why, Why::NetworkNotThePlans);
    assert_eq!(found.token, "slirp4netns");
}

/// A network listing no host ports is the default network.
#[test]
fn test_no_listed_port_is_the_default_network() {
    assert_eq!(Network::host_ports(Vec::new()), Network::default());
}

/// One listed host port renders as exactly one pasta -T forward.
#[test]
fn test_one_listed_port_renders_one_pasta_forward() {
    let text = argv_text(&podman(ports(&[11434])));
    assert!(text.contains("--network pasta:-T,11434 "), "{text}");
}

/// Each listed host port renders its own -T forward, in the order listed.
#[test]
fn test_each_listed_port_renders_its_own_forward_in_order() {
    let text = argv_text(&podman(ports(&[11434, 8080])));
    assert!(text.contains("--network pasta:-T,11434,-T,8080 "), "{text}");
    assert_eq!(text.matches("-T,").count(), 2, "{text}");
}

/// A spec listing a host port passes validation.
#[test]
fn test_a_listed_port_validates() {
    assert_eq!(judged(&podman(ports(&[11434]))), Ok(()));
}

/// The default network passes validation.
#[test]
fn test_the_default_network_validates() {
    assert_eq!(judged(&podman(Network::default())), Ok(()));
}

/// The rendered argv never contains host networking, whatever ports are listed.
#[test]
fn test_host_networking_is_never_rendered() {
    for network in [Network::default(), ports(&[11434]), ports(&[1, 65535])] {
        let text = argv_text(&podman(network));
        assert!(!text.contains("host"), "{text}");
    }
}

/// Host networking, loopback mapping, extra forwards and slirp4netns are refused in any argv,
/// whether the spec lists ports or not.
#[test]
fn test_host_networking_flags_are_refused_whatever_the_spec_lists() {
    for spec in [podman(Network::default()), podman(ports(&[11434]))] {
        for extra in [
            vec!["--network", "host"],
            vec!["--network=host"],
            vec!["--net", "host"],
            vec!["--network", "pasta:--map-host-loopback,169.254.1.2"],
            vec!["--network", "pasta:-T,11434,-T,5432"],
            vec!["--network", "slirp4netns"],
        ] {
            let mut argv: Vec<String> = spec.argv(Flavour::Linux).as_slice().to_vec();
            argv.retain(|w| w != "--network" && !w.starts_with("pasta:"));
            let mut at = vec![argv[0].clone()];
            at.extend(extra.iter().map(ToString::to_string));
            at.extend(argv[1..].iter().cloned());
            assert!(
                spec.validate_argv(&at, &chosen(), &Protected::empty())
                    .is_err(),
                "{extra:?}"
            );
        }
    }
}

/// A forward for a port the spec does not list is refused, naming the network token.
#[test]
fn test_an_unlisted_port_added_to_the_argv_is_refused() {
    let spec = podman(ports(&[11434]));
    let found = judged_argv(
        &spec,
        &[
            "create",
            "--network",
            "pasta:-T,11434,-T,5432",
            "--pull=never",
        ],
    )
    .expect_err("refused");
    assert_eq!(found.why, Why::NetworkNotThePlans);
    assert_eq!(found.token, "pasta:-T,11434,-T,5432");
}

/// A forward on a spec that lists no ports is refused.
#[test]
fn test_a_forward_on_a_spec_listing_none_is_refused() {
    let spec = podman(Network::default());
    let found =
        judged_argv(&spec, &["create", "--network", "pasta:-T,11434"]).expect_err("refused");
    assert_eq!(found.why, Why::NetworkNotThePlans);
}

/// The network flag given twice is refused, so a second flag cannot override the first.
#[test]
fn test_the_network_flag_given_twice_is_refused() {
    let spec = podman(ports(&[11434]));
    let mut argv: Vec<String> = spec.argv(Flavour::Linux).as_slice().to_vec();
    let at = argv.iter().position(|w| w == "--network").expect("flag");
    let again = argv[at..at + 2].to_vec();
    argv.splice(at..at, again);
    let found = spec
        .validate_argv(&argv, &chosen(), &Protected::empty())
        .expect_err("refused");
    assert_eq!(found.why, Why::NetworkNotThePlans);
}

/// Forwarding the daemon's own port is refused, so a container cannot reach the daemon
/// through a forward.
#[test]
fn test_the_daemons_own_port_is_refused_by_validate() {
    let spec = podman(ports(&[11434, DAEMON_PORT]));
    let found = judged(&spec).expect_err("refused");
    assert_eq!(found.why, Why::HostPortIsTheDaemons);
    assert_eq!(found.token, DAEMON_PORT.to_string());
    assert_eq!(found.code(), "container-runtime-spec-not-contained");
}

/// Port zero is refused as an invalid host port.
#[test]
fn test_port_zero_is_refused_by_validate() {
    let found = judged(&podman(ports(&[0]))).expect_err("refused");
    assert_eq!(found.why, Why::HostPortInvalid);
    assert_eq!(found.token, "0");
}

/// A port listed twice is refused as invalid.
#[test]
fn test_a_port_listed_twice_is_refused_by_validate() {
    let found = judged(&podman(ports(&[11434, 11434]))).expect_err("refused");
    assert_eq!(found.why, Why::HostPortInvalid);
    assert_eq!(found.token, "11434");
}

/// Listing host ports on docker is refused when the spec is built, since only rootless podman
/// can forward them.
#[test]
fn test_listed_ports_on_docker_are_refused_at_build() {
    let refused = spec_with(Cli::Docker, Ownership::Rootless, ports(&[11434]));
    assert_eq!(refused, Err(SpecRefusal::HostPortsNeedRootlessPodman));
}

/// Listing host ports on rootful podman is refused at build for the same reason.
#[test]
fn test_listed_ports_on_rootful_podman_are_refused_at_build() {
    let refused = spec_with(Cli::Podman, Ownership::Rootful, ports(&[11434]));
    assert_eq!(refused, Err(SpecRefusal::HostPortsNeedRootlessPodman));
}
