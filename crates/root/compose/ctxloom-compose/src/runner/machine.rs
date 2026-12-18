//! The runner's machine on a thread of its own: runner-core's [`Runner`]
//! over the engine's child half, fed every input in the order it came (the
//! daemon's orders, the engine's observations, the link's loss, the clock's
//! ticks), its facts and answers sent up through [`Upward`].

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use run_ports::ChildObservation;
use runner_core::{Applied, Cause, Clock, Fact, LaunchContext, Link, Message, Runner, Took, Up};
use tokio::sync::{mpsc, oneshot};

use super::engine::ChildHalf;

/// What the runner holds of the daemon's absence, shared with the link that reattaches: the
/// hello of an attach says it ([`Outage::state`]).
#[derive(Clone, Default)]
pub(crate) struct Outage(Arc<AtomicU8>);

impl Outage {
    fn keep(&self, state: runner_core::OutageState) {
        let word = match state {
            runner_core::OutageState::Attached => 0,
            runner_core::OutageState::Detached => 1,
            runner_core::OutageState::Grace => 2,
        };
        self.0.store(word, Ordering::SeqCst);
    }

    /// What the machine last held of the daemon's absence.
    pub(crate) fn state(&self) -> runner_core::OutageState {
        match self.0.load(Ordering::SeqCst) {
            0 => runner_core::OutageState::Attached,
            1 => runner_core::OutageState::Detached,
            _ => runner_core::OutageState::Grace,
        }
    }
}

/// How often the machine's timers are looked at when nothing comes.
const TICK: Duration = Duration::from_millis(250);

/// An order of the daemon's control stream, citing its recorded page.
#[derive(Debug)]
pub(crate) enum Order {
    Close(Cause),
    Stop(Cause),
    Interrupt(Cause),
    Clear { clear_id: String, cause: Cause },
}

/// What the machine is given.
pub(crate) enum Input {
    Observed(ChildObservation),
    /// A message of a turn down its Turn stream, and where to answer it.
    Feed {
        cause: Cause,
        message: Message,
        answer: oneshot::Sender<Took>,
    },
    /// Control message `number`, to be answered `Applied`.
    Control {
        number: u64,
        order: Order,
    },
    /// The daemon recorded this attach's grant of the outage warning, and
    /// cites its page.
    WarnGranted(Cause),
    /// The daemon recorded, at the re-attach, that it is back after an
    /// outage that warned the engine, and cites its page.
    WarnWithdrawn(Cause),
    /// The link to the daemon broke.
    Severed,
    /// The runner attached again, to this daemon or the next: what it held
    /// while none served is sent, in order.
    Restored,
}

/// What the machine sends up.
#[derive(Debug)]
pub(crate) enum Upward {
    Fact(Fact),
    Applied {
        number: u64,
        applied: Applied,
    },
    /// The engine ended for good: nothing more will come.
    Ended,
}

/// The link's half the machine holds: its facts, in order.
struct ChannelLink(mpsc::UnboundedSender<Upward>);

impl Link for ChannelLink {
    fn send(&mut self, up: Up) {
        // Nothing is held across an outage in this process yet: a flush
        // after one says nothing new.
        if let Up::Fact(fact) = up {
            let _ = self.0.send(Upward::Fact(fact));
        }
    }
}

/// The process's monotonic clock.
struct Since(Instant);

impl Clock for Since {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// Drive the runner of `context` over `engine` until its engine has ended
/// for good, or nothing can reach it any more.
pub(crate) fn run(
    context: LaunchContext,
    engine: ChildHalf,
    inputs: Receiver<Input>,
    up: mpsc::UnboundedSender<Upward>,
    outage: Outage,
) {
    let link = ChannelLink(up.clone());
    let mut runner = Runner::new(context, engine, link, Since(Instant::now()), []);
    runner.start();
    while !runner.ended() {
        match inputs.recv_timeout(TICK) {
            Ok(input) => given(&mut runner, input, &up),
            Err(RecvTimeoutError::Timeout) => runner.tick(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
        outage.keep(runner.outage_state());
    }
    let _ = up.send(Upward::Ended);
}

fn given<L: Link, C: Clock>(
    runner: &mut Runner<ChildHalf, L, C>,
    input: Input,
    up: &mpsc::UnboundedSender<Upward>,
) {
    match input {
        Input::Observed(observation) => runner.observe(observation),
        Input::Feed {
            cause,
            message,
            answer,
        } => {
            let _ = answer.send(runner.feed(cause, message));
        }
        Input::Control { number, order } => {
            let applied = match order {
                Order::Close(cause) => runner.close(cause),
                Order::Stop(cause) => runner.stop(cause),
                Order::Interrupt(cause) => runner.interrupt(cause),
                Order::Clear { clear_id, cause } => runner.clear(&clear_id, cause),
            };
            let _ = up.send(Upward::Applied { number, applied });
        }
        Input::WarnGranted(grant) => runner.grant_warning(grant),
        Input::WarnWithdrawn(page) => runner.withdraw_warning(page),
        Input::Severed => runner.severed(),
        Input::Restored => runner.restored(),
    }
}
