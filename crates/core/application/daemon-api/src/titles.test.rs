//! The titler hosted for a session owed a generated title: its project, its
//! agent and its environment, and none for a project without the agent.

use std::sync::Arc;

use daemon_board::TitleOwed;
use daemon_proto::v1;
use library_application::fakes::Setup;
use library_application::Library;

use crate::server::tests::World;
use crate::server::tests::{fixture, resolve, Fixture, COMMIT, PROJECT, ROOT};
use crate::titles::TITLING_OFF;
use crate::{Api, ApiError, Libraries};
use daemon_application::{ChildInputs, TitleHost};

/// The library of a project whose config says `layer`.
pub(crate) struct Declaring(pub(crate) &'static str);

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

pub(crate) const WITH_TITLER: &str = "schema_version: 10\nagents:\n  distiller:\n    engine: claude-code\n  small:\n    engine: opencode\n  dev:\n    engine: claude-code\ndefault_agent: dev\ninfrastructure:\n  titling: small\n";
pub(crate) const WITHOUT_TITLER: &str =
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

/// The titler hosted for an owed title runs the agent the infrastructure map names for titling, as a no-context one-shot in the session's project with the caller's environment and the titling purpose attached.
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

/// A project whose config names no titling agent hosts no titler and records nothing, since off is no failure.
#[tokio::test]
async fn a_project_whose_config_names_no_titling_agent_hosts_none_and_records_nothing() {
    let api = api(WITHOUT_TITLER).await;
    assert!(
        matches!(
            api.title_request(&owed(), &ChildInputs::default()),
            TitleHost::Skip
        ),
        "off is no failure: nothing is hosted and nothing is said on the stream"
    );
}

/// A project's prompted session, and an API reading `layer` as its config.
async fn prompted_session(layer: &'static str) -> (Fixture, Api<World>) {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.prompt("amber-swift-owl").await;
    f.catch_up().await;
    let api = f.reading(Arc::new(Declaring(layer)));
    (f, api)
}

const NAME: &str = "projects/calm-quiet-heron/sessions/amber-swift-owl";

async fn shown_failure(api: &Api<World>) -> String {
    api.get_session(v1::GetSessionRequest {
        name: NAME.to_string(),
        detail: false,
    })
    .await
    .unwrap()
    .title_failure
}

async fn listed_failure(api: &Api<World>) -> String {
    let listed = api
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            ..v1::ListSessionsRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(listed.sessions.len(), 1);
    listed.sessions[0].title_failure.clone()
}

/// Session show and list report titling as off for a session awaiting a title where no titling agent is named.
#[tokio::test]
async fn show_and_list_say_titling_is_off_for_a_session_awaiting_a_titler_where_no_agent_is_named()
{
    let (_f, api) = prompted_session(WITHOUT_TITLER).await;
    assert_eq!(shown_failure(&api).await, TITLING_OFF);
    assert_eq!(listed_failure(&api).await, TITLING_OFF);
}

/// Where a titling agent is named, show and list say nothing of titling for a session awaiting a title.
#[tokio::test]
async fn show_and_list_say_nothing_of_titling_where_an_agent_is_named() {
    let (_f, api) = prompted_session(WITH_TITLER).await;
    assert_eq!(shown_failure(&api).await, "");
    assert_eq!(listed_failure(&api).await, "");
}

/// Only a session that awaits a titler is said to have none: its neighbour of
/// the same project that was never prompted is said nothing of.
#[tokio::test]
async fn titling_is_said_off_of_the_session_that_awaits_one_and_not_of_its_neighbour() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.mint("brisk-copper-moth").await;
    f.prompt("amber-swift-owl").await;
    f.catch_up().await;
    let api = f.reading(Arc::new(Declaring(WITHOUT_TITLER)));
    let listed = api
        .list_sessions(v1::ListSessionsRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            ..v1::ListSessionsRequest::default()
        })
        .await
        .unwrap();
    let said: Vec<(String, String)> = listed
        .sessions
        .iter()
        .map(|s| {
            (
                s.name.rsplit('/').next().unwrap_or_default().to_string(),
                s.title_failure.clone(),
            )
        })
        .collect();
    assert_eq!(
        said.iter()
            .find(|(name, _)| name == "amber-swift-owl")
            .map(|(_, failure)| failure.as_str()),
        Some(TITLING_OFF),
        "{said:?}"
    );
    assert_eq!(
        said.iter()
            .find(|(name, _)| name == "brisk-copper-moth")
            .map(|(_, failure)| failure.as_str()),
        Some(""),
        "{said:?}"
    );
}

/// A session never prompted owes no title, so show does not say titling is off for it.
#[tokio::test]
async fn a_session_with_no_prompt_is_not_said_to_await_a_titler() {
    let f = fixture(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.mint("amber-swift-owl").await;
    f.catch_up().await;
    let api = f.reading(Arc::new(Declaring(WITHOUT_TITLER)));
    assert_eq!(shown_failure(&api).await, "");
}

/// A title owed for a project nobody registered hosts no titler.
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
