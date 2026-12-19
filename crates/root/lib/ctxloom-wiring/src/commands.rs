//! The program's commands as one extension of the command line: the
//! library's (S1) and the remote and dependency ones (S3). They share a noun,
//! `bundle` (the library inspects bundles; `push` and `move` publish and
//! relocate them), and the library reads the remotes through the dependency
//! use cases, so both are built together.

use crate::compose::{build_deps, build_setup};
use crate::routing::{Owners, Route};
use crate::sessions;
use crate::{LibError, LibraryCommands, Wiring};
use clap::Command;
use cli_support::Exit;
use ctxloom_cli::{Call, Extension, Failure};
use ctxloom_presentation::{Answering, Speaker};
use deps_application::Deps;
use process_env::EnvSnapshot;
use setup_application::Setup;
use std::io::Write;
use std::rc::Rc;
use std::sync::Arc;
/// `run --one-shot`, or `run` (the human's session): the user's daemon plans
/// and records it, this command its client (U4) or its frontend (U5). A
/// one-shot's prompt piped on standard input is read only where nothing else
/// gave one; a session is given the terminal.
fn one_shot(
    (env, version): (&Arc<EnvSnapshot>, &str),
    run: &clap::ArgMatches,
    call: &Call<'_>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let wiring = Wiring::new(Arc::clone(env)).map_err(|e| Failure::new(e, Exit::FAILED))?;
    let mut uses = crate::oneshot::OneShots::new(&wiring).stamped(version);
    if !run_cli::is_one_shot(run) {
        return run_cli::session(&mut uses, run, call, speaker, out, err);
    }
    run_cli::run(&mut uses, run, call, speaker, &mut piped_prompt, out, err)
}
/// The text piped on standard input, none where it is a terminal.
// Reads the process's own stdin, which a unit test cannot feed or make a terminal.
#[cfg_attr(test, mutants::skip)]
fn piped_prompt() -> Option<String> {
    use std::io::IsTerminal;
    let stdin = std::io::stdin();
    (!stdin.is_terminal()).then(|| std::io::read_to_string(stdin).unwrap_or_default())
}
/// The dependency pull `init` ends with, over the dependency use cases.
struct InitPulls<'a>(&'a Rc<Deps>);

impl setup_cli::Pulling for InitPulls<'_> {
    fn pull(&self) -> Result<u64, coded_diagnostic::Report> {
        use setup_application::Puller as _;
        crate::compose::DepsPuller(Rc::clone(self.0)).pull()
    }
}
/// The noun the project verbs of every crate are assembled under.
pub(crate) const PROJECT_NOUN: &str = "project";
/// `project`'s verbs in the order a person reaches for them.
const PROJECT_VERBS: [&str; 8] = [
    "list",
    "trust",
    "materialize",
    "clean",
    "uninstall",
    "hooks",
    "statusline",
    "key",
];

/// `project`: the verbs about the project itself, each from the crate that
/// owns it.
fn project_noun() -> Command {
    let mut verbs: Vec<Command> = session_cli::project_verbs()
        .into_iter()
        .chain(surface_cli::project_verbs())
        .chain(setup_cli::project_verbs())
        .chain(key_cli::project_verbs())
        .collect();
    verbs.sort_by_key(|verb| {
        PROJECT_VERBS
            .iter()
            .position(|name| *name == verb.get_name())
    });
    ctxloom_cli::shaped(verbs.into_iter().fold(
        Command::new(PROJECT_NOUN).about(
            "This project: who trusts it, what ctxloom delivered into it, its cache and its seal key",
        ),
        Command::subcommand,
    ))
}

