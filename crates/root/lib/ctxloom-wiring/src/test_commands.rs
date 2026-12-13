//! The hidden test-only commands (`ctxloom test ...`), mounted on the command
//! line as an [`Extension`](ctxloom_cli::Extension) noun beside the others,
//! so the command line's `Services` asks nothing of a build that has them and
//! a build without them alike. They exist only under `test-support`: the
//! exit ladder, the `--format` matrix, the error envelope, every diagnostic,
//! the id mints, the store open and the seed, reached through the binary
//! because no real command does them.

use cli_support::Exit;
use std::io::Write;

use clap::{Command, FromArgMatches, Subcommand};
use coded_diagnostic::Diagnostic;
use ctxloom_cli::{shaped, Call, CliError, Failure};
use ctxloom_presentation::{schema, Speaker};
use presentation::Render;
use serde::Serialize;

use ctxloom_compose::{LibError, SeedArgs, StoreTest, StoreVerb, TestError, Wiring};

/// The noun these commands own.
pub const NOUN: &str = "test";

/// One value of every diagnostic the binary can raise besides the wiring's
/// and the command line's own: what the composition root hands in.
pub type Samples = fn() -> Vec<Box<dyn Diagnostic>>;

#[derive(Subcommand, Debug)]
enum TestVerb {
    /// Refuse (exit 48)
    Refuse,
    /// Report fatal findings (exit 49)
    Findings,
    /// Print a sample list
    Sample {
        /// Print the empty list
        #[arg(long)]
        empty: bool,
    },
    /// Print every diagnostic the binary can raise, as envelopes
    Diagnostics,
    /// Mint a session id
    SessionId,
    /// Print a run's id
    RunId {
        /// The session's id (a UUID)
        session: String,
        /// The incarnation's number
        incarnation: u64,
    },
    /// Open a project's store under the home
    OpenStore {
        /// The project's id
        project: String,
    },
    /// Plant a session in the cwd's project store, and the files a fixture
    /// writes beside it; print its stable id
    SeedSession(SeedArgs),
    /// Print where the library's resource names are rooted: the cwd's
    /// project as the daemon names it (`projects/<harp>`), or `users/me`
    ProjectName,
    /// Print the resource name of the cwd's project's session, the project
    /// named in process, as a seed names it (no daemon reached)
    SessionName {
        /// The session's harp
        harp: String,
    },
    /// Print the events of the cwd's project's session, as json: each one's
    /// type, and a message's id and text
    SessionEvents {
        /// The session's harp
        harp: String,
        /// The events of its run of this incarnation instead
        #[arg(long)]
        run: Option<u32>,
    },
    /// Print the events of the cwd's checkout's library stream (or, with
    /// `--home`, the home's), as json: each event's type, cause, commits,
    /// motion and changes, by content id. The stream holds no bytes
    LibraryEvents {
        /// The home's library stream instead
        #[arg(long)]
        home: bool,
        /// Also print the bytes of each change, read from the version
        /// control's revision the change was made as
        #[arg(long)]
        content: bool,
    },
    /// Watch the cwd's project's library (or, with --home, the home's)
    /// through the daemon's WatchLibrary, printing each change as json,
    /// until --count changes have been printed
    WatchLibrary {
        /// The home's library instead
        #[arg(long)]
        home: bool,
        /// Stop once this many changes have been printed
        #[arg(long)]
        count: Option<u32>,
    },
    /// Watch a run through the daemon's WatchRun from a position, printing
    /// each event as json (`{"position", "event"}`) until the run's end
    WatchRun {
        /// The run's root or resource name
        run: String,
        /// The stream position to resume from
        #[arg(long)]
        from: Option<u64>,
    },
    /// Print every stream of the one store, as json: each event's type,
    /// its payload's bytes, and what the record's readers ask of it
    Record,
    /// Plant a child's past re-hosts in the one store, each recorded over
    /// the last minutes, its last host lost again
    SeedRehosts {
        /// The session's harp
        harp: String,
        /// How many re-hosts
        count: u32,
    },
    /// End the open run a seed planted for a session, as its frontend's exit
    /// would: the run records its exit and tells its session
    EndRun {
        /// The session's harp
        harp: String,
        /// The engine session its engine named, bound to the session before
        /// the end: what a later resume (`run --session`) resumes
        #[arg(long)]
        native_id: Option<String>,
    },
    /// Take the exclusive lock at a path through the platform's file lock
    /// (as the daemon takes a lifeline), print `held`, and keep it until
    /// killed (at most ten minutes), or until `--until`'s file is there
    HoldLock(HoldArgs),
}

/// The flags of `test hold-lock`.
#[derive(clap::Args, Debug)]
struct HoldArgs {
    /// The lock file's absolute path
    path: std::path::PathBuf,
    /// Let the lock go once this file exists
    #[arg(long)]
    until: Option<std::path::PathBuf>,
    /// Wait this many seconds for the lock (default ten); none had, fail
    #[arg(long)]
    wait_seconds: Option<u64>,
    /// Hold it at most this many tenths of a second (default ten minutes)
    #[arg(long)]
    hold_tenths: Option<u64>,
    /// Take it if it is free now and let it go at once: succeed when it
    /// was, fail when another held it
    #[arg(long)]
    probe: bool,
}

