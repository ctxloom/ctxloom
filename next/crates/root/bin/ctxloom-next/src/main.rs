//! The one program: supervisor, daemon, runner, the agent's tools and the person's commands.
//!
//! Tonight's commands: `daemon status|stop`, `mcp serve`, `hook claude-code execute <event>`, and the two that the
//! program starts itself, `supervise` and `daemon serve`. The data directory is the setting `--data`, else
//! `CTXLOOM_DATA_DIR`, else `~/.ctxloom-next` (`worker_host::Places::resolve`).

mod agent;
mod asked;
mod brings;
mod change;
mod companions;
mod container;
mod daemon;
mod error;
mod gives;
mod health;
mod hook_input;
mod keeper;
mod library;
mod look;
mod messages;
mod person;
mod program;
mod project;
mod pulled;
mod real;
mod runner;
mod runtime_end;
mod scope;
mod seams;
mod session_making;
mod start;
mod start_pieces;
mod status;
mod supervise;
mod switch;
#[cfg(feature = "test-support")]
mod test_children;
mod trust;
mod verbs;
mod version;
mod wake;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use file_system::Fs;
use process_env::EnvSnapshot;
use worker_host::Places;

use crate::error::{boxed, Failure, NextError};
use crate::seams::Seams;

#[derive(Parser)]
#[command(name = "ctxloom-next")]
struct Cli {
    /// The data directory: this, else CTXLOOM_DATA_DIR, else ~/.ctxloom-next.
    #[arg(long, global = true)]
    data: Option<PathBuf>,
    /// The output format: json or text (json when stdout is not a terminal). Under json a list or a show is one JSON value,
    /// an object for each entry with the names of the columns.
    #[arg(long, global = true, value_enum)]
    format: Option<worker_cli::Format>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Keeps the bus and the daemon of a home running, until a stop.
    #[command(hide = true)]
    Supervise {
        /// The nats-server program; beside this program unless given.
        #[arg(long)]
        nats_server: Option<PathBuf>,
        /// [inferred] The first wait before a program that ended is started again, in milliseconds (5000 unless given).
        #[arg(long)]
        first_wait_ms: Option<u64>,
        /// The longest wait, in milliseconds (300000 unless given).
        #[arg(long)]
        longest_wait_ms: Option<u64>,
        /// How long a run must last to start the waits anew, in milliseconds (600000 unless given).
        #[arg(long)]
        well_ms: Option<u64>,
    },
    /// The daemon.
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },
    /// Starts a worker of a role on this terminal. The first word is the role, and no longer the prompt.
    Run(worker_cli::RunArgs),
    /// The workers: list, show, resume, send, stop, close, transcript, set-aside-record.
    Worker {
        #[command(subcommand)]
        command: WorkerCommand,
    },
    /// What needs you: list, show, answer, resend, dismiss. Without a command, the list.
    Inbox {
        #[command(subcommand)]
        command: Option<worker_cli::InboxCommand>,
    },
    /// The projects you work in: `trust`, which shows what a project would run and keeps your yes.
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// The roles of this folder: `list`, `show`. Nothing is started, and the daemon is not asked.
    Role {
        #[command(subcommand)]
        command: verbs::RoleVerbs,
    },
    /// The profiles of the library: `list`, `show`.
    Profile {
        #[command(subcommand)]
        command: verbs::ProfileVerbs,
    },
    /// The bundles of the library: `list`.
    Bundle {
        #[command(subcommand)]
        command: verbs::BundleVerbs,
    },
    /// The containers: `build` makes the image that an agent's program runs in, `check` tries the wall.
    Container {
        #[command(subcommand)]
        command: container::ContainerCommand,
    },
    /// The programs that a role can name: `list`.
    Program {
        #[command(subcommand)]
        command: look::ProgramCommand,
    },
    /// The fragments of the library: `list`, `search`, `show`.
    Fragment {
        #[command(subcommand)]
        command: verbs::ItemVerbs,
    },
    /// The commands that the library's bundles bring for the agent's program: `list`, `search`, `show`.
    #[command(name = "command")]
    Prompt {
        #[command(subcommand)]
        command: verbs::ItemVerbs,
    },
    /// The skills of the library: `list`, `search`, `show`.
    Skill {
        #[command(subcommand)]
        command: verbs::SkillVerbs,
    },
    /// The servers that the library's bundles bring: `list`, `search`, `show`.
    Server {
        #[command(subcommand)]
        command: verbs::ServerVerbs,
    },
    /// The version of this program and the number of the form of its JSON.
    Version,
    /// The settings.
    Config {
        #[command(subcommand)]
        command: worker_cli::ConfigCommand,
    },
    /// The runner of one run of a worker: started by the daemon, or by the person's own program for a terminal.
    #[command(hide = true)]
    Runner {
        worker: String,
        run: String,
        /// The agent sits at the person's terminal, and this program's end code is its own.
        #[arg(long)]
        terminal: bool,
    },
    /// The runner of a one-off request of the new core: its session and its run, and the project's directory. The record of the run's
    /// door, which the daemon wrote, holds the key and the address. Started by the daemon.
    #[command(hide = true)]
    SessionRunner {
        session: String,
        run: String,
        directory: std::path::PathBuf,
        /// Started by the daemon for a child: the run goes on after its first turn, and waits for messages.
        #[arg(long)]
        child: bool,
        /// Told that the run is lost: it begins nothing, and settles it.
        #[arg(long)]
        settle: bool,
        /// The file that holds the run's key and the door's address, as the daemon wrote it: the daemon says where, the runner looks
        /// nowhere else. Without it, the place that a person's own command has for it.
        #[arg(long)]
        record: Option<std::path::PathBuf>,
        /// Until when the start is waited for, in seconds of ctxloom's clock: a runner that is late leaves.
        #[arg(long)]
        until: Option<i64>,
    },
    /// The agent's tools.
    Mcp {
        #[command(subcommand)]
        command: McpCommand,
    },
    /// What the agent's program calls back.
    Hook {
        #[command(subcommand)]
        engine: HookEngine,
    },
}

