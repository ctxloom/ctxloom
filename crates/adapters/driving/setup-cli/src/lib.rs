//! The setup commands as a driving adapter (S12): arguments in, answers out,
//! no logic. `project clean`, `doctor` and `init` (with `init prompt`).
//!
//! The whole command line is parsed by the program's own (one behaviour for
//! help, usage errors and the exit ladder); this crate gives it these nouns
//! and, given the matches of one, runs it on the use cases.
//!
//! - `project clean [--yes]`: reports the cache it would remove and says outright
//!   that it removed nothing, until `--yes`. Its json is the served
//!   `ctxloom.v2.CleanResponse`, whole.
//! - `doctor [--deps] [--check NAME] [--strict]`: one row per check, each
//!   with its check name; json is `{checks: [...]}`: the client's own report,
//!   the daemon's rows with the container probe and the engine-wiring read
//!   beside them, no one served message. Exit 48 when a row
//!   failed (a warning too under `--strict`), after the whole report. The
//!   text report lists every check. No command here takes a credential: the
//!   `credentials` row says whether each engine's is exported, by variable
//!   name and never its value.
//! - `init [--engine E] [--no-pull] [--dry-run]` is the one setup verb; its
//!   json is the served `ctxloom.v2.InitProjectResponse`, whole, with the
//!   two fields the message says the client sets (the pull, the note of
//!   repositories it did not ask for); and
//!   `init prompt` prints text unless `--format json` asks for the envelope: the
//!   prompt is the body an engine is handed.

mod commands;
mod text;

use cli_support::Exit;
use std::io::Write;

use clap::ArgMatches;
use coded_diagnostic::Diagnostic;
use coded_diagnostic::Report;
use ctxloom_presentation::{as_v2, schema, Speaker};
use daemon_proto::{v1, v2, Lifted};
use init_application::{interview, Outcome, Prompts, Sessions, Terminal};
use presentation::Format;

pub use commands::{nouns, project_verbs};

/// The program's name, for the warnings.
const PROG: &str = "ctxloom";

pub use cli_support::{Call, Failure};

/// The use cases the commands run on.
/// `clean` as the daemon answers it (step 10b U9, `Clean`): its cache trees
/// taken into the project's trash, or (`validate_only`) reported.
pub trait Cleaning {
    fn clean(&self, request: v1::CleanRequest) -> Result<v1::CleanResponse, Failure>;
}

/// The setup reads through the daemon (step 10c U5 and U6, D1): each
/// answered where the caller stands, none in process.
pub trait SetupReading {
    fn doctor(&self, request: v1::RunDoctorRequest) -> Result<v1::RunDoctorResponse, Failure>;
    /// What ctxloom has wired into each engine's own files where the caller
    /// stands: the `engine-wiring` row's facts.
    fn engine_wiring(
        &self,
        request: v1::CheckManageRequest,
    ) -> Result<v1::CheckManageResponse, Failure>;
    fn init_prompt(
        &self,
        request: v1::GetInitPromptRequest,
    ) -> Result<v1::GetInitPromptResponse, Failure>;
    /// Whether the agents' credential is exported where the caller stands,
    /// and the engines whose source is a file alone: `init`'s token guide.
    fn auth_status(
        &self,
        request: v1::GetAuthStatusRequest,
    ) -> Result<v1::GetAuthStatusResponse, Failure>;
}

/// `init` through the daemon (step 10c U6): its preview's needs and its
/// apply, then what the client does with what it answered.
pub trait Initializing {
    /// `InitProject`: a preview (`validate_only`) or an apply.
    fn init_project(
        &self,
        request: v1::InitProjectRequest,
    ) -> Result<v1::InitProjectResponse, Failure>;

    /// The project at the root bound (taskloom's marker and index; owner
    /// rulings 2026-11-13 and 14: init names its project): as the daemon
    /// named it, `project_id`, for a new one; for one that was there
    /// (`project_id` empty), the id it has, else one minted. A stale binding
    /// of the root that taskloom was absent to release is returned, as the
    /// cause of a warning; it is no failure.
    fn bind_project(&self, project_id: &str) -> Result<Option<Report>, Failure>;

    /// The project at the root named anew (ruling K4): a new harp written
    /// into its committed marker, which is returned. The new project starts
    /// empty; the old one's history stays under its own harp.
    fn remint_project(&self) -> Result<String, Failure>;
}

