//! What a session takes: the deliveries its own record says it can be sent.
//! A message command carries no capability evidence; the target's aggregate
//! decides from the engine and owner its launch recorded.

use crate::wake::wakeable;
use crate::{Delivery, SessionState};

/// The deliveries a child the daemon hosts takes on `engine` EXACTLY: what the
/// engine's adapter declares (`run_ports::ChildEngine::deliveries`); the
/// composition root's test holds this table to the adapters, and each adapter's
/// own test holds its list to what its conversation takes. An engine with
/// no child adapter takes none.
pub fn engine_deliveries(engine: &str) -> &'static [Delivery] {
    match engine {
        "claude-code" => &[
            Delivery::Wake,
            Delivery::Steer,
            Delivery::Urgent,
            Delivery::Interrupt,
        ],
        "opencode" => &[Delivery::Wake, Delivery::Steer, Delivery::Interrupt],
        _ => &[],
    }
}

/// The deliveries a primary's terminal takes EXACTLY on `engine`: what the
/// engine's terminal feed declares (`run_ports::TerminalWake::deliveries`); the
/// composition root's test holds this table to the adapters. claude's terminal
/// takes no interrupt (nothing cancels its running tool); an engine whose
/// terminal feed places nothing by kind takes a wake only.
pub fn terminal_deliveries(engine: &str) -> &'static [Delivery] {
    match engine {
        "claude-code" => &[Delivery::Wake, Delivery::Steer, Delivery::Urgent],
        _ => &[Delivery::Wake],
    }
}

/// The deliveries the daemon's own notices may be sent `held`
/// (`SendMessage.record_unwakeable`): a primary's, wakeable or not, because a notice to an engine-less primary is recorded and
/// waits for its first run; a child's, what its engine takes.
pub fn told_by_the_daemon(held: &SessionState) -> Vec<Delivery> {
    match driven(held) {
        true => takes(held),
        false => vec![Delivery::Wake],
    }
}

/// Whether the daemon drives `held`: a child it hosts, or a session whose own
/// launch is recorded (owned or not).
fn driven(held: &SessionState) -> bool {
    held.owner.is_some() || held.driven
}

/// The deliveries `held` takes: a driven session the daemon hosts takes what
/// its engine does; a primary takes what its engine's terminal does
/// ([`terminal_deliveries`]) while it is wakeable (it names an engine); any
/// other session none.
pub fn takes(held: &SessionState) -> Vec<Delivery> {
    match driven(held) {
        true => engine_deliveries(&held.engine).to_vec(),
        false if wakeable(held) => terminal_deliveries(&held.engine).to_vec(),
        false => Vec::new(),
    }
}

/// The neutral order of the deliveries, least to most urgent. The wire's
/// numbers do not follow it.
const LADDER: [Delivery; 4] = [
    Delivery::Wake,
    Delivery::Steer,
    Delivery::Urgent,
    Delivery::Interrupt,
];

/// The delivery an engine that `takes` these carries out for `requested`: the
/// kind itself when taken, else the nearest LESS urgent kind taken, never a
/// more urgent one (an engine architecture is described by what it takes, not
/// by a special case). None when no kind at or below `requested` is taken,
/// which only an engine that takes no wake gives. The one place a delivery is
/// lowered.
pub fn degraded(requested: Delivery, takes: &[Delivery]) -> Option<Delivery> {
    let at = LADDER.iter().position(|kind| *kind == requested)?;
    LADDER[..=at]
        .iter()
        .rev()
        .find(|kind| takes.contains(kind))
        .copied()
}