/// The worker commands of the daemon's door, and the one that is the person's own and needs no daemon.
#[derive(Subcommand)]
enum WorkerCommand {
    #[command(flatten)]
    Door(worker_cli::WorkerCommand),
    /// Moves a run record that cannot be opened aside, unchanged, and says where it went; the worker then starts with a new one.
    /// [inferred] The name of the command. Only the person's command does this: the agent's tools have no such call.
    SetAsideRecord { name: String },
}

#[derive(Subcommand)]
enum ProjectCommand {
    /// Shows what the project of this folder would run (what its roles may do, the servers, hooks and commands it brings), asks, and
    /// keeps your yes in these settings. The yes covers what the project brings later too, until you take it back. Only you answer it: it needs your terminal, and no agent of ctxloom's can.
    Trust,
}

#[derive(Subcommand)]
enum DaemonCommand {
    /// Serves: started by the supervisor.
    #[command(hide = true)]
    Serve,
    /// Starts the supervisor if none keeps the home, and waits until the daemon serves. [inferred] Hidden: what a command
    /// that needs the daemon does by itself, so far only for tests.
    #[command(hide = true)]
    Start {
        /// How long to wait for the daemon, in seconds (30 unless given).
        #[arg(long)]
        wait_s: Option<u64>,
        /// The nats-server program the supervisor runs; beside this program unless given.
        #[arg(long)]
        nats_server: Option<PathBuf>,
    },
    /// Says what runs, since when and whether the bus is there. Starts nothing.
    Status,
    /// Ends the supervisor, the daemon and the bus; agents go on. Says how many agents run still.
    Stop {
        /// Ends the agents too, before the daemon.
        #[arg(long)]
        with_agents: bool,
        /// [inferred] How long to wait, in seconds, for a daemon that runs and does not serve yet, before it is asked (15 unless given).
        #[arg(long, hide = true)]
        ask_wait_s: Option<u64>,
    },
}

#[derive(Subcommand)]
enum McpCommand {
    /// Serves ctxloom's tools to the agent over standard input and output.
    Serve {
        /// [inferred] The flag that the agent's adapter gives the server of a session the daemon hosts, as today's ctxloom has it.
        /// The tools here add no notes to their answers, so there is nothing for it to turn off: accepted, and nothing more.
        #[arg(long, hide = true)]
        no_message_notes: bool,
    },
}

#[derive(Subcommand)]
enum HookEngine {
    /// Claude Code's hooks.
    ClaudeCode {
        #[command(subcommand)]
        command: ClaudeHook,
    },
}

