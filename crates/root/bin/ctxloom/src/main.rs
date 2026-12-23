//! ctxloom: the composition root. It builds the catalog from every crate's
//! `EN_US`, reads what it needs from the process (its environment, once;
//! stdout's terminal, the version, the lock protocol), and hands the command
//! line the wiring. It refuses to run at all without a whole version stamp
//! (`stamp`, which the build script composes). It
//! holds no logic of its own.

use std::io::{self, IsTerminal, Write as _};
use std::process::ExitCode;
use std::sync::Arc;

use ctxloom_cli::{Catalog, Context, Exit, Extension, Failure, Services};
use presentation::Format;
use process_env::EnvSnapshot;

// build.rs composes the stamp; the program only checks it.
#[cfg_attr(not(test), allow(dead_code))]
mod stamp;
mod unstamped;

/// The version stamp the build script gave (build.rs, `stamp`).
const STAMP: &str = env!("CTXLOOM_VERSION_STAMP");

/// The binary's own en-US messages.
const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// The binary's en-US catalog: the wiring's one composition (the MCP server
/// renders from the same), the daemon's, and the binary's own.
fn catalog() -> Result<Catalog, presentation::CatalogError> {
    let mut sources = ctxloom_wiring::catalog_sources();
    sources.extend(ctxloom_daemon::catalog_sources());
    sources.push(EN_US);
    Catalog::en_us(&sources)
}

/// What the commands call, over the default wiring.
struct Wired {
    /// Every command of the program, wired when one first needs the home.
    library: ctxloom_wiring::Commands,
}

impl Wired {
    fn new(env: Arc<EnvSnapshot>, version: &str) -> Wired {
        // The build a daemon's give-up is compared with, wherever a client
        // would start one (a hook's path holds no stamp of its own).
        ctxloom_compose::daemon::declare_build(version);
        let library =
            ctxloom_wiring::Commands::new(env, version).entered_by(ctxloom_daemon::entry());
        // The test-only commands list every diagnostic of the binary.
        #[cfg(feature = "test-support")]
        let library = library.with_diagnostic_samples(diagnostic_samples);
        Wired { library }
    }
}

impl Services for Wired {
    fn extension(&mut self) -> &mut dyn Extension {
        &mut self.library
    }
}

/// One value of every diagnostic the binary can raise besides the wiring's and
/// the command line's own, for `ctxloom test diagnostics`.
#[cfg(feature = "test-support")]
fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let mut all = unstamped::diagnostic_samples();
    all.extend(ctxloom_daemon::diagnostic_samples());
    all.extend(project_dir::diagnostic_samples());
    all.extend(duration_text::diagnostic_samples());
    all.extend(bearer_token::diagnostic_samples());
    all.extend(library::diagnostic_samples());
    all.extend(library_application::diagnostic_samples());
    all.extend(deps::diagnostic_samples());
    all.extend(auth_application::diagnostic_samples());
    all.extend(deps_application::diagnostic_samples());
    all.extend(deps_files::diagnostic_samples());
    all.extend(forge_github::diagnostic_samples());
    all.extend(remote_git::diagnostic_samples());
    all.extend(content_fs::diagnostic_samples());
    all.extend(config_files::diagnostic_samples());
    all.extend(editor_process::diagnostic_samples());
    all.extend(surface_ports::diagnostic_samples());
    all.extend(setup_application::diagnostic_samples());
    all.extend(session_cli::diagnostic_samples());
    all.extend(mcp_server::diagnostic_samples());
    all.extend(hook_cli::diagnostic_samples());
    all.extend(session_files::diagnostic_samples());
    all.extend(sessions_application::diagnostic_samples());
    all.extend(sessions::diagnostic_samples());
    all.extend(projects::diagnostic_samples());
    all.extend(cache_files::diagnostic_samples());
    all.extend(reclaim_application::diagnostic_samples());
    all.extend(scope_systemd::diagnostic_samples());
    all.extend(setup_cli::diagnostic_samples());
    all.extend(isolation_application::diagnostic_samples());
    all.extend(container_application::diagnostic_samples());
    all.extend(held_projection::diagnostic_samples());
    all.extend(projection_ports::diagnostic_samples());
    all.extend(
        ctxloom_policies::diagnostic_samples()
            .into_iter()
            .map(|bug| Box::new(bug) as Box<dyn coded_diagnostic::Diagnostic>),
    );
    all.extend(worktree_git::diagnostic_samples());
    all.extend(library_api::diagnostic_samples());
    all.extend(library_station::diagnostic_samples());
    all.extend(library_tree::diagnostic_samples());
    all.extend(tasks_ports::diagnostic_samples());
    all.extend(container_cli::diagnostic_samples());
    all.extend(key_cli::diagnostic_samples());
    all.extend(station_cli::diagnostic_samples());
    all.extend(scheduler::diagnostic_samples());
    all.extend(scheduler_loop::diagnostic_samples());
    all.extend(run_application::diagnostic_samples());
    all.extend(run_control::diagnostic_samples());
    all.extend(run_launcher::diagnostic_samples());
    all.extend(run_cli::diagnostic_samples());
    all.extend(ctxloom_compose::container_diagnostic_samples());
    all.extend(daemon_api::diagnostic_samples());
    all.extend(daemon_api_contract::diagnostic_samples());
    all.extend(daemon_api_client::diagnostic_samples());
    all.extend(daemon_ports::diagnostic_samples());
    all
}

