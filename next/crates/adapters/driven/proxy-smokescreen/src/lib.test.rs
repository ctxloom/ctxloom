//! The adapter's words: what it writes for a run, what it refuses, and how it reads the log of the released program (lines taken from
//! a real run of v1.0.1 on podman, 30 December 2026).

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use container_ports::{Outcome, PlanFile, ProxyAdapter, ProxyError, ProxyNeeds, Sites, Weakening};
use serde_json::{json, Value};

use super::*;

fn needs(sites: Sites) -> ProxyNeeds {
    ProxyNeeds {
        listen: "10.231.7.18".parse::<Ipv4Addr>().unwrap(),
        port: 4750,
        deny_ranges: vec!["::/0".to_owned(), "81.2.69.142/32".to_owned()],
        sites,
        own: BTreeMap::new(),
    }
}

fn file(plan: &container_ports::ProxyPlan, name: &str) -> Value {
    let found = plan.files.iter().find(|f| f.name == name).expect(name);
    serde_json::from_str(&found.text).expect("the file is a document that a YAML reader takes")
}

#[test]
fn the_release_is_the_one_that_was_read() {
    let pin = Smokescreen.release();
    assert_eq!(pin.url, "https://github.com/stripe/smokescreen/releases/download/v1.0.1/smokescreen_v1.0.1_linux_amd64.tar.gz");
    assert_eq!(
        pin.archive_sha256,
        "6021eda5f2c95e37c7fc1966debccf3714f8740e2784ed9e9d0087b21a0ccf06"
    );
    assert_eq!(
        pin.program.sha256,
        "e232d546ff7ebdd1effdd084d0b7d92ebbedbdb872d59749f0cfd758749c904a"
    );
    assert_eq!(Smokescreen.name(), "smokescreen");
    assert_eq!(Smokescreen.version(), "1.0.1");
}

#[test]
fn an_open_internet_writes_the_settings_of_the_plan_and_an_acl_that_opens() {
    let plan = Smokescreen.plan(&needs(Sites::Open), None).unwrap();
    let config = file(&plan, "config.yaml");
    assert_eq!(config["ip"], "10.231.7.18");
    assert_eq!(config["port"], 4750);
    assert_eq!(config["network"], "ip4");
    assert_eq!(config["allow_missing_role"], true);
    assert_eq!(config["deny_ranges"], json!(["::/0", "81.2.69.142/32"]));
    assert_eq!(config["idle_timeout"], "15m");
    assert_eq!(config["exit_timeout"], "5s");
    assert_eq!(config["read_header_timeout"], "10s");
    assert_eq!(config["connect_timeout"], "10s");
    assert_eq!(config["dns_timeout"], "5s");
    assert_eq!(config["max_concurrent_connect_tunnels"], 256);
    assert_eq!(config["transport_max_idle_conns"], 32);
    assert_eq!(config["acl_file"], "/etc/smokescreen/acl.yaml");
    let acl = file(&plan, "acl.yaml");
    assert_eq!(
        acl,
        json!({"version": "v1", "services": [], "default": {"name": "agent", "project": "run", "action": "open"}})
    );
    assert_eq!(plan.inside, "/etc/smokescreen");
    assert_eq!(
        plan.command,
        vec!["--config-file", "/etc/smokescreen/config.yaml"]
    );
    assert_eq!(plan.url, "http://10.231.7.18:4750");
}

#[test]
fn a_list_of_sites_enforces() {
    let sites = Sites::only(&["crates.io".to_owned(), "api.anthropic.com".to_owned()]).unwrap();
    let plan = Smokescreen.plan(&needs(sites), None).unwrap();
    assert_eq!(
        file(&plan, "acl.yaml"),
        json!({"version": "v1", "services": [], "default": {
            "name": "agent", "project": "run", "action": "enforce",
            "allowed_domains": ["api.anthropic.com", "crates.io"]}})
    );
}

