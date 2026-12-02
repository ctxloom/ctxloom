//! The titler of a session owed a generated title (the daemon's own, not a
//! client's): a no-context one-shot under the agent the project's config
//! names for `infrastructure.titling`, in the environment the titled
//! session's own launch recorded (none for a session no launch recorded: the
//! DAEMON's environment is scrubbed on purpose and never a titler's), minted
//! with a launch title so nothing is generated for it. A project whose config
//! names no such agent has titling OFF, and that is recorded on the session,
//! never silently skipped: no model is ever inferred.

use daemon_application::{ChildInputs, HostProject, HostRequest, TitleHost};
use daemon_board::TitleOwed;
use library_application::{Flags, Function, RunRequest};
use run_application::OneShot;
use run_ports::Edge;
use session_policies::{launch_title, title_prompt, TitleFailure};

use crate::server::Api;

/// The code a session's failure carries when the config names no titling
/// agent.
pub const TITLING_OFF: &str = "infrastructure-titling-off";

/// The NAMES a titling launch depends on, never their values: the agent, its
/// engine and the variables its environment references.
fn inputs_of(agent: Option<&library_application::AgentRow>) -> String {
    match agent {
        None => "titling=off".to_string(),
        Some(agent) => {
            let mut env = agent.env.clone();
            env.sort();
            format!(
                "agent={};engine={};env={}",
                agent.name,
                agent.engine,
                env.join(",")
            )
        }
    }
}

impl<E: Edge + 'static> Api<E> {
    /// What titles `owed`, as `handed` (its session's recorded launch) has it
    /// run: the one-shot, or why there is none: titling off in this project's
    /// config (a failure to record), or nothing to generate (its project is
    /// unknown, or this daemon reads no library).
    pub fn title_request(&self, owed: &TitleOwed, handed: &ChildInputs) -> TitleHost {
        let Some(row) = self
            .parts
            .index
            .index()
            .project_identified_by(&owed.project_id)
        else {
            return TitleHost::Skip;
        };
        let flags = Flags {
            trusted: self.trusts(&row.project_id),
            ..Flags::default()
        };
        let Some(libraries) = self.libraries.as_deref() else {
            return TitleHost::Skip;
        };
        let env: Vec<(String, String)> = handed
            .env
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let mut named = None;
        let read = libraries.read(&owed.project_dir, &env, &mut |library| {
            named = Some(
                library
                    .infrastructure_agent(&flags, Function::Titling)
                    .result,
            );
        });
        let (Ok(()), Some(Ok(agent))) = (read, named) else {
            return TitleHost::Skip;
        };
        let inputs = inputs_of(agent.as_ref());
        let Some(agent) = agent else {
            return TitleHost::Declined(TitleFailure {
                reason: TITLING_OFF.to_string(),
                kind: sessions::TitleFailureKind::NeedsChange,
                inputs,
            });
        };
        TitleHost::Host {
            request: Box::new(HostRequest {
                project: Some(HostProject {
                    id: row.project_id,
                    harp: row.harp,
                    root: row.root,
                }),
                cwd: owed.project_dir.clone(),
                env: handed.env.clone(),
                flags,
                request: OneShot {
                    run: RunRequest {
                        agent: agent.name,
                        prompt: title_prompt(owed),
                        no_context: true,
                        ..RunRequest::default()
                    },
                    title: launch_title(owed),
                    titling: Some(runs::TitlePurpose {
                        session: owed.session.clone(),
                        project_id: owed.project_id.clone(),
                        retitle: owed.retitle.clone(),
                        attempt: owed.attempt,
                        inputs: inputs.clone(),
                    }),
                    ..OneShot::default()
                },
                program: handed.program.clone(),
                holder: None,
            }),
            inputs,
        }
    }
}

#[cfg(test)]
#[path = "titles.test.rs"]
pub(crate) mod tests;
