//! `mcp serve` composed.

/// A wake's nonce is of the shape its line is read back by, so a wake posted with it is known as a
/// wake by the prompt's hook, and each wake gets a fresh one.
#[test]
fn a_wakes_nonce_reads_back_from_its_line_and_each_is_fresh() {
    let nonce = super::nonce();
    assert_eq!(
        run_ports::wake_nonce(&run_ports::wake_line(&nonce)),
        Some(nonce.as_str())
    );
    assert_ne!(super::nonce(), nonce);
}

/// What a claude terminal exported to its MCP server: where its messaging socket is.
fn claude_exported(name: &str) -> Option<String> {
    (name == engine_claude::SOCKET_VARIABLE).then(|| "/tmp/claude.sock".to_string())
}

/// A claude terminal with no run client (one started without `ctxloom run`'s client, so nothing
/// else feeds it) is still woken: its MCP server posts the wake on the socket claude exported.
#[test]
fn a_claude_terminal_with_no_run_client_is_woken_by_its_mcp_server() {
    assert!(super::terminal_poster(true, &claude_exported, false, test_fs()).is_some());
}

/// A claude terminal whose run has a client is fed by it alone: its MCP server posts no wake of its
/// own, or each message would start two turns.
#[test]
fn a_claude_terminal_with_a_run_client_is_woken_by_the_client_alone() {
    assert!(super::terminal_poster(true, &claude_exported, true, test_fs()).is_none());
}

/// A hosted child's deliveries are the daemon's, and a terminal that exported no socket has nothing
/// to post on: neither is given a poster.
#[test]
fn a_hosted_child_or_a_terminal_with_no_socket_posts_no_wake() {
    assert!(super::terminal_poster(false, &claude_exported, false, test_fs()).is_none());
    assert!(super::terminal_poster(true, &|_| None, false, test_fs()).is_none());
}

/// The argument the engine's hosted entry carries parses in the MCP server and means it posts no
/// wakes.
#[test]
fn test_the_hosted_entrys_flag_is_the_servers_no_wake() {
    let mut argv = surface_ports::hosted_server_args();
    argv.remove(0);
    let matches = mcp_server::verb()
        .try_get_matches_from(argv)
        .expect("the entry's arguments parse");
    assert!(!mcp_server::posts_wakes(&matches));
}

// A session's call reaches the daemon on a worker of the MCP server's
// runtime, which has two: the reach's waits (a health probe, a spawn's
// wait) block, and a blocked worker serves no other call. Reached from a
// runtime of one thread, with a daemon that accepts and never answers (its
// probes run their whole second), a task beside the reach still runs.
/// A session's reach waits for the daemon's restart up to its total (here
/// one second by `CTXLOOM_DAEMON_WAIT`, against a quarter hour by default),
/// so the test reaches its end; the runtime is still free all that time.
#[tokio::test(flavor = "current_thread")]
async fn test_a_reach_waiting_on_a_daemon_leaves_the_runtime_free_to_run_other_tasks() {
    use daemon_api_client::Daemons as _;
    let mut world = crate::fixtures::World::new("reach-free");
    world.set(ctxloom_compose::daemon::WAIT_VARIABLE, "1");
    let wiring = world.wiring();
    let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let discovery = run_ports::Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 7,
        endpoint: format!("https://127.0.0.1:{}", holder.local_addr().unwrap().port()),
        cert: run_ports::PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
        bearer: run_ports::Token::from_bytes([7; 32]),
        home: wiring.home().display().to_string(),
    };
    crate::daemon::files_of(&wiring)
        .publish(&discovery)
        .unwrap();
    let reach = super::SessionReach {
        wiring: std::sync::Arc::new(wiring),
        stamp: "v0.1.0-abc1234".to_string(),
    };
    let ticks = std::sync::atomic::AtomicUsize::new(0);
    let ticker = async {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            ticks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    };
    let reached = tokio::select! {
        reached = reach.reach() => reached,
        () = ticker => unreachable!("the ticker never ends"),
    };
    assert!(
        reached.is_err(),
        "a daemon that never answers is not reached"
    );
    let ticked = ticks.load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        ticked >= 20,
        "the runtime ran other tasks while it waited: {ticked} ticks"
    );
    drop(holder);
}

/// One catalog serves every edge: a diagnostic a tool call raises through the MCP server reads as
/// the message the CLI says, never as its bare code. The library use cases' diagnostics are the
/// ones the CLI's catalog held and the MCP server's lacked.
#[test]
fn test_the_mcp_servers_catalog_says_every_library_diagnostic_in_english() {
    let catalog = super::tool_catalog().expect("the catalog composes");
    for sample in library_application::diagnostic_samples() {
        let said = catalog.message(sample.as_ref());
        assert_ne!(
            said,
            sample.code(),
            "{} is said as its bare code",
            sample.code()
        );
    }
}

/// Daemons that cannot be reached.
struct Down;

impl daemon_api_client::Daemons for Down {
    type Api = daemon_client::DaemonClient;

    async fn serving(
        &self,
    ) -> Result<Option<daemon_client::DaemonClient>, daemon_api_client::Unreached> {
        self.reach().await.map(Some)
    }