/// `setup`, its hooks reading the library and their contexts through the
/// daemon, as the client stamped `stamp` (a hook process's own setup).
pub fn with_hook_clients(setup: Setup, wiring: &Wiring, stamp: &str) -> Setup {
    setup
        // The hooks read the library through the daemon (O3), within their
        // bound from when the use cases were wired, which a hook does first.
        .with_hook_library(Box::new(
            crate::hook_library::DaemonHookLibrary::starting_now(Arc::clone(wiring.env()), stamp),
        ))
        // What a live session's hooks carry (a primary's pending messages,
        // the terminal wake, and what it is owed, U13), through the daemon
        // too, in ONE call (the lean hook RPC).
        .with_hook_contexts(Box::new(
            crate::hook_messages::DaemonHookContexts::starting_now(Arc::clone(wiring.env()), stamp),
        ))
}
/// The engines' callbacks that answer through the setup use cases.
pub struct Hooks<'a>(&'a Setup);
impl hook_cli::HookService for Hooks<'_> {
    fn execute(
        &self,
        engine: &str,
        native: &str,
        payload: &str,
        harp: &str,
    ) -> Result<hook_relay::HookAnswer, Box<dyn coded_diagnostic::Diagnostic>> {
        self.0
            .execute_hook(engine, native, payload, harp)
            .map_err(|e| Box::new(e) as _)
    }
}
/// Every command of the program, wired when one first needs the home.
pub struct Commands {
    /// The environment the process was launched in, read once.
    pub env: Arc<EnvSnapshot>,
    /// The binary's version stamp, as `ctxloom version` says it.
    pub version: String,
    wired: Option<Wired>,
    /// The daemon's composition, handed in by the binary.
    entry: crate::daemon::DaemonEntry,
    /// The diagnostics beyond the wiring's and the command line's that
    /// `ctxloom test diagnostics` lists: the composition root's to name.
    #[cfg(feature = "test-support")]
    samples: crate::Samples,
}
struct Wired {
    deps: Rc<Deps>,
    library: LibraryCommands,
    surface: Setup,
}
impl Commands {
    /// The commands over `env`, of the binary stamped `version`.
    pub fn new(env: Arc<EnvSnapshot>, version: &str) -> Commands {
        Commands {
            env,
            version: version.to_string(),
            wired: None,
            entry: crate::daemon::DaemonEntry::NONE,
            #[cfg(feature = "test-support")]
            samples: Vec::new,
        }
    }

    /// The daemon's composition (`ctxloom-daemon`'s [`DaemonEntry`]): what runs
    /// `daemon serve` and hosts the store's test commands. The binary hands it in, so the CLI's parse stays here.
    ///
    /// [`DaemonEntry`]: crate::daemon::DaemonEntry
    #[must_use]
    pub fn entered_by(mut self, entry: crate::daemon::DaemonEntry) -> Commands {
        self.entry = entry;
        self
    }

