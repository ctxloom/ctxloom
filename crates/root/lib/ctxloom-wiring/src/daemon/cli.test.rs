//! The `daemon` noun's renders: what `status` and `stop` say.

/// What `render` says of `value` in text.
fn said_text(value: &impl presentation::Render) -> String {
    let mut out = Vec::new();
    presentation::render(&mut out, presentation::Format::Text, value).expect("rendered");
    String::from_utf8(out).expect("utf-8")
}

/// `daemon stop` says what it stopped (or asked to drain, with the bound), or that nothing was
/// serving (smoke 2026-11-19, draft text).
#[test]
fn daemon_stop_says_what_it_stopped_and_when_nothing_served() {
    use super::{Stopped, Stopping};
    let daemon = daemon_proto::v1::Daemon {
        pid: 4242,
        version: "v0.1.0-abc1234".to_string(),
        ..daemon_proto::v1::Daemon::default()
    };
    assert_eq!(
        said_text(&Stopped(Some(daemon.clone()), Stopping::Plain)),
        "stopped the ctxloom daemon (pid 4242), ctxloom v0.1.0-abc1234\n"
    );
    assert_eq!(
        said_text(&Stopped(
            Some(daemon),
            Stopping::Drain(Some(std::time::Duration::from_secs(120)))
        )),
        "asked the ctxloom daemon (pid 4242), ctxloom v0.1.0-abc1234, to drain: it hands what it hosts over and exits within 2m\n"
    );
    assert_eq!(
        said_text(&Stopped(None, Stopping::Plain)),
        "no ctxloom daemon was serving: nothing to stop\n"
    );
}

/// A stalled daemon that `daemon stop` killed after the grace is told as killed, with why, so the
/// person knows its process did not stop on its own.
#[test]
fn daemon_stop_says_it_killed_a_daemon_that_did_not_answer() {
    let daemon = daemon_proto::v1::Daemon {
        pid: 4242,
        version: "v0.1.0-abc1234".to_string(),
        ..daemon_proto::v1::Daemon::default()
    };
    assert_eq!(
        said_text(&super::Killed(daemon)),
        "killed the ctxloom daemon (pid 4242), ctxloom v0.1.0-abc1234: it did not answer its health check\n"
    );
}

/// What `render` says of `value` in json.
fn said_json(value: &impl presentation::Render) -> serde_json::Value {
    let mut out = Vec::new();
    presentation::render(&mut out, presentation::Format::Json, value).expect("rendered");
    serde_json::from_slice(&out).expect("json")
}

/// One json schema for `daemon status` and `daemon stop`: `{"daemons": [...]}`, the daemon records
/// as the proto3 JSON, an empty list when none served (the text carries the message). Dogfood fix 3
/// (owner).
#[test]
fn daemon_status_and_stop_json_are_a_list_of_daemons() {
    use super::{Status, Stopped, Stopping};
    assert_eq!(
        said_json(&Status(None, Vec::new(), Vec::new(), None, None)),
        serde_json::json!({"daemons": []})
    );
    assert_eq!(
        said_json(&Stopped(None, Stopping::Plain)),
        serde_json::json!({"daemons": []})
    );
    let daemon = daemon_proto::v1::Daemon {
        pid: 4242,
        version: "v0.1.0-abc1234".to_string(),
        ..daemon_proto::v1::Daemon::default()
    };
    for json in [
        said_json(&Status(
            Some(daemon.clone()),
            Vec::new(),
            Vec::new(),
            None,
            None,
        )),
        said_json(&Stopped(Some(daemon.clone()), Stopping::Drain(None))),
    ] {
        let listed = json["daemons"].as_array().expect("a list");
        assert_eq!(listed.len(), 1, "{json}");
        assert_eq!(listed[0]["pid"], 4242, "{json}");
        assert_eq!(json.as_object().unwrap().len(), 1, "only `daemons`: {json}");
    }
}

