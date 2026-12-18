//! The session index on the projector port, caught up: each command runs
//! through angzarr-embedded's kernel over angzarr-ports' in-memory store,
//! and an index kept across commands catches up after each of them; a fresh
//! index catches up from the store, as every read of another process does.

use angzarr_embedded::angzarr_ports::memory::MemoryStore;
use angzarr_embedded::v1::{CommandBook, Cover, FactOrigin, ReferenceBook, Uuid};
use angzarr_embedded::{
    Any, CatchUp, CommandBookExt, EventStore, Kernel, OnRetryable, Payload, Purge,
    ReferenceBookExt, Registry, Sampled, StreamRef, Timestamp,
};
use sessions::{
    BindEngineSession, MintSession, Origin, Rotation, SessionAggregate, SessionCommand, SetKept,
    SESSION_DOMAIN,
};

use super::{OwedChange, SessionIndex, SessionIndexes, SessionRecord};
use runs::{RunAggregate, RunCommand, RUN_DOMAIN};

type Index = CatchUp<SessionIndexes>;

/// What a test sends: a command or a fact, each as the kernel takes it.
enum Sent {
    Command(CommandBook),
    Fact(ReferenceBook),
}

impl From<CommandBook> for Sent {
    fn from(book: CommandBook) -> Sent {
        Sent::Command(book)
    }
}

impl From<ReferenceBook> for Sent {
    fn from(book: ReferenceBook) -> Sent {
        Sent::Fact(book)
    }
}

/// The session and run aggregates as the kernel runs them: their generated adapters.
type SessionAdapter = sessions::adapters::Session<SessionAggregate>;
type RunAdapter = runs::adapters::Run<RunAggregate>;

use angzarr_embedded::testing::block_on_ready as ready;

const FIRST: u8 = 1;
const SECOND: u8 = 2;

/// One project's store, and the clock its commands are sampled at.
struct Project {
    store: MemoryStore,
    registry: Registry,
    seconds: i64,
    /// The sessions whose first run was enqueued.
    enqueued: Vec<u8>,
}

impl Project {
    fn new() -> Project {
        let mut registry = Registry::new();
        sessions::register_session(&mut registry, SessionAggregate::default).unwrap();
        runs::register_run(&mut registry, RunAggregate::default).unwrap();
        Project {
            store: MemoryStore::new(),
            registry,
            seconds: 100,
            enqueued: Vec::new(),
        }
    }

    /// Run `command` on the session stream `id`, then catch `index` up.
    fn run(&mut self, index: &mut Index, id: u8, command: impl Into<SessionCommand>) {
        self.run_book(index, book(id, command.into().to_any()));
    }

    /// Record a bind, a fact since the owner ruling of 2026-11-04 (S5 review
    /// item 8), as the hook delivers it.
    fn bound(&mut self, index: &mut Index, id: u8, bind: sessions::BindEngineSession) {
        self.run_book(index, sessions::bind_book(cover(id), &bind));
    }

    fn run_book(&mut self, index: &mut Index, book: impl Into<Sent>) {
        let book = book.into();
        let cover = match &book {
            Sent::Command(book) => book.cover.as_ref(),
            Sent::Fact(book) => book.cover.as_ref(),
        };
        let on_run = cover.is_some_and(|cover| cover.aggregate == runs::RUN_DOMAIN);
        if on_run {
            let id = session_of_run(cover.and_then(|c| c.root.as_ref()));
            if !self.enqueued.contains(&id) {
                self.enqueued.push(id);
                self.run_on_run(index, enqueue_book(id));
            }
            return self.run_on_run(index, book);
        }
        self.send::<SessionAdapter>(index, book);
    }

    /// `book` through the kernel on the aggregate `A`, then `index` caught up.
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn send<A: angzarr_embedded::Aggregate + angzarr_embedded::markup::Routed + 'static>(
        &mut self,
        index: &mut Index,
        book: impl Into<Sent>,
    ) {
        self.seconds += 1;
        let sampled = Sampled {
            now: Timestamp {
                seconds: self.seconds,
                nanos: 0,
            },
            command_id: Uuid::from_bytes([self.seconds as u8; 16]),
        };
        let kernel = Kernel::new(&self.registry).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        match book.into() {
            Sent::Command(book) => {
                ready(kernel.handle::<A, _>(&self.store, book, &sampled))
                    .map(|_| ())
                    .unwrap_or_else(|failure| panic!("{failure:?}"));
            }
            Sent::Fact(book) => {
                ready(kernel.record::<A, _>(&self.store, book, &sampled))
                    .map(|_| ())
                    .unwrap_or_else(|failure| panic!("{failure:?}"));
            }
        }
        self.catch_up(index);
    }

    /// Record `loadout` at `epoch` on the first run of session `id`, which is
    /// enqueued first when it was not, then catch `index` up.
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    fn loaded(&mut self, index: &mut Index, id: u8, epoch: u32, loadout: runs::Loadout) {
        let session = Uuid::from_bytes([id; 16]).to_string();
        if !self.enqueued.contains(&id) {
            self.enqueued.push(id);
            let enqueue = runs::EnqueueRun {
                session: session.clone(),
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
                face: None,
                owner: None,
                harp: String::new(),
                open_incarnation: None,
                location: None,
            };
            let cover = Cover {
                aggregate: RUN_DOMAIN.to_string(),
                root: Some(runs::run_root(&session, 1)),
                edition: None,
            };
            self.run_on_run(
                index,
                CommandBook::command_of(cover, &RunCommand::from(enqueue)),
            );
        }
        self.run_on_run(index, runs::loadout_book(&session, 1, epoch, loadout));
    }

    fn run_on_run(&mut self, index: &mut Index, book: impl Into<Sent>) {
        self.send::<RunAdapter>(index, book);
    }

    /// Purge session stream `id`: what a store's purge does.
    fn purge(&self, id: u8) -> u64 {
        let cover = cover(id);
        let stream = StreamRef::try_from(&cover).unwrap();
        let head = ready(EventStore::head(&self.store, stream)).unwrap();
        ready(Purge::purge(&self.store, stream, head.next_sequence)).unwrap()
    }

    fn catch_up(&self, index: &mut Index) {
        let caught = ready(index.step(&self.store, self.registry.catalog())).unwrap();
        assert!(caught.failures().is_empty(), "{:?}", caught.failures());
    }

    /// An index built afresh from the store: another process's.
    fn rebuilt(&self) -> Index {
        let mut index = SessionIndex::catch_up();
        self.catch_up(&mut index);
        index
    }
}

fn cover(id: u8) -> Cover {
    Cover {
        aggregate: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([id; 16])),
        edition: None,
    }
}

/// The text of session `id`'s stable id.
fn id_text_of(id: u8) -> String {
    uuid::Uuid::from_bytes([id; 16]).to_string()
}

/// Session `id`'s first run's stream.
fn run_cover(id: u8) -> Cover {
    Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(&id_text_of(id), 1)),
        edition: None,
    }
}

/// The session whose first run is the stream rooted at `root`.
fn session_of_run(root: Option<&Uuid>) -> u8 {
    (0..=u8::MAX)
        .find(|id| root == Some(&runs::run_root(&id_text_of(*id), 1)))
        .expect("the run of a test session")
}

/// The command that enqueues session `id`'s first run.
fn enqueue_book(id: u8) -> CommandBook {
    enqueue_run(id, 1)
}

/// The command that enqueues session `id`'s run of `incarnation`.
fn enqueue_run(id: u8, incarnation: u32) -> CommandBook {
    enqueue_run_at(id, incarnation, None)
}

/// The command that enqueues session `id`'s run of `incarnation`, at `location`.
fn enqueue_run_at(id: u8, incarnation: u32, location: Option<runs::RunLocation>) -> CommandBook {
    let enqueue = runs::RunCommand::from(runs::EnqueueRun {
        face: None,
        session: id_text_of(id),
        incarnation,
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
        grant: None,
        untrusted_settings: Vec::new(),
        spec: None,
        session_runtime: String::new(),
        owner: None,
        harp: String::new(),
        open_incarnation: None,
        location,
    });
    CommandBook::command(
        Cover {
            aggregate: runs::RUN_DOMAIN.to_string(),
            root: Some(runs::run_root(&id_text_of(id), incarnation)),
            edition: None,
        },
        enqueue.to_any(),
    )
}

fn book(id: u8, payload: Any) -> CommandBook {
    CommandBook::command(cover(id), payload)
}

fn mint(harp: &str) -> MintSession {
    MintSession {
        harp: harp.to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/work/proj".to_string(),
        output_dir: format!("/home/Documents/ctxloom/proj/{harp}"),
        engine: "claude-code".to_string(),
        origin: Origin::Session,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    }
}

fn bind(id: &str, path: &str) -> BindEngineSession {
    BindEngineSession {
        native_id: id.to_string(),
        transcript_path: path.to_string(),
        engine_version: None,
    }
}

