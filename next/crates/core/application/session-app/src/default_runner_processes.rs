//! DefaultRunnerProcesses: the reactor `runner-processes` of the page. A child's start that was made has its key made and its runner
//! started; a run that was lost has a runner started that settles it; a runner that did not stop or does not settle is ended. A run
//! that has ended has its key taken back. A start that cannot be made is the end of that run as one that could not start; a runner that
//! settles and cannot be started is told as the session's giving up, with why.
//!
//! It begins an act and returns, with one exception: the end of a runner waits until the process is gone, and the defence is this. The
//! run is over only when its process is, and the wait is what lets a daemon that is killed meanwhile be given the wish again, since
//! angzarr gives an event again until it is handled. Behind the wait stand only this session's own later events for this reactor
//! (the loss, the end of the run, the next start), which must wait for that process anyway; a stop goes to the run by another
//! handler and is not held, and other sessions are held only when all eight instances of the reactor are ending a runner at once.
//! The wait is bounded: each of at most two processes is given its grace (5 s) and, after the kill, 5 s more, so 20 s at most. A
//! process that is not gone then is told as the runner's loss, as ever, and the settle time and three losses end in the session's
//! giving up. What the runner makes of its start comes as the runner's own facts, and the loss of one as the daemon's look at its
//! lock. Asked twice: a second runner for the same run finds the lock taken and leaves; ending twice does nothing; a key that is gone
//! is gone, and the session records the end of a run once. A one-off request's runner and a person's own are not started here: they are
//! the person's own commands.

use session::domain::RunnerEndWhy;
use session::domain::{
    RecordNotSettled, RecordRunEnded, RecordRunnerGone, RunEnded, RunnerEndWanted, RunnerLost,
    SessionEnded, SessionRoot, StartMade,
};
use words_v2::domain::{Ending, Kind};

use angzarr_embedded::markup::AggregateRoot as _;

use crate::domain::*;
use crate::keys::RunKeys;
use crate::runners::RunnerStart;

#[derive(Clone, Debug, Default)]
pub struct DefaultRunnerProcesses {
    pub keys: Option<RunKeys>,
}

/// The fact that a run whose runner never came is over, at `when`.
pub fn never_came(run: &str, when: angzarr_embedded::Timestamp) -> RecordRunEnded {
    RecordRunEnded {
        run: run.to_owned(),
        how: Ending::CouldNotStart,
        code: 0,
        signal: 0,
        goes_on_as: String::new(),
        store_damaged: false,
        unreadable: String::new(),
        problem: String::new(),
        limit_until: angzarr_embedded::Timestamp::UNIX_EPOCH,
        differs: vec![],
        unanswered: vec![],
        cut_on_purpose: false,
        turn_completed: false,
        turn_cut: false,
        when,
    }
}

impl DefaultRunnerProcesses {
    fn keys(&self) -> Result<&RunKeys, Bug> {
        self.keys
            .as_ref()
            .ok_or_else(|| Bug::new("session-app-without-keys"))
    }

    /// The runner of `run` started, its key made first. `Err` says why not.
    fn start(&self, start: &RunnerStart) -> Result<(), String> {
        let keys = self.keys().map_err(|e| e.to_string())?;
        let mut start = start.clone();
        start.record = keys.make(&start.session, &start.run)?;
        let start = &start;
        // A runner that has gone takes with it the key of a run that has ended: a runner that settles does not attach, and there is nothing
        // else to tell the door that it is gone.
        let (keys, run) = (keys.clone(), start.run.clone());
        let exited = keys.clone();
        let settles = start.settles;
        keys.start(
            start,
            Box::new(move || {
                if settles {
                    exited.settler_gone(&run);
                } else {
                    exited.runner_gone(&run);
                }
            }),
        )
    }
}