/// `daemon status` tells the daemon's phase, so a starting daemon and a draining one are told apart
/// (owner ruling 2026-12-04); a draining one also says what it hands over.
#[test]
fn daemon_status_text_names_the_phase() {
    use daemon_proto::v1::daemon::Phase;
    let text_in = |phase: Phase| {
        said_text(&super::Status(
            Some(daemon_proto::v1::Daemon {
                pid: 4242,
                endpoint: "https://127.0.0.1:4242".to_string(),
                version: "v0.1.0-abc1234".to_string(),
                phase: phase as i32,
                ..daemon_proto::v1::Daemon::default()
            }),
            Vec::new(),
            Vec::new(),
            None,
            None,
        ))
    };
    for (phase, word) in [
        (Phase::Starting, "starting"),
        (Phase::Serving, "serving"),
        (Phase::Draining, "draining"),
        (Phase::Stopping, "stopping"),
    ] {
        let text = text_in(phase);
        assert!(text.contains(&format!("phase: {word}\n")), "{text}");
    }
    assert!(text_in(Phase::Draining).contains("handing what it hosts over"));
    assert!(!text_in(Phase::Serving).contains("handing what it hosts over"));
}

/// `daemon status` shows the services the daemon probes before it is ready and what each came to,
/// so a daemon held back says by what (owner ruling 2026-12-04): a failed probe's why is its coded
/// notice, said in the catalog's words.
#[test]
fn daemon_status_text_shows_each_readiness_probe_and_why_one_failed() {
    use daemon_proto::v1::readiness_probe::Outcome;
    let catalog = presentation::Catalog::en_us(&crate::catalog_sources()).expect("builds");
    let probe = |service: &str, outcome: Outcome, why: Option<daemon_proto::v1::Notice>| {
        daemon_proto::v1::ReadinessProbe {
            service: service.to_string(),
            outcome: outcome as i32,
            why,
        }
    };
    let daemon = daemon_proto::v1::Daemon {
        pid: 4242,
        endpoint: "https://127.0.0.1:4242".to_string(),
        version: "v0.1.0-abc1234".to_string(),
        readiness: vec![
            probe(
                "event-store",
                Outcome::Failed,
                Some(daemon_proto::v1::Notice {
                    code: "angzarr-ports-store-unavailable".to_string(),
                    args: vec![
                        daemon_proto::v1::NeedArg {
                            name: "class".to_string(),
                            value: "transient".to_string(),
                        },
                        daemon_proto::v1::NeedArg {
                            name: "cause".to_string(),
                            value: "disk gone".to_string(),
                        },
                    ],
                    text: String::new(),
                }),
            ),
            probe("engine", Outcome::Pending, None),
            probe("remote", Outcome::Passed, None),
        ],
        ..daemon_proto::v1::Daemon::default()
    };
    let whys = super::probe_whys(&daemon, &catalog);
    let text = said_text(&super::Status(Some(daemon), Vec::new(), whys, None, None));
    assert!(
        text.contains(
            "probe event-store: failed: the store is unavailable (transient): disk gone\n"
        ),
        "{text}"
    );
    assert!(text.contains("probe engine: pending\n"), "{text}");
    assert!(text.contains("probe remote: passed\n"), "{text}");
}

/// `daemon status` of a daemon that holds the lock and does not answer its health check says so,
/// with its pid, instead of "no ctxloom daemon is serving"; its json keeps the one `{"daemons":
/// [...]}` schema.
#[test]
fn daemon_status_reports_a_not_serving_daemon_with_its_pid() {
    use super::Status;
    let daemon = daemon_proto::v1::Daemon {
        pid: 4242,
        endpoint: "https://127.0.0.1:4242".to_string(),
        version: "v0.1.0-abc1234".to_string(),
        health: daemon_proto::v1::daemon::Health::NotServing as i32,
        ..daemon_proto::v1::Daemon::default()
    };
    let text = said_text(&Status(
        Some(daemon.clone()),
        Vec::new(),
        Vec::new(),
        None,
        None,
    ));
    assert!(text.contains("pid 4242"), "{text}");
    assert!(text.contains("NOT_SERVING"), "{text}");
    assert!(!text.contains("no ctxloom daemon is serving"), "{text}");
    let json = said_json(&Status(Some(daemon), Vec::new(), Vec::new(), None, None));
    assert_eq!(json["daemons"][0]["pid"], 4242, "{json}");
    assert_eq!(json["daemons"][0]["health"], "NOT_SERVING", "{json}");
    assert_eq!(json.as_object().unwrap().len(), 1, "{json}");
}

