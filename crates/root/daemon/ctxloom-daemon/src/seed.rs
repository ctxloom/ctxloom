//! The seed the acceptance tests plant sessions with (`ctxloom test
//! seed-session`, built with `test-support` only). Go's fixtures write a
//! session's sidecar; the Rust store has no sidecar to write, so the seed
//! mints the session in the cwd's project store through the domain and writes
//! beside it what a fixture writes: the session's lock and authored files.
//! Its transcript is what its hooks would deliver, a capture fact on its
//! stream (owner ruling 87a: no transcript file).
//!
//! It mints WITHOUT the session-name claim: the claim is the owner's design
//! (D5 Q1) and its tests await review. When it lands, the real mint (S6)
//! takes the claim first and this seed goes through it.

use std::path::Path;
use std::time::{Duration, SystemTime};

use angzarr_embedded::v1::{command_page, Command, CommandBook, CommandPage, Cover, Uuid};
use angzarr_embedded::{Kernel, Payload, Processed, ReadStore, Sampled, Store, Timestamp};
use ctxloom_store_sqlite::SqliteStores;
use file_system::{Open, Perms};
use os::Mode;
use ports::{Clock, CommandIds, Project, ProjectIdentity};
use session_ports::ProjectStores;
use sessions::{
    BindEngineSession, ClaimName, MintSession, NameClaimAggregate, NameClaimCommand, Origin,
    RecordEnd, SessionAggregate, SessionCommand, SetKept, NAMES_DOMAIN, SESSION_DOMAIN,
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
    /// Make its lock file, nothing holding it.
    pub lock_free: bool,
    /// Record the first prompt Go's fixture's transcript holds, as its hooks
    /// would (a capture fact).
    pub transcript: bool,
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
            lock_free: args.lock == "free",
            transcript: args.transcript,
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

    /// The project `project` (the cwd's for none) and its harp, named first
    /// as a run names it (slice 2 M1): by the commands that name it, sent
    /// through the edge of a core over the store (the daemon's own
    /// composition, as the daemon names a project), the core then let go,
    /// closed, so the file holds the commands with no log beside it.
    pub(crate) async fn named(
        &self,
        project: Option<&str>,
    ) -> Result<(Project, String), TestError> {
        self.named_by(project, None).await
    }

    /// The cwd's project named `harp`, a name other than its id: a project
    /// split from its id, as one registered before a project was named by its
    /// own id is, for the tests of the move that joins them.
    #[cfg(test)]
    pub(crate) async fn named_apart(&self, harp: &str) -> Result<(Project, String), TestError> {
        self.named_by(None, Some(harp)).await
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon crate's test-support seed plants before any daemon serves: it opens the store as the daemon's composition does"
    )]
    async fn named_by(
        &self,
        project: Option<&str>,
        apart: Option<&str>,
    ) -> Result<(Project, String), TestError> {
        let project = self.identity().for_write(project).map_err(seed_error_of)?;
        let stores = ctxloom_store_sqlite::Stores::new(self.fs(), self.home().to_path_buf());
        let store = stores.open_for(&project.id).await.map_err(seed_error)?;
        let core = crate::InProcessCore::start(store).await;
        let mut dispatch = crate::EdgeDispatch { edge: core.edge() };
        let named = match apart {
            Some(harp) => {
                sessions_application::name_with(&mut dispatch, &project, &[harp.to_string()]).await
            }
            None => {
                sessions_application::name_through(
                    &mut dispatch,
                    &project,
                    &crate::fresh_project_harps(),
                )
                .await
            }
        }
        .map_err(|e| seed_error(coded_diagnostic::Diagnostic::code(&e)));
        drop(dispatch);
        let closed = core.close().await.map_err(seed_error);
        let named = named?;
        closed?;
        Ok((project, named.harp))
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
        engine: "claude-code".to_string(),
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

/// The loadout `loadout` planted on the first run of the session `session` in
/// `store`: the run and the views its loadout opens, with the policies that
/// open them, as the daemon would write them.
#[expect(
    clippy::disallowed_methods,
    reason = "the daemon crate's test-support seed plants before any daemon serves: it writes the store as the daemon's composition does"
)]
async fn plant_loadout<S: Store>(
    store: &S,
    (session, loadout): (&str, &runs::Loadout),
    now: Timestamp,
) -> Result<(), TestError> {
    let mut registry = angzarr_embedded::Registry::new();
    registry
        .aggregate::<runs::RunAggregate>(runs::RunAggregate::default)
        .and_then(|registry| {
            registry.aggregate::<tree_viewers::TreeViewersAggregate>(
                tree_viewers::TreeViewersAggregate::default,
            )
        })
        .map_err(seed_error)?;
    ctxloom_policies::register(&mut registry);
    for book in loadout_books(session, loadout) {
        let sampled = Sampled {
            now,
            command_id: System.command_id(),
        };
        Kernel::new(&registry)
            .handle::<runs::RunAggregate, _>(store, book, &sampled)
            .await
            .map(drop)
            .map_err(|failure| seed_error(format!("{failure:?}")))?;
    }
    Ok(())
}

