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

use crate::error::{boxed, Failure, NextError};
use crate::health::{record_of, serving};
use crate::seams::Seams;
use crate::start;

/// What a person's command is.
pub enum Command {
    Run(seat_cli::RunArgs),
    Seat(seat_cli::SeatCommand),
    Inbox(Option<seat_cli::InboxCommand>),
    Config(seat_cli::ConfigCommand),
}

/// The runner's code, which is not here yet: `run` and `seat resume` stop at this seam, after the daemon has given its order.
struct NoRunnerYet;

impl Runner for NoRunnerYet {
    fn run(&self, order: TerminalOrder) -> Result<i32, CliError> {
        Err(CliError::RunnerFailed {
            seat: order.seat,
            ext_err_txt: "this program does not run an agent on a terminal yet".to_owned(),
        })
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
    start_it: bool,
) -> Result<Option<GrpcDesk>, Failure> {
    if start_it {
        let supervisor = start::own_supervisor(places, None)?;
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
    Ok(Some(GrpcDesk::new(record, Patience::commands())))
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
    let desk = desk(fs, places, true)
        .await?
        .expect("a desk of a daemon that was started");
    let directory = env.cwd().map_err(|e| {
        boxed(NextError::WorkingDirectory {
            ext_err_txt: e.to_string(),
        })
    })?;
    let ctx = Context {
        desk: &desk,
        runner: &NoRunnerYet,
        stdin: &RealStdin,
        now: std::time::UNIX_EPOCH + seams.clock.now().since_epoch(),
        zone: seams.zone.as_ref(),
        json,
        terminal,
        directory,
        new_id: &new_call_id,
    };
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
    let Some(desk) = desk(fs, places, false).await? else {
        return Ok(None);
    };
    let directory = env.cwd().unwrap_or_default();
    let ctx = Context {
        desk: &desk,
        runner: &NoRunnerYet,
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