/// Whether this machine can run an agent in a container: the container
/// check (`ctxloom doctor --check container`), asked once by `init`.
pub trait ContainerReach {
    /// What the container check found, or why it could not be asked.
    fn capability(&self) -> Result<v1::ContainerCapability, String>;

    /// None when the check passes; else the check's own diagnostic, one line.
    fn unavailable(&self) -> Option<String> {
        match self.capability() {
            Ok(found) if found.reachable => None,
            Ok(found) => Some(found.guidance.join("; ")),
            Err(unreadable) => Some(unreadable),
        }
    }
}

/// The dependency pull `init` ends with (unless `--no-pull`).
pub trait Pulling {
    /// The number of dependencies installed, or why the pull failed.
    fn pull(&self) -> Result<u64, coded_diagnostic::Report>;
}

pub struct UseCases<'a> {
    /// `clean`, the daemon's (step 10b U9).
    pub cleaning: &'a dyn Cleaning,
    /// `doctor`, its `engine-wiring` row and `init prompt`, the daemon's
    /// (step 10c U5, U6).
    pub reading: &'a dyn SetupReading,
    /// The call's global flags, as each request carries them.
    pub globals: v1::Globals,
    /// The pull `init` ends with.
    pub pulling: &'a dyn Pulling,
    /// The engines this build knows, which `init --engine` is judged against
    /// before any daemon is asked.
    pub engines: &'a [String],
    /// `init`, the daemon's (step 10c U6).
    pub initializing: &'a dyn Initializing,
    /// Whether a person is there, and her answer.
    pub terminal: &'a dyn Terminal,
    /// Whether this machine passes the doctor --check container; `init` offers and
    /// accepts a container runtime only when it does.
    pub containers: &'a dyn ContainerReach,
    /// The interactive sessions the interview launches.
    pub sessions: &'a dyn Sessions,
    /// The setup interview, read through the project's catalog (owner
    /// ruling 128).
    pub prompts: &'a dyn Prompts,
}

fn failure(cause: impl Diagnostic + 'static, exit: Exit) -> Failure {
    Failure::new(cause, exit)
}

/// A refusal to lift the served message to `ctxloom.v2`.
fn lift_failure(e: Lifted) -> Failure {
    failure(
        CliFault::Output {
            ext_err_txt: e.to_string(),
        },
        Exit::FAILED,
    )
}

fn output(error: std::io::Error) -> Failure {
    failure(
        CliFault::Output {
            ext_err_txt: error.to_string(),
        },
        Exit::FAILED,
    )
}

mod fault;
#[cfg(any(test, feature = "test-support"))]
pub use fault::diagnostic_samples;
pub use fault::{CliFault, EN_US};

/// Run the command at `path` (`["doctor"]`, `["project", "clean"]`), given the
/// matches of the whole line.
pub fn run<G>(
    uses: &UseCases<'_>,
    path: &[&str],
    call: &Call<'_, G>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let sub = path
        .iter()
        .try_fold(call.matches, |at, name| at.subcommand_matches(name))
        .unwrap_or_else(|| unreachable!("the line named {path:?}"));
    match path.last().copied().unwrap_or_default() {
        "clean" => clean(uses, sub, speaker, out, err),
        "remint" => remint(uses, out),
        "doctor" => doctor(uses, sub, speaker, out, err),
        _ => init(uses, sub, speaker, out, err),
    }
}

/// The daemon's notices, said as the use case's own were.
fn say_v1(notices: &[v1::Notice], speaker: &Speaker<'_>, err: &mut dyn Write) {
    let said: Vec<_> = library_api::reads::said_all(notices);
    speaker.notices(&said, err);
}

/// `speaker`'s catalog speaking plain words: for what is said to a person
/// at a terminal, which is no part of an answer's document.
fn words<'c>(speaker: &Speaker<'c>) -> Speaker<'c> {
    Speaker::new(Format::Text, speaker.catalog())
}

fn clean(
    uses: &UseCases<'_>,
    sub: &ArgMatches,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let yes = sub.get_flag("yes");
    let answered = uses.cleaning.clean(v1::CleanRequest {
        validate_only: !yes,
        ..v1::CleanRequest::default()
    })?;
    let said: Vec<_> = library_api::reads::said_all(&answered.notices);
    speaker.notices(&said, err);
    if !yes {
        speaker.previewed("ctxloom project clean --yes", err);
    }
    speaker
        .answer(
            out,
            &as_v2::<v2::CleanResponse>(&answered).map_err(lift_failure)?,
            |out| text::clean(&answered, out),
        )
        .map_err(output)?;
    if !yes {
        // Ruling 153: a preview with a target present that `--yes` would
        // remove.
        if answered.items.iter().any(|target| target.present) {
            return Ok(Exit::WOULD_CHANGE);
        }
    }
    Ok(Exit::OK)
}

