//! The seed the acceptance tests plant sessions with (`ctxloom test
//! seed-session`, built with `test-support` only). Go's fixtures write a
//! session's sidecar; the Rust store has no sidecar to write, so the seed
//! mints the session in the cwd's project store through the domain and writes
//! beside it what a fixture writes: the session's lock and authored files.
//! Its transcript is what its hooks would deliver, a capture fact on its
//! stream (owner ruling 87a: no transcript file).
//!
//! A name is kept unique by its stream (its root is the name's), so a name
//! seeded twice is refused by the second mint.

use std::path::Path;
use std::time::{Duration, SystemTime};

use angzarr_embedded::angzarr_ports::{Changes, FeedCursors};
use angzarr_embedded::v1::{CommandBook, Cover, FactOrigin, ReferenceBook, Uuid};
use angzarr_embedded::Driven;
use angzarr_embedded::{
    CommandBookExt, Kernel, Outbox, Payload, Processed, ReferenceBookExt, Sampled, Store, Timestamp,
};
use ctxloom_store_sqlite::SqliteStores;
use file_system::{Open, Perms};
use os::Mode;
use ports::{Clock, CommandIds, Project, ProjectIdentity};
use run_ports::Book;
use session_ports::ProjectStores;
use sessions::{
    BindEngineSession, MintSession, Origin, SessionAggregate, SessionCommand, SetKept,
    SESSION_DOMAIN,
};
use system::System;

use crate::store_tests::Harness;
use crate::SeedArgs;
use crate::TestError;

/// A session to plant.
#[derive(Clone, Debug, Default)]
pub struct Seed {
    pub harp: String,
    /// Another project than the cwd's.
    pub project: Option<String>,
    /// Seconds ago it was minted.
    pub started_ago: u64,
    /// Seconds ago its last run ended; none: it never ended.
    pub ended_ago: Option<u64>,
    /// Seconds ago its files were last written, recording no end.
    pub idle_ago: Option<u64>,
    /// Make its lock file, nothing holding it.
    pub lock_free: bool,
    /// Record the first prompt Go's fixture's transcript holds, as its hooks
    /// would (a capture fact).
    pub transcript: bool,
    /// Enqueue its first run (held by a frontend), whatever else it holds.
    pub run: bool,
    /// The engine it was minted on; none: claude-code.
    pub engine: Option<String>,
    pub keep: bool,
    pub oneshot: bool,
    /// The engine's session and transcript it is bound to.
    pub native: Option<(String, String)>,
    /// Authored files in the session directory.
    pub other_files: Vec<String>,
    /// Its first incarnation ended, as a run's end tells it, so the session
    /// can be resumed (`run --session`).
    pub resumable: bool,
    /// What its run was planned to draw on (step 10c U13's harness: a
    /// session on a profile), recorded as its loadout once it is minted.
    pub loadout: Option<runs::Loadout>,
}

impl From<SeedArgs> for Seed {
    fn from(args: SeedArgs) -> Seed {
        let native = match (args.native_id, args.native_transcript) {
            (None, None) => None,
            (id, transcript) => Some((id.unwrap_or_default(), transcript.unwrap_or_default())),
        };
        Seed {
            harp: args.harp,
            project: args.project,
            started_ago: args.started_ago,
            ended_ago: args.ended_ago,
            idle_ago: args.idle_ago,
            lock_free: args.lock == "free",
            transcript: args.transcript,
            run: args.run,
            engine: args.engine,
            keep: args.keep,
            oneshot: args.oneshot,
            native,
            other_files: args.other_file,
            resumable: args.resumable,
            // A profile's loadout is the daemon's assembly of it, made by
            // the command.
            loadout: None,
        }
    }
}

