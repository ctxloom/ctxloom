//! The one program: supervisor, daemon, runner, the agent's tools and the person's commands.

mod daemon;
mod supervise;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use file_system::Fs;

#[derive(Parser)]
#[command(name = "ctxloom-next")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Keeps the bus and the daemon of a home running, until a stop.
    Supervise {
        /// The data directory of the home.
        #[arg(long)]
        data: PathBuf,
        /// The nats-server program; beside this program unless given.
        #[arg(long)]
        nats_server: Option<PathBuf>,
        /// [inferred] The first wait before a program that ended is started again, in milliseconds (5000 unless given).
        #[arg(long, hide = true)]
        first_wait_ms: Option<u64>,
        /// The longest wait, in milliseconds (300000 unless given).
        #[arg(long, hide = true)]
        longest_wait_ms: Option<u64>,
        /// How long a run must last to start the waits anew, in milliseconds (600000 unless given).
        #[arg(long, hide = true)]
        well_ms: Option<u64>,
    },
    /// The daemon.
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },
}

#[derive(Subcommand)]
enum DaemonCommand {
    /// Serves: started by the supervisor.
    Serve {
        #[arg(long)]
        data: PathBuf,
    },
    /// Ends the supervisor, the daemon and the bus; agents go on.
    Stop {
        #[arg(long)]
        data: PathBuf,
        /// Ends the agents too. There are no agents yet: nothing more is ended.
        #[arg(long)]
        with_agents: bool,
    },
}

fn real_fs() -> Result<Arc<dyn Fs>, String> {
    // The one place that reads the working directory, for the paths that are not absolute (none are given here).
    let env = process_env::EnvSnapshot::from_process();
    let cwd = env
        .cwd()
        .map_err(|e| format!("the working directory: {e}"))?;
    let fs = file_system::Os::new(os::host(), &cwd).map_err(|e| format!("the file system: {e}"))?;
    Ok(Arc::new(fs))
}

/// `nats-server` beside this program, as it is installed.
fn nats_beside_this_program() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| format!("this program's place: {e}"))?;
    Ok(me.with_file_name(format!("nats-server{}", std::env::consts::EXE_SUFFIX)))
}

async fn dispatch(cli: Cli) -> Result<(), String> {
    let fs = real_fs()?;
    match cli.command {
        Command::Supervise {
            data,
            nats_server,
            first_wait_ms,
            longest_wait_ms,
            well_ms,
        } => {
            let settings = supervise::settings(first_wait_ms, longest_wait_ms, well_ms);
            let nats = match nats_server {
                Some(path) => path,
                None => nats_beside_this_program()?,
            };
            match supervise::run(fs, &data, &nats, settings).await? {
                supervise::Outcome::Kept => {}
                supervise::Outcome::AnotherKeeps => {
                    eprintln!("supervisor: another supervisor keeps this home");
                }
            }
            Ok(())
        }
        Command::Daemon {
            command: DaemonCommand::Serve { data },
        } => daemon::serve(fs, &data).await,
        Command::Daemon {
            command:
                DaemonCommand::Stop {
                    data,
                    with_agents: _,
                },
        } => {
            match supervise::stop(fs.as_ref(), &data)? {
                supervise::Stopped::Ended => println!("the daemon has ended"),
                supervise::Stopped::NothingRunning => println!("no daemon is running"),
            }
            Ok(())
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match dispatch(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("ctxloom-next: {why}");
            ExitCode::FAILURE
        }
    }
}
