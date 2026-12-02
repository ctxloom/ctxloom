//! The default setup a first init makes after the project (owner ruling
//! 2026-12-02): the profiles and agents [`init_application::setup_plan`]
//! plans for the languages the project's root files show, each made as
//! `profile create`, `agent create` and `agent default` make it, under a
//! request id derived from the init's own (a retry finds each write as it
//! left it). Every agent carries the engine the project resolves and the
//! runtime the person chose, both written explicitly: no model is chosen
//! here, and no runtime is inherited.
//!
//! No runtime chosen (off a terminal without `--runtime`): the profiles are
//! made and no agent is, and the response says why.

use daemon_api_contract::LibraryWriteRequest as _;
use daemon_proto::v1;
use daemon_proto::Carries as _;
use init_application::{detect_languages, marker_files, needs, setup_plan, Plan, RUNTIME_CHOICES};
use run_ports::Edge;

use crate::init::{derived_id, error_notice, given_of};
use crate::server::Api;

/// What the default setup asks the writes to make.
pub(crate) struct SetupWrites {
    pub(crate) profiles: Vec<v1::CreateProfileRequest>,
    pub(crate) agents: Vec<v1::CreateAgentRequest>,
    pub(crate) default_agent: Option<v1::SetDefaultAgentRequest>,
}

/// `plan` as the requests of the writes that make it under `parent`, its
/// agents on `engine` at `runtime` (none: no agent, no default).
pub(crate) fn writes(
    plan: &Plan,
    (parent, engine, runtime): (&str, &str, &str),
    request: &v1::InitProjectRequest,
) -> SetupWrites {
    let id = |key: String| derived_id(&request.request_id, &key);
    let profiles = plan
        .profiles
        .iter()
        .map(|profile| v1::CreateProfileRequest {
            parent: parent.to_string(),
            profile_id: profile.name.clone(),
            profile: Some(v1::Profile {
                parents: profile.parents.clone(),
                bundles: profile.bundles.clone(),
                ..<v1::Profile as Default>::default()
            }),
            request_id: id(format!("setup:profile:{}", profile.name)),
            caller: request.caller.clone(),
            ..v1::CreateProfileRequest::default()
        })
        .collect();
    if runtime.is_empty() {
        return SetupWrites {
            profiles,
            agents: Vec::new(),
            default_agent: None,
        };
    }
    let agents = plan
        .agents
        .iter()
        .map(|agent| v1::CreateAgentRequest {
            parent: parent.to_string(),
            agent_id: agent.name.clone(),
            agent: Some(v1::Agent {
                engine: engine.to_string(),
                profiles: vec![agent.profile.clone()],
                runtime: runtime.to_string(),
                ..<v1::Agent as Default>::default()
            }),
            request_id: id(format!("setup:agent:{}", agent.name)),
            caller: request.caller.clone(),
            ..v1::CreateAgentRequest::default()
        })
        .collect();
    let default_agent = Some(v1::SetDefaultAgentRequest {
        parent: parent.to_string(),
        agent: plan.default_agent.to_string(),
        request_id: id("setup:default-agent".to_string()),
        caller: request.caller.clone(),
        ..v1::SetDefaultAgentRequest::default()
    });
    SetupWrites {
        profiles,
        agents,
        default_agent,
    }
}

/// The edit that makes the project's `default` profile include
/// ctxloom-default's general bundles, as `profile edit --add-bundle` asks
/// it, under a request id derived from the init's own.
pub(crate) fn inheritance(
    parent: &str,
    request: &v1::InitProjectRequest,
) -> v1::UpdateProfileRequest {
    v1::UpdateProfileRequest {
        profile: Some(v1::Profile {
            name: format!("{parent}/bundles/project/profiles/default"),
            ..<v1::Profile as Default>::default()
        }),
        add_bundles: init_application::default_profile_bundles(),
        request_id: derived_id(&request.request_id, "setup:inherit-default"),
        caller: request.caller.clone(),
        ..v1::UpdateProfileRequest::default()
    }
}

/// The runtime a first init writes: `--runtime`, else the answer to the
/// runtime question; none when neither names one of the three axes.
fn runtime_of(request: &v1::InitProjectRequest) -> String {
    let flagged = request.runtime.trim();
    if RUNTIME_CHOICES.contains(&flagged) {
        return flagged.to_string();
    }
    needs::chosen(&given_of(&request.answers))
        .runtime
        .unwrap_or_default()
}