#[test]
fn nothing_that_lets_more_through_is_ever_written() {
    for sites in [Sites::Open, Sites::only(&["crates.io".to_owned()]).unwrap()] {
        let plan = Smokescreen.plan(&needs(sites), None).unwrap();
        for file in &plan.files {
            for never in [
                "allow_ranges",
                "allow_address",
                "unsafe_",
                "mitm_",
                "statsd_",
                "\"report\"",
                "prometheus",
            ] {
                assert!(!file.text.contains(never), "{} holds {never}", file.name);
            }
        }
        assert!(plan.command.iter().all(|word| !word.contains("unsafe")));
    }
}

#[test]
fn only_the_control_run_takes_the_private_ranges_away() {
    let plan = Smokescreen
        .plan(&needs(Sites::Open), Some(Weakening::PrivateRangesAllowed))
        .unwrap();
    assert!(plan
        .command
        .contains(&"--unsafe-allow-private-ranges".to_owned()));
    let wall = Smokescreen.plan(&needs(Sites::Open), None).unwrap();
    assert!(!wall
        .command
        .contains(&"--unsafe-allow-private-ranges".to_owned()));
}

#[test]
fn an_entry_that_the_adapter_does_not_understand_refuses_the_start_by_name() {
    let mut asked = needs(Sites::Open);
    asked.own.insert("verbose".to_owned(), json!(true));
    assert_eq!(
        Smokescreen.plan(&asked, None),
        Err(ProxyError::EntryNotUnderstood {
            proxy: "smokescreen".to_owned(),
            entry: "container.proxies.smokescreen.verbose".to_owned(),
        })
    );
}

#[test]
fn files_that_are_read_back_as_written_are_taken_and_others_refuse_the_start() {
    let asked = needs(Sites::only(&["crates.io".to_owned()]).unwrap());
    let plan = Smokescreen.plan(&asked, None).unwrap();
    assert_eq!(Smokescreen.verify(&asked, None, &plan.files), Ok(()));

    // A word that the proxy would pass over in silence: the file read back is not what was meant.
    let mut changed = plan.files.clone();
    for f in &mut changed {
        if f.name == "acl.yaml" {
            f.text = f.text.replace("allowed_domains", "alowed_domains");
        }
    }
    assert_eq!(
        Smokescreen.verify(&asked, None, &changed),
        Err(ProxyError::FileDiffers {
            proxy: "smokescreen".to_owned(),
            file: "acl.yaml".to_owned()
        })
    );
    // A file that is not there.
    let missing: Vec<PlanFile> = plan
        .files
        .iter()
        .filter(|f| f.name != "config.yaml")
        .cloned()
        .collect();
    assert_eq!(
        Smokescreen.verify(&asked, None, &missing),
        Err(ProxyError::FileDiffers {
            proxy: "smokescreen".to_owned(),
            file: "config.yaml".to_owned()
        })
    );
}