/// `project remint`: the project at the root named anew, its resource name on
/// the output stream.
fn remint(uses: &UseCases<'_>, out: &mut dyn Write) -> Result<Exit, Failure> {
    let harp = uses.initializing.remint_project()?;
    writeln!(out, "projects/{harp}").map_err(output)?;
    Ok(Exit::OK)
}

fn doctor(
    uses: &UseCases<'_>,
    sub: &ArgMatches,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let only = sub.get_one::<String>("check").map(String::as_str);
    let deps = sub.get_flag("deps");
    // The checks, the daemon's (step 10c U5): diagnosed where the caller
    // stands, never in process. The two rows about this machine and the
    // engines' own files are read beside them, and not at all for the one
    // check that asks for neither; the container probe takes seconds, so
    // only `--check container` makes it.
    let wants = |name: &str| only.is_none() || only == Some(name);
    let mut report = doctor_checks::Report { checks: Vec::new() };
    let daemon_rows = only.is_none_or(|name| name != "container" && name != "engine-wiring");
    if daemon_rows {
        let answered = uses.reading.doctor(v1::RunDoctorRequest {
            deps,
            caller: v1::Caller::of(Some(uses.globals.clone()), None),
            ..v1::RunDoctorRequest::default()
        })?;
        say_v1(&answered.notices, speaker, err);
        report = setup_api::wire::report(&answered.checks);
    }
    if !deps {
        let mut beside = Vec::new();
        if only == Some("container") {
            let found = uses
                .containers
                .capability()
                .map(|found| doctor_checks::ContainerFacts {
                    reachable: found.reachable,
                    runtime: found.runtime,
                    image: found.image,
                    image_present: found.image_present,
                    in_container: found.in_container,
                    shared_fs: found.shared_fs,
                    guidance: found.guidance,
                });
            beside.push(doctor_checks::container(
                found.as_ref().map_err(String::as_str),
            ));
        } else if only.is_none() {
            beside.push(doctor_checks::container_unprobed());
        }
        if wants("engine-wiring") {
            beside.push(engine_wiring(uses, speaker, err)?);
        }
        // Before the stated limit that ends the report, where it is there.
        let at = match report.checks.last() {
            Some(last) if last.check == "engine-ingestion" => report.checks.len() - 1,
            _ => report.checks.len(),
        };
        report.checks.splice(at..at, beside);
    }
    if let Some(name) = only {
        report.checks.retain(|check| check.check == name);
    }
    let text = |out: &mut dyn Write| text::doctor(&report, out);
    // A failing row ends the run with run's own status for a fatal finding,
    // after the whole report is written; under `--strict` a warning does too.
    // The report and the failure are one document.
    let exit = exit_of(&report, sub.get_flag("strict"));
    if exit == Exit::OK {
        speaker
            .document::<DoctorDoc, _>(out, &report, text)
            .map_err(output)?;
        return Ok(exit);
    }
    let count = |status| {
        report
            .checks
            .iter()
            .filter(|check| check.status == status)
            .count()
    };
    let failure = Failure::new(
        CliFault::DoctorFound {
            failed: count(doctor_checks::Status::Fail),
            warned: count(doctor_checks::Status::Warn),
        },
        exit,
    );
    speaker
        .document_failed::<DoctorDoc, _>((out, err), &report, &failure, text)
        .map_err(output)?;
    Ok(exit)
}

