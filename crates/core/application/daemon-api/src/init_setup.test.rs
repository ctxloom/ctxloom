//! The default setup's writes as requests: what a first init asks the
//! profile and agent writes to make.

use daemon_proto::v1;
use init_application::{setup_plan, Language};

use super::{inheritance, writes, SetupWrites};

const PARENT: &str = "projects/amber-quiet-heron";
const REQUEST_ID: &str = "0a8a9d0a-72e1-4a53-a8d6-1e0f6f7d9b11";

fn made(languages: &[Language], runtime: &str) -> SetupWrites {
    let request = v1::InitProjectRequest {
        request_id: REQUEST_ID.to_string(),
        ..v1::InitProjectRequest::default()
    };
    writes(
        &setup_plan(languages),
        (PARENT, "claude-code", runtime),
        &request,
    )
}

/// The default setup creates each profile under the project, in order, with the orchestrator carrying its delegation bundle and the working profile none.
#[test]
fn test_each_profile_is_a_create_under_the_project_with_its_includes() {
    let made = made(&[Language::Rust], "host");
    let names: Vec<&str> = made
        .profiles
        .iter()
        .map(|p| p.profile_id.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "orchestrator",
            "working",
            "reader",
            "triage",
            "distiller",
            "reviewer-rust"
        ]
    );
    let orchestrator = &made.profiles[0];
    assert_eq!(orchestrator.parent, PARENT);
    assert_eq!(
        orchestrator.profile.as_ref().unwrap().bundles,
        ["ctxloom#fragments/delegate-to-children"]
    );
    assert!(made.profiles[1]
        .profile
        .as_ref()
        .unwrap()
        .bundles
        .is_empty());
}

/// Every agent the setup creates names its engine, its runtime and exactly one profile.
#[test]
fn test_every_agent_carries_the_engine_and_the_runtime_explicitly() {
    let made = made(&[Language::Go], "container-rootless");
    assert_eq!(made.agents.len(), 6);
    for create in &made.agents {
        let agent = create.agent.as_ref().unwrap();
        assert_eq!(agent.engine, "claude-code", "{}", create.agent_id);
        assert_eq!(agent.runtime, "container-rootless", "{}", create.agent_id);
        assert_eq!(agent.profiles.len(), 1, "{}", create.agent_id);
        assert_eq!(create.parent, PARENT);
    }
    assert_eq!(made.agents[1].agent_id, "developer");
    assert_eq!(made.agents[1].agent.as_ref().unwrap().profiles, ["working"]);
}

/// The setup makes the orchestrator the project's default agent.
#[test]
fn test_the_orchestrator_is_made_the_default_agent() {
    let made = made(&[], "host");
    let default = made.default_agent.expect("a default agent");
    assert_eq!(default.agent, "orchestrator");
    assert_eq!(default.parent, PARENT);
}

/// With no runtime chosen the setup creates the profiles but no agents and no default agent.
#[test]
fn test_without_a_runtime_the_profiles_are_made_and_no_agent_is() {
    let made = made(&[Language::Python], "");
    assert_eq!(made.profiles.len(), 6);
    assert!(made.agents.is_empty());
    assert!(made.default_agent.is_none());
}

/// Each setup write gets its own request id derived from the init's, so a retried init finds each write again and no two share one.
#[test]
fn test_each_write_has_its_own_request_id_derived_from_the_inits() {
    let made = made(&[Language::Rust], "host");
    let mut ids: Vec<String> = made.profiles.iter().map(|p| p.request_id.clone()).collect();
    ids.extend(made.agents.iter().map(|a| a.request_id.clone()));
    ids.push(made.default_agent.unwrap().request_id);
    assert!(ids.iter().all(|id| !id.is_empty()));
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(ids.len(), unique.len(), "no two writes share an id");
}

/// An init that gave no request id derives none for its writes.
#[test]
fn test_an_init_with_no_request_id_derives_none() {
    let request = v1::InitProjectRequest::default();
    let made = writes(&setup_plan(&[]), (PARENT, "claude-code", "host"), &request);
    assert!(made.profiles.iter().all(|p| p.request_id.is_empty()));
}

/// The default profile is edited to add the general bundles, under a derived request id so a retry finds the edit.
#[test]
fn test_the_default_profile_is_edited_to_add_the_general_bundles_under_the_project() {
    let request = v1::InitProjectRequest {
        request_id: REQUEST_ID.to_string(),
        ..v1::InitProjectRequest::default()
    };
    let edit = inheritance(PARENT, &request);
    assert_eq!(
        edit.profile.as_ref().unwrap().name,
        format!("{PARENT}/bundles/project/profiles/default")
    );
    assert_eq!(
        edit.add_bundles,
        [
            "ctxloom-default/conduct",
            "ctxloom-default/code-quality",
            "ctxloom-default/ai-coding-general"
        ]
    );
    assert_ne!(edit.request_id, REQUEST_ID, "derived, so a retry finds it");
    assert!(edit.add_parents.is_empty() && edit.remove_bundles.is_empty());
}

/// Each created profile names `default` as its parent, so the library accepts it.
#[test]
fn test_each_created_profile_carries_its_parent_so_the_library_accepts_it() {
    let made = made(&[Language::Rust], "host");
    for create in &made.profiles {
        assert_eq!(
            create.profile.as_ref().unwrap().parents,
            ["default"],
            "{}",
            create.profile_id
        );
    }
}