#[derive(Subcommand)]
enum ClaudeHook {
    /// Passes Claude's JSON for the event to the runner and prints its answer.
    Execute { event: String },
}

fn real_fs(env: &EnvSnapshot) -> Result<Arc<dyn Fs>, Failure> {
    // The one place that reads the working directory, for the paths that are not absolute (none are given here).
    let cwd = env.cwd().map_err(|e| {
        boxed(NextError::WorkingDirectory {
            ext_err_txt: e.to_string(),
        })
    })?;
    let fs = file_system::Os::new(os::host(), &cwd).map_err(|e| {
        boxed(NextError::WorkingDirectory {
            ext_err_txt: e.to_string(),
        })
    })?;
    Ok(Arc::new(fs))
}

/// `nats-server` beside this program, as it is installed.
fn nats_beside_this_program() -> Result<PathBuf, Failure> {
    let me = std::env::current_exe().map_err(|e| {
        boxed(NextError::ThisProgram {
            ext_err_txt: e.to_string(),
        })
    })?;
    Ok(me.with_file_name(format!("nats-server{}", std::env::consts::EXE_SUFFIX)))
}

/// A string that failed in one of this program's parts, as the error that names it.
fn because<T>(result: Result<T, String>, make: fn(String) -> NextError) -> Result<T, Failure> {
    result.map_err(|why| boxed(make(why)))
}

/// Keeps the bus and the daemon of `places` running, until a stop.
async fn keep(
    fs: Arc<dyn Fs>,
    places: &Places,
    nats_server: Option<PathBuf>,
    seams: &Seams,
    settings: supervisor::Settings,
) -> Result<(), Failure> {
    let nats = match nats_server {
        Some(path) => path,
        None => nats_beside_this_program()?,
    };
    let kept = supervise::run(fs, places, &nats, seams, settings).await;
    match because(kept, |why| NextError::SupervisorFailed { why })? {
        supervise::Outcome::Kept => {}
        supervise::Outcome::AnotherKeeps => {
            eprintln!("supervisor: another supervisor keeps this home");
        }
    }
    Ok(())
}

/// A person's command, against the daemon of `places`.
async fn person(
    command: person::Command,
    json: bool,
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    env: &EnvSnapshot,
) -> Result<ExitCode, Failure> {
    person::execute(command, json, fs, places, seams, env).await
}