/// `ctxloom store export [<out.jsonl>]`: what was written, said once on stdout; or why not, in
/// words on the error stream, with the exit code of a failed command.
fn store_export(args: &[std::ffi::OsString], env: &EnvSnapshot, catalog: &Catalog) -> ExitCode {
    let target = args.get(3).map(std::path::PathBuf::from);
    match ctxloom_daemon::export_store(env, target.as_deref()) {
        Ok(exported) => {
            let _ = writeln!(
                io::stdout(),
                "exported {} records to {}",
                exported.records,
                exported.path.display()
            );
            ExitCode::SUCCESS
        }
        Err(refused) => {
            let speaker = ctxloom_presentation::Speaker::new(Format::Text, catalog);
            speaker.failed(&Failure::new(refused, Exit::FAILED), &mut io::stderr());
            ExitCode::from(Exit::FAILED.code(false))
        }
    }
}

/// `ctxloom store judge`: what this build can do with the store under the home, said once on
/// stdout; or why it could not be judged, in words on the error stream, with the exit code of a
/// failed command.
fn store_judge(env: &EnvSnapshot, catalog: &Catalog) -> ExitCode {
    match ctxloom_daemon::judge_store(env) {
        Ok(generation) => {
            let _ = writeln!(io::stdout(), "{}", ctxloom_daemon::judged_line(generation));
            ExitCode::SUCCESS
        }
        Err(refused) => {
            let speaker = ctxloom_presentation::Speaker::new(Format::Text, catalog);
            speaker.failed(&Failure::new(refused, Exit::FAILED), &mut io::stderr());
            ExitCode::from(Exit::FAILED.code(false))
        }
    }
}

fn main() -> ExitCode {
    let catalog = match catalog() {
        Ok(catalog) => catalog,
        Err(e) => {
            eprintln!("{}: {e}", ctxloom_cli::PROG);
            return ExitCode::FAILURE;
        }
    };
    let version = match unstamped::checked(STAMP) {
        Ok(version) => version,
        Err(refused) => {
            // Before any command line is read: words on the error stream.
            let speaker = ctxloom_presentation::Speaker::new(Format::Text, &catalog);
            speaker.failed(&Failure::new(refused, Exit::FAILED), &mut io::stderr());
            return ExitCode::from(Exit::FAILED.code(false));
        }
    };
    // The process's environment, read once: everything below is handed it.
    let env = Arc::new(EnvSnapshot::from_process());
    // The runner verb (ruling D7): hidden, run by the daemon alone, so it is
    // no command of the command line's.
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args
        .get(1)
        .is_some_and(|verb| verb == ctxloom_compose::daemon::RUNNER_VERB)
    {
        return ExitCode::from(ctxloom_compose::runner::main(args[1..].to_vec(), &env));
    }
    // The station process verb: hidden too, started by the daemon alone. The
    // human's `ctxloom station` is the visible verb (status, takeover).
    if args
        .get(1)
        .is_some_and(|verb| verb == ctxloom_compose::station_process::STATION_VERB)
    {
        return ExitCode::from(ctxloom_compose::station_process::main(
            args[1..].to_vec(),
            &env,
        ));
    }
    // The store export: hidden too, never in the help and never starting a daemon. The export
    // of the store to JSONL, for a later generation's build to import.
    if args
        .get(1)
        .is_some_and(|verb| verb == ctxloom_daemon::STORE_VERB)
        && args
            .get(2)
            .is_some_and(|word| word == ctxloom_daemon::EXPORT_WORD)
        && args.len() <= 4
    {
        return store_export(&args, &env, &catalog);
    }
    // The store's judgment, hidden as the export is: what the install asks before it moves a
    // store of the previous generation aside. No daemon is started for it.
    if args
        .get(1)
        .is_some_and(|verb| verb == ctxloom_daemon::STORE_VERB)
        && args
            .get(2)
            .is_some_and(|word| word == ctxloom_daemon::JUDGE_WORD)
        && args.len() == 3
    {
        return store_judge(&env, &catalog);
    }
    let context = Context {
        version: version.to_string(),
        lock_protocol: file_lock::LOCK_PROTOCOL,
        stdout_is_terminal: io::stdout().is_terminal(),
    };
    // The handles, never their locks: a lock held for the whole command would
    // deadlock any other thread's write (a wait's note, said from a worker).
    let (mut stdout, mut stderr) = (io::stdout(), io::stderr());
    ExitCode::from(ctxloom_cli::run(
        args,
        &context,
        &catalog,
        &mut Wired::new(env, version),
        &mut stdout,
        &mut stderr,
    ))
}

#[cfg(test)]
#[path = "catalog_edges.test.rs"]
mod catalog_edges;