impl Harness<'_> {
    /// The project registry the seed resolves its project through.
    fn identity(&self) -> project_registry::ProjectRegistry<harp_names::HarpNames> {
        ctxloom_compose::registry(self.fs(), self.environment(), harp_names::HarpNames)
    }

    /// The seed's own handle on the store.
    pub(crate) fn stores(&self) -> ctxloom_store_sqlite::SqliteStores {
        ctxloom_store_sqlite::SqliteStores::new(self.fs(), self.home().to_path_buf())
    }

    /// The project `project` (the cwd's for none) and its harp (its id, ruling K4), recorded
    /// first as a run records it: by the command that registers it, sent through the edge of a
    /// core over the store (the daemon's own composition), the core then let go, closed, so
    /// the file holds the commands with no log beside it.
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon crate's test-support seed plants before any daemon serves: it opens the store as the daemon's composition does"
    )]
    pub(crate) async fn named(
        &self,
        project: Option<&str>,
    ) -> Result<(Project, String), TestError> {
        let project = self.identity().for_write(project).map_err(seed_error_of)?;
        let stores = ctxloom_store_sqlite::Stores::new(self.fs(), self.home());
        let store = stores.open_for(&project.id).await.map_err(seed_error)?;
        let core = crate::InProcessCore::start(store).await;
        let mut dispatch = crate::EdgeDispatch { edge: core.edge() };
        let registered = sessions_application::register_rootless(&mut dispatch, &project)
            .await
            .map_err(|e| seed_error(coded_diagnostic::Diagnostic::code(&e)));
        drop(dispatch);
        let closed = core.close().await.map_err(seed_error);
        registered?;
        closed?;
        let harp = project.id.clone();
        Ok((project, harp))
    }
}

/// The origin a seeded session is minted with.
/// The mint of a seeded session: a primary claude-code session of
/// `project_id`, started at `started`.
fn seed_mint(
    seed: &Seed,
    project_id: &str,
    (cwd, output_dir): (&std::path::Path, &std::path::Path),
    started: Timestamp,
) -> MintSession {
    MintSession {
        harp: seed.harp.clone(),
        project_id: project_id.to_string(),
        project_dir: cwd.display().to_string(),
        output_dir: output_dir.display().to_string(),
        engine: seed
            .engine
            .clone()
            .unwrap_or_else(|| "claude-code".to_string()),
        origin: origin_of(seed),
        started_at: Some(started),
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    }
}

fn origin_of(seed: &Seed) -> Origin {
    if seed.oneshot {
        Origin::Internal
    } else {
        Origin::Session
    }
}

fn seed_error(detail: impl ToString) -> TestError {
    TestError::Seed {
        detail: detail.to_string(),
    }
}

/// `book` written through `registry` as of `sampled`: a command is handled, a fact recorded.
#[expect(
    clippy::disallowed_methods,
    reason = "the daemon crate's test-support seed plants before any daemon serves: it writes the store as the daemon's composition does"
)]
pub(crate) async fn write_book<S: Store + Outbox + Processed + Changes + FeedCursors>(
    store: &S,
    registry: &angzarr_embedded::Registry,
    book: Book,
    sampled: &Sampled,
) -> Result<(), TestError> {
    // Driven: a kernel alone feeds no policy, so the run's end would owe the session's
    // incarnation nothing; each write is followed by the bus's drive, as the daemon's own are.
    let kernel = Driven::new(Kernel::new(registry));
    match book {
        Book::Command(book) => match kernel
            .handle_any(store, book, sampled)
            .await
            .map_err(|failure| seed_error(format!("{failure:?}")))?
        {
            angzarr_embedded::Answer::Accepted(_) => Ok(()),
            angzarr_embedded::Answer::Refused(refusal) => {
                Err(seed_error(format!("refused: {refusal:?}")))
            }
        },
        Book::Fact(book) => kernel
            .record_any(store, book, sampled)
            .await
            .map(drop)
            .map_err(|failure| seed_error(format!("{failure:?}"))),
    }
}

/// `books` written to the run stream through the seed's registry, as of `at`.
pub(crate) async fn write_run_books<S: Store + Outbox + Processed + Changes + FeedCursors>(
    store: &S,
    books: Vec<Book>,
    at: Timestamp,
) -> Result<(), TestError> {
    let registry = run_registry()?;
    let sampled = Sampled {
        now: at,
        command_id: System.command_id(),
    };
    for book in books {
        write_book(store, &registry, book, &sampled).await?;
    }
    Ok(())
}

/// The registry the seed's run stream is written through: the run, the
/// session its end is told to, and the views and policies a loadout opens.
fn run_registry() -> Result<angzarr_embedded::Registry, TestError> {
    let mut registry = angzarr_embedded::Registry::new();
    runs::register_run(&mut registry, runs::RunAggregate::default).map_err(seed_error)?;
    sessions::register_session(&mut registry, SessionAggregate::default).map_err(seed_error)?;
    tree_viewers::register_tree_viewers(&mut registry, tree_viewers::TreeViewersAggregate::default)
        .map_err(seed_error)?;
    ctxloom_policies::register(&mut registry);
    owed_lease(&mut registry)?;
    Ok(registry)
}