fn records(index: &Index) -> Vec<SessionRecord> {
    index.projector().index().records()
}

fn harps(index: &Index) -> Vec<String> {
    records(index).into_iter().map(|r| r.harp).collect()
}

fn id_text(id: u8) -> String {
    let hex = format!("{id:02x}").repeat(16);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// The index holds every session minted in the store.
#[test]
fn the_index_holds_every_session_minted() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run(&mut index, SECOND, mint("brisk-copper-moth"));
    let mut got = harps(&index);
    got.sort();
    assert_eq!(got, ["amber-swift-owl", "brisk-copper-moth"]);
}

/// A record is the session as its events leave it: its places and engine, the current native binding with earlier ones as rotations, kept, and its start and end instants.
#[test]
fn a_record_is_the_session_its_events_fold() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.bound(&mut index, FIRST, bind("id-1", "/t1"));
    project.bound(&mut index, FIRST, bind("id-2", "/t2"));
    project.run(&mut index, FIRST, SetKept { kept: true });
    project.run_book(&mut index, incarnation_ended(FIRST));
    let [record] = records(&index).try_into().unwrap();
    assert_eq!(record.id, id_text(FIRST));
    assert_eq!(record.harp, "amber-swift-owl");
    assert_eq!(record.project_id, "calm-otter");
    assert_eq!(record.project_dir, "/work/proj");
    assert_eq!(record.engine, "claude-code");
    assert_eq!(record.origin, Some(Origin::Session));
    assert_eq!(record.native_id, "id-2");
    assert_eq!(record.transcript_path, "/t2");
    assert_eq!(record.rotations.len(), 1);
    assert_eq!(record.rotations[0].native_id, "id-1");
    assert!(record.kept);
    assert_eq!(
        record.started_at,
        Timestamp {
            seconds: 101,
            nanos: 0
        }
    );
    assert_eq!(record.ended_at.map(|at| at.seconds), Some(project.seconds));
}

/// Setting a title is the record's own: the harp and the places keyed by it stay as they were.
#[test]
fn a_titled_session_keeps_its_harp_and_carries_its_title() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    let before = index.projector().index().find("amber-swift-owl").unwrap();
    project.run(
        &mut index,
        FIRST,
        sessions::SetSessionTitle {
            title: "the auth refactor".to_string(),
            requester: None,
        },
    );
    assert_eq!(harps(&index), ["amber-swift-owl"]);
    let after = index.projector().index().find("amber-swift-owl").unwrap();
    assert_eq!(after.title, "the auth refactor");
    assert_eq!(after.output_dir, before.output_dir);
}

/// A titler's recorded failure becomes the record's `title_failure`, which `session show` and the top details view display.
#[test]
fn a_failed_titler_is_the_records_title_failure() {
    use angzarr_embedded::markup::DomainMessage;
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    assert!(index
        .projector()
        .index()
        .find("amber-swift-owl")
        .unwrap()
        .title_failure
        .is_empty());
    let fact = sessions::RecordTitleFailed {
        retitle: String::new(),
        reason: "run-credential-refused".to_string(),
        attempt: 1,
        kind: sessions::TitleFailureKind::NeedsChange,
        inputs: String::new(),
    };
    project.run_book(
        &mut index,
        ReferenceBook::fact(
            cover(FIRST),
            Any::from_msg(&fact.to_wire()).unwrap(),
            FactOrigin {
                external_id: "title-failed:s:".to_string(),
                description: String::new(),
            },
        ),
    );
    let held = index.projector().index().find("amber-swift-owl").unwrap();
    assert_eq!(held.title_failure, "run-credential-refused");
}

/// A native id resolves to its session through the current binding and through rotated-away ids, while an unknown or empty id names no session.
#[test]
fn a_native_id_resolves_through_the_current_binding_and_the_lineage() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.bound(&mut index, FIRST, bind("id-1", "/t1"));
    project.bound(&mut index, FIRST, bind("id-2", "/t2"));
    project.run(&mut index, SECOND, mint("brisk-copper-moth"));
    let index = index.projector().index();
    assert_eq!(
        index.find_by_native_id("id-2").unwrap().harp,
        "amber-swift-owl"
    );
    assert_eq!(
        index.find_by_native_id("id-1").unwrap().harp,
        "amber-swift-owl",
        "rotated away, still named by an old transcript"
    );
    assert!(index.find_by_native_id("nope").is_none());
    assert!(
        index.find_by_native_id("").is_none(),
        "no id names no session"
    );
}

/// The index lists sessions most recently started first (a tie by harp), since it knows only when each started.
#[test]
fn the_list_is_most_recently_started_first() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run(&mut index, SECOND, mint("brisk-copper-moth"));
    assert_eq!(harps(&index), ["brisk-copper-moth", "amber-swift-owl"]);
}

/// An index built afresh from the store, as another process's is, holds exactly the records of one kept across commands.
#[test]
fn a_fresh_index_catches_up_from_the_store() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.bound(&mut index, FIRST, bind("id-1", "/t1"));
    assert_eq!(records(&project.rebuilt()), records(&index));
}

/// A session stream purged whole leaves the index, while other sessions stay.
#[test]
fn a_session_stream_purged_leaves_the_index() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run(&mut index, SECOND, mint("brisk-copper-moth"));
    project.purge(FIRST);
    project.catch_up(&mut index);
    assert_eq!(harps(&index), ["brisk-copper-moth"]);
}

/// The projector is registered as `session-index`.
#[test]
fn the_projector_is_named_for_the_index() {
    use angzarr_embedded::ProjectorHandler;
    assert_eq!(SessionIndexes::default().name(), "session-index");
}

/// Looking up a stable id nobody holds finds no session, and a held id finds its session.
#[test]
fn an_id_nobody_holds_finds_no_session() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    let index = index.projector().index();
    assert!(index.find_by_id(&id_text(SECOND)).is_none());
    assert_eq!(
        index.find_by_id(&id_text(FIRST)).unwrap().harp,
        "amber-swift-owl"
    );
}

/// A stream purged and minted again on the same root starts afresh: the new session replaces the old and nothing of the old stream is left.
#[test]
fn a_stream_purged_and_minted_again_starts_afresh() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.bound(&mut index, FIRST, bind("id-1", "/t1"));
    project.purge(FIRST);
    project.run(&mut index, FIRST, mint("bright-keen-hawk"));
    let [record] = records(&index).try_into().unwrap();
    assert_eq!(record.harp, "bright-keen-hawk");
    assert_eq!(record.native_id, "", "nothing of the old stream is left");
}

/// A framework meta-event on a session stream is not a session event: it is not folded and is not the projector's bug.
#[test]
fn a_meta_event_is_not_folded() {
    use angzarr_embedded::v1::{event_page, EventBook, EventPage, MetaEvent};
    let mut index = SessionIndex::new();
    let meta = EventBook {
        cover: Some(cover(FIRST)),
        pages: vec![EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
            body: Some(event_page::Body::MetaEvent(MetaEvent::default())),
            meta: None,
        }],
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(1)),
        ..Default::default()
    };
    index.project(&meta).unwrap();
}

// ------------------------------------------------- the transcript (ruling 87a)

/// A fact on session stream `id`, as the daemon or a hook delivers it: keyed
/// by its external id, so a redelivery is a DUPLICATE.
fn fact(id: u8, payload: Any, external_id: &str) -> ReferenceBook {
    fact_on(cover(id), payload, external_id)
}

/// A capture fact on session `id`'s first run's stream, as a hook delivers it.
fn capture(id: u8, payload: Any, external_id: &str) -> ReferenceBook {
    fact_on(run_cover(id), payload, external_id)
}

fn fact_on(cover: Cover, payload: Any, external_id: &str) -> ReferenceBook {
    ReferenceBook::fact(
        cover,
        payload,
        FactOrigin {
            external_id: external_id.to_string(),
            description: String::new(),
        },
    )
}

/// The end of session `id`'s first incarnation, as the daemon tells it.
fn incarnation_ended(id: u8) -> ReferenceBook {
    fact(
        id,
        wire(&sessions::RecordIncarnationEnded {
            incarnation: 1,
            cause: "runner-exit".to_string(),
            unfinished: Vec::new(),
            unfinished_messages: Vec::new(),
            failure: None,
        }),
        "end:1",
    )
}

fn wire<M: angzarr_embedded::markup::DomainMessage>(message: &M) -> Any {
    Any::from_msg(&message.to_wire()).unwrap()
}

fn prompt(id: u8, prompt_id: &str, text: &str) -> ReferenceBook {
    let payload = wire(&runs::RecordPromptSubmitted {
        prompt_id: prompt_id.to_string(),
        prompt: text.to_string(),
        ..Default::default()
    });
    capture(id, payload, &format!("hook:prompt:{id}:{prompt_id}"))
}

