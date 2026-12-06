//! The setup commands as a driving adapter (S9): arguments in, answers out, no
//! logic. `manage uninstall|hooks|statusline`,
//! `materialize` and the hidden `util config-write`.
//!
//! The whole command line is parsed by the program's own command line (one
//! behaviour for help, usage errors and the exit ladder); this crate gives it
//! the setup [`nouns`] and, given the matches of one, [`run`]s it.

mod commands;
mod text;

use cli_support::{Exit, ExitClass};
use std::io::{self, Read, Write};

use clap::ArgMatches;
use cli_support::{flag, many, one};
use client_args::Flags;
use ctxloom_presentation::{schema, Schema, Speaker};
use daemon_proto::{v1, v2, Lifts, SchemaName};
use serde::Serialize;
use setup_application::{DiffRequest, Notice, Setup, SetupError, SurfaceSpec};

pub use commands::{nouns, project_verbs};

schema!(
    /// `project hooks`'s value.
    HooksDoc = "ctxloom.cli.v1.HooksList"
);
schema!(
    /// `project statusline --undo`'s preview value: no write is made, so no
    /// message is served for it.
    StatuslineDoc = "ctxloom.cli.v1.Statusline"
);
schema!(
    /// `materialize --diff`'s value.
    MaterializeDiffDoc = "ctxloom.cli.v1.MaterializeDiff"
);
schema!(
    /// `util config-write`'s value.
    ConfigWriteDoc = "ctxloom.cli.v1.ConfigWrite"
);

/// The config key whether ctxloom manages the HUD statusline is written to.
const STATUSLINE_KEY: &str = "config.statusline";

pub use cli_support::Failure;

/// One command, with the global flags the library's use cases take.
pub type Call<'a> = cli_support::Call<'a, Flags>;

/// A setup error as the failure it ends the command in.
trait IntoFailure {
    fn into_failure(self) -> Failure;
}

impl IntoFailure for SetupError {
    fn into_failure(self) -> Failure {
        let exit = self.exit();
        Failure::new(self, exit)
    }
}

fn failed(error: SetupError) -> Failure {
    error.into_failure()
}

/// The setup writes the daemon makes (step 10c U10): other tools' files,
/// written as one sequence of its own.
pub trait Foreign {
    fn materialize(
        &self,
        request: v1::MaterializeRequest,
    ) -> Result<v1::MaterializeResponse, Failure>;
    fn uninstall(
        &self,
        request: v1::UninstallManageRequest,
    ) -> Result<v1::UninstallManageResponse, Failure>;
    /// `UpdateConfig`: a config key written by the daemon, the one writer of
    /// the project's config (`project statusline`).
    fn update_config(
        &self,
        request: v1::UpdateConfigRequest,
    ) -> Result<v1::UpdateConfigResponse, Failure>;
}

struct Context<'a> {
    setup: &'a Setup,
    foreign: &'a dyn Foreign,
    flags: Flags,
    speaker: &'a Speaker<'a>,
}

/// Run the command at `path` (`["project", "uninstall"]`, `["util"]`), given
/// the matches of the whole line.
pub fn run(
    setup: &Setup,
    foreign: &dyn Foreign,
    path: &[&str],
    call: &Call<'_>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let cx = Context {
        setup,
        foreign,
        flags: call.globals.clone(),
        speaker,
    };
    let sub = path
        .iter()
        .try_fold(call.matches, |at, name| at.subcommand_matches(name))
        .ok_or_else(|| {
            failed(SetupError::Request {
                detail: format!("no {} command", path.join(" ")),
            })
        })?;
    match path.last().copied().unwrap_or_default() {
        "materialize" => materialize(&cx, sub, out, err),
        "uninstall" => uninstall(&cx, sub, out, err),
        "hooks" => hooks(&cx, sub, out, err),
        "statusline" => statusline(&cx, sub, out, err),
        _ => util(&cx, sub, &mut io::stdin(), out),
    }
}