/// `registry` given what the daemon's core gives its own ([`crate::core_link::ALARM_CONSUMERS`]):
/// the owed incarnation's lease, with the scheduler its alarms are armed on. The seed commits what
/// the daemon would have, so the lease is armed when an incarnation is owed and cancelled when
/// the run's lease is taken, as it is in a store the daemon wrote. Left out, the seed's
/// incarnation is owed to a policy that reads it only when the daemon first touches its stream,
/// which arms an alarm on the mint's instant, with the cancel on the run's stream not read yet.
fn owed_lease(registry: &mut angzarr_embedded::Registry) -> Result<(), TestError> {
    scheduler::register_scheduler(registry, scheduler::SchedulerAggregate::default)
        .map_err(seed_error)?;
    ctxloom_policies::register_owed_lease(registry);
    Ok(())
}

impl Harness<'_> {
    /// The events of the cwd's project's session `harp`, as `ctxloom test
    /// session-events` prints them (slice 3: a write applied once): each
    /// one's type name, and a message's id and text.
    pub fn session_events(
        &self,
        harp: &str,
        run: Option<u32>,
    ) -> Result<serde_json::Value, TestError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(seed_error)?;
        runtime.block_on(self.events_of(harp, run))
    }

    /// The type names of the events on the scheduler stream of `harp`'s session (the alarms armed
    /// for it, cancelled and fired), in order: what a seeded session leaves for the daemon's
    /// scheduler to read when it starts.
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon crate's test-support seed reads the store it planted, as the daemon's composition does"
    )]
    #[cfg(test)]
    pub fn scheduler_events(&self, harp: &str) -> Result<Vec<String>, TestError> {
        use angzarr_embedded::v1::event_page;
        use angzarr_embedded::{EventStore, StreamRef};
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(seed_error)?;
        runtime.block_on(async {
            let (project, project_harp) = self.named(None).await?;
            let mut stores = self.stores();
            let store = stores.open(&project).await.map_err(seed_error)?;
            let name = sessions::SessionName::new(&project_harp, harp).map_err(seed_error)?;
            let target = scheduler::Stream {
                domain: SESSION_DOMAIN.to_string(),
                root: name.root().value.to_vec(),
                edition: None,
            };
            let cover = Cover {
                aggregate: scheduler::SCHEDULER_DOMAIN.to_string(),
                root: Some(scheduler::stream_for(&target)),
                edition: None,
            };
            let stream = StreamRef::try_from(&cover).map_err(seed_error)?;
            let slice = store.read(stream, 0, None).await.map_err(seed_error)?;
            Ok(slice
                .pages
                .into_iter()
                .filter_map(|page| match page.body {
                    Some(event_page::Body::Event(event)) => Some(
                        event
                            .type_url
                            .rsplit('.')
                            .next()
                            .unwrap_or_default()
                            .to_string(),
                    ),
                    _ => None,
                })
                .collect())
        })
    }

    /// The events of `harp`'s session stream, or of its run of incarnation
    /// `run` when one is named (U5: the frontend's reports, as recorded).
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon crate's test-support seed plants before any daemon serves: it writes the store as the daemon's composition does"
    )]
    async fn events_of(
        &self,
        harp: &str,
        run: Option<u32>,
    ) -> Result<serde_json::Value, TestError> {
        use angzarr_embedded::v1::event_page;
        use angzarr_embedded::{EventStore, StreamRef};
        let (project, project_harp) = self.named(None).await?;
        let mut stores = self.stores();
        let read = async {
            let store = stores.open(&project).await.map_err(seed_error)?;
            let name = sessions::SessionName::new(&project_harp, harp).map_err(seed_error)?;
            let cover = match run {
                None => Cover {
                    aggregate: SESSION_DOMAIN.to_string(),
                    root: Some(name.root()),
                    edition: None,
                },
                Some(incarnation) => Cover {
                    aggregate: runs::RUN_DOMAIN.to_string(),
                    root: Some(runs::run_root(&name.uid(), incarnation)),
                    edition: None,
                },
            };
            let stream = StreamRef::try_from(&cover).map_err(seed_error)?;
            let slice = store.read(stream, 0, None).await.map_err(seed_error)?;
            let mut events = Vec::new();
            for page in slice.pages {
                let Some(event_page::Body::Event(event)) = page.body else {
                    continue;
                };
                let kind = event.type_url.rsplit('.').next().unwrap_or_default();
                let mut row = serde_json::json!({"type": kind});
                if let Ok(sessions::SessionEvent::MessageSent(sent)) =
                    <sessions::SessionEvent as Payload>::from_any(&event)
                {
                    row["message_id"] = sent.message_id.into();
                    row["text"] = sent.text.into();
                    if let Some(sender) = sent.sender {
                        row["sender"] = sender.session.into();
                    }
                }
                // Why a session was closed (`idle` for the daemon's own).
                if let Ok(sessions::SessionEvent::SessionClosed(closed)) =
                    <sessions::SessionEvent as Payload>::from_any(&event)
                {
                    row["cause"] = closed.cause.into();
                }
                // What a re-assembly handed the engine, by size and digest
                // (step 10c U13), and what a loadout names.
                if let Ok(sessions::SessionEvent::ContextRedelivered(handed)) =
                    <sessions::SessionEvent as Payload>::from_any(&event)
                {
                    row["bundles"] = handed.bundles.into();
                    row["cause"] = handed.cause.into();
                    row["size"] = handed.size.into();
                    row["sha256"] = handed.sha256.into();
                    row["carried_by"] = handed.carried_by.into();
                }
                if let Ok(runs::RunEvent::LoadoutRecorded(recorded)) =
                    <runs::RunEvent as Payload>::from_any(&event)
                {
                    row["profiles"] = recorded.loadout.profiles.into();
                    row["bundles"] = recorded.loadout.bundles.into();
                }
                // Why an incarnation or a run ended (a daemon dying under a
                // live TUI: the adoption's end path, as recorded).
                if let Ok(sessions::SessionEvent::IncarnationEnded(ended)) =
                    <sessions::SessionEvent as Payload>::from_any(&event)
                {
                    row["cause"] = ended.cause.into();
                }
                if let Ok(runs::RunEvent::RunEnded(ended)) =
                    <runs::RunEvent as Payload>::from_any(&event)
                {
                    row["cause"] = format!("{:?}", ended.cause).into();
                    if let Some(code) = ended.exit_code {
                        row["exit_code"] = code.into();
                    }
                }
                events.push(row);
            }
            Ok::<_, TestError>(serde_json::Value::Array(events))
        }
        .await;
        let closed = stores.close().await.map_err(seed_error);
        let events = read?;
        closed?;
        Ok(events)
    }

    /// The resource name of the cwd's project's session `harp`, the project
    /// named in process as [`Wiring::seed_session`] names it (s4-Q14's hook
    /// scenarios: a hook's `CTXLOOM_SESSION` without a daemon reached).
    pub fn session_resource(&self, harp: &str) -> Result<String, TestError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(seed_error)?;
        runtime.block_on(async {
            let (_, project_harp) = self.named(None).await?;
            let name = sessions::SessionName::new(&project_harp, harp).map_err(seed_error)?;
            Ok(name.to_string())
        })
    }

    /// Plant `seed`; its stable id.
    pub fn seed_session(&self, seed: &Seed) -> Result<String, TestError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(seed_error)?;
        runtime.block_on(self.seed(seed))
    }

    async fn seed(&self, seed: &Seed) -> Result<String, TestError> {
        let (project, project_harp) = self.named(seed.project.as_deref()).await?;
        let mut stores = self.stores();
        let seeded = self
            .seed_in(&mut stores, &project, &project_harp, seed)
            .await;
        // Closed, not dropped (ruling 131): the seed's commits are in the
        // file, with no log beside it, when the command exits.
        let closed = stores.close().await.map_err(seed_error);
        let id = seeded?;
        closed?;
        Ok(id)
    }

    /// Plant `seed` in `project`'s store, opened through `stores`.
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon crate's test-support seed plants before any daemon serves: it writes the store as the daemon's composition does"
    )]
    async fn seed_in(
        &self,
        stores: &mut SqliteStores,
        project: &Project,
        project_harp: &str,
        seed: &Seed,
    ) -> Result<String, TestError> {
        let store = stores.open(project).await.map_err(seed_error)?;
        let name = sessions::SessionName::new(project_harp, &seed.harp).map_err(seed_error)?;
        let cwd = self.fs().cwd().map_err(seed_error)?.to_path_buf();
        let output_dir = self.seed_output_dir(&seed.harp)?;

        let mut system = System;
        let now = system.now();
        let before = |ago: u64| Timestamp {
            seconds: now.seconds - i64::try_from(ago).unwrap_or(0),
            nanos: 0,
        };
        // Its stable id is the UUIDv5 of its name (slice 2 B3).
        let id = *name.id().as_bytes();
        let mut registry = sessions_application::registry();
        runs::register_run(&mut registry, runs::RunAggregate::default).map_err(seed_error)?;
        owed_lease(&mut registry)?;
        let registry = &registry;
        let session_cover = Cover {
            aggregate: SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(id)),
            edition: None,
        };
        let run_book = |at: Timestamp, book: Book| {
            let sampled = Sampled {
                now: at,
                command_id: System.command_id(),
            };
            async move { write_book(store, registry, book, &sampled).await }
        };
        let run = |at: Timestamp, command: SessionCommand| {
            run_book(
                at,
                Book::Command(CommandBook::command(
                    session_cover.clone(),
                    command.to_any(),
                )),
            )
        };
        let started = before(seed.started_ago);
        let mint = seed_mint(seed, &project.id, (&cwd, &output_dir), started);
        // A session still open is minted as of now, and says in its mint when it started: the
        // owed lease its mint arms is due a minute after the mint is recorded, so a mint recorded
        // a day ago would arm an alarm already due, which a daemon already serving fires before
        // the seed's next write cancels it (the run's lease taken, or the seed's own claim). One
        // that ended has no incarnation left to end.
        let open = seed.ended_ago.is_none() && !seed.resumable;
        run(if open { now } else { started }, mint.into()).await?;
        if let Some((native_id, transcript_path)) = &seed.native {
            // A bind is a fact (owner ruling 2026-11-04, S5 review item 8).
            run_book(
                before(seed.started_ago.saturating_sub(1)),
                Book::Fact(sessions::bind_book(
                    session_cover.clone(),
                    &BindEngineSession {
                        native_id: native_id.clone(),
                        transcript_path: transcript_path.clone(),
                        engine_version: None,
                    },
                )),
            )
            .await?;
        }
        // What the engine's hooks observe is the run's (ruling "Capture"): a
        // session that ended, or has a transcript, has its first run to tell it
        // on, enqueued and over (left open, the daemon's start would end it
        // launch-orphaned and make the session's lock), with the first prompt
        // when its fixture has one. A live session with none keeps its
        // incarnation open, for the children it orchestrates.
        if seed.transcript || seed.run || seed.ended_ago.is_some() || seed.loadout.is_some() {
            let session = uuid::Uuid::from_bytes(id).to_string();
            let books = self.first_run_books(seed, &session, (&cwd, project_harp))?;
            write_run_books(store, books, before(seed.started_ago.saturating_sub(1))).await?;
            // Its end told to the session as the daemon tells it (keyed so), at
            // the session's own end: left to the daemon, the session would end
            // at its start.
            if let Some(ago) = seed.ended_ago {
                run_book(before(ago), Book::Fact(incarnation_ended(&session_cover))).await?;
            }
        } else {
            // No run was enqueued to take the incarnation's lease, and none will be: a fixture's
            // incarnation is open as its fixture says, and no runner is owed it. The alarm the
            // mint armed (the daemon's own mint arms it) is withdrawn as a runner's lease would.
            let cancel = scheduler::SchedulerCommand::CancelAlarm(scheduler::CancelAlarm {
                alarm_id: sessions::owed_lease_alarm(&id, 1),
            });
            let target = scheduler::Stream {
                domain: SESSION_DOMAIN.to_string(),
                root: id.to_vec(),
                edition: None,
            };
            let cover = Cover {
                aggregate: scheduler::SCHEDULER_DOMAIN.to_string(),
                root: Some(scheduler::stream_for(&target)),
                edition: None,
            };
            run_book(
                started,
                Book::Command(CommandBook::command(cover, cancel.to_any())),
            )
            .await?;
        }
        if seed.keep {
            run(now, SetKept { kept: true }.into()).await?;
        }
        if seed.resumable {
            run_book(now, Book::Fact(incarnation_ended(&session_cover))).await?;
        }
        self.plant_files(seed, &project.id)?;
        Ok(uuid::Uuid::from_bytes(id).to_string())
    }

    /// The books of the first run of the session `session`, in the order the
    /// run takes them: its enqueue, its loadout (taken by a live run, so
    /// before its end), the first prompt where the fixture has one, then its
    /// end. A session that ended has its run over: left open, the daemon's
    /// start would end it launch-orphaned and make the session's lock. A live
    /// one's is held as a live frontend holds a run, which the start adopts
    /// and leaves open: no daemon is told of its end.
    fn first_run_books(
        &self,
        seed: &Seed,
        session: &str,
        (cwd, project_harp): (&Path, &str),
    ) -> Result<Vec<Book>, TestError> {
        let run_cover = Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(session, 1)),
            edition: None,
        };
        let enqueue = runs::RunCommand::from(first_run(session));
        let mut books = vec![Book::Command(CommandBook::command(
            run_cover.clone(),
            enqueue.to_any(),
        ))];
        if let Some(loadout) = &seed.loadout {
            let loadout = self.seeded_trees(loadout, cwd, project_harp);
            books.push(Book::Fact(runs::loadout_book(session, 1, 0, loadout)));
        }
        if seed.transcript {
            books.push(Book::Fact(first_prompt(&run_cover, session, &seed.harp)?));
        }
        books.push(match seed.ended_ago {
            Some(_) => Book::Fact(exit_book(&run_cover, session)?),
            None => Book::Fact(lease_book(&run_cover, session)?),
        });
        Ok(books)
    }

    /// `loadout` drawing on the trees a seeded session's would: its project's
    /// checkout (named by the harp its library was given, none yet and the
    /// home's alone) and the home's, with no file named, so every change to
    /// a bundle it draws on is owed (what the daemon's own source gives a run
    /// it has read no trees for).
    fn seeded_trees(
        &self,
        loadout: &runs::Loadout,
        cwd: &Path,
        project_harp: &str,
    ) -> runs::Loadout {
        let mut trees = Vec::new();
        if let Ok(Some(checkout)) =
            ctxloom_compose::checkout::checkout_harp(self.fs().as_ref(), &cwd.join(".ctxloom"))
        {
            trees.push(format!(
                "projects/{project_harp}/checkouts/{checkout}/library"
            ));
        }
        trees.push(library_tree::HOME_TREE.to_string());
        runs::Loadout {
            trees,
            ..loadout.clone()
        }
    }

    /// Where a seeded session's output goes: where a run's would
    /// (`<project>/<output.dir>/<harp>`, owner rulings 89, 106).
    fn seed_output_dir(&self, harp: &str) -> Result<std::path::PathBuf, TestError> {
        let library = ctxloom_compose::library_build::build(self).map_err(seed_error)?;
        let written = library
            .run_settings(&client_args::Flags::default())
            .map_or_else(
                || library_application::OUTPUT_DIR_DEFAULT.to_string(),
                |s| s.output_dir,
            );
        Ok(ctxloom_compose::oneshot::output_root(&self.project_dir(), &written).join(harp))
    }

    /// The files a fixture writes beside a session: its lock and authored
    /// files; each backdated to the session's end, as
    /// Go's `backdateSessionDir` does, so a session that ENDED then looks
    /// untouched since.
    fn plant_files(&self, seed: &Seed, project_id: &str) -> Result<(), TestError> {
        let dir = session_ports::session_dir(self.home(), project_id, &seed.harp);
        // A session that ran has its directory, whatever was planted in it.
        self.fs()
            .create_dir_all(&dir, Mode::from_bits(0o755))
            .map_err(seed_error)?;
        let mut written = Vec::new();
        let mut write = |path: &Path, body: &str| -> Result<(), TestError> {
            if let Some(parent) = path.parent() {
                self.fs()
                    .create_dir_all(parent, Mode::from_bits(0o755))
                    .map_err(seed_error)?;
            }
            self.fs()
                .write_atomic(path, body.as_bytes(), Perms::Exact(Mode::from_bits(0o600)))
                .map_err(seed_error)?;
            written.push(path.to_path_buf());
            Ok(())
        };
        for rel in &seed.other_files {
            write(&dir.join(rel), "authored\n")?;
        }
        if seed.lock_free {
            let lock = session_ports::lock_path(self.home(), project_id, &seed.harp);
            if let Some(parent) = lock.parent() {
                self.fs()
                    .create_dir_all(parent, Mode::from_bits(0o755))
                    .map_err(seed_error)?;
            }
            self.fs()
                .open(&lock, Open::Create(Mode::from_bits(0o600)))
                .map_err(seed_error)?;
            written.push(lock);
        }
        if let Some(ago) = seed.ended_ago.or(seed.idle_ago) {
            let at = SystemTime::now() - Duration::from_secs(ago);
            for path in written {
                self.fs()
                    .open(&path, Open::Append(Mode::from_bits(0o600)))
                    .and_then(|file| file.set_modified(at))
                    .map_err(seed_error)?;
            }
        }
        Ok(())
    }
}