/// `daemon ensure` tells where a client connects and which file names the certificate and the
/// bearer; never the bearer.
#[test]
fn daemon_ensure_says_where_it_serves_and_names_the_discovery_file() {
    let text = said_text(&super::Ensured {
        endpoint: "https://127.0.0.1:4242".to_string(),
        pid: 4242,
        version: "v0.1.0-abc1234".to_string(),
        home: "/home/u/.ctxloom".to_string(),
        discovery_file: "/home/u/.ctxloom/daemon/daemon.discovery".to_string(),
    });
    assert!(
        text.contains("serving at https://127.0.0.1:4242 (pid 4242), ctxloom v0.1.0-abc1234"),
        "{text}"
    );
    assert!(
        text.contains("discovery file: /home/u/.ctxloom/daemon/daemon.discovery"),
        "{text}"
    );
}

/// A daemon that holds the lock, advertises an endpoint something accepts connections on, and does
/// not answer its health check is reported with the pid, endpoint and stamp the discovery file
/// says, NOT_SERVING.
#[test]
fn a_silent_holder_is_reported_not_serving_from_its_discovery_file() {
    let root = file_system::Rooted::temp().unwrap();
    let home = root.root().join("home").join(".ctxloom");
    let fs: std::sync::Arc<dyn file_system::Fs> = std::sync::Arc::new(root);
    let files = ctxloom_compose::daemon::files::DaemonFiles::new(fs, &home);
    let _held = files
        .hold_instance(std::time::Duration::ZERO)
        .expect("the lock");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("https://{}", listener.local_addr().unwrap());
    let found = run_ports::Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 4242,
        endpoint: endpoint.clone(),
        cert: run_ports::PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
        bearer: run_ports::Token::from_bytes([7; 32]),
        home: "/home/u".to_string(),
    };
    files.publish(&found).unwrap();
    let daemon = super::not_serving(&files).expect("a silent holder");
    assert_eq!(daemon.pid, 4242);
    assert_eq!(daemon.endpoint, endpoint);
    assert_eq!(daemon.version, "v0.1.0-abc1234");
    assert_eq!(daemon.name, "daemon");
    assert_eq!(
        daemon.health,
        daemon_proto::v1::daemon::Health::NotServing as i32
    );
}

/// `daemon resolve` says the project's name and root in text.
#[test]
fn daemon_resolve_says_the_projects_name_and_root() {
    let text = said_text(&super::Resolved(daemon_proto::v1::Project {
        name: "projects/calm-otter".to_string(),
        root: "/work/p".to_string(),
        ..Default::default()
    }));
    assert_eq!(text, "projects/calm-otter (/work/p)\n");
}

/// A write that failed is the command's failure; one that did not is none.
#[test]
fn an_output_that_could_not_be_written_is_a_failure() {
    assert!(super::output(Ok(())).is_ok());
    assert!(super::output(Err(std::io::Error::other("pipe closed"))).is_err());
}

/// A warning is said in the catalog's words, with its fix where it has one.
#[test]
fn warnings_are_said_in_the_catalogs_words_with_their_fix() {
    let catalog = presentation::Catalog::en_us(&crate::catalog_sources()).expect("builds");
    let notice = daemon_proto::v1::Notice {
        code: "ctxloom-wiring-daemon-bad-duration".to_string(),
        args: vec![
            daemon_proto::v1::NeedArg {
                name: "value".to_string(),
                value: "disk".to_string(),
            },
            daemon_proto::v1::NeedArg {
                name: "ext_err_txt".to_string(),
                value: "no unit".to_string(),
            },
        ],
        ..Default::default()
    };
    let said = super::warned(&[notice.clone(), notice], &catalog);
    assert_eq!(said.len(), 2);
    assert!(said[0].starts_with("warning: "), "{said:?}");
    assert!(said[0].contains("disk"), "{said:?}");
    assert!(said[0].contains("\n  fix: "), "{said:?}");
    assert!(super::warned(&[], &catalog).is_empty());
}

