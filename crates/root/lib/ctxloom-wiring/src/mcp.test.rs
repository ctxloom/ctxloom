//! `mcp serve` composed.

// A wake's nonce is of the shape its line is read back by: a wake posted
// with it is known as a wake by the prompt's hook.
#[test]
fn a_wakes_nonce_reads_back_from_its_line_and_each_is_fresh() {
    let nonce = super::nonce();
    assert_eq!(
        run_ports::wake_nonce(&run_ports::wake_line(&nonce)),
        Some(nonce.as_str())
    );
    assert_ne!(super::nonce(), nonce);
}

// The argument the engine's entry carries is the one the server reads.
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
#[tokio::test(flavor = "current_thread")]
async fn test_a_reach_waiting_on_a_daemon_leaves_the_runtime_free_to_run_other_tasks() {
    use daemon_api_client::Daemons as _;
    let world = crate::fixtures::World::new("reach-free");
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

// ONE catalog serves every edge: a diagnostic a tool call raises through the
// MCP server reads as the message the CLI says, never as its bare code. The
// library use cases' diagnostics are the ones the CLI's catalog held and the
// MCP server's lacked.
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