/// The end of the session's first incarnation, as its run's end tells it
/// (keyed as the run's teller keys it).
fn incarnation_ended(cover: &Cover) -> ReferenceBook {
    use angzarr_embedded::markup::DomainMessage;
    let session = cover
        .root
        .as_ref()
        .and_then(|root| uuid::Uuid::from_slice(&root.value).ok())
        .map(|id| id.to_string())
        .unwrap_or_default();
    let fact = sessions::RecordIncarnationEnded {
        incarnation: 1,
        cause: "runner-exit".to_string(),
        unfinished: Vec::new(),

        unfinished_messages: Vec::new(),
        failure: None,
    };
    ReferenceBook::fact(
        cover.clone(),
        angzarr_embedded::Any::from_msg(&fact.to_wire()).expect("a fact encodes"),
        FactOrigin {
            external_id: format!("incarnation-ended:{session}:1"),
            description: String::new(),
        },
    )
}

/// A frontend's lease on the run, a day long.
fn lease_book(cover: &Cover, session: &str) -> Result<ReferenceBook, TestError> {
    use angzarr_embedded::markup::DomainMessage;
    let taken = runs::RecordLeaseTaken {
        holder: "frontend:seed".to_string(),
        ttl_seconds: 86_400,
    };
    Ok(ReferenceBook::fact(
        cover.clone(),
        angzarr_embedded::Any::from_msg(&taken.to_wire()).map_err(seed_error)?,
        FactOrigin {
            external_id: format!("lease:{session}:1:frontend:seed"),
            description: String::new(),
        },
    ))
}