const ALLOWED_DECISION: &str = r#"{"allow":true,"decision_reason":"default rule policy used","dns_lookup_time_ms":38,"enforce_would_deny":false,"id":"dcq7alsc2c3s73fpcscg","inbound_remote_addr":"10.231.7.1:56584","level":"info","msg":"CANONICAL-PROXY-DECISION","project":"run","proxy_type":"connect","requested_host":"example.com:443","role":"","start_time":"2026-12-30T03:07:03.248551947Z","time":"2026-12-30T03:07:03Z","trace_id":""}"#;
const ALLOWED_CLOSE: &str = r#"{"bytes_in":120,"bytes_out":340,"conn_establish_time_ms":9,"duration":0.004617483,"end_time":"2026-12-30T03:07:03.302420529Z","error":"","id":"dcq7alsc2c3s73fpcscg","inbound_remote_addr":"10.231.7.1:56584","last_activity":"2026-12-30T03:07:03.298404701Z","level":"info","msg":"CANONICAL-PROXY-CN-CLOSE","outbound_local_addr":"10.231.7.18:51104","outbound_remote_addr":"104.20.23.154:443","project":"run","proxy_type":"connect","requested_host":"example.com:443","role":"","start_time":"2026-12-30T03:07:03.248551947Z","time":"2026-12-30T03:07:03Z","trace_id":""}"#;
const REFUSED: &str = r#"{"allow":false,"content_length":149,"decision_reason":"no valid IP found among resolved addresses - 192.168.1.1 denied by rule 'Deny: Private Range'. ","dns_lookup_time_ms":0,"enforce_would_deny":true,"id":"dcq7amkc2c3s73fpcseg","inbound_remote_addr":"10.231.7.6:49584","level":"warning","msg":"CANONICAL-PROXY-DECISION","project":"run","proxy_type":"connect","requested_host":"192.168.1.1:80","role":"","start_time":"2026-12-30T03:07:06.558856998Z","status_code":407,"time":"2026-12-30T03:07:06Z","trace_id":""}"#;
const FAILED: &str = r#"{"allow":true,"content_length":81,"decision_reason":"default rule policy used","dns_lookup_time_ms":47,"enforce_would_deny":false,"error":"lookup 0x7f000001 on 8.8.8.8:53: no such host","id":"dcq7ancc2c3s73fpcsgg","inbound_remote_addr":"10.231.7.10:34012","level":"error","msg":"CANONICAL-PROXY-DECISION","project":"run","proxy_type":"connect","requested_host":"0x7f000001:80","role":"","start_time":"2026-12-30T03:07:09.490215868Z","status_code":502,"time":"2026-12-30T03:07:09Z","trace_id":""}"#;
const START: &str = r#"{"level":"info","msg":"starting","time":"2026-12-30T03:06:48Z"}"#;

#[test]
fn a_connection_that_was_allowed_and_closed_is_kept_with_its_real_address_and_bytes() {
    let log = format!("warn: no statsd addr provided, using noop client\n{START}\n{ALLOWED_DECISION}\n{ALLOWED_CLOSE}\n");
    let kept = Smokescreen.connections(&log);
    assert_eq!(kept.len(), 1);
    let c = &kept[0];
    assert_eq!(c.id, "dcq7alsc2c3s73fpcscg");
    assert_eq!(
        (c.server_address.as_str(), c.server_port),
        ("example.com", Some(443))
    );
    assert_eq!(c.peer_address.as_deref(), Some("104.20.23.154"));
    assert_eq!(c.transport, "tcp");
    assert_eq!(c.protocol, None);
    assert_eq!(c.outcome, Outcome::Allowed);
    assert_eq!(c.start, "2026-12-30T03:07:03.248551947Z");
    assert_eq!(c.end.as_deref(), Some("2026-12-30T03:07:03.302420529Z"));
    assert_eq!((c.bytes_in, c.bytes_out), (Some(120), Some(340)));
    assert_eq!(c.error_type, None);
}

#[test]
fn a_connection_that_is_still_open_is_kept_without_an_end() {
    let kept = Smokescreen.connections(ALLOWED_DECISION);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].outcome, Outcome::Allowed);
    assert_eq!(
        (kept[0].end.as_deref(), kept[0].peer_address.as_deref()),
        (None, None)
    );
}

#[test]
fn a_refused_connection_says_why() {
    let kept = Smokescreen.connections(REFUSED);
    assert_eq!(kept[0].outcome, Outcome::Refused);
    assert_eq!(kept[0].error_type.as_deref(), Some("private_range"));
    assert_eq!(
        (kept[0].server_address.as_str(), kept[0].server_port),
        ("192.168.1.1", Some(80))
    );
}

#[test]
fn an_allowed_request_that_could_not_be_made_is_failed_and_not_allowed() {
    let kept = Smokescreen.connections(FAILED);
    assert_eq!(kept[0].outcome, Outcome::Failed);
    assert_eq!(kept[0].error_type.as_deref(), Some("dns"));
}

