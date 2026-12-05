//! The CLI and the MCP server say a diagnostic from ONE composed catalog: the
//! CLI's is the wiring's sources plus the daemon's and the binary's own; the
//! MCP server's is the wiring's sources alone. What the two share they say
//! word for word.

use coded_diagnostic::Diagnostic;
use presentation::Catalog;

fn cli() -> Catalog {
    crate::catalog().expect("the CLI's catalog composes")
}

fn mcp() -> Catalog {
    ctxloom_wiring::mcp::tool_catalog().expect("the MCP server's catalog composes")
}

// A coded diagnostic of the shared composition, raised at either edge, reads
// as the same sentence: the report-only removal notice, whose message names a
// command, is rendered by both.
#[test]
fn test_one_coded_diagnostic_renders_identically_through_the_cli_and_the_mcp_edge() {
    let nothing = daemon_api_contract::RemovedNothing {
        command: "ctxloom session remove amber-swift-owl --yes".to_string(),
    };
    let (cli, mcp) = (cli().message(&nothing), mcp().message(&nothing));
    assert_eq!(cli, mcp);
    assert!(
        cli.starts_with("removed nothing: this was a report, not a removal."),
        "{cli}"
    );
    assert!(
        cli.contains("ctxloom session remove amber-swift-owl --yes"),
        "{cli}"
    );
}

// A tool call that fails on the library or on a run must not be said as its
// bare code and args: a library use case's refusal and a run's failure are
// said in English by the MCP server, and as the CLI says them.
#[test]
fn test_a_library_and_a_run_diagnostic_are_said_in_english_by_the_mcp_server_as_by_the_cli() {
    let library = library_application::AppError::ConfigNewer {
        path: "/p/config.yaml".to_string(),
        found: 9,
        current: 8,
    };
    let run = run_application::RunError::NotStarted {
        detail: "claude: not found".to_string(),
    };
    let (cli, mcp) = (cli(), mcp());
    let diagnostics: [&dyn Diagnostic; 2] = [&library, &run];
    for d in diagnostics {
        let said = mcp.message(d);
        assert_ne!(
            said,
            d.to_string(),
            "{} is said as its code and args",
            d.code()
        );
        assert_eq!(said, cli.message(d), "{}", d.code());
    }
}

// The MCP server's catalog is built from the wiring's sources, so it lacks no
// message of the library or the run use cases: each crate's whole catalog is
// among them.
#[test]
fn test_the_mcp_catalog_sources_hold_every_library_and_run_catalog_whole() {
    let sources = ctxloom_wiring::catalog_sources();
    for (crate_name, source) in [
        ("library-application", library_application::EN_US),
        ("library", library::EN_US),
        ("run-application", run_application::EN_US),
        ("run-control", run_control::EN_US),
        ("run-launcher", run_launcher::EN_US),
    ] {
        assert!(
            sources.contains(&source),
            "{crate_name}'s catalog is missing"
        );
    }
}
