//! The person's commands (`run`, `seat`, `inbox`, `config show`) and the daemon's side of `daemon stop`, wired to the daemon
//! over the person's door. A command that needs the daemon starts it (`start::ensure`), `list` too; what the daemon says is
//! read from its record, which only the person's user can read.

use std::io::{IsTerminal, Read};
use std::process::ExitCode;
use std::sync::Arc;

use file_system::Fs;
use process_env::EnvSnapshot;
use seat_cli::{
    new_call_id, CliError, Context, GrpcDesk, Outcome, Patience, Runner, Stdin, TerminalOrder,
};
use seat_host::Places;
use seat_ports::{RunId, SeatName, SeatedAt};

use crate::error::{boxed, Failure, NextError};
use crate::health::{record_of, serving};
use crate::runner;
use crate::seams::Seams;
use crate::start;

/// What a person's command is.
pub enum Command {
    Run(seat_cli::RunArgs),
    Seat(seat_cli::SeatCommand),
    Inbox(Option<seat_cli::InboxCommand>),
    Config(seat_cli::ConfigCommand),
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
    fn run_one_off(&self, order: TerminalOrder) -> Result<seat_cli::OneOffEnd, CliError> {
        self.one_off(order)
    }

    fn run(&self, order: TerminalOrder) -> Result<i32, CliError> {
        let seat = SeatName::from(order.seat.as_str());
        let args = runner::Args {
            run: RunId::from(order.run.as_str()),
            seat: seat.clone(),
            at: SeatedAt::Terminal,
            one_off: false,
        };
        let host = runner::Host {
            env: &self.env,
            fs: Arc::clone(&self.fs),
            places: &self.places,
            seams: &self.seams,
            agent_env: runner::agent_env(&self.seams, &seat),
        };
        let ended = tokio::task::block_in_place(|| self.runtime.block_on(runner::run(args, host)));
        match ended {
            Ok(code) => Ok(i32::from(code)),
            Err(failure) => Err(CliError::RunnerFailed {
                seat: order.seat,
                ext_err_txt: format!("{} [{}]", crate::messages::say(&*failure), failure.code()),
            }),
        }
    }
}

impl TerminalRunner {
    /// The one-off request of `order`: this process is its runner, on pipes, until its first turn ends.
    fn one_off(&self, order: TerminalOrder) -> Result<seat_cli::OneOffEnd, CliError> {
        let seat = SeatName::from(order.seat.as_str());
        let args = runner::Args {
            run: RunId::from(order.run.as_str()),
            seat: seat.clone(),
            at: SeatedAt::Pipes,
            one_off: true,
        };
        let host = runner::Host {
            env: &self.env,
            fs: Arc::clone(&self.fs),
            places: &self.places,
            seams: &self.seams,
            // A test names its stand-in agent: a one-off request has no seat to name it by, so it is `one-off`.
            agent_env: runner::agent_env(&self.seams, &SeatName::from("one-off")),
        };
        let ended =
            tokio::task::block_in_place(|| self.runtime.block_on(runner::one_off(args, host)));
        match ended {
            Ok(ended) => Ok(runner::end_of(&order.run, &ended)),
            Err(failure) => Err(CliError::RunnerFailed {
                seat: order.seat,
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

/// The desk of the daemon that serves at `places`, started if none does.
async fn desk(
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
    // Refused before a daemon is started for it: only `run` and `seat resume` need a terminal.
    let wants_terminal = match &command {
        // A one-off request is a script's too: it needs no terminal.
        Command::Run(args) if args.one_shot.is_some() => None,
        Command::Run(_) => Some("run"),
        Command::Seat(seat_cli::SeatCommand::Resume { .. }) => Some("seat resume"),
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
        runner: &terminal_runner,
        stdin: &RealStdin,
        now: std::time::UNIX_EPOCH + seams.clock.now().since_epoch(),
        zone: seams.zone.as_ref(),
        json,
        terminal,
        directory,
        new_id: &new_call_id,
    };
    if let Command::Seat(seat_cli::SeatCommand::Transcript {
        how: Some(seat_cli::TranscriptCommand::Watch { name }),
        ..
    }) = &command
    {
        // Followed as it comes: each thing is written and flushed when the daemon says it, and the command ends with the seat or with
        // the person's Ctrl-C, which ends this program and nothing else. A daemon that was gone and serves again is another
        // connection (its record is read again, and one is started if none serves), asked with the cursor that was kept.
        let mut out = |text: &str| {
            use std::io::Write as _;
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(text.as_bytes());
            let _ = out.flush();
        };
        let mut following = match seat_cli::Following::of(&ctx, name).await {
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
                    .map_or(ctx.desk, |d| d as &dyn seat_cli::Desk),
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
            match seat_cli::watch_on(&again, &mut following, &mut out).await {
                Ok(()) => return Ok(ExitCode::SUCCESS),
                Err(CliError::DaemonGone { .. }) => {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
                Err(error) => return Ok(show(&Outcome::refused(&error))),
            }
        }
    }
    let outcome = match command {
        Command::Run(args) => seat_cli::run(&ctx, args).await,
        Command::Seat(command) => seat_cli::seat(&ctx, command).await,
        Command::Inbox(command) => seat_cli::inbox(&ctx, command).await,
        Command::Config(command) => seat_cli::config(&ctx, command).await,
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
        runner: &terminal_runner,
        stdin: &RealStdin,
        now: std::time::UNIX_EPOCH + seams.clock.now().since_epoch(),
        zone: seams.zone.as_ref(),
        json: false,
        terminal: false,
        directory,
        new_id: &new_call_id,
    };
    Ok(Some(seat_cli::daemon_stop(&ctx, with_agents).await))
}