impl RunnerProcesses for DefaultRunnerProcesses {
    async fn start_made_verdict(
        &self,
        _: &StartMade,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    /// A child's run is started in a process of its own; a one-off request's and a person's own are started by that person's command.
    async fn start_made(
        &self,
        event: &StartMade,
        ctx: &ReactorContext,
    ) -> Result<Outputs<RunnerProcessesSends>, Bug> {
        let launch = &event.launch;
        // Once more, with only the later end: no second runner (SESSION-START-001).
        if event.again || launch.opening.kind != Kind::Child {
            return Ok(Outputs::new());
        }
        let start = RunnerStart {
            session: launch.opening.name.clone(),
            run: launch.run.clone(),
            record: String::new(),
            until: event.until.as_second(),
            directory: launch.opening.directory.clone(),
            settles: false,
        };
        Ok(match self.start(&start) {
            Ok(()) => Outputs::new(),
            Err(why) => {
                eprintln!(
                    "runner-processes: the runner of {} was not started: {why}",
                    start.run
                );
                Outputs::new().send_to(
                    SessionRoot::of(ctx.source_root().clone()),
                    never_came(&start.run, ctx.recorded_at()),
                )
            }
        })
    }

    async fn runner_lost_verdict(
        &self,
        _: &RunnerLost,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    /// A runner that settles the run: it is told so, begins nothing and answers that the run is over.
    async fn runner_lost(
        &self,
        event: &RunnerLost,
        ctx: &ReactorContext,
    ) -> Result<Outputs<RunnerProcessesSends>, Bug> {
        // Once more, with only the later end: the runner that settles is there (SESSION-START-001).
        if event.again {
            return Ok(Outputs::new());
        }
        let start = RunnerStart {
            session: worker_rules::session_of(&event.run).to_owned(),
            run: event.run.clone(),
            record: String::new(),
            until: event.until.as_second(),
            directory: String::new(),
            settles: true,
        };
        Ok(match self.start(&start) {
            Ok(()) => Outputs::new(),
            Err(why) => Outputs::new().send_to(
                SessionRoot::of(ctx.source_root().clone()),
                RecordNotSettled {
                    run: event.run.clone(),
                    r#where: format!("no runner could be started to settle it: {why}"),
                },
            ),
        })
    }

    async fn run_ended_verdict(
        &self,
        _: &RunEnded,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn run_ended(
        &self,
        event: &RunEnded,
        _: &ReactorContext,
    ) -> Result<Outputs<RunnerProcessesSends>, Bug> {
        let keys = self
            .keys
            .as_ref()
            .ok_or_else(|| Bug::new("session-app-without-keys"))?;
        keys.take_back(&event.run);
        Ok(Outputs::new())
    }

    async fn session_ended_verdict(
        &self,
        _: &SessionEnded,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    /// A session that ended with no run (its start was refused) has a key that no run's end takes back. A session that ends because the
    /// person typed a clear names the run that goes on in the next one: that run is a run of its own, with a key of its own, made here
    /// and only for the next session of the same worker.
    async fn session_ended(
        &self,
        event: &SessionEnded,
        _: &ReactorContext,
    ) -> Result<Outputs<RunnerProcessesSends>, Bug> {
        let keys = self
            .keys
            .as_ref()
            .ok_or_else(|| Bug::new("session-app-without-keys"))?;
        keys.take_back_session(&event.session);
        if crate::keys::goes_on_in_the_next_session(
            &format!("{}.1", event.session),
            &event.run_goes_on,
        ) {
            keys.make(
                worker_rules::session_of(&event.run_goes_on),
                &event.run_goes_on,
            )
            .map_err(|_| Bug::new("session-app-no-key-for-the-run-that-goes-on"))?;
        }
        Ok(Outputs::new())
    }

    async fn runner_end_wanted_verdict(
        &self,
        _: &RunnerEndWanted,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn runner_end_wanted(
        &self,
        event: &RunnerEndWanted,
        ctx: &ReactorContext,
    ) -> Result<Outputs<RunnerProcessesSends>, Bug> {
        // Whatever lives and holds the lock of the run's session is ended, with all it started, and so is the process that was started for
        // the run; a runner that hangs is ended before the next is started.
        // The act waits for the process to be gone (see the head comment). One that is not gone is told as the runner's loss, as ever: the
        // settle time and the three losses lead to the session's giving up, which the person is told. It is not a failure of the event: three
        // quick tries and a dead letter would leave the session "ending" for good, with nothing that tells her.
        let ended = match self.keys.clone() {
            Some(keys) => {
                let (session, run) = (
                    worker_rules::session_of(&event.run).to_owned(),
                    event.run.clone(),
                );
                tokio::task::spawn_blocking(move || keys.end(&session, &run))
                    .await
                    .map_err(|_| Bug::new("session-app-runner-end-did-not-return"))?
            }
            None => Ok(false),
        };
        if let Err(why) = &ended {
            eprintln!(
                "runner-processes: the runner of {} is not gone: {why}",
                event.run
            );
        }
        // A runner that could not be ended was there: only an end that found nobody can say that none ever came.
        let came = ended.unwrap_or(true);
        let session = SessionRoot::of(ctx.source_root().clone());
        Ok(match event.why {
            // A runner that never held the lock and never made a store never came: the run is over, as one that could not start.
            RunnerEndWhy::DidNotStart if !came => {
                Outputs::new().send_to(session, never_came(&event.run, ctx.recorded_at()))
            }
            // Every other end finds nobody, or ends what it found, and the lock is free: the runner is gone, and a runner that settles is
            // started. No phase is left that only a start of the daemon gets out of.
            _ => Outputs::new().send_to(
                session,
                RecordRunnerGone {
                    run: event.run.clone(),
                },
            ),
        })
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<RunnerProcessesSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }
}