fn words(id: u8, prompt_id: &str, index: u32, text: &str) -> ReferenceBook {
    let payload = wire(&runs::RecordAssistantText {
        prompt_id: prompt_id.to_string(),
        turn_id: String::new(),
        message_id: "m1".to_string(),
        index,
        is_final: false,
        text: text.to_string(),
        ..Default::default()
    });
    capture(id, payload, &format!("hook:text:{id}:m1:{index}"))
}

fn turn_end(id: u8, prompt_id: &str) -> ReferenceBook {
    let payload = wire(&runs::RecordTurnEnded {
        prompt_id: prompt_id.to_string(),
        ..Default::default()
    });
    capture(id, payload, &format!("hook:turn-end:{id}:{prompt_id}"))
}

/// A session's transcript is read from its capture events as typed log entries in order, numbered by `seq` and dated at the page's instant.
#[test]
fn a_sessions_transcript_is_folded_from_its_capture_events() {
    use daemon_proto::v1::log_entry::Entry as Arm;
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run_book(&mut index, prompt(FIRST, "p1", "Fix the build"));
    project.run_book(&mut index, words(FIRST, "p1", 0, "Done."));
    project.run_book(&mut index, turn_end(FIRST, "p1"));
    let got = index
        .projector()
        .index()
        .transcript(&id_text(FIRST))
        .expect("a transcript");
    assert!(matches!(&got[0].entry, Some(Arm::Prompt(p)) if p.text == "Fix the build"));
    assert!(matches!(&got[1].entry, Some(Arm::Words(w)) if w.text == "Done."));
    assert!(matches!(&got[2].entry, Some(Arm::TurnEnd(_))));
    for (n, entry) in got.iter().enumerate() {
        assert_eq!(entry.seq, n as u64);
    }
    // The mint was sampled at 101, the run's enqueue at 102, the prompt at 103
    // (the Project's clock).
    assert_eq!(got[0].time.as_ref().map(|t| t.seconds), Some(103));
}

/// The capture facts of session `id`'s run of `incarnation`: a prompt, then a clear.
fn second_runs_lines(id: u8, incarnation: u32) -> [ReferenceBook; 2] {
    let cover = Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(&id_text_of(id), incarnation)),
        edition: None,
    };
    [
        fact_on(
            cover.clone(),
            wire(&runs::RecordPromptSubmitted {
                prompt_id: "p9".to_string(),
                prompt: "After the restart".to_string(),
                ..Default::default()
            }),
            "hook:prompt:second:p9",
        ),
        fact_on(
            cover,
            wire(&runs::RecordConversationCleared {
                native_session: "n2".to_string(),
                trigger: "clear".to_string(),
                ..Default::default()
            }),
            "hook:clear:second:n2",
        ),
    ]
}

/// A session's transcript is its runs': a second run's lines follow the first's in the one
/// transcript, each run's own pages counted once, and the context epoch counts the clears across
/// them.
#[test]
fn a_sessions_transcript_follows_its_runs_and_the_epoch_counts_their_clears() {
    use daemon_proto::v1::log_entry::Entry as Arm;
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run_book(&mut index, prompt(FIRST, "p1", "Fix the build"));
    assert_eq!(records(&index)[0].context_epoch, 0);
    project.run_on_run(&mut index, enqueue_run(FIRST, 2));
    for line in second_runs_lines(FIRST, 2) {
        project.run_on_run(&mut index, line);
    }
    let got = index
        .projector()
        .index()
        .transcript(&id_text(FIRST))
        .expect("a transcript");
    assert!(matches!(&got[0].entry, Some(Arm::Prompt(p)) if p.text == "Fix the build"));
    assert!(matches!(&got[1].entry, Some(Arm::Prompt(p)) if p.text == "After the restart"));
    assert!(matches!(&got[2].entry, Some(Arm::Clear(_))));
    assert_eq!(got.iter().map(|e| e.seq).collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(records(&index)[0].context_epoch, 1, "one clear");
    // Another process's index, built from the store, folds the same.
    let rebuilt = project.rebuilt();
    assert_eq!(
        rebuilt
            .projector()
            .index()
            .transcript(&id_text(FIRST))
            .map(|lines| lines.len()),
        Some(3)
    );
}

/// A session's transcript is in the order its lines happened, whichever run's stream a catch-up
/// folds first: a line of the first run recorded after the second run began sits after the second
/// run's, in a live index and in one rebuilt from the store, `seq` counting them in that order.
#[test]
fn a_transcript_is_ordered_by_time_across_runs_whatever_order_they_are_folded_in() {
    use daemon_proto::v1::log_entry::Entry as Arm;
    let texts = |index: &Index| -> Vec<(u64, String)> {
        index
            .projector()
            .index()
            .transcript(&id_text(FIRST))
            .expect("a transcript")
            .iter()
            .map(|entry| {
                let text = match &entry.entry {
                    Some(Arm::Prompt(p)) => p.text.clone(),
                    Some(Arm::Words(w)) => w.text.clone(),
                    other => format!("{other:?}"),
                };
                (entry.seq, text)
            })
            .collect()
    };
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run_book(&mut index, prompt(FIRST, "p1", "first run"));
    project.run_on_run(&mut index, enqueue_run(FIRST, 2));
    let [second, _] = second_runs_lines(FIRST, 2);
    project.run_on_run(&mut index, second);
    project.run_book(
        &mut index,
        words(FIRST, "p1", 0, "late line of the first run"),
    );
    let live = texts(&index);
    assert_eq!(
        live.iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>(),
        [
            "first run",
            "After the restart",
            "late line of the first run"
        ]
    );
    assert_eq!(
        live.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(texts(&project.rebuilt()), live);
}

/// Where a run is (ruling D-locations-session).
fn at(project: &str) -> runs::RunLocation {
    runs::RunLocation {
        project_dir: project.to_string(),
        output_dir: format!("{project}/out"),
    }
}

/// What the session's `last_location` says of a run that enqueued at `project`.
fn placed(project: &str, workspace: &str) -> crate::Location {
    crate::Location {
        project_dir: project.to_string(),
        workspace_dir: workspace.to_string(),
        output_dir: format!("{project}/out"),
    }
}

/// The runner of session `id`'s run of `incarnation` started in `workspace`.
fn runner_started(id: u8, incarnation: u32, workspace: &str) -> ReferenceBook {
    let cover = Cover {
        aggregate: runs::RUN_DOMAIN.to_string(),
        root: Some(runs::run_root(&id_text_of(id), incarnation)),
        edition: None,
    };
    fact_on(
        cover,
        wire(&runs::RecordRunnerStarted {
            runtime: "host".to_string(),
            workspace: workspace.to_string(),
            pid: 1,
        }),
        &format!("runner-started:{id}:{incarnation}"),
    )
}

/// A session's `last_location` is its latest run's, whichever stream a catch-up folds first, and an
/// index rebuilt from the store agrees: the project and outputs its enqueue resolved, and the
/// directory its runner started in (the checkout of a worktree child, which readers that want where
/// the run works take before the project). A session whose runs recorded none still says where its
/// mint put it.
#[test]
fn a_sessions_last_location_is_its_latest_runs_whatever_order_they_are_folded_in() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run(&mut index, SECOND, mint("brisk-copper-moth"));
    let found = |index: &Index, id: u8| {
        index
            .projector()
            .index()
            .find_by_id(&id_text_of(id))
            .and_then(|record| record.last_location)
    };
    let mint_place = |harp: &str| crate::Location {
        project_dir: "/work/proj".to_string(),
        output_dir: format!("/home/Documents/ctxloom/proj/{harp}"),
        ..crate::Location::default()
    };
    assert_eq!(
        found(&index, FIRST),
        Some(mint_place("amber-swift-owl")),
        "no run has said: the mint's"
    );
    // The second incarnation is folded before the first, its runner starts in a checkout.
    project.run_on_run(&mut index, enqueue_run_at(FIRST, 2, Some(at("/second"))));
    project.run_on_run(&mut index, runner_started(FIRST, 2, "/second/checkout"));
    project.run_on_run(&mut index, enqueue_run_at(FIRST, 1, Some(at("/first"))));
    project.run_on_run(&mut index, runner_started(FIRST, 1, "/first/checkout"));
    let last = found(&index, FIRST).expect("a location");
    assert_eq!(last, placed("/second", "/second/checkout"));
    assert_eq!(last.works_in(), "/second/checkout");
    assert_eq!(found(&project.rebuilt(), FIRST), Some(last));
    assert_eq!(
        found(&project.rebuilt(), SECOND),
        Some(mint_place("brisk-copper-moth"))
    );
}

/// A run whose runner has not started works in its project.
#[test]
fn a_location_with_no_workspace_works_in_its_project() {
    let place = placed("/p", "");
    assert_eq!(place.works_in(), "/p");
}

/// A session no hook has delivered for holds no transcript (it was never captured), and another session's lines are not its.
#[test]
fn a_session_with_no_capture_holds_no_transcript_and_none_of_anothers() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run(&mut index, SECOND, mint("brisk-copper-moth"));
    project.run_book(&mut index, prompt(SECOND, "p1", "only the second's"));
    let held = index.projector().index();
    assert_eq!(held.transcript(&id_text(FIRST)), None);
    let second = held.transcript(&id_text(SECOND)).expect("the second's");
    assert_eq!(second.len(), 1);
}