/// How long `test hold-lock` waits for its lock, and how long it holds it.
const HOLD_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
const HOLD_FOR: std::time::Duration = std::time::Duration::from_secs(600);

/// The noun, shaped like the command line's own and hidden from its help.
pub fn noun() -> Command {
    shaped(TestVerb::augment_subcommands(
        Command::new(NOUN)
            .about("Commands for the tests only")
            .hide(true)
            .subcommand_required(true),
    ))
}

#[derive(Serialize)]
struct Row {
    name: &'static str,
    count: u64,
}

/// A list of rows: the sample document.
struct Sample(Vec<Row>);

impl Render for Sample {
    fn json(&self) -> impl Serialize + '_ {
        &self.0
    }

    fn text(&self, out: &mut dyn Write) -> std::io::Result<()> {
        if self.0.is_empty() {
            return writeln!(out, "(none)");
        }
        for row in &self.0 {
            writeln!(out, "{}  {}", row.name, row.count)?;
        }
        Ok(())
    }
}

/// A failure of the command line itself: exit 32.
fn failed(cause: impl Diagnostic + 'static) -> Failure {
    Failure::new(cause, Exit::FAILED)
}

fn output(written: std::io::Result<()>) -> Result<(), Failure> {
    written.map_err(|e| {
        failed(CliError::Output {
            detail: e.to_string(),
        })
    })
}

/// The store test `verb` names.
fn store_verb(verb: TestVerb) -> StoreVerb {
    match verb {
        TestVerb::SessionName { harp } => StoreVerb::SessionName { harp },
        TestVerb::SessionEvents { harp, run } => StoreVerb::SessionEvents { harp, run },
        TestVerb::LibraryEvents { home, content } => StoreVerb::LibraryEvents { home, content },
        TestVerb::Record => StoreVerb::Record,
        TestVerb::SeedRehosts { harp, count } => StoreVerb::SeedRehosts { harp, count },
        TestVerb::EndRun { harp, native_id } => StoreVerb::EndRun { harp, native_id },
        TestVerb::OpenStore { project } => StoreVerb::OpenStore { project },
        _ => unreachable!("a store test"),
    }
}

/// `test sample`'s rows, as its answer.
fn answer_sample(speaker: &Speaker<'_>, out: &mut dyn Write, empty: bool) -> Result<(), Failure> {
    let view = Sample(sample(empty));
    let json = view.json();
    let written = speaker.document::<SampleSchema, _>(out, &json, |out| view.text(out));
    output(written)
}

