//! The person's commands (`run`, `worker`, `inbox`, `config show`) and the daemon's side of `daemon stop`, wired to the daemon
//! over the person's door. A command that needs the daemon starts it (`start::ensure`), `list` too; what the daemon says is
//! read from its record, which only the person's user can read.

use std::io::{IsTerminal, Read};
use std::process::ExitCode;
use std::sync::Arc;

use file_system::Fs;
use process_env::EnvSnapshot;
use worker_cli::{
    new_call_id, CliError, Context, GrpcDesk, Outcome, Patience, Runner, Stdin, TerminalOrder,
};
use worker_host::Places;
use worker_ports::{RunId, WorkerAt, WorkerName};

use crate::error::{boxed, Failure, NextError};
use crate::health::{record_of, serving};
use crate::runner;
use crate::seams::Seams;
use crate::start;

/// What a person's command is.
pub enum Command {
    Run(worker_cli::RunArgs),
    Worker(worker_cli::WorkerCommand),
    Inbox(Option<worker_cli::InboxCommand>),
    Config(worker_cli::ConfigCommand),
}

/// The agent on the person's own terminal: the runner's code in this process, whose end code is the agent's. It is called from
/// the command's task, so the runtime gives its thread up to it while it waits.
struct TerminalRunner {
    fs: Arc<dyn Fs>,
    places: Places,
    seams: Seams,
    env: EnvSnapshot,
    runtime: tokio::runtime::Handle,
}

impl TerminalRunner {
    /// The runner of the process that runs the command, which must be inside its runtime.
    fn here(fs: &Arc<dyn Fs>, places: &Places, seams: &Seams, env: &EnvSnapshot) -> TerminalRunner {
        TerminalRunner {
            fs: Arc::clone(fs),
            places: places.clone(),
            seams: seams.clone(),
            env: crate::real::copy_of(env),
            runtime: tokio::runtime::Handle::current(),
        }
    }
}

impl Runner for TerminalRunner {
    fn say(&self, text: &str) -> bool {
        eprint!("{text}");
        true
    }

    fn run_one_off(
        &self,
        order: worker_cli::OneOffOrder,
        refused: futures::future::BoxFuture<'_, worker_cli::StartRefusal>,
    ) -> Result<worker_cli::OneOffEnd, CliError> {
        self.one_off(order, refused)
    }

    fn run_own(&self, order: worker_cli::OwnOrder) -> Result<worker_cli::OwnEnd, CliError> {
        // A program at her terminal is told by the worker's name, whichever session it is: a test names its stand-in by it.
        let place = WorkerName::from(order.worker.as_str());
        let params = runner::Params::new(
            &order.run,
            &order.session,
            order.record.clone(),
            order.directory.clone(),
        )
        .noted(order.noted.clone())
        .at_a_terminal();
        let host = runner::Host {
            env: &self.env,
            fs: Arc::clone(&self.fs),
            places: &self.places,
            seams: &self.seams,
            agent_env: runner::agent_env(&self.seams, &place),
        };
        // Her command is told the start's refusal by the door's answer: nothing is waited for beside the run.
        let refusal = Box::pin(std::future::pending::<runner::StartRefused>());
        let ended = tokio::task::block_in_place(|| {
            self.runtime.block_on(runner::serve(params, host, refusal))
        });
        match ended {
            Ok(done) => Ok(runner::own_end::end_of(&order.worker, &done)),
            Err(failure) => Err(CliError::RunnerFailed {
                worker: order.worker,
                ext_err_txt: format!("{} [{}]", crate::messages::say(&*failure), failure.code()),
            }),
        }
    }

    fn run(&self, order: TerminalOrder) -> Result<i32, CliError> {
        let worker = WorkerName::from(order.worker.as_str());
        let args = runner::Args {
            run: RunId::from(order.run.as_str()),
            worker: worker.clone(),
            at: WorkerAt::Terminal,
        };
        let host = runner::Host {
            env: &self.env,
            fs: Arc::clone(&self.fs),
            places: &self.places,
            seams: &self.seams,
            agent_env: runner::agent_env(&self.seams, &worker),
        };
        let ended = tokio::task::block_in_place(|| self.runtime.block_on(runner::run(args, host)));
        match ended {
            Ok(code) => Ok(i32::from(code)),
            Err(failure) => Err(CliError::RunnerFailed {
                worker: order.worker,
                ext_err_txt: format!("{} [{}]", crate::messages::say(&*failure), failure.code()),
            }),
        }
    }
}

