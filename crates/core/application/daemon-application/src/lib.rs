//! The daemon's ONE launcher (owner T18), in the application ring: what the
//! user's daemon does with the one store (T14), over ports, so the
//! composition root only composes it.
//!
//! - Its START judges every run the store holds on its LEASE
//!   ([`Daemon::start_up`], P5): it holds `daemon.lock`, which proves every
//!   earlier daemon dead, so a run one held (a killed daemon's children) ends
//!   `RecordRunnerLost` (or orphaned, never started) through `run-launcher`'s
//!   [`Reaper`], before anything is hosted; a run a frontend holds is adopted: its
//!   lease is judged from the daemon's first sight of it.
//! - Each [`Daemon::tick`]: the read models catch up (the same folds the
//!   kernel runs inline, S32), the policy plan is made for each project on
//!   the board (`session-policies`), and its steps are taken: a launch
//!   claimed and minted, a child started (planned by its project's dry
//!   run, enqueued judged on its launcher's environment, its session home
//!   prepared and its engine started), a turn fed, a clear handed, an end
//!   asked; what a child said is recorded as its run's facts. A child's
//!   hand-off is read at each of its starts, deleted at its end, and a
//!   hand-off no open session holds is swept (T6, slice 4 U3).
//! - The one-shots it hosts ([`OneShots`], U4, T7): each is the run use
//!   case's one-shot run in the daemon over its one store, in its client's
//!   environment (the engine's TURN command, owner s4-Q8), its engine
//!   stopped by the tick's stop step once its run's stream asks.
//! - The interactive sessions it prepares ([`Terminals`], U5, T9): each is
//!   the run use case's interactive session run in the daemon, its one
//!   launch handed to the frontend that asked ([`Frontended`]), which starts
//!   it on the user's terminal and reports its start and exit.
//! - Engines are resolved by NAME through the registry the root composes
//!   ([`HostedEngine`]: an `Engine` beside its `ChildEngine`), never one
//!   adapter named in code.
//!
//! The clock, the runtime, the push and the poll stay the root's: it calls
//! [`Daemon::tick`] when a commit lands or the poll passes, and decides the
//! idle exit from [`Daemon::hosting`].

mod adopt;
mod daemon;
mod feed_token;
mod give_up;
mod holder_records;
mod idle;
mod lease;
mod liveness;
pub mod loaded;
mod one_shot;
mod ports;
pub mod reactions;
mod recorder;
mod rehost;
mod reports;
mod runner_child;
mod station_attach;
mod tail;
mod terminal;
mod unlaunched;
mod unvisited;

pub use daemon::STUCK_SURVEY_INTERVAL;
pub use daemon::{record_bootstrap, Daemon, Folds, Place, Ports, Taken};
pub use feed_token::answered;
pub use give_up::{parse as parse_give_up, RetryConfig, KEY as GIVE_UP_KEY};
pub use holder_records::StoreHolderRecords;
pub use idle::{IdleConfig, IdleConfigError, IdlePeriods};
pub use lease::runner_holder;
pub(crate) use lease::FRONTEND_HOLDERS;
pub use liveness::{Holding, Liveness, Open};
pub use one_shot::{
    Created, HostProject, HostRequest, OneShotHost, OneShots, Told, STOP_GRACE_MS, STOP_SIGNAL,
};
pub use ports::{
    child_env_field, ChildHomes, ChildInputs, ChildPlans, ChildWorkspaces, Ears, ForLaunch,
    HoldFlushed, Holds, HostedEngine, Monotonic, Program, Recording, StartHolds, StuckLetters,
    TitleHost, TitleHosting, Transcripts, WallClock,
};
pub use reports::RunRecord;
pub use run_launcher::{LostRun, Reaper, Swept};
pub use runner_child::{Down, RunnerChild, RunnerHosts, RunnerLaunch, RunnerStreams};
pub use station_attach::{
    AttachError, Attached, LaunchStation, Launched, Presented, StationAttach, StationHosts,
};
pub use tail::{
    stop_requested, unreadable_reason, BoxFuture, Logged, Read, Retry, RunLog, RunTail, Sleeper,
};
pub use terminal::{
    Created as TerminalCreated, FrontendReports, Frontended, Placed as TerminalPlaced,
    PreparedLaunches, RunCredentials, Seen, TerminalHost, TerminalRequest, Terminals,
    Told as TerminalTold, Waits, START_WITHIN,
};

#[cfg(test)]
#[path = "daemon.test.rs"]
mod tests;

#[cfg(test)]
#[path = "hosted.test.rs"]
mod hosted;

#[cfg(test)]
#[path = "hosted_runner.test.rs"]
mod hosted_runner;