    /// The diagnostics `ctxloom test diagnostics` lists besides the wiring's
    /// and the command line's own.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_diagnostic_samples(mut self, samples: crate::Samples) -> Commands {
        self.samples = samples;
        self
    }

    /// The engines' callbacks, over the setup use cases.
    pub fn hooks(&mut self) -> Result<Hooks<'_>, LibError> {
        Ok(Hooks(&self.wired()?.surface))
    }

    fn wired(&mut self) -> Result<&mut Wired, LibError> {
        if self.wired.is_none() {
            let wiring = Wiring::new(Arc::clone(&self.env))?;
            let deps = Rc::new(build_deps(&wiring)?);
            let library = LibraryCommands::new(Arc::clone(&self.env))
                .with_remotes(deps.clone())
                .with_version(&self.version);
            let surface =
                with_hook_clients(build_setup(&wiring, deps.clone())?, &wiring, &self.version);
            self.wired = Some(Wired {
                deps,
                library,
                surface,
            });
        }
        Ok(self
            .wired
            .as_mut()
            .unwrap_or_else(|| unreachable!("just built")))
    }
}
impl Commands {
    /// A setup command: `project clean`, `doctor` or `init`.
    fn setup(
        &mut self,
        path: &[&str],
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        let env = Arc::clone(&self.env);
        let stamp = self.version.clone();
        let wired = self.wired().map_err(|e| Failure::new(e, Exit::FAILED))?;
        let terminal = crate::interview::StdTerminal::new(&env);
        let sessions = crate::interview::SetupSessions {
            env: &env,
            flags: &call.globals,
            stamp: &stamp,
        };
        let containers = crate::isolation::ContainerCheck {
            env: &env,
            version: &stamp,
            flags: &call.globals,
        };
        let cleaning = crate::library::DaemonServed::new(Arc::clone(&env), stamp.clone());
        let pulling = InitPulls(&wired.deps);
        let engine_names: Vec<String> = ctxloom_compose::library_build::declared_engines()
            .names()
            .into_iter()
            .map(ToString::to_string)
            .collect();
        let uses = setup_cli::UseCases {
            pulling: &pulling,
            engines: &engine_names,
            cleaning: &cleaning,
            reading: &cleaning,
            globals: library_api::reads::globals_of(&call.globals),
            initializing: &cleaning,
            terminal: &terminal,
            containers: &containers,
            sessions: &sessions,
            prompts: &sessions,
        };
        // `init` names the project it set up (owner rulings 2026-11-13 and
        // 14), as the daemon named it (step 10c U6: `Initializing`).
        setup_cli::run(&uses, path, call, speaker, out, err)
    }
}
impl Extension for Commands {
    fn nouns(&self) -> Vec<Command> {
        let mut nouns: Vec<Command> = library_cli::nouns()
            .into_iter()
            .map(|noun| {
                if noun.get_name() == "run" {
                    return run_cli::with_one_shot(noun);
                }
                if noun.get_name() != "bundle" {
                    return noun;
                }
                deps_cli::bundle_verbs()
                    .into_iter()
                    .fold(noun, |noun, verb| noun.subcommand(verb))
            })
            .collect();
        // ctxloom's own MCP server, hidden plumbing an engine starts (slice 3,
        // T20): the one verb of `mcp`.
        nouns.push(ctxloom_cli::shaped(
            Command::new(crate::mcp::NOUN)
                .about("ctxloom's own MCP server (an engine starts it)")
                .hide(true)
                .subcommand(mcp_server::verb()),
        ));
        nouns.extend(deps_cli::nouns());
        nouns.extend(surface_cli::nouns());
        nouns.extend(setup_cli::nouns());
        nouns.extend(container_cli::nouns());
        nouns.extend(station_cli::nouns());
        nouns.push(project_noun());
        nouns.push(ctxloom_cli::shaped(session_cli::home_write_noun()));
        nouns.extend(sessions::nouns());
        nouns.push(crate::daemon::cli::noun());
        nouns.push(crate::library_migrate::noun());
        #[cfg(feature = "test-support")]
        nouns.push(crate::test_commands::noun());
        nouns
    }

    fn answering(&self, call: &Call<'_>) -> Answering {
        let noun = call.matches.subcommand_name().unwrap_or_default();
        let below = call.matches.subcommand_matches(noun);
        let verb = below.and_then(|m| m.subcommand_name()).unwrap_or_default();
        match (noun, verb) {
            // `deck`, a transcript and a build's or a prune's events are
            // streams: one document a line.
            (sessions::DECK_NOUN, _) | ("container", "build" | "prune") => Answering::Stream,
            ("session", "transcript") => {
                let show = below
                    .and_then(|m| m.subcommand_matches("transcript"))
                    .and_then(|m| m.subcommand_name());
                match show {
                    Some("show") => Answering::Stream,
                    _ => Answering::Document,
                }
            }
            // An engine's hook and the MCP server own standard output.
            ("hook", _) => Answering::Protocol,
            // The daemon's own processes (`serve`, `supervise`) have no
            // stdout and their stderr is their log, where a death says why:
            // one envelope a line.
            ("daemon", "serve" | "supervise") => Answering::Log,
            (noun, verb) if crate::mcp::is_serve(noun, verb) => Answering::Protocol,
            _ => Answering::Document,
        }
    }