/// A plain stop with no server answering ends the supervisor by its recorded pid: asked to stop
/// (SIGTERM), it exits, and the stop says it ended.
#[test]
fn a_supervisor_asked_to_end_supervision_exits() {
    use super::{ended_supervisor, pid};
    let mut supervisor = std::process::Command::new("sleep")
        .arg("600")
        .spawn()
        .expect("`sleep` starts");
    let ended = ended_supervisor(supervisor.id());
    let waited = supervisor.wait().expect("it was ended");
    assert_ne!(ended, super::stalled::Ended::Survived);
    assert!(!waited.success(), "it was signalled: {waited:?}");
    assert!(pid::exited(supervisor.id()));
}

/// The supervisor's say of a stop is no daemon's: its text names the supervisor's pid and its json
/// lists no daemon.
#[test]
fn a_stopped_supervisor_says_so_and_lists_no_daemon() {
    let said = said_text(&super::Unsupervised(4242));
    assert_eq!(
        said,
        "stopped the ctxloom supervisor (pid 4242): no daemon was serving\n"
    );
    let mut out = Vec::new();
    presentation::render(
        &mut out,
        presentation::Format::Json,
        &super::Unsupervised(4242),
    )
    .expect("rendered");
    let json: serde_json::Value = serde_json::from_slice(&out).expect("json");
    assert_eq!(json, serde_json::json!({"daemons": []}));
}

