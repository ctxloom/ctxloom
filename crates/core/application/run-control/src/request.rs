//! What a run is asked and what it came to: the vocabulary a command and the
//! daemon's hosting of a run share.

use client_args::{Flags, RunRequest};
use library_application::Notice;

use crate::error::RunControlError;

/// What a one-shot is asked.
#[derive(Clone, Debug, Default)]
pub struct OneShot {
    /// What the library plans from: the agent or the hand-assembled context,
    /// the prompt, the saved command.
    pub run: RunRequest,
    /// `--engine`: the engine to drive instead of the plan's.
    pub engine: String,
    /// `--session <harp>`: the session to resume (owner ruling 115); empty
    /// is a new session.
    pub session: String,
    /// What the run is FOR when it is for more than its prompt: a distill's
    /// item, recorded on the run's enqueue so its answer is written as the
    /// item's distilled form by a policy on the recorded answer.
    pub distill: Option<runs::DistillPurpose>,
    /// The title the session is minted with (what the run is called in a
    /// listing); empty is untitled, and a title is generated for it if it is
    /// a person's or an agent's.
    pub title: String,
    /// What the run is FOR when it is a session's titler: the session its
    /// answer is to suggest a title for, recorded on the run's enqueue.
    pub titling: Option<runs::TitlePurpose>,
}

/// A distill run whose answer is recorded and waits to be written as the item's
/// form: what the effect that hosts the run writes (INTERIM: the file is
/// written host-side by that effect until the runner client writes it).
#[derive(Clone, Debug, PartialEq)]
pub struct DistillDue {
    /// The run's stream root, as text.
    pub run: String,
    /// The session's id.
    pub session: String,
    pub purpose: runs::DistillPurpose,
    pub answer: String,
}

/// What a one-shot answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub harp: String,
    pub session: String,
    pub engine: String,
    pub answer: String,
}

impl Answer {
    /// The reply as a primary may hold it where no human reads it: one
    /// escaped `<message>` element (owner ruling 2026-11-20), the same
    /// containment a hook-delivered message has. The reply is trimmed.
    pub fn contained(&self) -> String {
        hook_relay::contained_reply(&self.session, &self.harp, self.answer.trim_end())
    }
}

/// What a human's session came to: it was hers, and it is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub harp: String,
    pub session: String,
    pub engine: String,
    /// The engine's exit code, none where a signal ended it.
    pub code: Option<i32>,
}

/// What a command came to: its answer or its error, and what it noticed. The
/// error is the client's own ([`RunControlError`]) unless the daemon's
/// hosting of a run names its own.
pub struct Done<T, E = RunControlError> {
    pub result: Result<T, E>,
    pub notices: Vec<Notice>,
}

/// What a driving adapter calls: the run use cases behind one trait, blocking.
pub trait RunService {
    /// `run --one-shot`.
    fn one_shot(&mut self, flags: &Flags, request: &OneShot) -> Done<Answer>;

    /// `run`: the human's session, in her terminal.
    fn interactive(&mut self, flags: &Flags, request: &OneShot) -> Done<Ended>;
}