/// The transcript is live: it holds what hooks delivered so far, an index kept across deliveries and one caught up afresh read the same, and a redelivered fact adds no line.
#[test]
fn the_transcript_holds_what_was_delivered_so_far_and_a_redelivery_adds_nothing() {
    let mut project = Project::new();
    let mut kept = SessionIndex::catch_up();
    project.run(&mut kept, FIRST, mint("amber-swift-owl"));
    project.run_book(&mut kept, prompt(FIRST, "p1", "first"));
    let before = kept.projector().index().transcript(&id_text(FIRST));
    assert_eq!(before.as_deref().map(<[_]>::len), Some(1));
    project.run_book(&mut kept, words(FIRST, "p1", 0, "partial"));
    project.run_book(&mut kept, words(FIRST, "p1", 0, "partial"));
    let after = kept
        .projector()
        .index()
        .transcript(&id_text(FIRST))
        .unwrap();
    assert_eq!(after.len(), 2, "the redelivery is a DUPLICATE: {after:#?}");
    assert_eq!(after[1].seq, 1);
    let fresh = project.rebuilt();
    assert_eq!(
        fresh.projector().index().transcript(&id_text(FIRST)),
        Some(after)
    );
}

/// A destroyed session's stream is purged whole and its transcript with it, so nothing of it is read again, even by an index rebuilt from the store.
#[test]
fn a_destroyed_sessions_transcript_is_gone_with_its_stream() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run_book(&mut index, prompt(FIRST, "p1", "to be destroyed"));
    assert!(index
        .projector()
        .index()
        .transcript(&id_text(FIRST))
        .is_some());
    project.purge(FIRST);
    project.catch_up(&mut index);
    assert_eq!(index.projector().index().transcript(&id_text(FIRST)), None);
    assert_eq!(
        project
            .rebuilt()
            .projector()
            .index()
            .transcript(&id_text(FIRST)),
        None
    );
}

/// A session's last capture is the instant of its newest capture event, and none before any capture.
#[test]
fn a_records_last_capture_is_its_newest_capture_events_instant() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    assert_eq!(records(&index)[0].last_captured, None);
    project.run_book(&mut index, prompt(FIRST, "p1", "first"));
    project.run_book(&mut index, words(FIRST, "p1", 0, "then"));
    let last = records(&index)[0].last_captured.expect("captured");
    assert_eq!(last.seconds, project.seconds);
}

/// A record's outbox state follows the flusher's facts (draining once a batch was taken, clear once the flush settled), is absent for a session no outbox fact touched, and reads the same in a rebuilt index.
#[test]
fn a_records_outbox_is_what_the_flushers_facts_said() {
    use sessions::OutboxPhase;
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    assert_eq!(records(&index)[0].outbox, None);
    project.run_book(
        &mut index,
        fact(
            FIRST,
            wire(&sessions::RecordOutboxDraining {
                entries: 2,
                oldest: None,
                first_key: "k1".to_string(),
            }),
            "outbox-draining:r:k1",
        ),
    );
    let draining = records(&index)[0].outbox.clone().expect("draining");
    assert_eq!(
        (draining.phase, draining.entries),
        (OutboxPhase::Draining, 2)
    );
    project.run_book(
        &mut index,
        fact(
            FIRST,
            wire(&sessions::RecordOutboxFlushed {
                delivered: 2,
                duplicate: 0,
                set_aside: 0,
                remaining: 0,
                oldest_remaining: None,
                last_key: "k2".to_string(),
            }),
            "outbox-flushed:r:k2",
        ),
    );
    let clear = records(&index)[0].outbox.clone().expect("clear");
    assert_eq!(
        (clear.phase, clear.flushed_key.as_str()),
        (OutboxPhase::Clear, "k2")
    );
    assert_eq!(records(&project.rebuilt())[0].outbox, Some(clear));
}

// ------------------------------------------------------------ owner link

/// A record carries the owner a child was minted for, whether it is closed, and the children an owner holds (launched minus ended).
#[test]
fn a_record_carries_its_owner_its_close_and_the_children_it_holds() {
    let owner = sessions::SessionRef {
        project_id: "calm-otter".to_string(),
        session: id_text(FIRST),
    };
    let child = |n: u8| sessions::SessionRef {
        project_id: "calm-otter".to_string(),
        session: id_text(n),
    };
    let launch = |n: u8| sessions::LaunchChild {
        child_project_id: "calm-otter".to_string(),
        harp: String::new(),
        output_dir: "/work/out/kid".to_string(),
        child_session: id_text(n),
        child_root: format!("/w/{n}"),
        trust: sessions::TargetTrust {
            same_project: true,
            trusted: false,
        },
        delegation_limit: 4,
        requester: None,
        runtime: "host".to_string(),
        workspace: "none".to_string(),
        launch: Some(sessions::AgentLaunch::default()),
    };
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("owner-owl"));
    project.run(&mut index, FIRST, launch(SECOND));
    project.run(&mut index, FIRST, launch(3));
    project.run(
        &mut index,
        FIRST,
        sessions::EndChild {
            child: Some(child(3)),
            cause: "closed".to_string(),
        },
    );
    project.run(
        &mut index,
        SECOND,
        MintSession {
            owner: Some(owner.clone()),
            depth: 1,
            ..mint("kid-2")
        },
    );
    project.run(
        &mut index,
        SECOND,
        sessions::CloseSession {
            cause: "done".to_string(),
            requester: None,
            idle: None,
        },
    );
    let index = project.rebuilt();
    let found = |harp: &str| index.projector().index().find(harp).unwrap();
    let held = found("owner-owl");
    assert_eq!(held.owner, None);
    assert!(!held.closed);
    assert_eq!(
        held.children,
        vec![sessions::Child {
            session: Some(child(SECOND)),
            root: "/w/2".to_string(),
        }]
    );
    let kid = found("kid-2");
    assert_eq!(kid.owner, Some(owner));
    assert!(kid.closed);
    assert!(kid.children.is_empty());
}

// S32: registered in the kernel, the index is what a HandleSync waits for,
// and it answers the command's session as its resource message, named by
// its project's harp and its own (S42, S54); a catch-up of the same index
// after it folds nothing twice.
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
/// Registered in the kernel, the index is what a synchronous command waits for and it answers the command's session as its resource, named by its project's harp and its own; a later catch-up folds nothing twice.
#[test]
fn handle_sync_answers_the_session_as_its_resource_named_by_both_harps() {
    use prost::Message as _;
    let index = SessionIndexes::default();
    let mut registry = Registry::new();
    sessions::register_session(&mut registry, SessionAggregate::default).unwrap();
    projects::register_project(&mut registry, projects::ProjectAggregate::default).unwrap();
    registry
        .described_projector(super::descriptor(), index.clone())
        .unwrap();
    let store = MemoryStore::new();
    let sampled = |n: u8| Sampled {
        now: Timestamp {
            seconds: 100 + i64::from(n),
            nanos: 0,
        },
        command_id: Uuid::from_bytes([n; 16]),
    };
    let named = projects::ProjectCommand::from(projects::RegisterProject {
        project_id: "calm-otter".to_string(),
        name: "calm".to_string(),
        ..projects::RegisterProject::default()
    });
    let project = Cover {
        aggregate: projects::PROJECTS_DOMAIN.to_string(),
        root: Some(sessions::project_id_root("calm-otter")),
        edition: None,
    };
    let kernel = angzarr_embedded::testing::Driven::new(Kernel::new(&registry));
    ready(kernel.handle_any(
        &store,
        angzarr_embedded::CommandBookExt::command_of(project, &named),
        &sampled(1),
    ))
    .unwrap();
    let angzarr_embedded::Answer::Accepted(synced) = ready(kernel.handle_sync(
        &store,
        book(
            FIRST,
            SessionCommand::from(mint("amber-swift-owl")).to_any(),
        ),
        &["session-index".to_string()],
        &sampled(2),
    ))
    .unwrap_or_else(|failure| panic!("{failure:?}")) else {
        panic!("the command is refused");
    };
    let [projection] = synced.projections.as_slice() else {
        panic!("one projection: {:?}", synced.projections);
    };
    assert_eq!(projection.projector, "session-index");
    let any = projection.projection.as_ref().expect("a view");
    let session = daemon_proto::v1::Session::decode(any.value.as_ref()).unwrap();
    assert_eq!(session.name, "projects/calm-otter/sessions/amber-swift-owl");
    assert_eq!(session.uid, id_text(FIRST));
    assert_eq!(session.engine, "claude-code");
    let mut caught = SessionIndex::caught_up(index.clone());
    ready(caught.step(&store, registry.catalog())).unwrap();
    assert_eq!(index.index().records().len(), 1, "folded once");
}

