use crate::At;

/// Who sits at a seat: a child has nobody beside it, a person's own seat has that person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatKind {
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

/// Who sent a message to a stopped seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sender {
    Person,
    /// The orchestrator that started the seat.
    Orchestrator,
    Other,
}

/// What follows a cut of a run, for each kind of seat (SEAT-LOST, SEAT-STOP, RUN-FEED-003). `was_busy`: it was in a turn.
/// A cut on purpose leaves nothing due, and so cancels a restart that was due. [inferred] An idle person's seat that crashed
/// has lost nothing, so nothing is asked.
pub fn follows(kind: SeatKind, cut: Cut, was_busy: bool) -> Follow {
    match (kind, cut, was_busy) {
        (_, Cut::OnPurpose, _) | (SeatKind::OneOff, _, _) => Follow::Nothing,
        (SeatKind::Child, _, false) => Follow::WaitForMessage,
        (SeatKind::Child, Cut::Limit { until: Some(at) }, true) => Follow::RestartAt(at),
        (SeatKind::Child, _, true) => Follow::Restart,
        (SeatKind::Person, _, true) => Follow::AskPerson,
        (SeatKind::Person, _, false) => Follow::Nothing,
    }
}

/// Whether a message from `from` starts a stopped (or given-up) seat. A child starts for its person and its own orchestrator;
/// a person's own seat has no terminal to start on, so only a resume starts it. What does not start it waits.
pub fn wakes_stopped(kind: SeatKind, from: Sender) -> bool {
    kind == SeatKind::Child && matches!(from, Sender::Person | Sender::Orchestrator)
}

#[cfg(test)]
#[path = "follow.test.rs"]
mod tests;