/// `worker set-aside-record NAME`: what lies where the records of the worker's runs are, as the person's own program does it.
async fn set_aside_record(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    name: &str,
    json: bool,
) -> Result<ExitCode, Failure> {
    let worker = worker_ports::WorkerName::from(name);
    // Nothing left to move is no end of it: an earlier try may have moved the record and been cut off before the daemon was told.
    let moved = match runner::set_aside(fs, places, &worker).await {
        Ok(moved) => moved,
        Err(e) if e.code() == coded_diagnostic::code!("nothing-damaged") => Vec::new(),
        Err(e) => return Err(e),
    };
    // The worker is held back by the damage until the daemon has it on record that the record is aside: it is asked, and answers when
    // that is so (the record is already moved, which it finds where it lies).
    let lifted = person::lift_damage(fs, places, seams, &worker).await?;
    if moved.is_empty() && lifted == person::Lifted::NotHeld {
        return Err(boxed(NextError::NothingDamaged {
            worker: worker.to_string(),
        }));
    }
    if json {
        let moved: Vec<serde_json::Value> = moved
            .iter()
            .map(|m| {
                serde_json::json!({
                    "from": m.from.display().to_string(),
                    "to": m.to.display().to_string(),
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::json!({ "worker": name, "set_aside": moved })
        );
    } else {
        for m in &moved {
            println!(
                "the run record {} of {name} is set aside, unchanged, as {}; the next run of {name} is recorded in a new one",
                m.from.display(),
                m.to.display()
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// `daemon start`: starts the supervisor if none keeps the home, and waits until the daemon serves.
async fn daemon_start(
    fs: &Arc<dyn Fs>,
    places: &Places,
    wait_s: Option<u64>,
    nats_server: Option<&std::path::Path>,
) -> Result<ExitCode, Failure> {
    let wait = wait_s.map_or(start::LIMIT, std::time::Duration::from_secs);
    let supervisor = start::own_supervisor(places, nats_server)?;
    let daemon = start::ensure(fs.as_ref(), places, supervisor, wait).await?;
    println!("the daemon serves at {}", daemon.endpoint);
    Ok(ExitCode::SUCCESS)
}

/// How long a stop waits for a daemon that runs and does not serve yet, before it asks it. [inferred] Half what a start waits.
const STOP_ASKS_WITHIN: std::time::Duration = std::time::Duration::from_secs(15);

/// What a stop finds of the daemon.
enum Found {
    Serving,
    /// Nothing of the home runs.
    Nothing,
    /// A daemon or a supervisor runs, and no daemon serves within the time given.
    Silent,
}

/// Waits for a daemon that is on its way: until it serves, or nothing runs, or `within` is over.
async fn find(fs: &Arc<dyn Fs>, places: &Places, within: std::time::Duration) -> Found {
    let until = std::time::Instant::now() + within;
    loop {
        if health::serving(fs.as_ref(), places).await.is_some() {
            return Found::Serving;
        }
        if !supervise::something_runs(fs, places) {
            return Found::Nothing;
        }
        if std::time::Instant::now() >= until {
            return Found::Silent;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// `daemon stop`: the daemon's side first, when one serves: its agents, if they are to end, and how many run still. A daemon that
/// runs and does not serve yet is waited for, within a bound; one that does not serve in time is ended all the same by a plain stop,
/// which says that it could not ask, and is not touched by a stop that is to end the agents. A stop that is to end the agents and
/// finds no daemon says so, and fails: agents can outlive a daemon. A daemon that cannot end its agents when asked to is not stopped.
async fn stop(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    env: &EnvSnapshot,
    (with_agents, ask_wait_s): (bool, Option<u64>),
) -> Result<ExitCode, Failure> {
    let within = ask_wait_s.map_or(STOP_ASKS_WITHIN, std::time::Duration::from_secs);
    let seconds = within.as_secs();
    match find(fs, places, within).await {
        Found::Serving => {
            let agents = person::stop_agents(fs, places, seams, env, with_agents).await?;
            if let Some(agents) = &agents {
                match (agents.code, with_agents) {
                    (0, _) => print!("{}", agents.stdout),
                    (code, true) => {
                        eprint!("{}", agents.stderr);
                        return Ok(ExitCode::from(code));
                    }
                    // A plain stop ends the daemon all the same, and says first that it could not be asked how many agents run, and why.
                    (_, false) => println!(
                        "{}",
                        messages::say(&NextError::DaemonNotAsked {
                            why: agents.stderr.trim().to_owned()
                        })
                    ),
                }
            }
        }
        Found::Nothing if with_agents => return Err(boxed(NextError::NoDaemonToEndAgents)),
        Found::Nothing => {}
        Found::Silent if with_agents => {
            return Err(boxed(NextError::AgentsNotStopped { seconds }));
        }
        Found::Silent => println!(
            "{}",
            messages::say(&NextError::DaemonNotAsked {
                why: format!("it did not serve within {seconds} seconds")
            })
        ),
    }
    let stopped = supervise::stop(fs, places).await;
    match because(stopped, |why| NextError::StopFailed { why })? {
        supervise::Stopped::Ended => println!("the daemon has ended"),
        supervise::Stopped::NothingRunning => println!("no daemon is running"),
    }
    Ok(ExitCode::SUCCESS)
}

/// `project trust`: the person's own command, which needs no daemon.
fn project_trust(
    fs: &Arc<dyn Fs>,
    places: &Places,
    env: &EnvSnapshot,
) -> Result<ExitCode, Failure> {
    let folder = env.cwd().map_err(|e| {
        boxed(NextError::WorkingDirectory {
            ext_err_txt: e.to_string(),
        })
    })?;
    let terminal = std::io::IsTerminal::is_terminal(&std::io::stdin())
        && std::io::IsTerminal::is_terminal(&std::io::stdout());
    project::trust(
        fs,
        places,
        env,
        &folder,
        &mut project::Io {
            terminal,
            input: &mut std::io::stdin().lock(),
            output: &mut std::io::stdout().lock(),
        },
    )?;
    Ok(ExitCode::SUCCESS)
}

/// Whether the command is one of the person's own that change the library, or `project trust`: they need no daemon to be run.
fn is_own(command: &Command) -> bool {
    matches!(
        command,
        Command::Project { .. }
            | Command::Role {
                command: verbs::RoleVerbs::Change(_)
            }
            | Command::Profile {
                command: verbs::ProfileVerbs::Change(_)
            }
            | Command::Bundle {
                command: verbs::BundleVerbs::Change(_)
            }
            | Command::Fragment {
                command: verbs::ItemVerbs::Change(_)
            }
            | Command::Prompt {
                command: verbs::ItemVerbs::Change(_)
            }
            | Command::Skill {
                command: verbs::SkillVerbs::Change(_)
            }
            | Command::Server {
                command: verbs::ServerVerbs::Change(_)
            }
    )
}

/// A secret, as it is given: the next line of standard input, never an argument. At a terminal it is not asked for: this tree has no way
/// to turn the echo off, and a secret that is shown as it is typed is not one, so the command is refused there and says how to give it.
fn hear_secret(_question: &str) -> Option<String> {
    use std::io::{BufRead, IsTerminal};
    if std::io::stdin().is_terminal() {
        return None;
    }
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line).ok()?;
    (read > 0).then(|| line.trim_end_matches(['\r', '\n']).to_string())
}

/// A question put to the person at her terminal, and whether her answer is a yes.
fn said_yes(question: &str) -> bool {
    use std::io::{BufRead, Write};
    print!("{question}");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    let _ = std::io::Read::take(&mut std::io::stdin().lock(), 64).read_line(&mut answer);
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

/// The person's own commands, which need no daemon: `project trust`, and those that change the library, in the folder they are in.
async fn own(
    command: Command,
    json: bool,
    (fs, places, seams): (&Arc<dyn Fs>, &Places, &Seams),
    env: &EnvSnapshot,
) -> Result<ExitCode, Failure> {
    let folder = env.cwd().map_err(|e| {
        boxed(NextError::WorkingDirectory {
            ext_err_txt: e.to_string(),
        })
    })?;
    let command = match command {
        Command::Project {
            command: ProjectCommand::Trust,
        } => return project_trust(fs, places, env),
        Command::Fragment {
            command: verbs::ItemVerbs::Change(c),
        } => change::Command::Fragment(c),
        Command::Prompt {
            command: verbs::ItemVerbs::Change(c),
        } => change::Command::Item(c),
        Command::Skill {
            command: verbs::SkillVerbs::Change(c),
        } => change::Command::Skill(c),
        Command::Server {
            command: verbs::ServerVerbs::Change(c),
        } => change::Command::Server(c, Vec::new()),
        Command::Bundle {
            command: verbs::BundleVerbs::Change(c),
        } => change::Command::Bundle(c),
        Command::Profile {
            command: verbs::ProfileVerbs::Change(c),
        } => change::Command::Profile(c),
        Command::Role {
            command: verbs::RoleVerbs::Change(c),
        } => change::Command::Role(c),
        _ => unreachable!("only the commands that change the library are handed here"),
    };
    // The daemon records what is changed; one that cannot be had is no reason to leave the files as they were.
    let told = match person::desk(fs, places, seams, true).await {
        Ok(desk) => change::ByDoor::Serving {
            desk: Arc::new(desk.expect("a desk of a daemon that was started")),
            runtime: tokio::runtime::Handle::current(),
        },
        Err(failure) => change::ByDoor::Down(messages::say(&*failure)),
    };
    // A person at a terminal may say yes to a removal that she did not say `--yes` to; nobody else is asked.
    let terminal = std::io::IsTerminal::is_terminal(&std::io::stdin())
        && std::io::IsTerminal::is_terminal(&std::io::stdout());
    let mut yes = said_yes;
    let ask: change::Ask<'_> = terminal.then_some(&mut yes);
    let mut hear = hear_secret;
    change::execute(
        command,
        json,
        (fs, places, env),
        (&folder, &told),
        (ask, &mut hear),
    )
}

/// A command that looks at the library: in this process, from the files, with no daemon.
fn look_at(
    fs: &Arc<dyn Fs>,
    places: &Places,
    env: &EnvSnapshot,
    json: bool,
    run: impl FnOnce(&look::Ctx<'_>) -> Result<look::Looked, Failure>,
) -> Result<ExitCode, Failure> {
    let ctx = look::Ctx {
        fs,
        places,
        env,
        json,
        terminal: std::io::IsTerminal::is_terminal(&std::io::stdout()),
    };
    run(&ctx)?.print()
}

/// The commands that look at the library.
fn look_command(
    command: Command,
    fs: &Arc<dyn Fs>,
    places: &Places,
    env: &EnvSnapshot,
    json: bool,
) -> Result<ExitCode, Failure> {
    use look::Which;
    look_at(fs, places, env, json, |ctx| match command {
        Command::Role {
            command: verbs::RoleVerbs::Look(command),
        } => look::roles_run(ctx, command),
        Command::Profile {
            command: verbs::ProfileVerbs::Look(look::ProfileCommand::List),
        } => look::profiles::list(ctx),
        Command::Profile {
            command: verbs::ProfileVerbs::Look(look::ProfileCommand::Show { name }),
        } => look::profiles::show(ctx, &name),
        Command::Program { command } => look::profiles::programs(ctx, command),
        Command::Bundle {
            command: verbs::BundleVerbs::Look(look::BundleCommand::List),
        } => look::bundles::list(ctx),
        Command::Bundle {
            command: verbs::BundleVerbs::Look(look::BundleCommand::Show { name }),
        } => look::bundles::show(ctx, &name),
        Command::Fragment {
            command: verbs::ItemVerbs::Look(command),
        } => look::items::run(ctx, Which::Fragment, command),
        Command::Prompt {
            command: verbs::ItemVerbs::Look(command),
        } => look::items::run(ctx, Which::Command, command),
        Command::Skill {
            command: verbs::SkillVerbs::Look(command),
        } => look::items::run(ctx, Which::Skill, command),
        Command::Server {
            command: verbs::ServerVerbs::Look(command),
        } => look::items::run(ctx, Which::Server, command),
        _ => unreachable!("only the commands that look are handed here"),
    })
}

#[allow(
    clippy::too_many_lines,
    reason = "one arm for each command of the program, each handing over at once"
)]
/// The commands that the daemon and the supervisor are, which wait on a runtime of their own making.
async fn dispatch(cli: Cli, env: &EnvSnapshot, fs: Arc<dyn Fs>) -> Result<ExitCode, Failure> {
    let places = Places::resolve(cli.data.as_deref(), env).map_err(boxed)?;
    // A one-off request prints its answer alone, also to a pipe: json is only for whoever asks for it.
    let one_shot = matches!(&cli.command, Command::Run(args) if args.one_shot.is_some());
    let json = if one_shot {
        cli.format == Some(worker_cli::Format::Json)
    } else {
        worker_cli::Format::choose(
            cli.format,
            std::io::IsTerminal::is_terminal(&std::io::stdout()),
        ) == worker_cli::Format::Json
    };
    let seams = Seams::of(env)?;
    match cli.command {
        Command::Supervise {
            nats_server,
            first_wait_ms,
            longest_wait_ms,
            well_ms,
        } => {
            let settings = supervise::settings(first_wait_ms, longest_wait_ms, well_ms);
            keep(fs, &places, nats_server, &seams, settings).await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Daemon {
            command: DaemonCommand::Serve,
        } => daemon::serve(fs, &places, &seams, env)
            .await
            .map(|()| ExitCode::SUCCESS),
        Command::Daemon {
            command:
                DaemonCommand::Start {
                    wait_s,
                    nats_server,
                },
        } => daemon_start(&fs, &places, wait_s, nats_server.as_deref()).await,
        Command::Daemon {
            command: DaemonCommand::Status,
        } => {
            for line in status::lines(&fs, &places).await? {
                println!("{line}");
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Daemon {
            command:
                DaemonCommand::Stop {
                    with_agents,
                    ask_wait_s,
                },
        } => stop(&fs, &places, &seams, env, (with_agents, ask_wait_s)).await,
        Command::Run(args) => {
            person(person::Command::Run(args), json, &fs, &places, &seams, env).await
        }
        Command::Worker {
            command: WorkerCommand::SetAsideRecord { name },
        } => set_aside_record(&fs, &places, &seams, &name, json).await,
        Command::Worker {
            command: WorkerCommand::Door(command),
        } => {
            person(
                person::Command::Worker(command),
                json,
                &fs,
                &places,
                &seams,
                env,
            )
            .await
        }
        Command::Project {
            command: ProjectCommand::Trust,
        } => project_trust(&fs, &places, env),
        Command::Container { command } => container::run(command, json, (&fs, &places, env)),
        Command::Inbox { command } => {
            person(
                person::Command::Inbox(command),
                json,
                &fs,
                &places,
                &seams,
                env,
            )
            .await
        }
        Command::Config { command } => {
            person(
                person::Command::Config(command),
                json,
                &fs,
                &places,
                &seams,
                env,
            )
            .await
        }
        command if is_own(&command) => own(command, json, (&fs, &places, &seams), env).await,
        Command::Role { .. }
        | Command::Profile { .. }
        | Command::Program { .. }
        | Command::Bundle { .. }
        | Command::Fragment { .. }
        | Command::Prompt { .. }
        | Command::Skill { .. }
        | Command::Server { .. } => look_command(cli.command, &fs, &places, env, json),
        Command::Version => {
            print!("{}", version::say(json));
            Ok(ExitCode::SUCCESS)
        }
        Command::Mcp { .. }
        | Command::Hook { .. }
        | Command::Runner { .. }
        | Command::SessionRunner { .. } => {
            unreachable!("the agent's commands are run before the runtime")
        }
    }
}

fn run() -> Result<ExitCode, Failure> {
    let cli = Cli::parse();
    let env = EnvSnapshot::from_process();
    let fs = real_fs(&env)?;
    // The agent's tools make a runtime of their own, so they are not run inside this one.
    match &cli.command {
        Command::Mcp {
            command: McpCommand::Serve { .. },
        } => {
            agent::mcp_serve(&env, fs.as_ref())?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Hook {
            engine:
                HookEngine::ClaudeCode {
                    command: ClaudeHook::Execute { event },
                },
        } => {
            let code = agent::hook(&env, fs.as_ref(), event);
            return Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)));
        }
        _ => {}
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            boxed(NextError::HookFailed {
                why: format!("the runtime: {e}"),
            })
        })?;
    if let Command::Runner {
        worker,
        run,
        terminal,
    } = &cli.command
    {
        let places = Places::resolve(cli.data.as_deref(), &env).map_err(boxed)?;
        let seams = Seams::of(&env)?;
        let worker = worker_ports::WorkerName::from(worker.as_str());
        // A test names its stand-in agent by the worker; the real program has nothing to add.
        let agent_env = runner::agent_env(&seams, &worker);
        let args = runner::Args {
            worker,
            run: worker_ports::RunId::from(run.as_str()),
            at: if *terminal {
                worker_ports::WorkerAt::Terminal
            } else {
                worker_ports::WorkerAt::Pipes
            },
        };
        let host = runner::Host {
            env: &env,
            fs,
            places: &places,
            seams: &seams,
            agent_env,
        };
        return runtime
            .block_on(runner::run(args, host))
            .map(ExitCode::from);
    }
    if let Command::SessionRunner {
        session,
        run,
        directory,
        child,
        settle,
        record,
        until,
    } = &cli.command
    {
        let places = Places::resolve(cli.data.as_deref(), &env).map_err(boxed)?;
        let seams = Seams::of(&env)?;
        let agent_env = runner::agent_env(&seams, &daemon_node::held::place_of(session));
        let record = record.clone().unwrap_or_else(|| places.run_door(run));
        let params = runner::Params::new(run, session, record, directory.clone())
            .of_a_child_if(*child)
            .settling_if(*settle)
            .until(until.unwrap_or_default());
        let host = runner::Host {
            env: &env,
            fs,
            places: &places,
            seams: &seams,
            agent_env,
        };
        // [inferred] Nobody tells this process that the start was refused yet: the daemon ends a refused session, and this process is
        // ended with it.
        let done = runtime.block_on(runner::serve(
            params,
            host,
            Box::pin(std::future::pending()),
        ));
        // A wait for a lock is on a thread that nothing ends: the program ends with it, and does not wait for it.
        runtime_end::end(runtime, runtime_end::GRACE);
        if let Some(answer) = done?.answer() {
            println!("{answer}");
        }
        return Ok(ExitCode::SUCCESS);
    }
    let ended = runtime.block_on(dispatch(cli, &env, fs));
    // The daemon's runners are waited for by blocking threads: the program ends with them.
    runtime_end::end(runtime, runtime_end::GRACE);
    ended
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(failure) => {
            eprintln!(
                "ctxloom-next: {} [{}]",
                messages::say(&*failure),
                failure.code()
            );
            ExitCode::FAILURE
        }
    }
}