/// The projects' stream of calm-otter, registering it with the display name `name`, as the store
/// hands it; `pages` none for a gone stream, else its one event.
fn project_book(name: Option<&str>, next_sequence: u64) -> angzarr_embedded::v1::EventBook {
    use angzarr_embedded::v1::{event_page, EventBook, EventPage};
    let pages = name
        .map(|name| {
            vec![EventPage {
                sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
                body: Some(event_page::Body::Event(
                    projects::ProjectEvent::ProjectRegistered(projects::ProjectRegistered {
                        project_id: "calm-otter".to_string(),
                        name: name.to_string(),
                        ..projects::ProjectRegistered::default()
                    })
                    .to_any(),
                )),
                meta: None,
            }]
        })
        .unwrap_or_default();
    EventBook {
        cover: Some(Cover {
            aggregate: projects::PROJECTS_DOMAIN.to_string(),
            root: Some(sessions::project_id_root("calm-otter")),
            edition: None,
        }),
        pages,
        snapshot: None,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next_sequence)),
    }
}

fn hand(index: &SessionIndexes, book: angzarr_embedded::v1::EventBook) {
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::ProjectorHandler;
    ready(index.dispatch(&ProjectRequest {
        events: Some(book),
        resequenced: false,
    }))
    .unwrap();
}

/// A session's resource names it by its project's harp and its own, summarises it by its first prompt, and carries its times, kept and closed flags, incarnation, and owner and children by name.
#[test]
fn a_session_is_its_resource_with_its_owner_and_children_named() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("boss"));
    project.run(
        &mut index,
        FIRST,
        sessions::LaunchChild {
            child_project_id: "calm-otter".to_string(),
            harp: String::new(),
            output_dir: "/work/out/kid".to_string(),
            child_session: id_text(SECOND),
            child_root: "/work/proj".to_string(),
            trust: sessions::TargetTrust {
                same_project: true,
                trusted: true,
            },
            delegation_limit: 1,
            requester: None,
            runtime: "host".to_string(),
            workspace: "none".to_string(),
            launch: Some(sessions::AgentLaunch::default()),
        },
    );
    project.run(
        &mut index,
        SECOND,
        MintSession {
            depth: 1,
            owner: Some(sessions::SessionRef {
                project_id: "calm-otter".to_string(),
                session: id_text(FIRST),
            }),
            ..mint("kid")
        },
    );
    project.run_book(&mut index, prompt(SECOND, "p1", "Fix the build"));
    project.run(&mut index, SECOND, SetKept { kept: true });
    project.run_book(&mut index, incarnation_ended(SECOND));
    project.run(
        &mut index,
        SECOND,
        sessions::CloseSession {
            cause: "done".to_string(),
            requester: None,
            idle: None,
        },
    );
    hand(index.projector(), project_book(Some("calm"), 1));
    let held = index.projector().index();
    let child = held.resource(&held.find_by_id(&id_text(SECOND)).unwrap());
    assert_eq!(child.name, "projects/calm-otter/sessions/kid");
    assert_eq!(child.summary, "Fix the build");
    assert!(child.start_time.is_some());
    assert!(child.end_time.is_some());
    assert!(child.kept);
    assert!(child.closed);
    assert_eq!(child.incarnation, 1);
    assert_eq!(child.owner, "projects/calm-otter/sessions/boss");
    let owner = held.resource(&held.find_by_id(&id_text(FIRST)).unwrap());
    assert_eq!(owner.children, ["projects/calm-otter/sessions/kid"]);
    assert!(!owner.kept && !owner.closed);
}

/// A project stream closed by a purge takes its harp with it, so a session's name is built from its project id again; a book with no page changes nothing.
#[test]
fn a_closed_project_stream_takes_its_harp_with_it() {
    let mut index = SessionIndex::new();
    let record = SessionRecord {
        project_id: "calm-otter".to_string(),
        harp: "amber-swift-owl".to_string(),
        ..SessionRecord::default()
    };
    index.project(&project_book(Some("calm"), 1)).unwrap();
    index.project(&project_book(None, 1)).unwrap();
    assert_eq!(
        index.name_of(&record),
        "projects/calm-otter/sessions/amber-swift-owl"
    );
    let mut closed = project_book(None, 2);
    closed
        .pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(1));
    index.project(&closed).unwrap();
    assert_eq!(
        index.name_of(&record),
        "projects/calm-otter/sessions/amber-swift-owl"
    );
}

/// A session whose project was never named is still named, never empty: the project's id stands where its harp would, in the same shape.
#[test]
fn a_session_of_an_unnamed_project_is_named_from_its_project_id() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    let mut leaked = mint("jolly-mute-magma");
    leaked.project_id = "sinuous-onstage-dullness".to_string();
    project.run(&mut index, FIRST, leaked);
    let index = index.projector().index();
    let record = &index.records()[0];
    assert_eq!(
        record.name,
        "projects/sinuous-onstage-dullness/sessions/jolly-mute-magma"
    );
    assert_eq!(index.resource(record).name, record.name);
}

/// Sessions of two different unnamed projects do not collapse into one name even when their harps match.
#[test]
fn sessions_of_different_unnamed_projects_have_distinct_names() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    let mut first = mint("jolly-mute-magma");
    first.project_id = "sinuous-onstage-dullness".to_string();
    let mut second = mint("jolly-mute-magma");
    second.project_id = "brisk-copper-moth".to_string();
    project.run(&mut index, FIRST, first);
    project.run(&mut index, SECOND, second);
    let index = index.projector().index();
    let mut names: Vec<String> = index.records().into_iter().map(|r| r.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 2);
    assert!(names.iter().all(|name| !name.is_empty()));
}

/// A record carries its resource name, using the project id until the project is named, and the resource carries the set title beside the first-prompt summary.
#[test]
fn a_record_carries_its_name_and_the_resource_its_title() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    assert_eq!(
        records(&index)[0].name,
        "projects/calm-otter/sessions/amber-swift-owl",
        "no project harp yet: the project id stands in"
    );
    hand(index.projector(), project_book(Some("calm"), 1));
    assert_eq!(
        records(&index)[0].name,
        "projects/calm-otter/sessions/amber-swift-owl"
    );
    project.run(
        &mut index,
        FIRST,
        sessions::SetSessionTitle {
            title: "the auth refactor".to_string(),
            requester: None,
        },
    );
    let index = index.projector().index();
    let record = &index.records()[0];
    let resource = index.resource(record);
    assert_eq!(resource.title, "the auth refactor");
    assert_eq!(resource.name, record.name);
}

/// A fill that records each gap it is asked and reads nothing.
#[derive(Default)]
struct Recording(std::sync::Mutex<Vec<(u64, u64)>>);

impl held_projection::Fill for Recording {
    fn pages<'a>(
        &'a self,
        _: &'a angzarr_embedded::v1::Cover,
        from: u64,
        to: u64,
    ) -> angzarr_embedded::angzarr_ports::BoxFuture<
        'a,
        Result<Vec<angzarr_embedded::v1::EventPage>, angzarr_embedded::StoreError>,
    > {
        self.0.lock().unwrap().push((from, to));
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// A model made with a fill reads a gap through it: a session book that starts past where the model is asks for the pages before it.
#[test]
fn a_filled_model_reads_a_gap_through_its_fill() {
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::ProjectorHandler;
    let fill = std::sync::Arc::new(Recording::default());
    let model = crate::SessionIndexes::filled(fill.clone());
    let late = angzarr_embedded::v1::EventBook {
        cover: Some(angzarr_embedded::v1::Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes([7; 16])),
            edition: None,
        }),
        pages: vec![angzarr_embedded::v1::EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(2)),
            body: None,
            meta: None,
        }],
        snapshot: None,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(3)),
    };
    angzarr_embedded::testing::block_on_ready(model.dispatch(&ProjectRequest {
        events: Some(late),
        resequenced: false,
    }))
    .unwrap();
    assert_eq!(*fill.0.lock().unwrap(), [(0, 2)]);
}

/// A project stream's book of `events`, as the store hands it.
fn project_events_book(events: &[projects::ProjectEvent]) -> angzarr_embedded::v1::EventBook {
    use angzarr_embedded::v1::{event_page, EventPage};
    let mut book = project_book(None, events.len() as u64);
    for (sequence, event) in (0..).zip(events) {
        book.pages.push(EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
            body: Some(event_page::Body::Event(event.to_any())),
            meta: None,
        });
    }
    book
}