impl TerminalRunner {
    /// The one-off request of `order`: this process is its runner, on pipes, until its first turn ends.
    fn one_off(
        &self,
        order: worker_cli::OneOffOrder,
        refused: futures::future::BoxFuture<'_, worker_cli::StartRefusal>,
    ) -> Result<worker_cli::OneOffEnd, CliError> {
        let params = runner::Params::new(
            &order.run,
            &order.session,
            order.record.clone(),
            order.directory.clone(),
        )
        .noted(order.noted.clone());
        let host = runner::Host {
            env: &self.env,
            fs: Arc::clone(&self.fs),
            places: &self.places,
            seams: &self.seams,
            // A test names its stand-in agent: a one-off request has no worker to name it by, so it is `one-off`.
            agent_env: runner::agent_env(&self.seams, &WorkerName::from("one-off")),
        };
        // What the session's row says of a refused start is told to the runner as the words it waits for.
        let refusal = Box::pin(async move {
            let said = refused.await;
            runner::StartRefused {
                why: said.why,
                detail: said.detail,
                advice: said.advice,
            }
        });
        let ended = tokio::task::block_in_place(|| {
            self.runtime.block_on(runner::serve(params, host, refusal))
        });
        match ended {
            Ok(done) => {
                // A signal ended the wait, and the record had not taken what the run told: said once, as the first refusal said it.
                if let Some(trouble) = &done.trouble {
                    eprintln!(
                        "the end of this request could not be recorded: {}",
                        worker_cli::plain::line(trouble)
                    );
                } else if !done.told {
                    // A request has no next run to tell it later: what is left is in its run's own store.
                    eprintln!(
                        "the daemon is away: the record of this run is kept in its own store, and is not told to the daemon"
                    );
                }
                Ok(runner::one_off_end::end_of(&order.run, &done))
            }
            Err(failure) => Err(CliError::RunnerFailed {
                worker: order.session,
                ext_err_txt: format!("{} [{}]", crate::messages::say(&*failure), failure.code()),
            }),
        }
    }
}

/// Standard input, as the real one is.
struct RealStdin;

impl Stdin for RealStdin {
    fn is_terminal(&self) -> bool {
        std::io::stdin().is_terminal()
    }

    fn read_all(&self) -> std::io::Result<String> {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text)?;
        Ok(text)
    }
}

/// What the daemon said to the telling that a damaged record is set aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lifted {
    /// The daemon held the damage, and has it off the worker.
    Told,
    /// The daemon held no damage for the worker: nothing was held back.
    NotHeld,
}

/// Tells the daemon that the damaged run record of `worker` is set aside, and waits until it has that on record, so that a resume that
/// follows is not refused for the damage. Always asked, also when there was nothing left to move (an earlier try may have moved the
/// file and been cut off before this), and a daemon is started if none serves: the damage is in its store, and is there when it begins
/// again. A record that could not be moved is an answer with its reason, which she reads.
pub(crate) async fn lift_damage(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    worker: &worker_ports::WorkerName,
) -> Result<Lifted, Failure> {
    use door_proto::workerdoor::v1::worker_answer::Answer;
    use worker_cli::SessionDesk as _;
    let desk = desk(fs, places, seams, true).await?.ok_or_else(|| {
        boxed(NextError::SetAsideFailed {
            worker: worker.to_string(),
            why: "no daemon serves".to_owned(),
        })
    })?;
    let answer = desk
        .door_set_aside(door_proto::workerdoor::v1::NamedRequest {
            call_id: new_call_id(),
            worker: worker.to_string(),
        })
        .await
        .map_err(|e| {
            boxed(NextError::SetAsideFailed {
                worker: worker.to_string(),
                why: e.to_string(),
            })
        })?;
    match answer.answer {
        Some(Answer::Refused(r)) if r.code == "set-aside-failed" => {
            Err(boxed(NextError::SetAsideFailed {
                worker: worker.to_string(),
                why: r.detail,
            }))
        }
        // Not damaged to the daemon's mind, or not a worker of the new core: nothing is held back.
        Some(Answer::Refused(_)) => Ok(Lifted::NotHeld),
        _ => Ok(Lifted::Told),
    }
}

/// The desk of the daemon that serves at `places`, started if none does.
pub(crate) async fn desk(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    start_it: bool,
) -> Result<Option<GrpcDesk>, Failure> {
    if start_it {
        let supervisor = start::own_supervisor(places, seams.nats_server.as_deref())?;
        start::ensure(fs.as_ref(), places, supervisor, start::LIMIT).await?;
    } else if serving(fs.as_ref(), places).await.is_none() {
        return Ok(None);
    }
    let record = record_of(fs.as_ref(), places).ok_or_else(|| {
        boxed(NextError::DaemonNotServing {
            seconds: 0,
            log: places.supervisor_log().display().to_string(),
        })
    })?;
    // A daemon that is killed while a command is under way is started again by its supervisor as another server: the tries that
    // follow read its record again.
    let (fs, places) = (Arc::clone(fs), places.clone());
    Ok(Some(
        GrpcDesk::new(record, Patience::commands())
            .renewing(move || record_of(fs.as_ref(), &places)),
    ))
}

fn show(outcome: &Outcome) -> ExitCode {
    print!("{}", outcome.stdout);
    eprint!("{}", outcome.stderr);
    ExitCode::from(outcome.code)
}