/// The `engine-wiring` row: what ctxloom has wired into each engine's own
/// files, read where the caller stands.
fn engine_wiring(
    uses: &UseCases<'_>,
    speaker: &Speaker<'_>,
    err: &mut dyn Write,
) -> Result<doctor_checks::Check, Failure> {
    let answered = uses.reading.engine_wiring(v1::CheckManageRequest {
        caller: v1::Caller::of(Some(uses.globals.clone()), None),
        ..v1::CheckManageRequest::default()
    })?;
    say_v1(&answered.notices, speaker, err);
    let engines: Vec<doctor_checks::EngineWiring> = answered
        .backends
        .iter()
        .map(|backend| doctor_checks::EngineWiring {
            engine: backend.backend.clone(),
            settings_exists: backend.settings_exists,
            hooks_present: backend.hooks_present,
            hooks_at_launch: backend.hooks_at_launch,
            statusline: backend.statusline,
            mcp_present: backend.mcp_present,
        })
        .collect();
    // `materialized` or `stale`: the daemon's two words for a delivery.
    let stale: Vec<(String, String)> = answered
        .surfaces
        .iter()
        .filter(|surface| surface.status == STALE)
        .map(|surface| (surface.route.clone(), surface.backend.clone()))
        .collect();
    Ok(doctor_checks::engine_wiring(&engines, &stale))
}

schema!(
    /// `init prompt`'s value under json: the interview's prompt, as text.
    InitPromptDoc = "ctxloom.cli.v1.InitPrompt"
);
schema!(
    /// `doctor`'s value.
    DoctorDoc = "ctxloom.cli.v1.DoctorReport"
);

/// The word a delivery whose file no longer shows it is answered with.
const STALE: &str = "stale";

/// The exit a report ends the run with: refused (48) when a row failed, the
/// status of the run's refusal that row guarantees (ruling 152: 21 is the run
/// plan's fatal findings alone), and under `--strict` when one warned.
fn exit_of(report: &doctor_checks::Report, strict: bool) -> Exit {
    let warned = report
        .checks
        .iter()
        .any(|c| c.status == doctor_checks::Status::Warn);
    if report.failed() || (strict && warned) {
        Exit::REFUSED
    } else {
        Exit::OK
    }
}

/// What init says when no token is exported, from claude's own docs:
/// `claude setup-token` makes a one-year token for a Pro, Max, Team or
/// Enterprise plan.
fn token_guide() -> CliFault {
    CliFault::TokenNotExported
}

/// The names the `--remote` repositories are registered under.
fn personal_name(index: usize) -> String {
    match index {
        0 => "personal".to_string(),
        n => format!("personal-{}", n + 1),
    }
}

/// Each of init's needs put at the terminal, in order, and answered as the
/// person answered (step 10c U6): an `Ask` with what she typed (none typed,
/// empty: its suggestion stands), a `Choose` with one of its words (asked
/// again, at most [`init_application::PREMISED_TRIES`] times, while her
/// answer is neither; then, or for a bare Enter or a closed input, the
/// first), a `Confirm` with her yes or no.
fn answered(
    uses: &UseCases<'_>,
    speaker: &Speaker<'_>,
    err: &mut dyn Write,
    needs: &[v1::Need],
) -> Vec<v1::Answer> {
    use v1::answer::Answer as Given;
    use v1::need::Kind;
    let terminal = uses.terminal;
    needs
        .iter()
        .filter_map(|need| {
            let given = match need.kind.as_ref()? {
                Kind::Choose(choose) if need.id == init_application::RUNTIME_ID => Given::Chosen(
                    chosen(terminal, &runtime_choose(uses, speaker, err, choose)),
                ),
                Kind::Ask(ask) => Given::Text(
                    terminal
                        .ask(&ask.text, &ask.suggestion)
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                ),
                Kind::Choose(choose) => Given::Chosen(chosen(terminal, choose)),
                Kind::Confirm(confirm) => Given::Confirmed(terminal.confirm(&confirm.text)),
                Kind::Edit(_) => return None,
            };
            Some(v1::Answer {
                need_id: need.id.clone(),
                answer: Some(given),
            })
        })
        .collect()
}

/// The runtime question as this machine can answer it: the daemon's three
/// runtimes where the doctor --check container passes, host alone (the first, the
/// suggestion) where it does not, with one line saying why. Either way the
/// question says host is not isolated.
fn runtime_choose(
    uses: &UseCases<'_>,
    speaker: &Speaker<'_>,
    err: &mut dyn Write,
    offered: &v1::Choose,
) -> v1::Choose {
    let first = offered.choices.first().cloned().unwrap_or_default();
    match uses.containers.unavailable() {
        None => {
            let (last, rest) = offered.choices.split_last().unwrap_or((&first, &[]));
            let choices = if rest.is_empty() {
                last.clone()
            } else {
                format!("{} or {last}", rest.join(", "))
            };
            v1::Choose {
                text: speaker.message(&CliFault::RuntimeQuestion { choices }),
                choices: offered.choices.clone(),
                ..v1::Choose::default()
            }
        }
        Some(reason) => {
            words(speaker).notice(&CliFault::RuntimeContainersAbsent { reason }, err);
            v1::Choose {
                text: speaker.message(&CliFault::RuntimeQuestionHostOnly),
                choices: vec![first],
                ..v1::Choose::default()
            }
        }
    }
}