fn registered(root: &str, common: &str, commit: &str) -> projects::ProjectEvent {
    projects::ProjectEvent::ProjectRegistered(projects::ProjectRegistered {
        project_id: "calm-otter".to_string(),
        root: root.to_string(),
        git_common_dir: common.to_string(),
        root_commit: commit.to_string(),
        name: "calm".to_string(),
    })
}

/// The index finds a project by its id (its harp) with the root and VCS identity it was registered from, for the daemon's project lookup.
#[test]
fn a_project_is_found_by_its_id_with_its_registration() {
    let index = SessionIndexes::default();
    hand(
        &index,
        project_events_book(&[registered("/work/calm", "/work/calm/.git", "c0ffee")]),
    );
    let row = index
        .index()
        .project_identified_by("calm-otter")
        .expect("found by its id");
    assert_eq!(
        row,
        crate::ProjectRow {
            project_id: "calm-otter".to_string(),
            name: "calm".to_string(),
            root: "/work/calm".to_string(),
            git_common_dir: "/work/calm/.git".to_string(),
            root_commit: "c0ffee".to_string(),
        }
    );
    assert_eq!(index.index().project_harp("calm-otter"), Some("calm-otter"));
    assert!(index.index().project_identified_by("far-heron").is_none());
}

/// Every project the index holds is listed with its row, as a daemon's start walks them.
#[test]
fn every_project_is_listed_with_its_row() {
    let index = SessionIndexes::default();
    assert!(index.index().projects().is_empty());
    hand(&index, project_book(Some("calm"), 2));
    let listed = index.index().projects();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].project_id, "calm-otter");
    assert_eq!(listed[0].name, "calm");
}

/// A project registered outside git that later adopted its first VCS identity is found with that identity, and the root it was seen at then.
#[test]
fn a_project_that_adopted_its_identity_is_found_with_it() {
    let index = SessionIndexes::default();
    hand(
        &index,
        project_events_book(&[
            registered("/work/calm", "", ""),
            projects::ProjectEvent::ProjectIdentityAdopted(projects::ProjectIdentityAdopted {
                project_id: "calm-otter".to_string(),
                git_common_dir: "/work/calm/.git".to_string(),
                root_commit: "c0ffee".to_string(),
                root: "/work/calm-wt".to_string(),
            }),
        ]),
    );
    let row = index
        .index()
        .project_identified_by("calm-otter")
        .expect("found by its id");
    assert_eq!(
        (
            row.root.as_str(),
            row.git_common_dir.as_str(),
            row.root_commit.as_str()
        ),
        ("/work/calm-wt", "/work/calm/.git", "c0ffee")
    );
}

/// The project's root is the last one seen: a later `ProjectRootChanged` replaces it.
#[test]
fn a_project_root_is_the_last_one_seen() {
    let index = SessionIndexes::default();
    hand(
        &index,
        project_events_book(&[
            registered("/work/calm", "/work/calm/.git", "c0ffee"),
            projects::ProjectEvent::ProjectRootChanged(projects::ProjectRootChanged {
                root: "/work/calm-wt".to_string(),
            }),
        ]),
    );
    let row = index.index().project_identified_by("calm-otter").unwrap();
    assert_eq!(row.root, "/work/calm-wt");
}

/// A project's harp is its id, and belongs to that project alone: registering one project says nothing of another.
#[test]
fn a_project_harp_is_only_its_own_projects() {
    let index = SessionIndexes::default();
    hand(&index, project_book(Some("calm"), 1));
    assert_eq!(index.index().project_harp("calm-otter"), Some("calm-otter"));
    assert_eq!(index.index().project_harp("far-otter"), None);
}

/// The resource carries the record's native binding, its places and its rotation lineage as the record holds them.
#[test]
fn the_resource_carries_the_binding_places_and_rotations() {
    let record = SessionRecord {
        native_id: "id-2".to_string(),
        project_dir: "/work/proj".to_string(),
        output_dir: "/work/proj/ctxloom/amber-swift-owl".to_string(),
        rotations: vec![Rotation {
            native_id: "id-1".to_string(),
            transcript_path: "/t/id-1.jsonl".to_string(),
            rotated_at: Some(Timestamp {
                seconds: 5,
                nanos: 0,
            }),
        }],
        ..SessionRecord::default()
    };
    let resource = SessionIndex::new().resource(&record);
    assert_eq!(resource.native_session, "id-2");
    assert_eq!(resource.project_root, "/work/proj");
    assert_eq!(resource.output_dir, "/work/proj/ctxloom/amber-swift-owl");
    assert_eq!(
        resource.rotations,
        [daemon_proto::v1::SessionRotation {
            native_id: "id-1".to_string(),
            transcript_path: "/t/id-1.jsonl".to_string(),
            rotated_at: Some(daemon_proto::google::protobuf::Timestamp {
                seconds: 5,
                nanos: 0,
            }),
        }]
    );
}

/// The loadout of one bundle (named `<profile>-bundle`) and the files it holds.
fn run_loadout(profile: &str, files: &[(&str, &str, &str)]) -> runs::Loadout {
    runs::Loadout {
        agent: String::new(),
        profiles: vec![profile.to_string()],
        bundles: vec![format!("{profile}-bundle")],
        trees: Vec::new(),
        files: files
            .iter()
            .map(|(tree, path, id)| runs::LoadedFile {
                tree: tree.to_string(),
                path: path.to_string(),
                content_id: id.to_string(),
            })
            .collect(),
    }
}

/// A record carries the loadout its session's run last recorded (a later recording replaces an earlier one), none before one is recorded, none of another session's and none of a purged stream's.
#[test]
fn a_record_carries_the_loadout_its_sessions_run_last_recorded() {
    let loadout = |profile: &str| sessions::Loadout {
        agent: String::new(),
        profiles: vec![profile.to_string()],
        bundles: vec![format!("{profile}-bundle")],
        trees: Vec::new(),
        files: Vec::new(),
    };
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run(&mut index, SECOND, mint("brisk-copper-moth"));
    let of = |index: &Index, harp: &str| {
        index
            .projector()
            .index()
            .find(harp)
            .and_then(|record| record.loadout)
    };
    assert_eq!(of(&index, "amber-swift-owl"), None);
    project.loaded(&mut index, FIRST, 0, run_loadout("dev", &[]));
    assert_eq!(of(&index, "amber-swift-owl"), Some(loadout("dev")));
    project.loaded(&mut index, FIRST, 1, run_loadout("review", &[]));
    assert_eq!(of(&index, "amber-swift-owl"), Some(loadout("review")));
    assert_eq!(of(&index, "brisk-copper-moth"), None);
    assert_eq!(
        of(&project.rebuilt(), "amber-swift-owl"),
        Some(loadout("review")),
        "caught up afresh, as another process's index"
    );
    let handed = |index: &Index, harp: &str| {
        index
            .projector()
            .index()
            .find(harp)
            .and_then(|record| record.context)
    };
    assert!(handed(&index, "amber-swift-owl").is_some());
    assert_eq!(handed(&index, "brisk-copper-moth"), None);
    // Purged and minted again: nothing of the old stream's loadout is left.
    project.purge(FIRST);
    project.run(&mut index, FIRST, mint("bright-keen-hawk"));
    assert_eq!(of(&index, "bright-keen-hawk"), None);
    assert_eq!(
        index
            .projector()
            .index()
            .find("bright-keen-hawk")
            .and_then(|record| record.context),
        None
    );
}

/// A loadout recorded at an earlier epoch of a run than one already recorded (a late recording) is
/// not the session's: its record keeps the later epoch's loadout. A new run (another incarnation)
/// starts again at epoch 0 and is the session's.
#[test]
fn a_loadout_recorded_late_does_not_replace_the_record_of_a_later_epoch() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    let of = |index: &Index| {
        index
            .projector()
            .index()
            .find("amber-swift-owl")
            .and_then(|record| record.loadout)
            .map(|loadout| loadout.profiles)
    };
    project.loaded(&mut index, FIRST, 1, run_loadout("later", &[]));
    project.loaded(&mut index, FIRST, 0, run_loadout("earlier", &[]));
    assert_eq!(of(&index), Some(vec!["later".to_string()]));
    project.loaded(&mut index, FIRST, 2, run_loadout("latest", &[]));
    assert_eq!(of(&index), Some(vec!["latest".to_string()]));
}