/// `daemon status` of a home whose supervisor gave up says so beside "no daemon is serving": the
/// build, when, why, and how to try again; its json stays the daemons alone.
#[test]
fn daemon_status_says_what_the_supervisor_gave_up_on() {
    use super::Status;
    let gave_up = ctxloom_compose::daemon::giveup::GiveUp {
        stamp: "v0.7.0-abc1234-20261207T101500".to_string(),
        at_unix_seconds: 1_796_638_500,
        why: "5 crashes with no 10 minutes of healthy service between".to_string(),
    };
    let text = said_text(&Status(
        None,
        Vec::new(),
        Vec::new(),
        Some(gave_up.clone()),
        None,
    ));
    assert!(text.contains("no ctxloom daemon is serving"), "{text}");
    for said in [
        "v0.7.0-abc1234-20261207T101500",
        "2026-12-07T10:15:00Z",
        "5 crashes with no 10 minutes of healthy service between",
        "ctxloom daemon start",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    let plain = said_text(&Status(None, Vec::new(), Vec::new(), None, None));
    assert!(!plain.contains("gave up"), "{plain}");
    assert_eq!(
        said_json(&Status(None, Vec::new(), Vec::new(), Some(gave_up), None)),
        serde_json::json!({"daemons": []})
    );
}

/// `daemon status` says the broker beside the daemon (or beside none), in text, and in json under
/// `broker` next to `daemons`, with its code when it gave up; a home with no broker keeps `daemons`
/// alone.
#[test]
fn daemon_status_says_the_broker_in_text_and_json() {
    use super::broker_status::BrokerStatus;
    use super::Status;
    let ready = BrokerStatus {
        state: "ready",
        process: Some(4242),
        version: Some("v2.14.10".to_string()),
        url: Some("nats://127.0.0.1:4222".to_string()),
        code: None,
        why: None,
    };
    let gave_up = BrokerStatus {
        state: "gave-up",
        process: None,
        version: None,
        url: None,
        code: Some("ctxloom-wiring-broker-missing".to_string()),
        why: Some("no nats-server".to_string()),
    };
    let daemon = daemon_proto::v1::Daemon {
        pid: 7,
        version: "v0.1.0-abc1234".to_string(),
        ..daemon_proto::v1::Daemon::default()
    };
    let with = |daemon: Option<daemon_proto::v1::Daemon>, broker| {
        Status(daemon, Vec::new(), Vec::new(), None, Some(broker))
    };
    let text = said_text(&with(Some(daemon.clone()), ready.clone()));
    assert!(
        text.contains("broker: ready (pid 4242, nats-server v2.14.10) at nats://127.0.0.1:4222"),
        "{text}"
    );
    let text = said_text(&with(None, gave_up.clone()));
    assert!(text.contains("no ctxloom daemon is serving"), "{text}");
    assert!(
        text.contains("broker: gave up (ctxloom-wiring-broker-missing): no nats-server"),
        "{text}"
    );
    let json = said_json(&with(Some(daemon), ready));
    assert_eq!(json["broker"]["state"], "ready", "{json}");
    assert_eq!(json["broker"]["process"], 4242, "{json}");
    assert_eq!(json["daemons"].as_array().map(Vec::len), Some(1), "{json}");
    let json = said_json(&with(None, gave_up));
    assert_eq!(
        json["broker"]["code"], "ctxloom-wiring-broker-missing",
        "{json}"
    );
    assert_eq!(
        said_json(&Status(None, Vec::new(), Vec::new(), None, None)),
        serde_json::json!({"daemons": []})
    );
}

/// `daemon status` says the daemon's own connection to its broker beside the supervisor's broker:
/// where, whether connected, since when, and the names ctxloom gave its stream and subjects; a
/// daemon with none says nothing of it, and the json carries it in the daemon's record.
#[test]
fn daemon_status_says_the_daemons_connection_to_its_broker() {
    use super::Status;
    let linked = |connected: bool| daemon_proto::v1::Daemon {
        pid: 7,
        version: "v0.1.0-abc1234".to_string(),
        broker: Some(daemon_proto::v1::BrokerLink {
            url: "nats://127.0.0.1:4222".to_string(),
            connected,
            since: connected.then(|| {
                angzarr_embedded::Timestamp {
                    seconds: 1_796_638_500,
                    nanos: 0,
                }
                .into()
            }),
            stream: "CTXLOOM".to_string(),
            prefix: "ctxloom".to_string(),
        }),
        ..daemon_proto::v1::Daemon::default()
    };
    let text = said_text(&Status(
        Some(linked(true)),
        Vec::new(),
        Vec::new(),
        None,
        None,
    ));
    assert!(
        text.contains(
            "broker connection: connected to nats://127.0.0.1:4222 since 2026-12-07T10:15:00Z"
        ),
        "{text}"
    );
    assert!(
        text.contains("stream CTXLOOM, subjects ctxloom.>"),
        "{text}"
    );
    let text = said_text(&Status(
        Some(linked(false)),
        Vec::new(),
        Vec::new(),
        None,
        None,
    ));
    assert!(
        text.contains("broker connection: not connected to nats://127.0.0.1:4222"),
        "{text}"
    );
    let plain = daemon_proto::v1::Daemon {
        pid: 7,
        ..daemon_proto::v1::Daemon::default()
    };
    let text = said_text(&Status(Some(plain), Vec::new(), Vec::new(), None, None));
    assert!(!text.contains("broker connection"), "{text}");
    let json = said_json(&Status(
        Some(linked(true)),
        Vec::new(),
        Vec::new(),
        None,
        None,
    ));
    assert_eq!(json["daemons"][0]["broker"]["connected"], true, "{json}");
    assert_eq!(json["daemons"][0]["broker"]["stream"], "CTXLOOM", "{json}");
    assert!(!json.to_string().contains("token"), "{json}");
}

/// A client run inside a session never starts a daemon (owner, 2026-12-05). Each verb that would
/// (`ensure`, `start`, `resolve`) is refused, naming the variable and exit 48, and starts nothing:
/// no discovery file, log or lock.
#[test]
fn a_session_client_asked_to_start_a_daemon_is_refused_and_starts_none() {
    use crate::fixtures::{exists, try_line, World, WorldCommands};
    use ctxloom_compose::daemon::{files_of, instance_lock};
    for verb in ["ensure", "start", "resolve"] {
        let mut child = World::new("daemon-verb-child");
        child.set(run_ports::SESSION_VARIABLE, "projects/p/sessions/s");
        let refused = try_line(
            &mut child.commands(),
            presentation::Format::Json,
            &["daemon", verb],
        )
        .expect_err(verb);
        assert_eq!(
            refused.cause.code(),
            "ctxloom-compose-child-daemon-start-refused",
            "{verb}"
        );
        assert_eq!(refused.exit, cli_support::Exit::REFUSED, "{verb}");
        let wiring = child.wiring();
        let files = files_of(&wiring);
        assert!(!exists(files.discovery_path()), "{verb}");
        assert!(!exists(files.log_path()), "{verb}");
        assert!(!exists(instance_lock(&wiring)), "{verb}");
    }
}