    async fn reach(&self) -> Result<daemon_client::DaemonClient, daemon_api_client::Unreached> {
        Err(daemon_api_client::Unreached::NotStarted {
            log: "daemon.log".to_string(),
        })
    }
}

/// A session's MCP server holds the writes it cannot deliver in its session's hold under the home,
/// where its hooks' facts are held and the next flush delivers them: with no daemon, a message is
/// answered queued and the session's hold counts it.
#[tokio::test]
async fn test_a_message_with_no_daemon_waits_in_the_sessions_hold_under_the_home() {
    use run_ports::HeldFacts as _;
    const NAMED: &str = "projects/amber-quiet-heron/sessions/jolly-mute-magma";
    let world = crate::fixtures::World::new("mcp-outbox");
    let wiring = world.wiring();
    let caller = daemon_api_client::Caller::new(
        Down,
        NAMED,
        daemon_proto::v1::Caller::default(),
        Box::new(|| "id-1".to_string()),
    )
    .unwrap_or_else(|_| panic!("a session's name"))
    .outboxed(super::outbox(&wiring, "v0.2.0-abcdef0"));
    let written = caller
        .message(
            "brisk-copper-moth",
            sessions::Delivery::Wake,
            "hello",
            None,
            None,
        )
        .await
        .unwrap_or_else(|e| panic!("queued, not failed: {e:?}"));
    assert!(written.queued.is_some());
    let spool = fact_spool::Spool::at_home(wiring.fs(), wiring.home());
    let root =
        uuid::Uuid::from_bytes(*sessions::SessionName::parse(NAMED).unwrap().id().as_bytes());
    assert_eq!(spool.count(&root).unwrap(), 1);
}

use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::Answer;

/// One table drives both ends of a grant: each row is the limit a session's
/// launch granted it, whether its aggregate then admits a child it launches,
/// and whether its MCP server (told the limit as the daemon tells it) lists
/// `child_launch`. A session granted none is refused at its aggregate AND is
/// never offered the tool.
const GRANTS: [(u32, bool, bool); 3] = [(0, false, false), (1, true, true), (16, true, true)];

fn owner_launching(limit: u32) -> Result<(), String> {
    let cover = Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([7; 16])),
        edition: None,
    };
    let mut registry = angzarr_embedded::Registry::new();
    sessions::register_session(&mut registry, sessions::SessionAggregate::default).unwrap();
    let mut owner: Harness<sessions::adapters::Session<sessions::SessionAggregate>> =
        Harness::new(registry, cover).with_samples(Samples::starting_at(100));
    owner
        .when(sessions::MintSession {
            harp: "boss".to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/work".to_string(),
            output_dir: "/work/out".to_string(),
            engine: "claude-code".to_string(),
            origin: sessions::Origin::Agent,
            started_at: None,
            depth: 0,
            owner: None,
            workspace: String::new(),
            title: None,
            runtime: String::new(),
        })
        .handled()
        .unwrap();
    match owner
        .when(sessions::LaunchChild {
            child_project_id: "calm-otter".to_string(),
            child_session: "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c".to_string(),
            child_root: "/work".to_string(),
            trust: sessions::TargetTrust {
                same_project: true,
                trusted: false,
            },
            delegation_limit: limit,
            requester: None,
            runtime: "host".to_string(),
            workspace: "none".to_string(),
            harp: String::new(),
            output_dir: "/work/out/kid".to_string(),
        })
        .handled()
    {
        Ok(Answer::Accepted(_)) => Ok(()),
        Ok(Answer::Refused(_)) => Err("refused".to_string()),
        Err(other) => panic!("not an answer: {other:?}"),
    }
}

/// A session granted no children is refused a child launch at its aggregate and is never offered
/// the `child_launch` tool, while one granted any limit has both, so the two ends of a grant agree.
#[test]
fn a_session_granted_no_children_is_refused_its_launch_and_never_offered_the_tool() {
    for (limit, admitted, listed) in GRANTS {
        assert_eq!(
            owner_launching(limit).is_ok(),
            admitted,
            "aggregate, {limit}"
        );
        let told = limit.to_string();
        let offered = mcp_server::tools_offered(super::delegation_limit_of(Some(&told)));
        assert_eq!(
            offered.iter().any(|tool| tool.name == "child_launch"),
            listed,
            "tool list, {limit}"
        );
    }
}

/// Nothing told lists every tool; a value that is no count grants none, so a garbled limit fails
/// closed.
#[test]
fn the_limit_the_daemon_tells_is_read_and_a_bad_one_grants_none() {
    assert_eq!(super::delegation_limit_of(None), None);
    assert_eq!(super::delegation_limit_of(Some("3")), Some(3));
    assert_eq!(super::delegation_limit_of(Some(" 0 ")), Some(0));
    assert_eq!(super::delegation_limit_of(Some("many")), Some(0));
}

/// A filesystem the opencode wake reads its rendezvous through.
fn test_fs() -> std::sync::Arc<dyn file_system::Fs> {
    std::sync::Arc::new(file_system::Rooted::temp().unwrap())
}