/// The books that record `loadout` on the first run of the session `session`:
/// the run's enqueue, which only a live run takes a loadout after, and the
/// loadout (step 10c U13).
fn loadout_books(session: &str, loadout: &runs::Loadout) -> [CommandBook; 2] {
    use angzarr_embedded::CommandBookExt as _;
    let enqueue = runs::EnqueueRun {
        face: None,
        session: session.to_string(),
        incarnation: 1,
        mode: runs::RunMode::Structured,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: vec!["claude-code".to_string()],
        credential: runs::CredentialEvidence::default(),
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: None,
        spec: None,
        session_runtime: String::new(),
        owner: None,
        harp: String::new(),
    };
    let cover = Cover {
        domain: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(session, 1)),
        edition: None,
    };
    [
        CommandBook::command_of(cover, &runs::RunCommand::from(enqueue)),
        runs::loadout_book(session, 1, 0, loadout.clone()),
    ]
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
                    domain: SESSION_DOMAIN.to_string(),
                    root: Some(name.root()),
                    edition: None,
                },
                Some(incarnation) => Cover {
                    domain: runs::RUN_DOMAIN.to_string(),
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
        let registry = &sessions_application::registry();
        let session_cover = Cover {
            domain: SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(id)),
            edition: None,
        };
        let run_book = |at: Timestamp, book: CommandBook| {
            let sampled = Sampled {
                now: at,
                command_id: System.command_id(),
            };
            async move {
                Kernel::new(registry)
                    .handle::<SessionAggregate, _>(store, book, &sampled)
                    .await
                    .map(drop)
                    .map_err(|failure| seed_error(format!("{failure:?}")))
            }
        };
        let run = |at: Timestamp, command: SessionCommand| {
            let book = CommandBook {
                cover: Some(session_cover.clone()),
                page: Some(CommandPage {
                    body: Some(command_page::Body::Command(Command {
                        payload: Some(command.to_any()),
                        handling: None,
                    })),
                    ..CommandPage::default()
                }),
            };
            run_book(at, book)
        };
        let started = before(seed.started_ago);
        // The name first, as the real mint takes it (plan 3.1).
        claim_name(store, &project.id, seed, &name, started).await?;
        let mint = seed_mint(seed, &project.id, (&cwd, &output_dir), started);
        run(started, mint.into()).await?;
        if let Some((native_id, transcript_path)) = &seed.native {
            // A bind is a fact (owner ruling 2026-11-04, S5 review item 8).
            run_book(
                before(seed.started_ago.saturating_sub(1)),
                sessions::bind_book(
                    session_cover.clone(),
                    &BindEngineSession {
                        native_id: native_id.clone(),
                        transcript_path: transcript_path.clone(),
                        engine_version: None,
                    },
                ),
            )
            .await?;
        }
        // What the engine's hooks observe is the run's (ruling "Capture"): a
        // session that ended, or has a transcript, has its first run to tell it
        // on, enqueued and over (left open, the daemon's start would end it
        // launch-orphaned and make the session's lock), with the first prompt
        // when its fixture has one. A live session with none keeps its
        // incarnation open, for the children it orchestrates.
        if seed.transcript || seed.ended_ago.is_some() {
            let at = before(seed.started_ago.saturating_sub(1));
            let session = uuid::Uuid::from_bytes(id).to_string();
            let mut runs = angzarr_embedded::Registry::new();
            runs.aggregate::<runs::RunAggregate>(runs::RunAggregate::default)
                .map_err(seed_error)?;
            let sampled = Sampled {
                now: at,
                command_id: System.command_id(),
            };
            let run_cover = Cover {
                domain: runs::RUN_DOMAIN.to_string(),
                root: Some(runs::run_root(&session, 1)),
                edition: None,
            };
            let enqueue = runs::RunCommand::from(first_run(&session));
            let enqueue = CommandBook {
                cover: Some(run_cover.clone()),
                page: Some(CommandPage {
                    body: Some(command_page::Body::Command(Command {
                        payload: Some(enqueue.to_any()),
                        handling: None,
                    })),
                    ..CommandPage::default()
                }),
            };
            let mut books = vec![enqueue];
            if seed.transcript {
                books.push(first_prompt(&run_cover, &session, &seed.harp)?);
            }
            // A session that ended has its run over: left open, the daemon's
            // start would end it launch-orphaned and make the session's lock. A
            // live one's is held as a live frontend holds a run, which the
            // start adopts and leaves open: no daemon is told of its end.
            books.push(match seed.ended_ago {
                Some(_) => exit_book(&run_cover, &session)?,
                None => lease_book(&run_cover, &session)?,
            });
            for book in books {
                Kernel::new(&runs)
                    .handle::<runs::RunAggregate, _>(store, book, &sampled)
                    .await
                    .map(drop)
                    .map_err(|failure| seed_error(format!("{failure:?}")))?;
            }
            // Its end told to the session as the daemon tells it (keyed so), at
            // the session's own end: left to the daemon, the session would end
            // at its start.
            if let Some(ago) = seed.ended_ago {
                run_book(before(ago), incarnation_ended(&session_cover)).await?;
            }
        }
        if seed.keep {
            run(now, SetKept { kept: true }.into()).await?;
        }
        if let Some(ago) = seed.ended_ago {
            run(now, RecordEnd { at: before(ago) }.into()).await?;
        }
        if seed.resumable {
            run_book(now, incarnation_ended(&session_cover)).await?;
        }
        if let Some(loadout) = &seed.loadout {
            let loadout = self.seeded_trees(loadout, &cwd, project_harp);
            plant_loadout(
                store,
                (&uuid::Uuid::from_bytes(id).to_string(), &loadout),
                now,
            )
            .await?;
        }
        self.plant_files(seed, &project.id)?;
        Ok(uuid::Uuid::from_bytes(id).to_string())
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
        if let Some(ago) = seed.ended_ago {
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
fn incarnation_ended(cover: &Cover) -> CommandBook {
    use angzarr_embedded::markup::DomainMessage;
    use angzarr_embedded::v1::{Fact, FactOrigin};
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
    };
    CommandBook {
        cover: Some(cover.clone()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(
                    angzarr_embedded::Any::from_msg(&fact.to_wire()).expect("a fact encodes"),
                ),
                origin: Some(FactOrigin {
                    external_id: format!("incarnation-ended:{session}:1"),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

/// A frontend's lease on the run, a day long.
fn lease_book(cover: &Cover, session: &str) -> Result<CommandBook, TestError> {
    use angzarr_embedded::markup::DomainMessage;
    use angzarr_embedded::v1::{Fact, FactOrigin};
    let taken = runs::RecordLeaseTaken {
        holder: "frontend:seed".to_string(),
        ttl_seconds: 86_400,
    };
    Ok(CommandBook {
        cover: Some(cover.clone()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(
                    angzarr_embedded::Any::from_msg(&taken.to_wire()).map_err(seed_error)?,
                ),
                origin: Some(FactOrigin {
                    external_id: format!("lease:{session}:1:frontend:seed"),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    })
}

/// The run's exit, as its runner would report it.
fn exit_book(cover: &Cover, session: &str) -> Result<CommandBook, TestError> {
    use angzarr_embedded::markup::DomainMessage;
    use angzarr_embedded::v1::{Fact, FactOrigin};
    let exited = runs::RecordRunExited {
        code: 0,
        signal: 0,
        diagnosis: Default::default(),
    };
    Ok(CommandBook {
        cover: Some(cover.clone()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(
                    angzarr_embedded::Any::from_msg(&exited.to_wire()).map_err(seed_error)?,
                ),
                origin: Some(FactOrigin {
                    external_id: format!("exit:{session}:1"),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    })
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
    }
}

/// The fact its hooks would deliver for the session's first prompt, Go's
/// fixture's: keyed as a hook keys it.
fn first_prompt(cover: &Cover, session: &str, harp: &str) -> Result<CommandBook, TestError> {
    use angzarr_embedded::markup::DomainMessage;
    use angzarr_embedded::v1::{Fact, FactOrigin};
    let prompt = runs::RecordPromptSubmitted {
        prompt_id: "seed".to_string(),
        prompt: format!("Seeded prompt for {harp}."),
        ..Default::default()
    };
    Ok(CommandBook {
        cover: Some(cover.clone()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(
                    angzarr_embedded::Any::from_msg(&prompt.to_wire()).map_err(seed_error)?,
                ),
                origin: Some(FactOrigin {
                    external_id: format!("hook:prompt:{session}:seed"),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    })
}

/// A report from a port, as a seed error.
fn seed_error_of(report: coded_diagnostic::Report) -> TestError {
    seed_error(coded_diagnostic::Diagnostic::code(&report))
}

/// Claim the session's name, first, as the real mint does.
#[expect(
    clippy::disallowed_methods,
    reason = "the daemon crate's test-support seed plants before any daemon serves: it writes the store as the daemon's composition does"
)]
async fn claim_name<S: Store + ReadStore + Processed + Send + Sync>(
    store: &S,
    project_id: &str,
    seed: &Seed,
    name: &sessions::SessionName,
    started: Timestamp,
) -> Result<(), TestError> {
    let claim = NameClaimCommand::from(ClaimName {
        project_id: project_id.to_string(),
        harp: seed.harp.clone(),
        session: name.uid(),
    });
    let claims = sessions_application::registry();
    Kernel::new(&claims)
        .handle::<NameClaimAggregate, _>(
            store,
            CommandBook {
                cover: Some(Cover {
                    domain: NAMES_DOMAIN.to_string(),
                    root: Some(name.root()),
                    edition: None,
                }),
                page: Some(CommandPage {
                    body: Some(command_page::Body::Command(Command {
                        payload: Some(claim.to_any()),
                        handling: None,
                    })),
                    ..CommandPage::default()
                }),
            },
            &Sampled {
                now: started,
                command_id: System.command_id(),
            },
        )
        .await
        .map(drop)
        .map_err(|failure| seed_error(format!("{failure:?}")))
}

#[cfg(test)]
#[path = "seed.test.rs"]
mod tests;