#[test]
fn the_names_of_a_site_with_a_bracketed_address_are_split_at_the_last_colon() {
    let line = REFUSED.replace("192.168.1.1:80", "[::1]:8080");
    let kept = Smokescreen.connections(&line);
    assert_eq!(
        (kept[0].server_address.as_str(), kept[0].server_port),
        ("::1", Some(8080))
    );
}

#[test]
fn lines_that_are_no_connection_are_left_out() {
    assert!(Smokescreen
        .connections(&format!("{START}\nnot json at all\n{{}}\n"))
        .is_empty());
}

#[test]
fn what_the_proxy_cannot_do_is_said() {
    let cannot = Smokescreen.cannot();
    assert!(
        cannot.iter().any(|c| c.contains("plain request")),
        "{cannot:?}"
    );
}

#[test]
fn the_image_holds_the_program_and_its_licence_and_nothing_else() {
    let text = Smokescreen.containerfile();
    assert!(text.starts_with("FROM scratch\n"));
    assert!(text.contains("COPY smokescreen /smokescreen"));
    assert!(text.contains("COPY LICENSE.txt /LICENSE.txt"));
    assert!(text.contains("ENTRYPOINT [\"/smokescreen\"]"));
    assert_eq!(text.matches("COPY").count(), 2);
}

#[cfg(feature = "test-support")]
#[test]
fn the_control_without_a_limit_on_tunnels_changes_that_number_and_nothing_else() {
    let wall = Smokescreen.plan(&needs(Sites::Open), None).unwrap();
    let weak = Smokescreen
        .plan(&needs(Sites::Open), Some(Weakening::NoTunnelLimit))
        .unwrap();
    let (mut a, mut b) = (file(&wall, "config.yaml"), file(&weak, "config.yaml"));
    assert_eq!(b["max_concurrent_connect_tunnels"], 100_000);
    a["max_concurrent_connect_tunnels"] = json!(0);
    b["max_concurrent_connect_tunnels"] = json!(0);
    assert_eq!(a, b);
    assert_eq!(weak.command, wall.command);
    assert_eq!(file(&wall, "acl.yaml"), file(&weak, "acl.yaml"));
    // The files are read back against the same weakening.
    assert_eq!(
        Smokescreen.verify(
            &needs(Sites::Open),
            Some(Weakening::NoTunnelLimit),
            &weak.files
        ),
        Ok(())
    );
    assert!(Smokescreen
        .verify(&needs(Sites::Open), None, &weak.files)
        .is_err());
}

#[test]
fn a_tunnel_that_the_client_reset_was_made_and_stays_allowed_with_how_it_ended() {
    let close = ALLOWED_CLOSE.replace(
        r#""error":"""#,
        r#""error":"read tcp 10.231.7.2:4750->10.231.7.1:49066: read: connection reset by peer""#,
    );
    let kept = Smokescreen.connections(&format!("{ALLOWED_DECISION}\n{close}\n"));
    assert_eq!(kept[0].outcome, Outcome::Allowed);
    assert_eq!(kept[0].error_type.as_deref(), Some("connection_reset"));
    assert_eq!(kept[0].peer_address.as_deref(), Some("104.20.23.154"));
}

#[test]
fn a_hundred_thousand_connections_are_read_without_looking_each_one_up_in_a_list() {
    let mut log = String::new();
    for n in 0..100_000 {
        log.push_str(&REFUSED.replace("dcq7amkc2c3s73fpcseg", &format!("id{n}")));
        log.push('\n');
    }
    let started = std::time::Instant::now();
    let kept = Smokescreen.connections(&log);
    assert_eq!(kept.len(), 100_000);
    // Comparing each with every one before it would take minutes; a map takes well under a few seconds even at opt-level 0.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_host_name_of_any_length_is_cut_when_the_connection_is_made() {
    let line = REFUSED.replace("192.168.1.1:80", &format!("{}:80", "a".repeat(5000)));
    let kept = Smokescreen.connections(&line);
    assert_eq!(kept[0].server_address.len(), 253 + "[cut]".len());
    assert!(kept[0].server_address.ends_with("[cut]"));
}