/// `engine` (empty is none given) is one ctxloom drives; else the refusal
/// names the engines it does, in name order.
fn refuse_unknown_engine(uses: &UseCases<'_>, engine: &str) -> Result<(), Failure> {
    if engine.is_empty() || uses.engines.iter().any(|known| known == engine) {
        return Ok(());
    }
    let mut known: Vec<&str> = uses.engines.iter().map(String::as_str).collect();
    known.sort_unstable();
    Err(failure(
        CliFault::UnknownEngine {
            engine: engine.to_string(),
            known: known.join(", "),
        },
        Exit::REFUSED,
    ))
}

/// `--runtime` names a container runtime and the doctor --check container fails here:
/// refused before anything is written. `host` needs no check.
fn refuse_unavailable_runtime(uses: &UseCases<'_>, runtime: &str) -> Result<(), Failure> {
    if runtime.is_empty() || runtime == init_application::RUNTIME_CHOICES[0] {
        return Ok(());
    }
    match uses.containers.unavailable() {
        None => Ok(()),
        Some(reason) => Err(failure(
            CliFault::RuntimeContainerUnavailable {
                runtime: runtime.to_string(),
                reason,
            },
            Exit::REFUSED,
        )),
    }
}

/// A `Choose` asked as [`answered`] asks it.
fn chosen(terminal: &dyn Terminal, choose: &v1::Choose) -> String {
    let first = choose.choices.first().cloned().unwrap_or_default();
    for _ in 0..init_application::PREMISED_TRIES {
        let typed = terminal.ask(&choose.text, &first);
        match typed.map(|line| line.trim().to_lowercase()).as_deref() {
            None | Some("") => break,
            Some(word) if choose.choices.iter().any(|c| c == word) => return word.to_string(),
            Some(_) => {}
        }
    }
    first
}

