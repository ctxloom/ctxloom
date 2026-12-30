//! What the two runtimes say, in the shapes that they say it.

use std::net::Ipv4Addr;

use super::*;

#[test]
fn a_docker_image_has_its_id_with_the_digests_name_and_its_labels_in_its_config() {
    let text = r#"[{"Id": "sha256:aa11", "RepoTags": ["ctxloom-next-base:own"], "Created": "2026-12-29T20:06:44.97Z",
        "Size": 123, "Config": {"Labels": {"io.ctxloom.next.image": "base"}}}]"#;
    let facts = images(text).unwrap();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].id, "sha256:aa11");
    assert_eq!(facts[0].size, 123);
    assert_eq!(facts[0].tags, vec!["ctxloom-next-base:own"]);
    assert_eq!(facts[0].labels["io.ctxloom.next.image"], "base");
}

#[test]
fn a_podman_image_has_a_bare_id_that_is_given_the_digests_name() {
    let text = r#"[{"Id": "bb22", "RepoTags": ["localhost/x:1"], "Created": "2026-12-29T20:06:44Z", "Size": 5,
        "Labels": {"a": "b"}, "Config": {"Labels": null}}]"#;
    let facts = images(text).unwrap();
    assert_eq!(facts[0].id, "sha256:bb22");
    assert_eq!(facts[0].labels["a"], "b");
}

