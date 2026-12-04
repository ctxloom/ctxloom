//! `run --one-shot` as a driving adapter: arguments in, the engine's reply
//! out, no logic. The `run` command itself is the library's (it previews with
//! `--dry-run`); this crate adds the flags a one-shot takes ([`with_one_shot`])
//! and, for a line that names `--one-shot`, [`run`]s it: the prompt is given
//! as arguments, with `--prompt`, as a saved command, or piped on standard
//! input; the reply is written as the text itself, or as json with the name of
//! the session that made it; what the plan noticed is said on the error
//! stream.

use cli_support::{Exit, ExitClass};
use std::io::{self, Write};

use clap::{Arg, ArgAction, ArgMatches, Command};
use cli_support::{flag, many, one, say_notices};
use library_application::{Flags, RunRequest};
use presentation::{Catalog, Format};
use run_application::{Answer, OneShot, RunError, RunService};
use serde::Serialize;

pub use cli_support::Failure;

/// What a run's error ends the command with: its exit, and the refusals an
/// aggregate refusal holds, in check order, for the command line to list
/// (owner rulings 73b, 73i).
fn failed(error: RunError) -> Failure {
    let exit = error.exit();
    let refusals = error.refusals();
    Failure::new(error, exit).with_refusals(refusals)
}

/// One command, with the global flags the library's use cases take.
pub type Call<'a> = cli_support::Call<'a, Flags>;

/// The program's name, for the warnings.
const PROG: &str = "ctxloom";

/// `run` with the flags of a one-shot added.
pub fn with_one_shot(run: Command) -> Command {
    let run = run.arg(
        Arg::new("one-shot")
            .long("one-shot")
            .action(ArgAction::SetTrue)
            .help("Take one turn on the prompt, print the reply and exit"),
    );
    // `--session <harp>` resumes a session (owner ruling 115), a one-shot's
    // or the terminal's.
    let run = run.arg(
        Arg::new("session")
            .long("session")
            .value_name("HARP")
            .help("Resume this session: its engine's own session, in the same session home"),
    );
    // The library's `run` names its engine already (a dry run takes it too).
    if run.get_arguments().any(|a| a.get_id() == "engine") {
        return run;
    }
    run.arg(
        Arg::new("engine")
            .long("engine")
            .value_name("ENGINE")
            .help("Drive this engine instead of the agent's"),
    )
}

/// Whether the line given to `run` asked for a one-shot.
pub fn is_one_shot(run: &ArgMatches) -> bool {
    flag(run, "one-shot")
}

/// What a one-shot answers as json.
#[derive(Serialize)]
struct Reply<'a> {
    harp: &'a str,
    session: &'a str,
    engine: &'a str,
    answer: &'a str,
}

/// Run the one-shot the line of `run` asks for. `piped` gives the text piped
/// on standard input, or nothing where standard input is a terminal; it is
/// asked only when the line gave no prompt by any other door.
pub fn run<S: RunService>(
    service: &mut S,
    run: &ArgMatches,
    call: &Call<'_>,
    catalog: &Catalog,
    piped: &mut dyn FnMut() -> Option<String>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let format = call.format();
    let mut prompt = prompt_of(run);
    if prompt.trim().is_empty() && one(run, "command").unwrap_or_default().is_empty() {
        prompt = piped().unwrap_or_default();
    }
    let request = request_of(run, prompt);
    let done = service.one_shot(&call.globals, &request);
    say_notices(
        &library_application::Notice::collapse_stale(done.notices),
        PROG,
        format,
        catalog,
        err,
    );
    let answer = done.result.map_err(failed)?;
    write_answer(format, call.stdout_is_terminal, &answer, out).map_err(|e| {
        Failure::new(
            OutputFailure {
                ext_err_txt: e.to_string(),
            },
            Exit::FAILED,
        )
    })?;
    Ok(Exit::OK)
}

/// The prompt the line gave: `--prompt`, else the words.
fn prompt_of(run: &ArgMatches) -> String {
    let prompt = one(run, "prompt").unwrap_or_default();
    if prompt.is_empty() {
        many(run, "prompt_words").join(" ")
    } else {
        prompt
    }
}

fn request_of(run: &ArgMatches, prompt: String) -> OneShot {
    OneShot {
        run: RunRequest {
            agent: one(run, "agent").unwrap_or_default(),
            profile: one(run, "profile").unwrap_or_default(),
            fragments: many(run, "fragment"),
            tags: many(run, "tag"),
            // The plan resolves the agent on the engine asked for (its block
            // for it, owner ruling 57); the run drives it (below).
            engine: one(run, "engine").unwrap_or_default(),
            engine_named: false,
            prompt,
            saved_command: one(run, "command").unwrap_or_default(),
            workspace: one(run, "workspace").unwrap_or_default(),
            no_context: flag(run, "no-context"),
        },
        engine: one(run, "engine").unwrap_or_default(),
        session: one(run, "session").unwrap_or_default(),
        distill: None,
        title: one(run, "title").unwrap_or_default(),
        titling: None,
    }
}

/// `run` without `--one-shot`: the human's session. The engine is given her
/// terminal, so nothing is read from standard input and nothing is printed
/// here; what the plan noticed is said on the error stream, and the exit is
/// the engine's, as ctxloom's classes say it (`Exit::from_child_status`).
pub fn session<S: RunService>(
    service: &mut S,
    run: &ArgMatches,
    call: &Call<'_>,
    catalog: &Catalog,
    _out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let request = request_of(run, prompt_of(run));
    let done = service.interactive(&call.globals, &request);
    say_notices(
        &library_application::Notice::collapse_stale(done.notices),
        PROG,
        call.format(),
        catalog,
        err,
    );
    let ended = done.result.map_err(failed)?;
    Ok(Exit::from_child_status(ended.code, None))
}

fn write_answer(
    format: Format,
    terminal: bool,
    answer: &Answer,
    out: &mut dyn Write,
) -> io::Result<()> {
    let reply = Reply {
        harp: &answer.harp,
        session: &answer.session,
        engine: &answer.engine,
        answer: &answer.answer,
    };
    cli_support::emit(format, out, &reply, |out| {
        let reply = answer.answer.trim_end();
        // Text where no human reads it (a primary's Bash tool) holds another
        // model's words: contained, like a hook-delivered message (owner
        // ruling 2026-11-20). A terminal is a person; json names its parts.
        if terminal {
            writeln!(out, "{reply}")
        } else {
            writeln!(out, "{}", answer.contained())
        }
    })
}

/// The reply could not be written.
#[derive(Debug)]
struct OutputFailure {
    ext_err_txt: String,
}

impl std::fmt::Display for OutputFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl coded_diagnostic::Diagnostic for OutputFailure {
    fn code(&self) -> &str {
        coded_diagnostic::code!("output")
    }

    fn args(&self) -> Vec<(&str, coded_diagnostic::Arg)> {
        vec![("ext_err_txt", self.ext_err_txt.as_str().into())]
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    vec![Box::new(OutputFailure {
        ext_err_txt: "broken pipe".to_string(),
    })]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
