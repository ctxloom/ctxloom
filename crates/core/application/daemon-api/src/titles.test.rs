//! The titler hosted for a session owed a generated title: its project, its
//! agent and its environment, and none for a project without the agent.

use std::sync::Arc;

use daemon_board::TitleOwed;
use library_application::fakes::Setup;
use library_application::Library;

use crate::server::tests::World;
use crate::server::tests::{fixture, resolve, COMMIT, PROJECT, ROOT};
use crate::titles::TITLING_OFF;
use crate::{Api, ApiError, Libraries};
use daemon_application::{ChildInputs, TitleHost};

/// The library of a project whose config says `layer`.
struct Declaring(&'static str);

impl Libraries for Declaring {
    fn root(&self, dir: &str, _: &[(String, String)]) -> Option<String> {
        Some(dir.to_string())
    }

    fn read(
        &self,
        _: &str,
        _: &[(String, String)],
        read: &mut dyn FnMut(&Library),
    ) -> Result<(), ApiError> {
        let library = Setup {
            layers: &[self.0],
            ..Setup::default()
        }
        .library();
        read(&library);
        Ok(())
    }

    fn read_deps(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &mut dyn FnMut(&deps_application::Deps),
    ) -> Result<(), ApiError> {
        Err(ApiError::Failed {
            detail: "no deps here".to_string(),
        })
    }
}

const WITH_TITLER: &str = "schema_version: 10\nagents:\n  distiller:\n    engine: claude-code\n  small:\n    engine: opencode\n  dev:\n    engine: claude-code\ndefault_agent: dev\ninfrastructure:\n  titling: small\n";
const WITHOUT_TITLER: &str =
    "schema_version: 10\nagents:\n  distiller:\n    engine: claude-code\n  dev:\n    engine: claude-code\ndefault_agent: dev\n";

fn owed() -> TitleOwed {
    TitleOwed {
        session: "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a".to_string(),
        project_id: PROJECT.to_string(),
        harp: "amber-swift-owl".to_string(),
        project_dir: ROOT.to_string(),
        prompt: "fix the build".to_string(),
        retitle: "q1".to_string(),
        attempt: 2,
        needs_change_since: None,
    }
}

pub(crate) async fn api(layer: &'static str) -> Api<World> {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.catch_up().await;
    f.restarted().await.reading(Arc::new(Declaring(layer)))
}

fn handed(env: &[(&str, &str)]) -> ChildInputs {
    ChildInputs {
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..ChildInputs::default()
    }
}

#[tokio::test]
async fn the_agent_infrastructure_names_for_titling_hosts_a_no_context_one_shot() {
    let api = api(WITH_TITLER).await;
    let TitleHost::Host { request, inputs } =
        api.title_request(&owed(), &handed(&[("HOME", "/home/u")]))
    else {
        panic!("a titler");
    };
    let project = request.project.expect("its project");
    assert_eq!(project.id, PROJECT);
    assert_eq!(request.cwd, ROOT);
    assert_eq!(request.env.get("HOME").map(String::as_str), Some("/home/u"));
    // The agent is the one the map names, not the one called `distiller`.
    assert_eq!(request.request.run.agent, "small");
    assert!(request.request.run.no_context);
    assert!(request.request.run.prompt.contains("fix the build"));
    assert_eq!(request.request.title, "title: amber-swift-owl");
    let purpose = request.request.titling.expect("what it is for");
    assert_eq!(purpose.session, owed().session);
    assert_eq!(purpose.project_id, PROJECT);
    assert_eq!((purpose.retitle.as_str(), purpose.attempt), ("q1", 2));
    assert_eq!(purpose.inputs, inputs);
    assert!(
        inputs.contains("small") && inputs.contains("opencode"),
        "{inputs}"
    );
}

#[tokio::test]
async fn a_project_whose_config_names_no_titling_agent_declines_it_as_off() {
    let api = api(WITHOUT_TITLER).await;
    let TitleHost::Declined(failure) = api.title_request(&owed(), &ChildInputs::default()) else {
        panic!("off is said, not skipped");
    };
    assert_eq!(failure.reason, TITLING_OFF);
    assert_eq!(failure.kind, sessions::TitleFailureKind::NeedsChange);
    // Naming one changes what it depends on.
    let named = api_inputs(WITH_TITLER).await;
    assert_ne!(failure.inputs, named);
}

async fn api_inputs(layer: &'static str) -> String {
    match api(layer)
        .await
        .title_request(&owed(), &ChildInputs::default())
    {
        TitleHost::Host { inputs, .. } => inputs,
        _ => panic!("a titler"),
    }
}

#[tokio::test]
async fn a_session_of_a_project_nobody_registered_is_titled_by_none() {
    let api = api(WITH_TITLER).await;
    let stranger = TitleOwed {
        project_id: "far-heron".to_string(),
        ..owed()
    };
    assert!(matches!(
        api.title_request(&stranger, &ChildInputs::default()),
        TitleHost::Skip
    ));
}