    fn run(
        &mut self,
        noun: &str,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        // A hook in a session ctxloom did not launch does nothing (R-hand-started-paused):
        // decided before the root is applied, a note made or a payload buffered. Its
        // payload is drained to a sink, unbuffered and unbounded, never read: the engine
        // writing it to the pipe would otherwise find it closed and report the hook failed.
        if self.is_hook(noun) && self.hand_started() {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            return Ok(cli_support::Exit::OK);
        }
        // The project root the flag names, as `CTXLOOM_ROOT` for everything
        // wired after this (and the daemon, which reads the caller's whole
        // environment).
        self.env = crate::root_flag::applied(
            &self.env,
            call.matches
                .try_get_one::<String>("root")
                .ok()
                .flatten()
                .map(String::as_str),
        )
        .map_err(|e| Failure::new(e, cli_support::Exit::REFUSED))?;
        self.env = crate::root_flag::data_dir_applied(
            &self.env,
            call.matches
                .try_get_one::<String>("data_dir")
                .ok()
                .flatten()
                .map(String::as_str),
        );
        // A working directory in another repository than CTXLOOM_ROOT's
        // resolves from itself (owner ruling 2026-11-29): said once, on
        // a note of the answer, naming both.
        if let Some(over) = Wiring::new(Arc::clone(&self.env))
            .ok()
            .and_then(|wiring| wiring.root_overridden())
        {
            speaker.notice(
                &crate::RootOverridden {
                    ctxloom_root: over.ctxloom_root.display().to_string(),
                    cwd_repository: over.cwd_repository.display().to_string(),
                },
                err,
            );
        }
        // The note of a wait for the daemon follows the command's format.
        crate::daemon::note_in(speaker.format());
        // What the flush on the way in set aside and what the daemon's answers
        // warned of are heard as the command goes, and are notes of its
        // document: asked for as the document is written.
        speaker.pending_with(|| {
            let mut notes: Vec<Box<dyn coded_diagnostic::Diagnostic>> = Vec::new();
            for set_aside in crate::daemon::flush::take_said() {
                notes.push(Box::new(set_aside));
            }
            for heard in crate::daemon::heard::take_heard() {
                notes.push(Box::new(heard));
            }
            notes
        });
        let ran = self.run_noun(noun, call, speaker, out, err);
        // What the flush on the way in set aside (s4-Q14, H3), said once
        // a session as the command ends.
        for set_aside in crate::daemon::flush::take_said() {
            speaker.notice(&set_aside, err);
        }
        // What the daemon's answers warned of (OD-52: its start-up catch-up
        // failed; OD-54: it hands over), heard from the answers themselves
        // (OD-55), each said once as the command ends.
        for warning in crate::daemon::heard::take_heard() {
            speaker.notice(&warning, err);
        }
        ran
    }
}
impl Commands {
    /// `project <verb>`: each verb run by the crate that owns it.
    fn project(
        &mut self,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        let project = call
            .matches
            .subcommand_matches(PROJECT_NOUN)
            .unwrap_or_else(|| unreachable!("the line named {PROJECT_NOUN}"));
        // A bare noun lists.
        let Some((verb, args)) = project.subcommand() else {
            return self.trusted(speaker, out, err);
        };
        match verb {
            "list" => self.trusted(speaker, out, err),
            "trust" => self.trust(args, speaker, out, err),
            "key" => self.key(call, speaker, out),
            "clean" | "remint" => self.setup(&[PROJECT_NOUN, verb], call, speaker, out, err),
            _ => {
                let env = Arc::clone(&self.env);
                let version = self.version.clone();
                let wired = self.wired().map_err(|e| Failure::new(e, Exit::FAILED))?;
                let foreign = crate::library::DaemonServed::new(env, version);
                surface_cli::run(
                    &wired.surface,
                    &foreign,
                    &[PROJECT_NOUN, verb],
                    call,
                    speaker,
                    out,
                    err,
                )
            }
        }
    }