#[test]
fn an_image_without_a_size_or_an_id_is_not_taken_for_one() {
    assert!(images(r#"[{"Id": "x"}]"#).is_err());
    assert!(images(r#"[{"Size": 1}]"#).is_err());
    assert!(images("not json").is_err());
}

#[test]
fn a_docker_network_says_its_gateway_in_its_ipam() {
    let text = r#"[{"IPAM": {"Config": [{"Subnet": "172.17.0.0/16", "Gateway": "172.17.0.1"}]}}]"#;
    let facts = network(text).unwrap();
    assert_eq!(facts.gateway, Some(Ipv4Addr::new(172, 17, 0, 1)));
    assert_eq!(facts.subnet, "172.17.0.0/16");
}

#[test]
fn a_podman_network_says_it_in_its_subnets() {
    let text = r#"[{"subnets": [{"subnet": "10.88.0.0/16", "gateway": "10.88.0.1"}]}]"#;
    assert_eq!(
        network(text).unwrap().gateway,
        Some(Ipv4Addr::new(10, 88, 0, 1))
    );
}

#[test]
fn a_network_that_has_no_gateway_has_the_first_address_of_its_range_for_the_one_it_would_have() {
    let text = r#"[{"IPAM": {"Config": [{"Subnet": "172.20.5.0/24"}]}}]"#;
    assert_eq!(
        network(text).unwrap().gateway,
        Some(Ipv4Addr::new(172, 20, 5, 1))
    );
    let masked = r#"[{"IPAM": {"Config": [{"Subnet": "10.99.7.77/20"}]}}]"#;
    assert_eq!(
        network(masked).unwrap().gateway,
        Some(Ipv4Addr::new(10, 99, 0, 1))
    );
}

#[test]
fn a_thing_is_read_from_the_line_that_the_inspect_template_makes() {
    let line = r#"{"id":"abc","name":"/ctxloom-next-x","labels":{"io.ctxloom.next.owner":"o1"}}"#;
    let thing = thing(line).unwrap();
    assert_eq!(
        (thing.id.as_str(), thing.name.as_str()),
        ("abc", "ctxloom-next-x")
    );
    assert_eq!(thing.labels["io.ctxloom.next.owner"], "o1");
    assert!(super::thing(r#"{"name":"x"}"#).is_err());
}

#[test]
fn a_thing_with_no_labels_has_none() {
    assert!(thing(r#"{"id":"a","name":"n","labels":null}"#)
        .unwrap()
        .labels
        .is_empty());
}

#[test]
fn every_range_of_a_docker_or_a_podman_network_is_read_and_a_range_of_ipv6_is_left_out() {
    let docker = r#"[{"IPAM": {"Config": [{"Subnet": "172.17.0.0/16", "Gateway": "172.17.0.1"}, {"Subnet": "fd00::/64"}]}},
        {"IPAM": {"Config": null}}]"#;
    assert_eq!(subnets(docker).unwrap(), vec!["172.17.0.0/16"]);
    let podman = r#"[{"subnets": [{"subnet": "10.89.0.0/24", "gateway": "10.89.0.1"}, {"subnet": "fd01::/64"}]}]"#;
    assert_eq!(subnets(podman).unwrap(), vec!["10.89.0.0/24"]);
    assert!(subnets("nonsense").is_err());
}

mod made {
    use container_ports::{NetworkKind, Runtime};

    use super::super::{env_names, env_refused, network_is};

    const DOCKER_CLOSED: &str = r#"[{"Internal": true, "Options": {"com.docker.network.bridge.gateway_mode_ipv4": "isolated"}}]"#;
    const DOCKER_IGNORED: &str = r#"[{"Internal": true, "Options": {}}]"#;
    const DOCKER_OUT: &str = r#"[{"Internal": false, "Options": {}}]"#;
    const PODMAN_CLOSED: &str = r#"[{"internal": true, "dns_enabled": false}]"#;
    const PODMAN_DNS: &str = r#"[{"internal": true, "dns_enabled": true}]"#;
    const PODMAN_OUT: &str = r#"[{"internal": false, "dns_enabled": true}]"#;

    #[test]
    fn a_closed_network_is_what_was_asked_only_if_it_is_internal_and_the_options_are_in_force() {
        assert!(network_is(Runtime::Docker, NetworkKind::Closed, DOCKER_CLOSED).is_ok());
        assert!(network_is(Runtime::Podman, NetworkKind::Closed, PODMAN_CLOSED).is_ok());
        // An option that the runtime passed over without a word.
        assert!(network_is(Runtime::Docker, NetworkKind::Closed, DOCKER_IGNORED).is_err());
        assert!(network_is(Runtime::Podman, NetworkKind::Closed, PODMAN_DNS).is_err());
        // One that leads out is no closed one.
        assert!(network_is(Runtime::Docker, NetworkKind::Closed, DOCKER_OUT).is_err());
        assert!(network_is(Runtime::Podman, NetworkKind::Closed, PODMAN_OUT).is_err());
    }

    #[test]
    fn the_control_with_the_hole_is_internal_without_the_options_and_the_outward_one_is_not_internal(
    ) {
        assert!(network_is(Runtime::Docker, NetworkKind::ClosedWithHole, DOCKER_IGNORED).is_ok());
        assert!(network_is(Runtime::Podman, NetworkKind::ClosedWithHole, PODMAN_DNS).is_ok());
        assert!(network_is(Runtime::Docker, NetworkKind::ClosedWithHole, DOCKER_OUT).is_err());
        assert!(network_is(Runtime::Docker, NetworkKind::Outward, DOCKER_OUT).is_ok());
        assert!(network_is(Runtime::Podman, NetworkKind::Outward, PODMAN_OUT).is_ok());
        assert!(network_is(Runtime::Docker, NetworkKind::Outward, DOCKER_CLOSED).is_err());
        // A runtime that does not say is not taken for yes.
        assert!(network_is(Runtime::Docker, NetworkKind::Outward, "[{}]").is_err());
    }

    #[test]
    fn a_box_may_have_what_a_runtime_and_an_image_put_in_and_no_variable_that_names_a_proxy() {
        let names = env_names(r#"["PATH=/bin","HTTP_PROXY=http://x","https_proxy=y","container=podman","LD_PRELOAD=/x"]"#).unwrap();
        assert_eq!(
            env_refused(&names),
            vec!["HTTP_PROXY", "https_proxy", "LD_PRELOAD"]
        );
        assert!(env_refused(&env_names("null").unwrap()).is_empty());
        assert!(env_refused(
            &env_names(r#"["PATH=/bin","HOSTNAME=a","HOME=/","TERM=xterm"]"#).unwrap()
        )
        .is_empty());
    }
}
