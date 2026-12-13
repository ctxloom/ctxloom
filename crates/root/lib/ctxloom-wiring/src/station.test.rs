//! The station noun's wiring: what a daemon that does not serve a method is
//! told, and how a probe of the published address is said.

use ctxloom_compose::station_process::EndpointStatus;
use daemon_api_client::CallError;
use daemon_ports::Called;
use station_cli::Endpoint;

use super::{endpoint_of, failed};

/// A daemon that answers UNIMPLEMENTED is older than the command: the failure is the command's
/// `daemon-older`, which carries the fix, and not the bare status.
#[test]
fn test_a_daemon_that_does_not_serve_the_method_is_said_older_than_the_command() {
    let failure = failed(
        "GetSiteStatus",
        CallError::Call(Called::Unimplemented {
            method: "/ctxloom.v1.Ctxloom/GetSiteStatus".to_string(),
        }),
    );
    assert_eq!(failure.cause.code(), "station-cli-daemon-older");
}

/// Any other failure of the call is the daemon's own, unchanged.
#[test]
fn test_any_other_failed_call_is_the_daemons_own() {
    let failure = failed(
        "TakeOverStation",
        CallError::Call(Called::Unreachable {
            detail: "gone".to_string(),
        }),
    );
    assert_ne!(failure.cause.code(), "station-cli-daemon-older");
}

/// What the probe found is said as the command's own four states, an address with its host and
/// port when there is one.
#[test]
fn test_an_endpoint_probe_is_said_in_the_commands_four_states() {
    assert_eq!(
        endpoint_of(&EndpointStatus::Unpublished),
        Endpoint::Unpublished
    );
    assert_eq!(
        endpoint_of(&EndpointStatus::Unreadable),
        Endpoint::Unreadable
    );
}