/// The run's exit, as its runner would report it.
pub(crate) fn exit_book(cover: &Cover, session: &str) -> Result<ReferenceBook, TestError> {
    use angzarr_embedded::markup::DomainMessage;
    let exited = runs::RecordRunExited {
        detail: String::new(),
        code: 0,
        signal: 0,
        diagnosis: Default::default(),
    };
    Ok(ReferenceBook::fact(
        cover.clone(),
        angzarr_embedded::Any::from_msg(&exited.to_wire()).map_err(seed_error)?,
        FactOrigin {
            external_id: format!("exit:{session}:1"),
            description: String::new(),
        },
    ))
}

/// The session's first run, enqueued as an interactive one the engine drives
/// (no grant, no spec: what a transcript needs of a run is that there is one).
fn first_run(session: &str) -> runs::EnqueueRun {
    runs::EnqueueRun {
        session: session.to_string(),
        incarnation: 1,
        mode: runs::RunMode::Interactive,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string()],
        credential: runs::CredentialEvidence {
            file_only: false,
            builtin_variables: Vec::new(),
            accepted_variables: Vec::new(),
            accepted_set: false,
        },
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: None,
        session_runtime: String::new(),
        face: None,
        owner: None,
        harp: String::new(),
        // The session was minted just before, with its first incarnation open.
        open_incarnation: Some(1),
        location: None,
    }
}

/// The fact its hooks would deliver for the session's first prompt, Go's
/// fixture's: keyed as a hook keys it.
fn first_prompt(cover: &Cover, session: &str, harp: &str) -> Result<ReferenceBook, TestError> {
    use angzarr_embedded::markup::DomainMessage;
    let prompt = runs::RecordPromptSubmitted {
        prompt_id: "seed".to_string(),
        prompt: format!("Seeded prompt for {harp}."),
        ..Default::default()
    };
    Ok(ReferenceBook::fact(
        cover.clone(),
        angzarr_embedded::Any::from_msg(&prompt.to_wire()).map_err(seed_error)?,
        FactOrigin {
            external_id: format!("hook:prompt:{session}:seed"),
            description: String::new(),
        },
    ))
}

/// A report from a port, as a seed error.
fn seed_error_of(report: coded_diagnostic::Report) -> TestError {
    seed_error(coded_diagnostic::Diagnostic::code(&report))
}

#[cfg(test)]
#[path = "seed.test.rs"]
mod tests;
