//! Each function of ctxloom's own runs the agent the config names for it:
//! titling and distilling, here, different ones.

use client_args::Flags;
use daemon_api_contract::ApiError;
use daemon_application::HostRequest;
use library_application::Function;

use crate::titles::tests::api;

const BOTH: &str = "schema_version: 10\nagents:\n  small:\n    engine: opencode\n  strong:\n    engine: claude-code\ninfrastructure:\n  titling: small\n  distilling: strong\n";
const TITLING_ONLY: &str = "schema_version: 10\nagents:\n  small:\n    engine: opencode\n  distiller:\n    engine: claude-code\ninfrastructure:\n  titling: small\n";
const UNKNOWN: &str = "schema_version: 10\nagents:\n  small:\n    engine: opencode\ninfrastructure:\n  distilling: ghost\n";

fn host() -> HostRequest {
    HostRequest {
        cwd: crate::server::tests::ROOT.to_string(),
        ..HostRequest::default()
    }
}

/// Titling and distilling each run the agent the config's `infrastructure` key names for them, so the two can be different agents.
#[tokio::test]
async fn titling_and_distilling_each_run_the_agent_their_key_names() {
    let api = api(BOTH).await;
    let mut distill = host();
    api.run_as_infrastructure(&mut distill, Function::Distilling)
        .unwrap();
    assert_eq!(distill.request.run.agent, "strong");
    let mut title = host();
    api.run_as_infrastructure(&mut title, Function::Titling)
        .unwrap();
    assert_eq!(title.request.run.agent, "small");
}

/// A function with no `infrastructure` key is off and refused with a typed code; an agent that happens to be called `distiller` is never picked up by name.
#[tokio::test]
async fn distilling_with_no_key_is_off_and_refused_by_name_never_found_as_distiller() {
    let api = api(TITLING_ONLY).await;
    let mut distill = host();
    let refused = api
        .run_as_infrastructure(&mut distill, Function::Distilling)
        .unwrap_err();
    let ApiError::Refused(typed) = refused else {
        panic!("off is a typed refusal: {refused:?}");
    };
    let said = daemon_api_contract::rejection_of(&typed.refusal)
        .expect("a rejection")
        .report();
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&said),
        "library-application-infrastructure-off"
    );
    assert!(
        distill.request.run.agent.is_empty(),
        "an agent called distiller is no one's"
    );
}

/// A function whose key names an agent the config does not declare is refused with the agent-unknown code.
#[tokio::test]
async fn a_function_naming_an_agent_the_config_does_not_declare_is_refused_with_its_code() {
    let api = api(UNKNOWN).await;
    let mut distill = host();
    let refused = api
        .run_as_infrastructure(&mut distill, Function::Distilling)
        .unwrap_err();
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&refused),
        "library-application-infrastructure-agent-unknown"
    );
    let _ = Flags::default();
}