/// Runs one of the person's commands against the daemon of `places`, which it starts when none serves.
pub async fn execute(
    command: Command,
    json: bool,
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    env: &EnvSnapshot,
) -> Result<ExitCode, Failure> {
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    // Refused before a daemon is started for it: only `run` and `worker resume` need a terminal.
    let wants_terminal = match &command {
        // A one-off request is a script's too: it needs no terminal.
        Command::Run(args) if args.one_shot.is_some() => None,
        Command::Run(_) => Some("run"),
        Command::Worker(worker_cli::WorkerCommand::Resume { .. }) => Some("worker resume"),
        _ => None,
    };
    if let (false, Some(named)) = (terminal, wants_terminal) {
        let error = CliError::NeedsTerminal {
            command: named.to_owned(),
        };
        return Ok(show(&Outcome::refused(&error)));
    }
    let desk = desk(fs, places, seams, true)
        .await?
        .expect("a desk of a daemon that was started");
    let directory = env.cwd().map_err(|e| {
        boxed(NextError::WorkingDirectory {
            ext_err_txt: e.to_string(),
        })
    })?;
    let terminal_runner = TerminalRunner::here(fs, places, seams, env);
    let ctx = Context {
        desk: &desk,
        sessions: &desk,
        runner: &terminal_runner,
        stdin: &RealStdin,
        now: std::time::UNIX_EPOCH + seams.clock.now().since_epoch(),
        zone: seams.zone.as_ref(),
        json,
        terminal,
        directory,
        new_id: &new_call_id,
    };
    if let Command::Worker(worker_cli::WorkerCommand::Transcript {
        how: Some(worker_cli::TranscriptCommand::Watch { name }),
        ..
    }) = &command
    {
        // Followed as it comes: each thing is written and flushed when the daemon says it, and the command ends with the worker or with
        // the person's Ctrl-C, which ends this program and nothing else. A daemon that was gone and serves again is another
        // connection (its record is read again, and one is started if none serves), asked with the cursor that was kept.
        let mut out = |text: &str| {
            use std::io::Write as _;
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(text.as_bytes());
            let _ = out.flush();
        };
        let mut following = match worker_cli::Following::of(&ctx, name).await {
            Ok(following) => following,
            Err(error) => return Ok(show(&Outcome::refused(&error))),
        };
        let mut first = true;
        loop {
            // The desk of the daemon that serves now: the first is the one made above, the next are made when the daemon was gone.
            let fresh = if first {
                None
            } else {
                Some(
                    self::desk(fs, places, seams, true)
                        .await?
                        .expect("a desk of a daemon that was started"),
                )
            };
            let again = Context {
                desk: fresh
                    .as_ref()
                    .map_or(ctx.desk, |d| d as &dyn worker_cli::Desk),
                sessions: ctx.sessions,
                runner: ctx.runner,
                stdin: ctx.stdin,
                now: ctx.now,
                zone: ctx.zone,
                json: ctx.json,
                terminal: ctx.terminal,
                directory: ctx.directory.clone(),
                new_id: ctx.new_id,
            };
            first = false;
            match worker_cli::watch_on(&again, &mut following, &mut out).await {
                Ok(()) => return Ok(ExitCode::SUCCESS),
                Err(CliError::DaemonGone { .. }) => {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
                Err(error) => return Ok(show(&Outcome::refused(&error))),
            }
        }
    }
    let outcome = match command {
        Command::Run(args) => worker_cli::run(&ctx, args).await,
        Command::Worker(command) => worker_cli::worker(&ctx, command).await,
        Command::Inbox(command) => worker_cli::inbox(&ctx, command).await,
        Command::Config(command) => worker_cli::config(&ctx, command).await,
    };
    Ok(show(&outcome))
}

/// The daemon's side of `daemon stop`, when a daemon serves: ends its agents if asked, and says how many run still. `None`
/// when no daemon serves. The caller goes no further when the outcome is a failure and the agents were to be ended.
pub async fn stop_agents(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    env: &EnvSnapshot,
    with_agents: bool,
) -> Result<Option<Outcome>, Failure> {
    let Some(desk) = desk(fs, places, seams, false).await? else {
        return Ok(None);
    };
    let directory = env.cwd().unwrap_or_default();
    // A stop of the daemon runs no agent.
    let terminal_runner = TerminalRunner::here(fs, places, seams, env);
    let ctx = Context {
        desk: &desk,
        sessions: &desk,
        runner: &terminal_runner,
        stdin: &RealStdin,
        now: std::time::UNIX_EPOCH + seams.clock.now().since_epoch(),
        zone: seams.zone.as_ref(),
        json: false,
        terminal: false,
        directory,
        new_id: &new_call_id,
    };
    Ok(Some(worker_cli::daemon_stop(&ctx, with_agents).await))
}