/// A library change of `tree`, its files and the id each holds now, as the
/// fan-out tells the session, with the loadout the run recorded as the
/// evidence: the session decides what is owed.
fn owed(tree: &str, loaded: &runs::Loadout, now: &[(&str, &str)]) -> ReferenceBook {
    let session_file = |path: &str, id: &str| sessions::LoadedFile {
        tree: tree.to_string(),
        path: path.to_string(),
        content_id: id.to_string(),
    };
    let payload = wire(&sessions::RecordContentChanged {
        tree: tree.to_string(),
        changed: now
            .iter()
            .map(|(path, id)| session_file(path, id))
            .collect(),
        loaded: Some(sessions::Loadout {
            trees: vec![tree.to_string()],
            bundles: loaded.bundles.clone(),
            files: loaded
                .files
                .iter()
                .filter(|file| file.tree == tree)
                .map(|file| session_file(&file.path, &file.content_id))
                .collect(),
            agent: String::new(),
            profiles: Vec::new(),
        }),
    });
    // Each telling is a fact of its own, as each announcement's is (the kernel keys a policy's fact
    // by the event it answers).
    static TOLD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let key = format!(
        "owed-test:{}",
        TOLD.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    fact(FIRST, payload, &key)
}

/// A session is owed each file whose id is not the one its run's loadout holds; a delivery covers only the files and ids it names, so a file changed again while it was being handed stays owed, and a loadout re-recorded over the new ids owes nothing.
#[test]
fn test_a_session_is_owed_each_file_whose_id_its_loadout_does_not_hold() {
    const TREE: &str = "projects/p/checkouts/c/library";
    const HOME: &str = "users/me/library";
    const DEMO_PATH: &str = "content/bundles/v2/demo/fragments/a.md";
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    let loadout = runs::Loadout {
        agent: "a".to_string(),
        profiles: Vec::new(),
        bundles: vec!["demo".to_string()],
        trees: vec![TREE.to_string(), HOME.to_string()],
        files: vec![
            runs::LoadedFile {
                tree: TREE.to_string(),
                path: DEMO_PATH.to_string(),
                content_id: "v1".to_string(),
            },
            runs::LoadedFile {
                tree: HOME.to_string(),
                path: DEMO_PATH.to_string(),
                content_id: "h1".to_string(),
            },
        ],
    };
    project.loaded(&mut index, FIRST, 0, loadout.clone());
    let handed = |index: &Index| {
        index
            .projector()
            .index()
            .find("amber-swift-owl")
            .and_then(|record| record.context)
            .expect("its context")
    };
    assert!(handed(&index).owed.is_empty());
    // The id it already holds: not owed.
    project.run_book(&mut index, owed(TREE, &loadout, &[(DEMO_PATH, "v1")]));
    assert!(handed(&index).owed.is_empty(), "{:?}", handed(&index));
    // Changed ids, and the tree's config, which every loadout draws on.
    project.run_book(&mut index, owed(TREE, &loadout, &[(DEMO_PATH, "v2")]));
    project.run_book(&mut index, owed(TREE, &loadout, &[("config.yaml", "c2")]));
    project.run_book(&mut index, owed(HOME, &loadout, &[(DEMO_PATH, "h2")]));
    assert_eq!(handed(&index).owed_bundles(), vec!["config", "demo"]);
    assert_eq!(
        handed(&index).owed_paths(),
        [(TREE, "config.yaml"), (TREE, DEMO_PATH), (HOME, DEMO_PATH)]
            .map(|(t, p)| (t.to_string(), p.to_string()))
            .to_vec(),
        "every path owed, with its tree, sorted"
    );
    // A delivery of what was read: the file changed again meanwhile (v3) is
    // past the id it names, and stays owed.
    project.run_book(&mut index, owed(TREE, &loadout, &[(DEMO_PATH, "v3")]));
    let file = |tree: &str, path: &str, id: &str| sessions::LoadedFile {
        tree: tree.to_string(),
        path: path.to_string(),
        content_id: id.to_string(),
    };
    let delivered = wire(&sessions::RecordContextRedelivered {
        bundles: vec!["config".to_string(), "demo".to_string()],
        cause: String::new(),
        size: 1,
        sha256: String::new(),
        carried_by: "UserPromptSubmit".to_string(),
        files: vec![
            file(TREE, DEMO_PATH, "v2"),
            file(TREE, "config.yaml", "c2"),
            file(HOME, DEMO_PATH, "h2"),
        ],
    });
    project.run_book(&mut index, fact(FIRST, delivered, "reinject:1:a"));
    assert_eq!(
        handed(&index).owed,
        vec![OwedChange {
            tree: TREE.to_string(),
            bundles: vec!["demo".to_string()],
            changed: vec![file(TREE, DEMO_PATH, "v3")],
        }]
    );
    // The loadout re-recorded over the new ids is a fresh assembly: nothing owed.
    let again = runs::Loadout {
        files: vec![runs::LoadedFile {
            tree: TREE.to_string(),
            path: DEMO_PATH.to_string(),
            content_id: "v3".to_string(),
        }],
        ..loadout
    };
    project.loaded(&mut index, FIRST, 1, again);
    assert!(handed(&index).owed.is_empty());
    assert_eq!(
        project
            .rebuilt()
            .projector()
            .index()
            .find("amber-swift-owl")
            .and_then(|record| record.context)
            .map(|h| h.owed),
        Some(Vec::new()),
        "caught up afresh, as another process's index"
    );
}

/// A trust flip is owed as a change of the project's config under its own tree and id: one delivery covers it, a flip told again at the id already delivered owes nothing, and the next flip is owed.
#[test]
fn test_a_trust_change_is_owed_once_and_delivered_once() {
    const TRUST: &str = "projects/p/trust";
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    let loadout = runs::Loadout {
        agent: "a".to_string(),
        profiles: Vec::new(),
        bundles: vec!["demo".to_string()],
        trees: vec!["projects/p/checkouts/c/library".to_string()],
        files: Vec::new(),
    };
    project.loaded(&mut index, FIRST, 0, loadout.clone());
    let owed_files = |index: &Index| {
        index
            .projector()
            .index()
            .find("amber-swift-owl")
            .and_then(|record| record.context)
            .expect("its context")
            .owed_files()
    };
    let file = |id: &str| sessions::LoadedFile {
        tree: TRUST.to_string(),
        path: "config.yaml".to_string(),
        content_id: id.to_string(),
    };
    project.run_book(
        &mut index,
        owed(TRUST, &loadout, &[("config.yaml", "trusted@3")]),
    );
    assert_eq!(owed_files(&index), vec![file("trusted@3")]);
    let delivered = wire(&sessions::RecordContextRedelivered {
        bundles: vec!["config".to_string()],
        cause: String::new(),
        size: 1,
        sha256: String::new(),
        carried_by: "UserPromptSubmit".to_string(),
        files: vec![file("trusted@3")],
    });
    project.run_book(&mut index, fact(FIRST, delivered, "reinject:trust:1"));
    assert!(owed_files(&index).is_empty());
    // Told again at the id already delivered: nothing is owed.
    project.run_book(
        &mut index,
        owed(TRUST, &loadout, &[("config.yaml", "trusted@3")]),
    );
    assert!(owed_files(&index).is_empty());
    // The next flip is a change of its own.
    project.run_book(
        &mut index,
        owed(TRUST, &loadout, &[("config.yaml", "untrusted@4")]),
    );
    assert_eq!(owed_files(&index), vec![file("untrusted@4")]);
}

/// A session's resource carries the agent, profiles and bundles (its tags) of the loadout its run recorded, for `ctxloom top`'s columns.
#[test]
fn test_a_session_resource_carries_the_agent_profiles_and_bundles_of_its_loadout() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    let bare = |index: &Index| {
        let projector = index.projector().index();
        let record = projector.find("amber-swift-owl").expect("the session");
        projector.resource(&record)
    };
    let before = bare(&index);
    assert!(before.agent.is_empty() && before.profiles.is_empty() && before.tags.is_empty());
    project.loaded(
        &mut index,
        FIRST,
        0,
        runs::Loadout {
            agent: "reviewer".to_string(),
            profiles: vec!["review".to_string()],
            bundles: vec!["team-rules".to_string(), "review-kit".to_string()],
            trees: Vec::new(),
            files: Vec::new(),
        },
    );
    let after = bare(&index);
    assert_eq!(after.agent, "reviewer");
    assert_eq!(after.profiles, vec!["review"]);
    assert_eq!(after.tags, vec!["team-rules", "review-kit"]);
}

/// An index of `n` sessions: the first owns the rest, and each holds a prompt.
fn owned_sessions(n: u8) -> Index {
    owned_sessions_in(n).1
}

/// [`owned_sessions`], with the project whose store it caught up from.
fn owned_sessions_in(n: u8) -> (Project, Index) {
    let owner = sessions::SessionRef {
        project_id: "calm-otter".to_string(),
        session: id_text(FIRST),
    };
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("boss"));
    project.run_book(&mut index, prompt(FIRST, "p1", "Lead"));
    for kid in 2..=n {
        project.run(
            &mut index,
            FIRST,
            sessions::LaunchChild {
                child_project_id: "calm-otter".to_string(),
                harp: String::new(),
                output_dir: "/work/out/kid".to_string(),
                child_session: id_text(kid),
                child_root: format!("/w/{kid}"),
                trust: sessions::TargetTrust {
                    same_project: true,
                    trusted: false,
                },
                delegation_limit: 255,
                requester: None,
                runtime: "host".to_string(),
                workspace: "none".to_string(),
                launch: Some(sessions::AgentLaunch::default()),
            },
        );
        project.run(
            &mut index,
            kid,
            MintSession {
                owner: Some(owner.clone()),
                depth: 1,
                ..mint(&format!("kid-{kid}"))
            },
        );
        project.run_book(&mut index, prompt(kid, "p1", "Work"));
    }
    (project, index)
}