fn emit<S: Schema, T: Serialize>(
    cx: &Context<'_>,
    out: &mut dyn Write,
    value: &T,
    text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<(), Failure> {
    cx.speaker
        .document::<S, T>(out, value, text)
        .map_err(unwritten)
}

/// The message the daemon served, as the `ctxloom.v2` message `V` the
/// document carries: the same fields, whole, its enum values by
/// `ctxloom.v2`'s names.
fn as_v2<V: Lifts>(served: &V::V1) -> Result<V, Failure>
where
    V::V1: Clone,
{
    V::from_v1(served.clone()).map_err(|e| {
        failed(SetupError::Request {
            detail: format!("the answer could not be lifted to ctxloom.v2: {e}"),
        })
    })
}

fn unwritten(e: io::Error) -> Failure {
    failed(SetupError::Request {
        detail: format!("the answer could not be written: {e}"),
    })
}

/// The answer a served message is: its `ctxloom.v2` proto3 JSON, whole, or
/// its text.
fn answer<V>(
    cx: &Context<'_>,
    out: &mut dyn Write,
    served: &V::V1,
    text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<(), Failure>
where
    V: Lifts + SchemaName + Serialize,
    V::V1: Clone,
{
    cx.speaker
        .answer(out, &as_v2::<V>(served)?, text)
        .map_err(unwritten)
}

/// [`answer`] for a command that failed with its answer in hand: one
/// document holding the message and the failure.
fn answer_failed<V>(
    cx: &Context<'_>,
    streams: (&mut dyn Write, &mut dyn Write),
    served: &V::V1,
    failure: &Failure,
    text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<(), Failure>
where
    V: Lifts + SchemaName + Serialize,
    V::V1: Clone,
{
    cx.speaker
        .answer_failed(streams, &as_v2::<V>(served)?, failure, text)
        .map_err(unwritten)
}

/// `project uninstall`: what an at-rest delivery wrote into the project, for
/// every engine, given back; without `--yes` it only says what it would.
fn uninstall(
    cx: &Context<'_>,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let applied = flag(args, "yes");
    let answered = cx.foreign.uninstall(v1::UninstallManageRequest {
        validate_only: !applied,
        caller: v1::Caller::of(Some(library_api::reads::globals_of(&cx.flags)), None),
        ..v1::UninstallManageRequest::default()
    })?;
    say_v1(cx, &answered.notices, err);
    let text = |w: &mut dyn Write| text::uninstall(w, &answered, applied);
    // A report that holds errors is the answer and the failure, in one document.
    match answered.errors.first() {
        Some(first) => {
            let failure = failed(SetupError::Request {
                detail: first.clone(),
            });
            answer_failed::<v2::UninstallManageResponse>(
                cx,
                (out, err),
                &answered,
                &failure,
                text,
            )?;
            Err(failure)
        }
        None => {
            answer::<v2::UninstallManageResponse>(cx, out, &answered, text)?;
            Ok(Exit::OK)
        }
    }
}

/// `project hooks`: the hooks that will fire, per event, in their order.
fn hooks(
    cx: &Context<'_>,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let done = cx
        .setup
        .hooks_list(
            one(args, "event").as_deref(),
            &many(args, "profile"),
            &cx.flags,
        )
        .map_err(failed)?;
    cx.speaker
        .notices(&Notice::collapse_stale(done.notices), err);
    emit::<HooksDoc, _>(cx, out, &done.value, |w| text::hooks(w, &done.value))?;
    Ok(Exit::OK)
}

/// `project statusline [--undo [--yes]]`: whether ctxloom manages the HUD
/// statusline; taking it back without `--yes` only says that it would.
fn statusline(
    cx: &Context<'_>,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let undo = flag(args, "undo");
    if undo && !flag(args, "yes") {
        // The value is what `--yes` would leave; the note says it is only a
        // preview and what applies it.
        cx.speaker
            .previewed("ctxloom project statusline --undo --yes", err);
        let doc = StatuslineAnswer {
            status: "disabled",
            statusline: false,
        };
        emit::<StatuslineDoc, _>(cx, out, &doc, |w| {
            writeln!(
                w,
                "ctxloom would stop managing the HUD statusline; nothing was changed. Pass --yes to do it."
            )
        })?;
        return Ok(Exit::OK);
    }
    // One config write, the daemon's: the key words are the schema's
    // (`config.statusline: ctxloom | none`).
    let enabled = !undo;
    let answered = cx.foreign.update_config(v1::UpdateConfigRequest {
        path: STATUSLINE_KEY.to_string(),
        value: if enabled { "ctxloom" } else { "none" }.to_string(),
        caller: v1::Caller::of(Some(library_api::reads::globals_of(&cx.flags)), None),
        ..v1::UpdateConfigRequest::default()
    })?;
    say_v1(cx, &answered.notices, err);
    let state = if enabled { "enabled" } else { "disabled" };
    answer::<v2::UpdateConfigResponse>(cx, out, &answered, |w| {
        writeln!(w, "ctxloom HUD statusline: {state}")?;
        writeln!(
            w,
            "Run 'ctxloom run' or 'ctxloom project materialize' to apply the change."
        )
    })?;
    Ok(Exit::OK)
}

/// The daemon's notices, said as the use case's own were.
fn say_v1(cx: &Context<'_>, notices: &[v1::Notice], err: &mut dyn Write) {
    let said: Vec<_> = library_api::reads::said_all(notices);
    cx.speaker.notices(&said, err);
}

#[derive(Serialize)]
struct StatuslineAnswer {
    status: &'static str,
    statusline: bool,
}

fn materialize(
    cx: &Context<'_>,
    args: &ArgMatches,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let surfaces = many(args, "surface")
        .iter()
        .map(|s| SurfaceSpec::parse(s))
        .collect::<Result<Vec<_>, _>>()
        .map_err(failed)?;
    if let Some(file) = one(args, "diff") {
        let request = DiffRequest {
            profiles: many(args, "profiles"),
            engines: many(args, "engine"),
            surfaces,
            release: flag(args, "release"),
            file,
            flags: cx.flags.clone(),
        };
        let done = cx.setup.materialize_diff(&request).map_err(failed)?;
        cx.speaker
            .notices(&Notice::collapse_stale(done.notices), err);
        emit::<MaterializeDiffDoc, _>(cx, out, &done.value, |w| {
            text::materialize_diff(w, &done.value)
        })?;
        return Ok(Exit::OK);
    }
    // Parsed above so a malformed one is refused before the daemon is
    // asked; the daemon parses what it is sent.
    let _ = surfaces;
    let answered = cx.foreign.materialize(v1::MaterializeRequest {
        profiles: many(args, "profiles"),
        target: one(args, "to").unwrap_or_default(),
        yes: flag(args, "yes"),
        backends: many(args, "engine"),
        surfaces: many(args, "surface"),
        release: flag(args, "release"),
        dry_run: flag(args, "dry-run"),
        caller: v1::Caller::of(Some(library_api::reads::globals_of(&cx.flags)), None),
        ..v1::MaterializeRequest::default()
    })?;
    say_v1(cx, &answered.notices, err);
    let text = |w: &mut dyn Write| text::materialize(w, &answered);
    // A delivery that was refused leaves the file as it was, and the command
    // is refused (ruling 152): a script gating on the exit code must not
    // believe it landed. The report and the refusal are one document.
    match answered.failures.first() {
        Some(first) => {
            let failure = Failure::new(library_api::reads::reported(first), Exit::REFUSED);
            answer_failed::<v2::MaterializeResponse>(cx, (out, err), &answered, &failure, text)?;
            Err(failure)
        }
        None => {
            answer::<v2::MaterializeResponse>(cx, out, &answered, text)?;
            Ok(Exit::OK)
        }
    }
}

/// `util config-write`: the patch is read from `input` (stdin), and only when
/// the verb is there.
fn util(
    cx: &Context<'_>,
    sub: &ArgMatches,
    input: &mut dyn Read,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let Some(("config-write", args)) = sub.subcommand() else {
        return Ok(Exit::OK);
    };
    let mut patch = String::new();
    input.read_to_string(&mut patch).map_err(|e| {
        failed(SetupError::ConfigWrite {
            detail: format!("read patch from stdin: {e}"),
        })
    })?;
    let file = one(args, "file").unwrap_or_default();
    let done = cx.setup.config_write(&file, &patch).map_err(failed)?;
    emit::<ConfigWriteDoc, _>(cx, out, &done, |w| {
        writeln!(
            w,
            "Merged {} into {} ({})",
            done.merged_keys.join(", "),
            done.file,
            if done.created { "created" } else { "updated" }
        )
    })?;
    Ok(Exit::OK)
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

#[cfg(test)]
#[path = "world.test.rs"]
mod world;

/// The setup writes served by the use cases in this process, as the tests'
/// fake of the daemon (`project statusline`, `materialize` and `uninstall`
/// run in the daemon; nothing constructs this outside a test).
#[cfg(test)]
mod in_process;
