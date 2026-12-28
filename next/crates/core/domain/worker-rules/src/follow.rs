use crate::At;

/// Who sits at a worker: a child has nobody beside it, a person's own worker has that person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerKind {
    Child,
    Person,
    /// A one-off request: it has no next run, and nothing is asked of the person; its own process says how it ended.
    OneOff,
}

/// How a run came to be cut off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// Its runner or its agent ended without being told to, whatever the exit code.
    Crash,
    /// Someone stopped it, or the terminal was closed.
    OnPurpose,
    /// The agent reached a usage limit that it does not wait out; `until` is when the limit lifts, if told.
    Limit { until: Option<At> },
    /// The run's record could not be opened, so it never began: nothing is wrong with the agent, and nothing is started by
    /// itself again, since a start would meet the same record.
    RecordDamaged,
    /// The run was ended because its runner and the daemon speak versions that cannot talk. Nothing is wrong with the agent, and a
    /// new run, with the new version, goes on where this one was.
    Upgrade { at: At },
    /// An agent of an earlier run runs where ctxloom cannot end it, so this run never began. `at` is when the next try is to come.
    OldAgentRuns { at: At },
}

/// What follows a cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// A new run, after the wait of `Patience`.
    Restart,
    /// A new run, not before this moment.
    RestartAt(At),
    /// Nothing is started; the next message starts it.
    WaitForMessage,
    /// Nothing is started; the person decides, with what may have been lost in their inbox.
    AskPerson,
    /// Nothing, and nothing is due.
    Nothing,
}

/// Who sent a message to a stopped worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sender {
    Person,
    /// The orchestrator that started the worker.
    Orchestrator,
    Other,
}

/// What follows a cut of a run, for each kind of worker (WORKER-LOST, WORKER-STOP, RUN-FEED-003). `was_busy`: it was in a turn.
/// A cut on purpose leaves nothing due, and so cancels a restart that was due. [inferred] An idle person's worker that crashed
/// has lost nothing, so nothing is asked.
pub fn follows(kind: WorkerKind, cut: Cut, was_busy: bool) -> Follow {
    match (kind, cut, was_busy) {
        (_, Cut::OnPurpose, _) | (WorkerKind::OneOff, _, _) => Follow::Nothing,
        (WorkerKind::Child, Cut::RecordDamaged, _) => Follow::WaitForMessage,
        (WorkerKind::Person, Cut::RecordDamaged, _) => Follow::Nothing,
        // An upgrade is no crash: a child that was busy goes on at once (no wait that grows, and no giving up), an idle one with its
        // next message, and a person is told instead, since nothing can start an agent on her terminal for her.
        (WorkerKind::Child, Cut::Upgrade { at }, true) => Follow::RestartAt(at),
        // The old agent is waited for by its exit, which a try after a wait finds out: a child that has work goes on trying, and one that
        // has none waits for its next message; a person starts it again by resuming.
        (WorkerKind::Child, Cut::OldAgentRuns { at }, true) => Follow::RestartAt(at),
        (WorkerKind::Person, Cut::OldAgentRuns { .. }, _) => Follow::Nothing,
        (WorkerKind::Child, _, false) => Follow::WaitForMessage,
        (WorkerKind::Child, Cut::Limit { until: Some(at) }, true) => Follow::RestartAt(at),
        (WorkerKind::Child, _, true) => Follow::Restart,
        (WorkerKind::Person, _, true) => Follow::AskPerson,
        (WorkerKind::Person, _, false) => Follow::Nothing,
    }
}

/// Whether a message from `from` starts a stopped (or given-up) worker. A child starts for its person and its own orchestrator;
/// a person's own worker has no terminal to start on, so only a resume starts it. What does not start it waits.
pub fn wakes_stopped(kind: WorkerKind, from: Sender) -> bool {
    kind == WorkerKind::Child && matches!(from, Sender::Person | Sender::Orchestrator)
}

#[cfg(test)]
#[path = "follow.test.rs"]
mod tests;