/// Each `--remote` as the apply registers it (owner ruling 2026-11-19: init
/// answers one message), named `personal` and then numbered.
fn remotes_of(sub: &ArgMatches) -> Vec<v1::InitRemote> {
    let forge = sub.get_one::<String>("forge").cloned().unwrap_or_default();
    sub.get_many::<String>("remote")
        .map(|urls| {
            urls.enumerate()
                .map(|(index, url)| v1::InitRemote {
                    remote_id: personal_name(index),
                    url: url.clone(),
                    forge: forge.clone(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The remotes a first init registers, and whether anyone was asked for more:
/// ctxloom-default unless `--bare` (at a terminal, confirmed
/// first), then each `--remote`, then each repository she types at a terminal
/// until a blank line, each named as `--remote`'s are.
struct Remotes {
    list: Vec<v1::InitRemote>,
    /// She was asked for additional repositories (a terminal, a first init).
    asked: bool,
}

fn remotes_for_first_init(sub: &ArgMatches, terminal: &dyn Terminal) -> Remotes {
    let mut list = Vec::new();
    let at_terminal = terminal.is_terminal();
    if !sub.get_flag("bare")
        && (!at_terminal || terminal.confirm(init_application::DEFAULT_REMOTE_QUESTION))
    {
        list.push(v1::InitRemote {
            remote_id: init_application::DEFAULT_REMOTE_ID.to_string(),
            url: init_application::DEFAULT_REMOTE_URL.to_string(),
            forge: String::new(),
        });
    }
    let forge = sub.get_one::<String>("forge").cloned().unwrap_or_default();
    let mut personal = remotes_of(sub);
    if at_terminal {
        while let Some(typed) = terminal.ask(init_application::MORE_REMOTES_QUESTION, "") {
            let url = typed.trim();
            if url.is_empty() {
                break;
            }
            personal.push(v1::InitRemote {
                remote_id: personal_name(personal.len()),
                url: url.to_string(),
                forge: forge.clone(),
            });
        }
    }
    list.extend(personal);
    Remotes {
        list,
        asked: at_terminal,
    }
}

/// What the apply answered of the companions and the remotes, said in
/// text: each companion added, each one that was not (a warning), each
/// remote added, each one that would not register (a warning); init goes on.
fn say_registered(
    done: &v1::InitProjectResponse,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    for companion in &done.companions {
        let name = &companion.name;
        match companion.outcome.as_str() {
            "added" => writeln!(out, "Added companion \"{name}\""),
            "already" => writeln!(out, "Companion \"{name}\" is already registered"),
            "missing" => writeln!(
                err,
                "{PROG}: could not add companion \"{name}\": its program {} is not on this machine",
                companion.program
            ),
            _ => writeln!(
                err,
                "{PROG}: could not add companion \"{name}\": {}",
                companion.error.as_ref().map_or("", |e| e.text.as_str())
            ),
        }
        .map_err(output)?;
    }
    for remote in &done.remotes {
        say_v1(&remote.notices, &words(speaker), err);
        if remote.registered {
            writeln!(out, "Added remote \"{}\": {}", remote.remote_id, remote.url)
                .map_err(output)?;
        } else {
            let why = CliFault::RemoteNotAdded {
                remote: remote.remote_id.clone(),
                url: remote.url.clone(),
                cause: library_api::deps_wire::api::report_of(
                    &remote.error.clone().unwrap_or_default(),
                ),
            };
            words(speaker).notice(&why, err);
        }
    }
    Ok(())
}

/// What the apply answered of the default setup, said in text: each profile
/// and agent made, where the agents run, the default agent, each write that
/// failed (a warning), and why no agents were made when none were.
fn say_setup(
    done: &v1::InitProjectResponse,
    out: &mut dyn Write,
    err: &mut dyn Write,
    speaker: &Speaker<'_>,
) -> Result<(), Failure> {
    for made in &done.setup {
        match (made.kind.as_str(), made.outcome.as_str()) {
            ("profile", "created") => writeln!(out, "Created profile \"{}\"", made.name),
            ("agent", "created") => writeln!(out, "Created agent \"{}\"", made.name),
            ("inherit", "created") => writeln!(
                out,
                "Profile \"{}\" includes the general bundles of ctxloom-default",
                made.name
            ),
            ("default-agent", "created") => writeln!(out, "Default agent: {}", made.name),
            _ => {
                let why = CliFault::NotCreated {
                    kind: made.kind.clone(),
                    name: made.name.clone(),
                    cause: library_api::deps_wire::api::report_of(
                        &made.error.clone().unwrap_or_default(),
                    ),
                };
                words(speaker).notice(&why, err);
                Ok(())
            }
        }
        .map_err(output)?;
    }
    if !done.setup_runtime.is_empty() {
        writeln!(out, "Agents run in: {}", done.setup_runtime).map_err(output)?;
    }
    if !done.setup_note.is_empty() {
        writeln!(out, "{}", done.setup_note).map_err(output)?;
    }
    Ok(())
}

/// `init prompt`: the daemon's (step 10c U6), read through the caller's
/// catalog under the project's trust. Said with their remedy: a passed-over
/// prompt names `ctxloom project trust`.
fn init_prompt(
    uses: &UseCases<'_>,
    speaker: &Speaker<'_>,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let read = uses.reading.init_prompt(v1::GetInitPromptRequest {
        caller: v1::Caller::of(Some(uses.globals.clone()), None),
        ..v1::GetInitPromptRequest::default()
    })?;
    // The prompt is the body under text: so are its notes in words. Under
    // json it is the `value` of one envelope, its notes beside it.
    if json {
        say_v1(&read.notices, speaker, err);
        speaker
            .document::<InitPromptDoc, _>(out, &read.text, |_| Ok(()))
            .map_err(output)?;
        return Ok(Exit::OK);
    }
    say_v1(&read.notices, &words(speaker), err);
    write!(out, "{}", read.text).map_err(output)?;
    Ok(Exit::OK)
}

/// What the apply answered, said: one json message, or the text lines.
fn say_init(
    done: &v1::InitProjectResponse,
    speaker: &Speaker<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
    failure: Option<&Failure>,
) -> Result<(), Failure> {
    if speaker.structured() {
        // ONE message (ruling 146): what the apply answered, whole; each
        // remote's notices are said as well.
        for remote in &done.remotes {
            say_v1(&remote.notices, speaker, err);
        }
        let message = as_v2::<v2::InitProjectResponse>(done).map_err(lift_failure)?;
        return match failure {
            // The interview was refused: the answer and the refusal are one
            // document.
            Some(failure) => speaker.answer_failed((out, err), &message, failure, |_| Ok(())),
            None => speaker.answer(out, &message, |_| Ok(())),
        }
        .map_err(output);
    }
    say_created(done, out)?;
    if let Some(pull) = &done.pull {
        text::pull(pull, speaker, out).map_err(output)?;
    }
    say_registered(done, speaker, out, err)?;
    say_setup(done, out, err, speaker)?;
    if !done.additional_remotes_note.is_empty() {
        writeln!(out, "{}", done.additional_remotes_note).map_err(output)?;
    }
    Ok(())
}

fn init(
    uses: &UseCases<'_>,
    sub: &ArgMatches,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    if sub.subcommand_matches("prompt").is_some() {
        // Only a `--format json` asked for is the envelope: the prompt is the
        // body an engine is handed, whatever format a pipe defaults to.
        let json = matches!(
            sub.try_get_one::<String>("format"),
            Ok(Some(asked)) if asked == "json"
        );
        return init_prompt(uses, speaker, json, out, err);
    }
    // The daemon's (step 10c U6): its preview asks; at a terminal she
    // answers, off one nobody does and each question keeps its suggestion
    // unwritten; then the apply creates the project whole.
    let at_terminal = uses.terminal.is_terminal();
    let bare = sub.get_flag("bare");
    let runtime = sub
        .get_one::<String>("runtime")
        .cloned()
        .unwrap_or_default();
    let engine = sub.get_one::<String>("engine").cloned().unwrap_or_default();
    refuse_unknown_engine(uses, &engine)?;
    refuse_unavailable_runtime(uses, &runtime)?;
    let preview = uses.initializing.init_project(v1::InitProjectRequest {
        validate_only: true,
        bare,
        runtime: runtime.clone(),
        engine: engine.clone(),
        caller: v1::Caller::of(
            Some(uses.globals.clone()),
            Some(v1::Presentable {
                can_ask: at_terminal,
                can_launch: at_terminal,
            }),
        ),
        ..v1::InitProjectRequest::default()
    })?;
    // The engine is recorded only while scaffolding a project.
    if !engine.is_empty() && preview.existed {
        return Err(failure(
            CliFault::EngineNotApplied { engine },
            Exit::REFUSED,
        ));
    }
    let no_pull = sub.get_flag("no-pull");
    if sub.get_flag("dry-run") {
        // Only the preview was asked: what the apply would do, written.
        speaker.previewed("ctxloom init", err);
        speaker
            .answer(
                out,
                &as_v2::<v2::InitProjectResponse>(&preview).map_err(lift_failure)?,
                |out| text::plan(&preview, &engine, no_pull, out),
            )
            .map_err(output)?;
        return Ok(Exit::OK);
    }
    let answers = if at_terminal {
        answered(uses, speaker, err, &preview.needs)
    } else {
        Vec::new()
    };
    // The default remote and the repository questions are a first init's, as
    // its other questions are: a re-run registers what `--remote` names and
    // asks nothing.
    let remotes = if preview.existed {
        Remotes {
            list: remotes_of(sub),
            asked: true,
        }
    } else {
        remotes_for_first_init(sub, uses.terminal)
    };
    let mut done = uses.initializing.init_project(v1::InitProjectRequest {
        etag: preview.etag.clone(),
        answers,
        remotes: remotes.list,
        bare,
        runtime,
        engine,
        caller: v1::Caller::of(Some(uses.globals.clone()), None),
        ..v1::InitProjectRequest::default()
    })?;
    say_v1(&done.notices, speaker, err);
    if let Some(cause) = uses.initializing.bind_project(&done.project_id)? {
        speaker.notice(&CliFault::StaleBindingNotReleased { cause }, err);
    }
    if !remotes.asked {
        done.additional_remotes_note = init_application::NO_ADDITIONAL_REMOTES_ASKED.to_string();
    }
    // A first init pulls nothing (its default content is built in); a
    // re-run ends with the pull of the dependencies the project declares.
    done.pull = done
        .existed
        .then(|| pulled(uses.pulling, no_pull))
        .filter(|pull| pull.status != PULLED || pull.installed > 0);
    // The guides are notes of the answer, so they are said before it is.
    say_token_guides(uses, speaker, err)?;
    if speaker.structured() {
        // The interview (at a terminal) is run before the document is written,
        // so that a refusal to launch it rides the document.
        let launched = interview(uses.terminal, uses.sessions, uses.prompts)
            .map_err(|launch| Failure::boxed(launch.cause, launch.exit));
        say_init(&done, speaker, (out, err), launched.as_ref().err())?;
        return settled(launched?, speaker, out, err);
    }
    say_init(&done, speaker, (out, err), None)?;
    interviewed(uses, speaker, out, err)
}

/// Delegated agents authenticate with a token the human mints and exports;
/// init guides her to it, and never blocks on it or asks for it. An engine
/// whose source is a file alone authenticates no child (owner ruling 64):
/// said as its children's runs are refused.
fn say_token_guides(
    uses: &UseCases<'_>,
    speaker: &Speaker<'_>,
    err: &mut dyn Write,
) -> Result<(), Failure> {
    let status = uses.reading.auth_status(v1::GetAuthStatusRequest {
        caller: v1::Caller::of(Some(uses.globals.clone()), None),
        ..v1::GetAuthStatusRequest::default()
    })?;
    if !status.agent_token_exported {
        speaker.notices(&[token_guide()], err);
    }
    say_v1(&status.file_only, speaker, err);
    say_v1(&status.notices, speaker, err);
    Ok(())
}

/// On a terminal, the setup interview, and the offer to restart into the
/// session it configured. Off one, nothing is launched and nothing asked.
fn interviewed(
    uses: &UseCases<'_>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    let interviewed = interview(uses.terminal, uses.sessions, uses.prompts)
        .map_err(|launch| Failure::boxed(launch.cause, launch.exit))?;
    settled(interviewed, speaker, out, err)
}

/// What the interview came to, said, and the exit it ends the command with.
fn settled(
    interviewed: init_application::Interviewed,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Exit, Failure> {
    for notice in &interviewed.notices {
        words(speaker).notice(notice.as_ref(), err);
    }
    Ok(match interviewed.outcome {
        Outcome::NotATerminal => Exit::OK,
        Outcome::Declined => {
            if speaker.format() == Format::Text {
                writeln!(
                    out,
                    "Start your configured session when you are ready: {}",
                    init_application::RESTART_COMMAND
                )
                .map_err(output)?;
            }
            Exit::OK
        }
        Outcome::Interrupted { code } | Outcome::Restarted { code } => {
            Exit::from_child_status(code, None)
        }
    })
}

/// The status of a pull that ran and did not fail.
const PULLED: &str = "pulled";

/// The pull, run unless `no_pull`; a failed one is said and the init stands.
/// A pull that installed nothing is said by neither the text nor the json.
fn pulled(pulling: &dyn Pulling, no_pull: bool) -> v1::InitPull {
    let said = |status: &str, installed: u64, error: Option<v1::Notice>| v1::InitPull {
        status: status.to_string(),
        installed,
        error,
    };
    if no_pull {
        return said("skipped", 0, None);
    }
    match pulling.pull() {
        Ok(installed) => said(PULLED, installed, None),
        Err(error) => said(
            "failed",
            0,
            Some(library_api::deps_wire::api::notice_of(&error)),
        ),
    }
}

/// What a text init says of the directory it made or kept.
fn say_created(done: &v1::InitProjectResponse, out: &mut dyn Write) -> Result<(), Failure> {
    if done.existed {
        // A re-run is no refusal: the directory is kept and init goes on, to
        // the remotes it was given, the token guide and the interview.
        writeln!(
            out,
            "ctxloom directory already exists: {} (kept as it is; init goes on)",
            done.app_dir
        )
        .map_err(output)?;
        if !done.gitignore_status.is_empty() {
            writeln!(
                out,
                "{}: {}/.gitignore",
                done.gitignore_status, done.app_dir
            )
            .map_err(output)?;
        }
    } else {
        writeln!(out, "Created ctxloom directory: {}", done.app_dir).map_err(output)?;
        if !done.output_dir.is_empty() {
            writeln!(
                out,
                "Session outputs go to {} (not gitignored: they can be committed)",
                done.output_dir
            )
            .map_err(output)?;
        }
        if !done.premised.is_empty() {
            let said = if done.premised == init_application::PREMISED_ALWAYS {
                "Conditional guidance always loads"
            } else {
                "Conditional guidance loads only when it applies"
            };
            writeln!(out, "{said} (config.premised: {})", done.premised).map_err(output)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "text.test.rs"]
mod text_tests;

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
