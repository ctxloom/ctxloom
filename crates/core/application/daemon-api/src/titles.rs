//! The titler of a session owed a generated title (the daemon's own, not a
//! client's): a no-context one-shot under the agent the project's config
//! names for `infrastructure.titling`, in the environment the titled
//! session's own launch recorded (none for a session no launch recorded: the
//! DAEMON's environment is scrubbed on purpose and never a titler's), minted
//! with a launch title so nothing is generated for it. A project whose config
//! names no such agent has titling OFF: nothing is hosted and nothing is
//! recorded (the session stays owed), and what a session shows of it is
//! derived from that config when it is read ([`TitlingOff`]): no model is
//! ever inferred, and the off state is never an event.

use std::collections::BTreeMap;
use std::sync::Arc;

use client_args::Flags;
use client_args::RunRequest;
use daemon_application::{ChildInputs, HostProject, HostRequest, TitleHost};
use daemon_board::TitleOwed;
use daemon_proto::v1;
use library_application::Function;
use run_control::OneShot;
use run_ports::Edge;
use session_policies::{launch_title, title_prompt};

use crate::server::Api;
use crate::Libraries;

/// What a session shows as why it has no generated title when the config
/// names no titling agent: derived at read time, never recorded.
pub const TITLING_OFF: &str = "infrastructure-titling-off";

/// The NAMES a titling launch depends on, never their values: the agent, its
/// engine and the variables its environment references.
fn inputs_of(agent: &library_application::AgentRow) -> String {
    let mut env = agent.env.clone();
    env.sort();
    format!(
        "agent={};engine={};env={}",
        agent.name,
        agent.engine,
        env.join(",")
    )
}

impl<E: Edge + 'static> Api<E> {
    /// What titles `owed`, as `handed` (its session's recorded launch) has it
    /// run: the one-shot, or none: titling off in this project's config
    /// (nothing is recorded; the session stays owed), or nothing to generate
    /// (its project is unknown, or this daemon reads no library).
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
        let Some(agent) = agent else {
            return TitleHost::Skip;
        };
        let inputs = inputs_of(&agent);
        TitleHost::Host {
            request: Box::new(HostRequest {
                project: Some(HostProject {
                    harp: row.project_id.clone(),
                    id: row.project_id,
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

/// What derives "titling off" for the sessions a read serves: the sessions
/// the board says await a titler, in a project whose config names none.
#[derive(Clone)]
pub(crate) struct TitlingOff {
    libraries: Arc<dyn Libraries>,
    board: daemon_board::Boards,
    index: session_index::SessionIndexes,
    trusting: Option<crate::Trusting>,
}

impl TitlingOff {
    /// `sessions` read, each that awaits a titler and shows no failure of its
    /// own, in a project whose config names no titling agent, saying titling
    /// is off. One config read per project, the board's and the index's locks
    /// taken one at a time.
    pub(crate) fn mark<'a>(&self, sessions: impl IntoIterator<Item = &'a mut v1::Session>) {
        let awaiting = self.board.board().awaiting_titler();
        if awaiting.is_empty() {
            return;
        }
        let mut off: BTreeMap<String, bool> = BTreeMap::new();
        for session in sessions {
            if !session.title_failure.is_empty() || !awaiting.contains(&session.uid) {
                continue;
            }
            let Some(record) = self.index.index().find_by_id(&session.uid) else {
                continue;
            };
            let is_off = *off
                .entry(record.project_id.clone())
                .or_insert_with(|| self.names_no_titler(&record.project_id, &record.project_dir));
            if is_off {
                session.title_failure = TITLING_OFF.to_string();
            }
        }
    }

    /// Whether the project's config, read where the project is, names no
    /// titling agent. A config that cannot be read says nothing of it.
    fn names_no_titler(&self, project_id: &str, dir: &str) -> bool {
        let trusted = self
            .trusting
            .as_ref()
            .is_some_and(|trusting| trusting.index.index().trusts(project_id));
        let flags = Flags {
            trusted,
            ..Flags::default()
        };
        let mut named = None;
        let read = self.libraries.read(dir, &[], &mut |library| {
            named = Some(
                library
                    .infrastructure_agent(&flags, Function::Titling)
                    .result,
            );
        });
        matches!((read, named), (Ok(()), Some(Ok(None))))
    }
}

impl<E: Edge + 'static> Api<E> {
    /// What derives "titling off" for a read of sessions; none where this
    /// daemon reads no library.
    pub(crate) fn titling_off(&self) -> Option<TitlingOff> {
        Some(TitlingOff {
            libraries: Arc::clone(self.libraries.as_ref()?),
            board: self.parts.board.clone(),
            index: self.parts.index.clone(),
            trusting: self.trusting.clone(),
        })
    }
}

#[cfg(test)]
#[path = "titles.test.rs"]
pub(crate) mod tests;