/// What resourcing every session of an index of `n` does.
fn work_of_every_resource(n: u8) -> super::tally::Work {
    let index = owned_sessions(n);
    let held = index.projector().index();
    super::tally::take();
    for record in held.records() {
        held.resource(&record);
    }
    super::tally::take()
}

/// Resourcing every session for a `top` refresh does work that grows with the number of sessions, not with its square.
#[test]
fn resourcing_every_session_does_work_in_proportion_to_the_sessions() {
    let few = work_of_every_resource(16);
    let many = work_of_every_resource(32);
    assert!(
        many.records <= 2 * few.records + 2,
        "records built: {few:?} for 16, {many:?} for 32"
    );
    assert!(
        many.ids <= 2 * few.ids + 2,
        "ids rendered: {few:?} for 16, {many:?} for 32"
    );
}

/// A session's resource reads its transcript for the title but copies none of it.
#[test]
fn resourcing_a_session_copies_no_transcript() {
    let index = owned_sessions(4);
    let held = index.projector().index();
    let record = held.find_by_id(&id_text(FIRST)).unwrap();
    super::tally::take();
    let resource = held.resource(&record);
    assert_eq!(resource.summary, "Lead");
    assert_eq!(super::tally::take().cloned, 0);
}

/// Every row of `index` is what its session derives to fresh: its record
/// (bar the last capture, which no row carries), its resource and its
/// project's harp; and there is a row for each session, none other.
fn assert_rows_fresh(index: &Index) {
    let held = index.projector().index();
    let rows = held.rows();
    let records = held.records();
    assert_eq!(rows.len(), records.len(), "a row per session");
    for record in records {
        let row = rows.get(&record.id).expect("a row for every session");
        assert_eq!(row.resource, held.resource(&record), "{}", record.harp);
        assert_eq!(
            row.project_harp.as_deref(),
            held.project_harp(&record.project_id)
        );
        assert_eq!(
            row.record,
            SessionRecord {
                last_captured: None,
                ..record
            }
        );
    }
}

/// Reading every row under the index's lock copies a handle and builds no record or id, however many sessions there are.
#[test]
fn reading_the_rows_builds_nothing_however_many_sessions() {
    let index = owned_sessions(32);
    let held = index.projector().index();
    super::tally::take();
    let rows = held.rows();
    assert_eq!(super::tally::take(), super::tally::Work::default());
    assert_eq!(rows.len(), 32);
}

/// The work a fold of one prompt on one session does in an index of `n`.
fn work_of_one_fold(n: u8) -> super::tally::Work {
    let (mut project, mut index) = owned_sessions_in(n);
    super::tally::take();
    project.run_book(&mut index, prompt(n, "p2", "Again"));
    super::tally::take()
}

/// A fold rebuilds the rows of the session it touched and those naming it, not every row, so its work does not grow with the number of sessions.
#[test]
fn a_fold_does_work_independent_of_how_many_sessions_there_are() {
    let few = work_of_one_fold(8);
    let many = work_of_one_fold(32);
    assert_eq!(few, many, "work for 8 sessions, then 32");
    assert!(few.records > 0, "the touched row is rebuilt: {few:?}");
}

/// After every kind of change (mint, launch, child naming its owner, prompt, close, project named, child purged) each row equals what its session derives to fresh.
#[test]
fn every_row_is_its_sessions_fresh_derivation_after_each_change() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("boss"));
    assert_rows_fresh(&index);
    project.run(
        &mut index,
        FIRST,
        sessions::LaunchChild {
            child_project_id: "calm-otter".to_string(),
            harp: String::new(),
            output_dir: "/work/out/kid".to_string(),
            child_session: id_text(SECOND),
            child_root: "/work/proj".to_string(),
            trust: sessions::TargetTrust {
                same_project: true,
                trusted: true,
            },
            delegation_limit: 1,
            requester: None,
            runtime: "host".to_string(),
            workspace: "none".to_string(),
            launch: Some(sessions::AgentLaunch::default()),
        },
    );
    assert_rows_fresh(&index);
    project.run(
        &mut index,
        SECOND,
        MintSession {
            depth: 1,
            owner: Some(sessions::SessionRef {
                project_id: "calm-otter".to_string(),
                session: id_text(FIRST),
            }),
            ..mint("kid")
        },
    );
    assert_rows_fresh(&index);
    project.run_book(&mut index, prompt(SECOND, "p1", "Fix the build"));
    assert_rows_fresh(&index);
    project.run(
        &mut index,
        SECOND,
        sessions::CloseSession {
            cause: "done".to_string(),
            requester: None,
            idle: None,
        },
    );
    assert_rows_fresh(&index);
    hand(index.projector(), project_book(Some("calm"), 1));
    assert_rows_fresh(&index);
    {
        let held = index.projector().index();
        let rows = held.rows();
        assert_eq!(
            rows[&id_text(FIRST)].resource.children,
            ["projects/calm-otter/sessions/kid"],
            "the owner's row names its child by the project's harp"
        );
    }
    project.purge(SECOND);
    project.catch_up(&mut index);
    assert_rows_fresh(&index);
}

/// The index's rows revision now.
fn revision(index: &Index) -> u64 {
    use held_projection::Model as _;
    index.projector().index().revision()
}

/// A fold that changes no row, such as a transcript line past the first prompt, leaves the rows' revision, so a view of the rows is not woken.
#[test]
fn a_transcript_only_fold_leaves_the_rows_revision() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run_book(&mut index, prompt(FIRST, "p1", "Lead"));
    let at = revision(&index);
    project.run_book(&mut index, words(FIRST, "p1", 0, "working on it"));
    project.run_book(&mut index, prompt(FIRST, "p2", "And then"));
    assert_eq!(revision(&index), at);
}

/// A fold that changes a row (a mint, the first prompt that sets the summary, a close) moves the rows' revision.
#[test]
fn a_fold_that_changes_a_row_moves_the_rows_revision() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    let mut at = revision(&index);
    let mut moved = |index: &Index, what: &str| {
        let now = revision(index);
        assert!(now > at, "{what} moved no revision");
        at = now;
    };
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    moved(&index, "a mint");
    project.run_book(&mut index, prompt(FIRST, "p1", "Lead"));
    moved(&index, "the first prompt");
    project.run(
        &mut index,
        FIRST,
        sessions::CloseSession {
            cause: "done".to_string(),
            requester: None,
            idle: None,
        },
    );
    moved(&index, "a close");
}

/// A listing reads how big a session's transcript prints and whether it holds one from running values, cloning no entry.
#[test]
fn a_sessions_capture_is_read_without_cloning_its_transcript() {
    let index = owned_sessions(4);
    let held = index.projector().index();
    super::tally::take();
    let captured = held.captured(&id_text(FIRST)).expect("a capture");
    assert_eq!(super::tally::take().cloned, 0);
    let entries = held.transcript(&id_text(FIRST)).unwrap();
    assert_eq!(captured.bytes, super::printed_bytes(&entries));
}

/// A session with no capture event has no capture size, however it is asked.
#[test]
fn a_session_with_no_capture_has_no_captured_size() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    assert_eq!(index.projector().index().captured(&id_text(FIRST)), None);
}

/// The running printed size equals the printed size of the entries however many arrive, and each session's size is its own.
#[test]
fn the_running_printed_size_equals_printed_bytes_after_several_appends() {
    let mut project = Project::new();
    let mut index = SessionIndex::catch_up();
    project.run(&mut index, FIRST, mint("amber-swift-owl"));
    project.run(&mut index, SECOND, mint("brisk-copper-moth"));
    project.run_book(&mut index, prompt(SECOND, "p1", "another"));
    for (n, text) in ["Fix the build", "then \"quote\" it", "na\u{ef}ve \u{2713}"]
        .iter()
        .enumerate()
    {
        let prompt_id = format!("p{n}");
        project.run_book(&mut index, prompt(FIRST, &prompt_id, text));
        project.run_book(&mut index, words(FIRST, &prompt_id, 0, "Done."));
        project.run_book(&mut index, turn_end(FIRST, &prompt_id));
        let held = index.projector().index();
        for id in [FIRST, SECOND] {
            let entries = held.transcript(&id_text(id)).unwrap();
            assert_eq!(
                held.captured(&id_text(id)).unwrap().bytes,
                super::printed_bytes(&entries)
            );
        }
    }
}

#[path = "stored.test.rs"]
mod kept;