    /// The nouns about ctxloom's own process (the test commands, the daemon,
    /// the MCP server), answered before any project is looked at;
    /// `None` for every other noun.
    fn run_host_noun(
        &self,
        noun: &str,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
    ) -> Option<Result<Exit, Failure>> {
        #[cfg(feature = "test-support")]
        if noun == crate::test_commands::NOUN {
            let env = Arc::clone(&self.env);
            return Some(crate::test_commands::run(
                || Wiring::new(env),
                &self.version,
                (self.samples, self.entry.store_tests.hook()),
                call,
                speaker,
                out,
            ));
        }
        if noun == crate::library_migrate::NOUN {
            return Some(crate::library_migrate::run(&self.env, speaker, out));
        }
        if noun == crate::station::NOUN {
            return Some(crate::station::run(
                &self.env,
                &self.version,
                call,
                speaker,
                out,
            ));
        }
        if noun == crate::daemon::NOUN {
            return Some(crate::daemon::cli::run(
                self.entry.serve,
                &self.env,
                &self.version,
                call,
                speaker,
                out,
            ));
        }
        let serve = call
            .matches
            .subcommand_matches(noun)
            .and_then(|m| m.subcommand_name());
        if crate::mcp::is_serve(noun, serve.unwrap_or_default()) {
            let notes = call
                .matches
                .subcommand_matches(noun)
                .and_then(|m| m.subcommand_matches(mcp_server::VERB))
                .is_none_or(mcp_server::has_message_notes);
            return Some(crate::mcp::serve(&self.env, &self.version, notes, out));
        }
        None
    }

    /// Whether `noun`'s call is an engine's hook: the `hook` noun alone. The route is no test: the
    /// sessions' route also carries `session` and `deck`, which a person runs by hand.
    fn is_hook(&self, noun: &str) -> bool {
        noun == crate::sessions::HOOK_NOUN
    }

    /// [`Extension::run`]'s command, before what its flush set aside is said.
    fn run_noun(
        &mut self,
        noun: &str,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        if let Some(ran) = self.run_host_noun(noun, call, speaker, out) {
            return ran;
        }
        let verb = call
            .matches
            .subcommand_matches(noun)
            .and_then(|m| m.subcommand_name())
            .unwrap_or_default();
        let route = Owners::declared().route(noun, deps_cli::is_bundle_verb(verb));
        if route == Route::Container {
            return crate::isolation::container(&self.env, &self.version, call, speaker, out);
        }
        if noun == PROJECT_NOUN {
            return self.project(call, speaker, out, err);
        }
        if noun == sessions::DECK_NOUN {
            return self.deck(call, speaker, out, err);
        }
        if noun == session_cli::HOME_WRITE_NOUN {
            return self.home_write(call, speaker, out);
        }
        if route == Route::Sessions {
            if noun == "session" {
                return self.session(call, speaker, out, err);
            }
            // Some engines report a failed hook if stdin is closed before the
            // payload is read, so it is read to the end first.
            let input = crate::hook_input::read_bounded(
                std::io::stdin(),
                crate::hook_input::MAX_HOOK_INPUT_BYTES,
            )
            .map_err(|e| Failure::new(e, Exit::REFUSED))?;
            return self.hook(&input, call, speaker, out, err);
        }
        if route == Route::Setup {
            return self.setup(&[noun], call, speaker, out, err);
        }
        let env = Arc::clone(&self.env);
        let version = self.version.clone();
        let wired = self.wired().map_err(|e| Failure::new(e, Exit::FAILED))?;
        if noun == "run" {
            let run = call.matches.subcommand_matches("run");
            if let Some(run) = run.filter(|m| !cli_support::flag(m, "dry-run")) {
                return one_shot((&env, &version), run, call, speaker, out, err);
            }
        }
        if route == Route::Surface {
            let foreign = crate::library::DaemonServed::new(Arc::clone(&env), version.clone());
            return surface_cli::run(&wired.surface, &foreign, &[noun], call, speaker, out, err);
        }
        if route != Route::Deps {
            return wired.library.run(noun, call, speaker, out, err);
        }
        let served = crate::library::DaemonServed::new(env, version);
        let globals = library_api::reads::globals_of(&call.globals);
        deps_cli::run((&served, Some(globals)), noun, call, speaker, out, err)
    }
}
#[cfg(test)]
#[path = "commands.test.rs"]
pub mod tests;

#[cfg(test)]
#[path = "help_surface.test.rs"]
mod help_surface;