/// `verb` run where the home is, by the daemon's composition.
fn stored(
    wiring: impl FnOnce() -> Result<Wiring, LibError>,
    store_tests: StoreTest,
    version: &str,
    verb: StoreVerb,
    (speaker, out): (&Speaker<'_>, &mut dyn Write),
) -> Result<(), Failure> {
    let wiring = wiring().map_err(failed)?;
    // The store test prints its own words or json; a json answer is the value
    // of the one document, as any command's.
    let mut printed = Vec::new();
    store_tests(&wiring, version, verb, &mut printed)?;
    match serde_json::from_slice::<serde_json::Value>(&printed) {
        Ok(value) if speaker.structured() => {
            output(speaker.document::<StoreSchema, _>(out, &value, |out| out.write_all(&printed)))
        }
        _ => output(out.write_all(&printed)),
    }
}

schema!(
    /// What a store test (`test record`, `test library-events` ...) printed.
    StoreSchema = "ctxloom.cli.v1.TestStore"
);

/// Run the `test` noun's verb.
pub fn run(
    wiring: impl FnOnce() -> Result<Wiring, LibError>,
    version: &str,
    (samples, store_tests): (Samples, StoreTest),
    call: &Call<'_>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let matches = call
        .matches
        .subcommand_matches(NOUN)
        .unwrap_or_else(|| unreachable!("the line named {NOUN}"));
    let verb = TestVerb::from_arg_matches(matches)
        .unwrap_or_else(|_| unreachable!("the command line parsed {NOUN}"));
    match verb {
        TestVerb::Refuse => Err(Failure::new(
            TestError::Refused {
                verb: "refuse".to_string(),
            },
            Exit::REFUSED,
        )),
        TestVerb::Findings => Err(Failure::new(
            TestError::Findings { count: 1 },
            Exit::FATAL_FINDINGS,
        )),
        TestVerb::Sample { empty } => answer_sample(speaker, out, empty),
        TestVerb::Diagnostics => output(diagnostics(samples, speaker, out)),
        TestVerb::SessionId => output(writeln!(out, "{}", crate::session_name())),
        TestVerb::RunId {
            session,
            incarnation,
        } => {
            let id = crate::run_id(&session, incarnation).map_err(failed)?;
            output(writeln!(out, "{id}"))
        }
        TestVerb::SeedSession(seed) => {
            let wiring = wiring().map_err(failed)?;
            // On a profile (step 10c U13): its loadout, as the daemon
            // assembles the profile, as a launch on it would be planned.
            let loadout = match &seed.profile {
                Some(profile) => Some(crate::daemon::profile_loadout(&wiring, version, profile)?),
                None => None,
            };
            store_tests(
                &wiring,
                version,
                StoreVerb::SeedSession {
                    args: Box::new(seed),
                    loadout,
                },
                out,
            )?;
            Ok(())
        }
        TestVerb::ProjectName => {
            let wiring = wiring().map_err(failed)?;
            let parent = crate::daemon::library_parent(&wiring, version, crate::Minting::AtRoot)?;
            output(writeln!(out, "{parent}"))
        }
        TestVerb::WatchLibrary { home, count } => watched(wiring, version, out, |w, v, o| {
            crate::daemon::watch::watch_library(w, v, home, count, o)
        }),
        TestVerb::WatchRun { run, from } => watched(wiring, version, out, |w, v, o| {
            crate::daemon::watch::watch_run(w, v, &run, from, o)
        }),
        TestVerb::HoldLock(args) => hold_lock(&Hold::from(args), out),
        store @ (TestVerb::SessionName { .. }
        | TestVerb::SessionEvents { .. }
        | TestVerb::LibraryEvents { .. }
        | TestVerb::Record
        | TestVerb::SeedRehosts { .. }
        | TestVerb::EndRun { .. }
        | TestVerb::OpenStore { .. }) => stored(
            wiring,
            store_tests,
            version,
            store_verb(store),
            (speaker, out),
        ),
    }
    .map(|()| Exit::OK)
}

/// What `test hold-lock` was asked.
struct Hold {
    path: std::path::PathBuf,
    until: Option<std::path::PathBuf>,
    wait: std::time::Duration,
    hold: std::time::Duration,
    probe: bool,
}

impl From<HoldArgs> for Hold {
    /// The verb's flags, the unsaid ones defaulted.
    fn from(args: HoldArgs) -> Hold {
        Hold {
            path: args.path,
            until: args.until,
            wait: args
                .wait_seconds
                .map_or(HOLD_WAIT, std::time::Duration::from_secs),
            hold: args.hold_tenths.map_or(HOLD_FOR, |tenths| {
                std::time::Duration::from_millis(tenths * 100)
            }),
            probe: args.probe,
        }
    }
}

/// `test hold-lock`: the platform's lock, not `flock(1)` (macOS has not) nor
/// perl's `flock` (not the platform's on Windows), on the host's own
/// filesystem: it needs no home, so a fixture program can run it with any
/// environment.
fn hold_lock(hold: &Hold, out: &mut dyn Write) -> Result<(), Failure> {
    let host = os::host();
    let top = host.flavor().top().to_owned();
    use file_system::Fs as _;
    let fs = match file_system::Os::new(host, std::path::Path::new(&top)) {
        Ok(fs) => fs,
        Err(e) => return output(Err(e)),
    };
    let held = file_lock::lock_within(&fs, &hold.path, hold.wait).map_err(failed)?;
    if hold.probe {
        return Ok(());
    }
    output(writeln!(out, "held").and_then(|()| out.flush()))?;
    let end = std::time::Instant::now() + hold.hold;
    while std::time::Instant::now() < end {
        if hold
            .until
            .as_deref()
            .is_some_and(|until| fs.exists(until).unwrap_or(false))
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    drop(held);
    Ok(())
}

/// A watch command: the wiring built, then the watch run on it.
fn watched<W>(
    wiring: impl FnOnce() -> Result<Wiring, LibError>,
    version: &str,
    out: &mut dyn Write,
    watch: W,
) -> Result<(), Failure>
where
    W: FnOnce(&Wiring, &str, &mut dyn Write) -> Result<(), Failure>,
{
    let wiring = wiring().map_err(failed)?;
    watch(&wiring, version, out)
}

fn sample(empty: bool) -> Vec<Row> {
    if empty {
        return Vec::new();
    }
    vec![
        Row {
            name: "alpha",
            count: 1,
        },
        Row {
            name: "beta",
            count: 2,
        },
    ]
}

schema!(
    /// `test sample`'s value.
    SampleSchema = "ctxloom.cli.v1.TestSample"
);
schema!(
    /// `test diagnostics`' value: each diagnostic as its line.
    DiagnosticsSchema = "ctxloom.cli.v1.TestDiagnostics"
);

/// Every diagnostic as its line, in one json array.
fn diagnostics(
    samples: Samples,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    let mut all = ctxloom_cli::diagnostic_samples();
    all.extend(crate::diagnostic_samples());
    all.extend(engine_claude::diagnostic_samples());
    all.extend(engine_opencode::diagnostic_samples());
    all.extend(crate::test_error::diagnostic_samples());
    all.extend(samples());
    let lines: Vec<_> = all
        .iter()
        .map(|d| speaker.line(cli_support::Said::Error(&**d)))
        .collect();
    speaker.document::<DiagnosticsSchema, _>(out, &lines, |out| {
        lines
            .iter()
            .try_for_each(|line| writeln!(out, "{}: {}", line.code, line.message))
    })
}

#[cfg(test)]
#[path = "test_commands.test.rs"]
mod tests;