fn result(kind: &str, name: &str, outcome: &str, error: Option<v1::Notice>) -> v1::InitSetupResult {
    v1::InitSetupResult {
        kind: kind.to_string(),
        name: name.to_string(),
        outcome: outcome.to_string(),
        error,
    }
}

impl<E: Edge + 'static> Api<E> {
    /// The `default` profile includes ctxloom-default's general bundles when
    /// the remote is registered, whether or not its clone fetched anything
    /// (the notice of a failed clone says to run `deps pull`). A person who
    /// declined the remote at the prompt gets a bare profile.
    async fn inherit_default(
        &self,
        request: &v1::InitProjectRequest,
        parent: &str,
        done: &mut v1::InitProjectResponse,
    ) {
        let registered = done
            .remotes
            .iter()
            .any(|r| r.remote_id == init_application::DEFAULT_REMOTE_ID && r.registered);
        if !registered {
            return;
        }
        let edit = inheritance(parent, request);
        let wrote = self
            .library_write(&edit, "profile edit", |library, flags, apply| {
                library_api::served_writes::update_profile::plan(library, flags, &edit, apply)
            })
            .await;
        done.setup
            .push(outcome("inherit", "default", wrote.map(|_| ())));
    }

    /// The default setup of a first init under `parent` (module docs), what
    /// came of each write said in `done.setup`; never a failure of the init.
    pub(crate) async fn default_setup(
        &self,
        request: &v1::InitProjectRequest,
        parent: &str,
        done: &mut v1::InitProjectResponse,
    ) {
        self.inherit_default(request, parent, done).await;
        let Ok((site, _)) = self
            .resolve(
                request.target(),
                request.caller_cwd(),
                request.caller_env(),
                request.caller_globals(),
            )
            .await
        else {
            done.setup_note = init_application::SETUP_NOT_MADE.to_string();
            return;
        };
        let root = site
            .libraries
            .root(&site.at, &site.env)
            .unwrap_or_else(|| site.at.clone());
        let present = site
            .libraries
            .present_files(&root, &site.env, &marker_files());
        let plan = setup_plan(&detect_languages(&present));
        let mut engine = String::new();
        let _ = site.libraries.read(&site.at, &site.env, &mut |library| {
            if let Ok(found) = library.default_engine(&site.flags).result {
                engine = found;
            }
        });
        let mut runtime = runtime_of(request);
        if engine.is_empty() {
            runtime.clear();
        }
        let made = writes(&plan, (parent, &engine, &runtime), request);
        for create in &made.profiles {
            let wrote = self
                .library_write(create, "profile create", |library, flags, apply| {
                    library_api::served_writes::create_profile::plan(library, flags, create, apply)
                })
                .await;
            done.setup
                .push(outcome("profile", &create.profile_id, wrote.map(|_| ())));
        }
        for create in &made.agents {
            let wrote = self
                .library_write(create, "agent create", |library, flags, apply| {
                    library_api::served_writes::create_agent::plan(library, flags, create, apply)
                })
                .await;
            done.setup
                .push(outcome("agent", &create.agent_id, wrote.map(|_| ())));
        }
        if let Some(default) = &made.default_agent {
            let wrote = self
                .library_write(default, "agent default", |library, flags, apply| {
                    library_api::served_writes::set_default_agent::plan(
                        library, flags, default, apply,
                    )
                })
                .await;
            done.setup
                .push(outcome("default-agent", &default.agent, wrote.map(|_| ())));
        }
        if runtime.is_empty() {
            done.setup_note = init_application::NO_AGENTS_WITHOUT_RUNTIME.to_string();
        } else {
            done.setup_runtime = runtime;
        }
    }
}

fn outcome(
    kind: &str,
    name: &str,
    wrote: Result<(), daemon_api_contract::ApiError>,
) -> v1::InitSetupResult {
    match wrote {
        Ok(()) => result(kind, name, "created", None),
        Err(error) => result(kind, name, "failed", Some(error_notice(&error))),
    }
}

#[cfg(test)]
#[path = "init_setup.test.rs"]
mod tests;
