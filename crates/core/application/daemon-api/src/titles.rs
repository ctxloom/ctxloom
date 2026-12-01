//! The titler of a session owed a generated title (the daemon's own, not a
//! client's): a no-context one-shot under the project's `distiller` agent,
//! hosted in the DAEMON's own process environment (`env`, which the root
//! hands over: no client sent one), minted with a launch title so nothing is
//! generated for it. A project that declares no such agent has none: no
//! model is ever inferred, and the session keeps its literal title.

use daemon_application::{HostProject, HostRequest};
use daemon_board::TitleOwed;
use library_application::{Flags, RunRequest};
use run_application::OneShot;
use run_ports::Edge;
use session_policies::{launch_title, title_prompt, TITLER_AGENT};

use crate::server::Api;

impl<E: Edge + 'static> Api<E> {
    /// The one-shot that titles `owed`, in `env`; none when its project is
    /// unknown, this daemon reads no library, or the project declares no
    /// titler agent.
    pub fn title_request(&self, owed: &TitleOwed, env: &[(String, String)]) -> Option<HostRequest> {
        let row = self
            .parts
            .index
            .index()
            .project_identified_by(&owed.project_id)?;
        let flags = Flags {
            trusted: self.trusts(&row.project_id),
            ..Flags::default()
        };
        let mut declared = false;
        self.libraries
            .as_deref()?
            .read(&owed.project_dir, env, &mut |library| {
                declared = library
                    .agent_list(&flags)
                    .result
                    .is_ok_and(|rows| rows.iter().any(|agent| agent.name == TITLER_AGENT));
            })
            .ok()?;
        declared.then(|| HostRequest {
            project: Some(HostProject {
                id: row.project_id,
                harp: row.harp,
                root: row.root,
            }),
            cwd: owed.project_dir.clone(),
            env: env.iter().cloned().collect(),
            flags,
            request: OneShot {
                run: RunRequest {
                    agent: TITLER_AGENT.to_string(),
                    prompt: title_prompt(owed),
                    no_context: true,
                    ..RunRequest::default()
                },
                title: launch_title(owed),
                titling: Some(runs::TitlePurpose {
                    session: owed.session.clone(),
                    project_id: owed.project_id.clone(),
                    retitle: owed.retitle.clone(),
                }),
                ..OneShot::default()
            },
            program: None,
            holder: None,
        })
    }
}

#[cfg(test)]
#[path = "titles.test.rs"]
mod tests;
