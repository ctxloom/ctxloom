//! A session on angzarr-embedded, driven through its kernel exactly as the
//! binary drives it: `Kernel::handle` over angzarr-ports' in-memory store
//! (angzarr-embedded's test support, `Harness`). The rules are Go's, from
//! `internal/core/sessions` (release/0.7): each test names the Go test or
//! condition it ports, or says it is design.

use std::collections::BTreeMap;

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{Harness, Samples};
use angzarr_embedded::v1::{
    command_page, CommandBook, CommandPage, Cover, EventPage, Fact, FactOrigin, Uuid,
};
use angzarr_embedded::{Any, Failure, Payload, Registry, Timestamp};
use coded_diagnostic::{Arg, Diagnostic};

use crate::{
    AdoptRotations, BindEngineSession, EndRecorded, EngineSessionBound, KeptChanged, MintSession,
    Origin, RecordEnd, Rotation, SessionAggregate, SessionCommand, SessionEvent, SessionRejection,
    SessionState, SetKept, SESSION_DOMAIN,
};

pub(crate) const HARP: &str = "amber-swift-owl";

/// What a diagnostic says: its key and its args, each as text, by name
/// (decision 14.37: a key and a map, never English).
pub(crate) type Said = (String, BTreeMap<String, String>);

/// The domain's rejection a typed refusal is, by its type.
fn refused(rejected: &angzarr_embedded::Rejected) -> SessionRejection {
    let typed = rejected
        .rejection::<angzarr_embedded::markup::TypedRefusal>()
        .expect("a typed refusal");
    SessionRejection::try_from(typed).expect("a refusal of this domain")
}

pub(crate) fn said(diagnostic: &dyn Diagnostic) -> Said {
    let args = diagnostic
        .args()
        .into_iter()
        .map(|(name, arg)| {
            let text = match arg {
                Arg::Int(n) => n.to_string(),
                Arg::Uint(n) => n.to_string(),
                Arg::Str(s) => s,
                Arg::Nested(cause) => cause.code().to_string(),
            };
            (name.to_string(), text)
        })
        .collect();
    (diagnostic.code().to_string(), args)
}

fn at(seconds: i64) -> Timestamp {
    Timestamp { seconds, nanos: 0 }
}

fn cover() -> Cover {
    Cover {
        domain: SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([7; 16])),
        edition: None,
    }
}

/// One project's store holding one session's stream, through
/// angzarr-embedded's test support: the kernel over an in-memory store, each
/// command one second after the last (from second 101).
pub(crate) struct Session {
    harness: Harness<SessionAggregate>,
}

impl Session {
    pub(crate) fn new() -> Session {
        let mut registry = Registry::new();
        registry
            .aggregate::<SessionAggregate>(SessionAggregate::default)
            .unwrap();
        Session {
            harness: Harness::new(registry, cover()).with_samples(Samples::starting_at(100)),
        }
    }

    /// A session minted at second 101.
    pub(crate) fn minted() -> Session {
        let mut session = Session::new();
        session.run(mint(HARP)).unwrap();
        session
    }

    /// Run `command` one second after the last: the events it committed, or
    /// its refusal as said.
    pub(crate) fn run(
        &mut self,
        command: impl Into<SessionCommand>,
    ) -> Result<Vec<SessionEvent>, Said> {
        match self.harness.when(command).result() {
            Ok(events) => Ok(events),
            Err(Failure::Rejected(rejected)) => Err(said(&refused(&rejected))),
            Err(other) => panic!("not a rejection: {other:?}"),
        }
    }

    /// Record a bind as the hook delivers it: the fact book `bind_book` builds,
    /// with its `bind:<session>:<native_id>` external id (owner ruling
    /// 2026-11-04, S5 review item 8). A fact is never refused.
    pub(crate) fn bound(&mut self, bind: BindEngineSession) -> Result<Vec<SessionEvent>, Said> {
        let book = crate::bind_book(cover(), &bind);
        // A repeat of the same id is answered DUPLICATE: nothing new recorded.
        match self
            .harness
            .when_book(book)
            .handled()
            .expect("a fact is never refused")
        {
            angzarr_embedded::Handled::Applied(recorded) => Ok(recorded
                .books()
                .iter()
                .filter(|book| book.cover.as_ref() == Some(&cover()))
                .flat_map(|book| &book.pages)
                .map(|page| SessionEvent::from_any(event_any(page)).unwrap())
                .collect()),
            _ => Ok(Vec::new()),
        }
    }

    /// Record `fact` as the listener delivers one: a Fact body with its
    /// derived `external_id` (S5). The events it recorded, or none for a
    /// fact that records nothing.
    pub(crate) fn fact(
        &mut self,
        fact: impl DomainMessage,
        external_id: &str,
    ) -> Vec<SessionEvent> {
        let book = CommandBook {
            cover: Some(cover()),
            page: Some(CommandPage {
                body: Some(command_page::Body::Fact(Fact {
                    payload: Some(Any::from_msg(&fact.to_wire()).unwrap()),
                    origin: Some(FactOrigin {
                        external_id: external_id.to_string(),
                        description: String::new(),
                    }),
                })),

                ..CommandPage::default()
            }),
        };
        // A redelivery is answered DUPLICATE: nothing new recorded.
        match self
            .harness
            .when_book(book)
            .handled()
            .expect("a fact is never refused")
        {
            angzarr_embedded::Handled::Applied(recorded) => recorded
                .books()
                .iter()
                .filter(|book| book.cover.as_ref() == Some(&cover()))
                .flat_map(|book| &book.pages)
                .map(|page| SessionEvent::from_any(event_any(page)).unwrap())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Send `command` under the command id keyed `key` (`crate::keyed_book`):
    /// the events it recorded, `None` for a DUPLICATE, or its refusal.
    pub(crate) fn keyed(
        &mut self,
        command: &impl DomainMessage,
        key: &str,
    ) -> Result<Option<Vec<SessionEvent>>, Said> {
        let book = crate::keyed_book(cover(), command, key);
        match self.harness.when_book(book).handled() {
            Ok(angzarr_embedded::Handled::Applied(recorded)) => Ok(Some(
                recorded
                    .books()
                    .iter()
                    .filter(|book| book.cover.as_ref() == Some(&cover()))
                    .flat_map(|book| &book.pages)
                    .map(|page| SessionEvent::from_any(event_any(page)).unwrap())
                    .collect(),
            )),
            Ok(angzarr_embedded::Handled::Duplicate(..)) => Ok(None),
            Err(Failure::Rejected(rejected)) => Err(said(&refused(&rejected))),
            Err(other) => panic!("not a rejection: {other:?}"),
        }
    }

    /// Purge the stream as the daemon's destroy does: its events go and a
    /// tombstone is appended at its head.
    pub(crate) fn purge(&self) -> u64 {
        use angzarr_embedded::{EventStore, Purge, StreamRef};
        let cover = cover();
        let stream = StreamRef::try_from(&cover).unwrap();
        let store = self.harness.store().inner();
        let head = angzarr_embedded::testing::block_on_ready(EventStore::head(store, stream))
            .unwrap()
            .next_sequence;
        angzarr_embedded::testing::block_on_ready(Purge::purge(store, stream, head)).unwrap()
    }

    /// The pages stored, oldest first.
    pub(crate) fn pages(&self) -> Vec<EventPage> {
        self.harness.pages()
    }

    /// The session, replayed from the store as the next process would.
    pub(crate) fn state(&self) -> SessionState {
        self.harness.state().state().clone()
    }

    /// The aggregate, replayed from the store as the next process would.
    pub(crate) fn aggregate(&self) -> SessionAggregate {
        self.harness.state()
    }

    /// The harness: its store and stream, for what a test reads of them.
    pub(crate) fn harness(&self) -> &Harness<SessionAggregate> {
        &self.harness
    }

    /// The stream holds `events` already (stored before: a retired event).
    pub(crate) fn given<const N: usize>(&mut self, events: [SessionEvent; N]) {
        self.harness.given(events);
    }
}

pub(crate) fn mint(harp: &str) -> MintSession {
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

fn bind(native_id: &str, transcript_path: &str) -> BindEngineSession {
    BindEngineSession {
        native_id: native_id.to_string(),
        transcript_path: transcript_path.to_string(),
        engine_version: None,
    }
}

fn rotation(native_id: &str, transcript_path: &str, rotated_at: Timestamp) -> Rotation {
    Rotation {
        native_id: native_id.to_string(),
        transcript_path: transcript_path.to_string(),
        rotated_at: Some(rotated_at),
    }
}

// ------------------------------------------------------------------- mint

/// Go: `AssignHarp` records the project dir and the backend; the output dir is
/// recorded at the mint, absolute; the start is `time.Now()`, here the
/// context's `recorded_at`, the one instant the application sampled.
#[test]
fn a_mint_records_the_session_at_the_sampled_instant() {
    let mut session = Session::new();
    let events = session.run(mint(HARP)).unwrap();
    // Updated per the owner ruling 2026-11-04 (S5 review Q1 (b)): a mint now
    // emits [SessionMinted, IncarnationOwed{1}], not [SessionMinted] alone.
    let [SessionEvent::SessionMinted(minted), SessionEvent::IncarnationOwed(_)] = events.as_slice()
    else {
        panic!("SessionMinted then IncarnationOwed, not {events:?}");
    };
    assert_eq!(minted.harp, HARP);
    assert_eq!(
        minted.started_at, None,
        "the event copies no instant: its page's recorded_at is the start"
    );
    let state = session.state();
    assert_eq!(state.harp, HARP);
    assert_eq!(state.project_id, "calm-otter");
    assert_eq!(state.project_dir, "/work/proj");
    assert_eq!(
        state.output_dir,
        "/home/Documents/ctxloom/proj/amber-swift-owl"
    );
    assert_eq!(state.engine, "claude-code");
    assert_eq!(state.origin, Some(Origin::Session));
    assert_eq!(state.started_at, at(101));
    assert!(state.native_id.is_empty(), "pending until the engine binds");
    assert!(!state.kept);
    assert_eq!(state.ended_at, None);
}

/// The importer mints a session Go started long ago: Go's `started_at`, read in
/// preference to the instant of the import (design: plan 9).
#[test]
fn a_mint_that_carries_a_start_is_started_then() {
    let mut session = Session::new();
    let started = at(1_700_000_000);
    session
        .run(MintSession {
            started_at: Some(started),
            ..mint(HARP)
        })
        .unwrap();
    assert_eq!(session.state().started_at, started);
}

/// Go: `harp.Validate` is the rule for every name that becomes a path component.
#[test]
fn a_mint_with_a_harp_that_cannot_be_a_name_is_refused_and_records_nothing() {
    let mut session = Session::new();
    let refusal = session.run(mint("../etc")).unwrap_err();
    assert_eq!(
        refusal,
        said(&SessionRejection::HarpInvalid {
            harp: "../etc".to_string(),
            reason: "separator".to_string(),
        })
    );
    assert!(session.pages().is_empty(), "a refusal records nothing");
}

// ------------------------------------------------------------------- bind

/// Go: TestBindSession_FillsPendingEntry.
#[test]
fn a_bind_fills_the_pending_session() {
    let mut session = Session::minted();
    let events = session
        .bound(bind("session-uuid-123", "/tmp/transcript.jsonl"))
        .unwrap();
    let [SessionEvent::EngineSessionBound(bound)] = events.as_slice() else {
        panic!("one EngineSessionBound, not {events:?}");
    };
    assert_eq!(bound.displaced, None, "the first bind displaces nothing");
    let state = session.state();
    assert_eq!(state.native_id, "session-uuid-123");
    assert_eq!(state.transcript_path, "/tmp/transcript.jsonl");
    assert!(state.rotations.is_empty());
}

/// Go: TestBindSession_Idempotent. A repeat of the bound id records nothing:
/// the hook fires again on every resume.
#[test]
fn a_bind_of_the_bound_id_records_nothing() {
    let mut session = Session::minted();
    session.bound(bind("uuid-1", "/t1")).unwrap();
    let before = session.pages().len();
    let events = session.bound(bind("uuid-1", "/t1")).unwrap();
    assert!(events.is_empty());
    assert_eq!(session.pages().len(), before);
    assert!(
        session.state().rotations.is_empty(),
        "an idempotent rebind never appends a rotation (Go: TestBindSession_IdempotentRebindNeverAppendsRotation)"
    );
}

/// Go: TestBindSession_RotationRepointsTheBinding. A new id that arrives with a
/// transcript is the engine rotating its transcript under a live process
/// (claude-code's /clear): the binding follows it and the displaced one is kept
/// in the lineage, stamped when it was displaced.
#[test]
fn a_bind_of_a_new_id_with_a_transcript_rotates_and_keeps_the_displaced_binding() {
    let mut session = Session::minted();
    session.bound(bind("first-id", "/orig")).unwrap();
    let events = session.bound(bind("second-id", "/new")).unwrap();
    let [SessionEvent::EngineSessionBound(bound)] = events.as_slice() else {
        panic!("one EngineSessionBound, not {events:?}");
    };
    let displaced = bound.displaced.as_ref().expect("the displaced binding");
    assert_eq!(
        (
            displaced.native_id.as_str(),
            displaced.transcript_path.as_str()
        ),
        ("first-id", "/orig")
    );
    let state = session.state();
    assert_eq!(state.native_id, "second-id", "rotation re-points the id");
    assert_eq!(state.transcript_path, "/new", "and the transcript");
    assert_eq!(state.rotations.len(), 1);
    assert_eq!(state.rotations[0].native_id, "first-id");
    assert_eq!(state.rotations[0].transcript_path, "/orig");
    assert_eq!(
        state.rotations[0].rotated_at,
        Some(at(103)),
        "stamped with the instant it was displaced"
    );
}

/// Go: TestBindSession_MultipleRotationsAppendOldestFirst.
#[test]
fn rotations_accumulate_oldest_first() {
    let mut session = Session::minted();
    for (id, path) in [("id-1", "/t1"), ("id-2", "/t2"), ("id-3", "/t3")] {
        session.bound(bind(id, path)).unwrap();
    }
    let state = session.state();
    assert_eq!(state.native_id, "id-3");
    let lineage: Vec<(&str, &str)> = state
        .rotations
        .iter()
        .map(|r| (r.native_id.as_str(), r.transcript_path.as_str()))
        .collect();
    assert_eq!(lineage, [("id-1", "/t1"), ("id-2", "/t2")]);
}

/// Go: TestBindSession_IDOnlyBindNeverDisplacesALiveBinding. A binder that
/// knows an id but names no transcript (the compactor's backstop) must never
/// displace what the SessionStart hook established.
#[test]
fn a_bind_of_a_new_id_with_no_transcript_never_displaces_the_binding() {
    let mut session = Session::minted();
    session.bound(bind("first-id", "/orig")).unwrap();
    let before = session.pages().len();
    let events = session.bound(bind("stale-id", "")).unwrap();
    assert!(events.is_empty());
    assert_eq!(session.pages().len(), before);
    let state = session.state();
    assert_eq!(state.native_id, "first-id");
    assert_eq!(state.transcript_path, "/orig");
    assert!(state.rotations.is_empty());
}

/// Go: BindSession short-circuits when both are empty, "the ordinary shape of
/// a hook payload that carried no session identifier at all".
#[test]
fn a_bind_naming_neither_an_id_nor_a_transcript_records_nothing() {
    let mut session = Session::minted();
    let before = session.pages().len();
    assert!(session.bound(bind("", "")).unwrap().is_empty());
    assert_eq!(session.pages().len(), before);
}

/// Go: BindSession on an unbound entry sets the transcript path when the id is
/// empty ("if transcriptPath != ''").
#[test]
fn a_bind_of_a_transcript_alone_binds_the_transcript() {
    let mut session = Session::minted();
    session.bound(bind("", "/t0")).unwrap();
    let state = session.state();
    assert_eq!(state.native_id, "");
    assert_eq!(state.transcript_path, "/t0");
}

/// Go: BindSession records the engine's version only with `RecordEngineVersion`;
/// here it rides the bind that learned it, and an empty one never blanks it.
#[test]
fn a_bind_records_the_engine_version_and_a_later_one_without_it_keeps_it() {
    let mut session = Session::minted();
    session
        .bound(BindEngineSession {
            engine_version: Some("2.1.229 (Claude Code)".to_string()),
            ..bind("id-1", "/t1")
        })
        .unwrap();
    assert_eq!(session.state().engine_version, "2.1.229 (Claude Code)");
    session.bound(bind("id-2", "/t2")).unwrap();
    assert_eq!(session.state().engine_version, "2.1.229 (Claude Code)");
}

/// Go: TestBindSession_UnknownHarpErrors. Updated per the owner ruling
/// 2026-11-04 (S5 review item 8): a bind is a fact now, never refused, so a
/// bind on a stream holding no session records nothing.
#[test]
fn a_bind_on_a_stream_holding_no_session_records_nothing() {
    let mut session = Session::new();
    assert!(session.bound(bind("uuid", "/t")).unwrap().is_empty());
    assert!(session.pages().is_empty());
}

/// NEW-DESIGN, owner ruling 2026-11-04 (S5 review item 8; plan 3.1/4.3): the
/// bind is a fact whose external_id is `bind:<session>:<native_id>`, recorded on
/// the event's meta, and the same bind again is answered DUPLICATE.
#[test]
fn a_bind_fact_carries_its_external_id_and_a_repeat_is_a_duplicate() {
    let mut session = Session::minted();
    session.bound(bind("uuid-1", "/t1")).unwrap();
    let origin = session
        .pages()
        .last()
        .and_then(|page| page.meta.clone())
        .and_then(|meta| match meta.causation {
            Some(angzarr_embedded::v1::event_meta::Causation::Fact(cause)) => cause.origin,
            _ => None,
        })
        .expect("the event records its fact origin");
    assert_eq!(
        origin.external_id,
        "bind:07070707-0707-0707-0707-070707070707:uuid-1"
    );
    let again = crate::bind_book(cover(), &bind("uuid-1", "/t1"));
    let handled = session.harness.when_book(again).handled().unwrap();
    assert!(matches!(handled, angzarr_embedded::Handled::Duplicate(..)));
}

/// NEW-DESIGN (same ruling): a bind that names no native id is keyed by its
/// transcript, so two different transcript-only binds are not one id.
#[test]
fn a_transcript_only_bind_is_identified_by_its_transcript() {
    let book = |path: &str| crate::bind_book(cover(), &bind("", path));
    let id = |b: angzarr_embedded::v1::CommandBook| match b.page.unwrap().body.unwrap() {
        angzarr_embedded::v1::command_page::Body::Fact(fact) => fact.origin.unwrap().external_id,
        other => panic!("not a fact: {other:?}"),
    };
    assert_eq!(
        id(book("/t0")),
        "bind:07070707-0707-0707-0707-070707070707:path:/t0"
    );
    assert_ne!(id(book("/t0")), id(book("/t1")));
}

/// An engine version given empty never blanks the one held.
#[test]
fn a_bind_naming_an_empty_engine_version_keeps_the_one_held() {
    let mut session = Session::minted();
    session
        .bound(BindEngineSession {
            engine_version: Some("2.1".to_string()),
            ..bind("id-1", "/t1")
        })
        .unwrap();
    session
        .bound(BindEngineSession {
            engine_version: Some(String::new()),
            ..bind("id-2", "/t2")
        })
        .unwrap();
    assert_eq!(session.state().engine_version, "2.1");
}

/// A repeat of a transcript-only bind (an unbound session) changes nothing.
#[test]
fn a_repeat_of_a_transcript_only_bind_records_nothing() {
    let mut session = Session::minted();
    session.bound(bind("", "/t0")).unwrap();
    let before = session.pages().len();
    assert!(session.bound(bind("", "/t0")).unwrap().is_empty());
    assert!(
        session.bound(bind("id-1", "")).unwrap().len() == 1,
        "an id alone binds an unbound session"
    );
    assert_eq!(session.pages().len(), before + 1);
    assert_eq!(
        session.state().transcript_path,
        "/t0",
        "and keeps the transcript"
    );
}

// ------------------------------------------------------------------ adopt

/// One adopt naming a session twice records it once.
#[test]
fn an_adopt_naming_a_session_twice_records_it_once() {
    let mut session = Session::minted();
    let events = adopted(
        &mut session,
        vec![rotation("id-1", "/a", at(5)), rotation("id-1", "/b", at(6))],
    );
    let [SessionEvent::SessionAdopted(event)] = events.as_slice() else {
        panic!("one SessionAdopted, not {events:?}");
    };
    assert_eq!(event.rotations.len(), 1);
    assert_eq!(session.state().rotations.len(), 1);
}

fn adopted(session: &mut Session, rotations: Vec<Rotation>) -> Vec<SessionEvent> {
    session.run(AdoptRotations { rotations }).unwrap()
}

/// Go: TestAppendRotations_InsertsBeforeExistingByRotatedAt. The adopted
/// rotation is chronologically earliest, so it sorts first; the live binding
/// is untouched.
#[test]
fn an_adopted_rotation_is_ordered_by_when_it_rotated() {
    let mut session = Session::minted();
    session.bound(bind("id-2", "/t2")).unwrap();
    session.bound(bind("id-3", "/t3")).unwrap();
    adopted(&mut session, vec![rotation("id-1", "/t1", at(5))]);
    let state = session.state();
    let ids: Vec<&str> = state
        .rotations
        .iter()
        .map(|r| r.native_id.as_str())
        .collect();
    assert_eq!(ids, ["id-1", "id-2"]);
    assert_eq!(state.native_id, "id-3", "the live binding is untouched");
}

/// Go: TestAppendRotations_SkipsSessionIDAlreadyInLineage.
#[test]
fn an_adopt_skips_what_the_lineage_already_holds() {
    let mut session = Session::minted();
    session.bound(bind("id-1", "/t1")).unwrap();
    session.bound(bind("id-2", "/t2")).unwrap();
    let events = adopted(
        &mut session,
        vec![
            rotation("id-1", "/t1", at(500)),
            rotation("id-2", "/t2", at(500)),
            rotation("id-3", "/t3", at(500)),
        ],
    );
    let [SessionEvent::SessionAdopted(event)] = events.as_slice() else {
        panic!("one SessionAdopted, not {events:?}");
    };
    let recorded: Vec<&str> = event
        .rotations
        .iter()
        .map(|r| r.native_id.as_str())
        .collect();
    assert_eq!(recorded, ["id-3"], "only the genuinely new rotation");
    let state = session.state();
    let mut ids: Vec<&str> = state
        .rotations
        .iter()
        .map(|r| r.native_id.as_str())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["id-1", "id-3"]);
}

/// Go: TestAppendRotations_EmptyIsANoOp, and the repeat adopt "a safe no-op
/// rather than a duplicate-lineage hazard".
#[test]
fn an_adopt_of_nothing_new_records_nothing() {
    let mut session = Session::minted();
    let before = session.pages().len();
    assert!(adopted(&mut session, Vec::new()).is_empty());
    adopted(&mut session, vec![rotation("id-1", "/t1", at(5))]);
    let after_first = session.pages().len();
    assert!(adopted(&mut session, vec![rotation("id-1", "/t1", at(5))]).is_empty());
    assert_eq!(session.pages().len(), after_first);
    assert_eq!(after_first, before + 1);
}

/// Go: TestAppendRotations_UnknownHarpErrors.
#[test]
fn an_adopt_on_a_stream_holding_no_session_is_refused() {
    let mut session = Session::new();
    assert_eq!(
        session
            .run(AdoptRotations {
                rotations: vec![rotation("x", "", at(1))]
            })
            .unwrap_err(),
        said(&SessionRejection::NoSession)
    );
}

// ------------------------------------------------------------------- keep

/// Go: SetKeep: "Idempotent: an unchanged mark is not rewritten."
#[test]
fn keep_marks_and_unmarks_and_records_only_a_change() {
    let mut session = Session::minted();
    let events = session.run(SetKept { kept: true }).unwrap();
    assert_eq!(
        events,
        [SessionEvent::KeptChanged(KeptChanged { kept: true })]
    );
    assert!(session.state().kept);
    let before = session.pages().len();
    assert!(session.run(SetKept { kept: true }).unwrap().is_empty());
    assert_eq!(
        session.pages().len(),
        before,
        "an unchanged mark records nothing"
    );
    session.run(SetKept { kept: false }).unwrap();
    assert!(!session.state().kept);
    assert!(session.run(SetKept { kept: false }).unwrap().is_empty());
}

// ------------------------------------------------------------------ title

fn title(text: &str) -> crate::SetSessionTitle {
    crate::SetSessionTitle {
        title: text.to_string(),
        requester: None,
    }
}

/// S55 (owner, 2026-11-12, slice 2): `session title` sets the title; the
/// harp, the name and every place keyed by them stay as they were.
#[test]
fn a_title_is_recorded_and_the_harp_and_places_are_untouched() {
    let mut session = Session::minted();
    let held = session.state();
    let events = session.run(title("the auth refactor")).unwrap();
    assert_eq!(
        events,
        [SessionEvent::TitleSet(crate::TitleSet {
            title: "the auth refactor".to_string(),
            generated: false,
        })]
    );
    let state = session.state();
    assert_eq!(state.title, "the auth refactor");
    assert_eq!(
        SessionState {
            title: String::new(),
            titled: false,
            ..state
        },
        held,
        "nothing but the title changed"
    );
}

/// Setting the title already held records nothing, and an empty title clears
/// it, except where there was no title to clear.
#[test]
fn the_title_held_again_records_nothing_and_an_empty_one_clears_it() {
    let mut session = Session::minted();
    session.run(title("the auth refactor")).unwrap();
    let before = session.pages().len();
    assert!(session.run(title("the auth refactor")).unwrap().is_empty());
    assert_eq!(session.pages().len(), before);
    assert_eq!(session.run(title("")).unwrap().len(), 1);
    assert_eq!(session.state().title, "");
    assert!(
        Session::minted().run(title("")).unwrap().is_empty(),
        "no title, cleared, is no change"
    );
}

/// A title is free text that a harp's rules could never allow.
#[test]
fn a_title_is_free_text_a_harp_could_never_be() {
    let mut session = Session::minted();
    let text = "auth: the / refactor, part 2 \u{2014} long enough to pass any harp's bound";
    session.run(title(text)).unwrap();
    assert_eq!(session.state().title, text);
    assert_eq!(session.state().harp, HARP);
}

/// A title on a stream with no session is refused.
#[test]
fn a_title_on_a_stream_with_no_session_is_refused() {
    assert_eq!(
        Session::new().run(title("x")).unwrap_err(),
        said(&SessionRejection::NoSession)
    );
}

// -------------------------------------------------- generated titles

fn suggest(text: &str, run: &str) -> crate::SuggestTitle {
    crate::SuggestTitle {
        title: text.to_string(),
        run: run.to_string(),
    }
}

/// A suggested title on an untitled session is recorded as a generated title.
#[test]
fn a_suggested_title_is_recorded_on_an_untitled_session() {
    let mut session = Session::minted();
    let events = session
        .run(suggest("Fixing the auth refactor", "r1"))
        .unwrap();
    assert_eq!(
        events,
        [SessionEvent::TitleSet(crate::TitleSet {
            title: "Fixing the auth refactor".to_string(),
            generated: true,
        })]
    );
    let state = session.state();
    assert_eq!(state.title, "Fixing the auth refactor");
    assert!(state.titled && state.title_generated);
}

/// A suggestion arriving after the user renamed the session records nothing, so
/// a generated title never overwrites an explicit one.
#[test]
fn a_suggested_title_loses_to_an_earlier_rename() {
    let mut session = Session::minted();
    session.run(title("mine")).unwrap();
    let before = session.pages().len();
    assert!(session.run(suggest("theirs", "r1")).unwrap().is_empty());
    assert_eq!(session.pages().len(), before);
    assert_eq!(session.state().title, "mine");
    assert!(!session.state().title_generated);
}

/// A rename after a generated title overwrites it and makes the title explicit.
#[test]
fn a_rename_after_a_generated_title_overwrites_it() {
    let mut session = Session::minted();
    session.run(suggest("generated", "r1")).unwrap();
    session.run(title("mine")).unwrap();
    let state = session.state();
    assert_eq!(state.title, "mine");
    assert!(state.titled && !state.title_generated);
}

/// Renaming to the very text that was generated still records the rename and
/// marks the title explicit.
#[test]
fn a_rename_to_the_generated_text_makes_it_explicit() {
    let mut session = Session::minted();
    session.run(suggest("same", "r1")).unwrap();
    assert_eq!(session.run(title("same")).unwrap().len(), 1);
    assert!(!session.state().title_generated);
}

/// A suggestion arriving after the user cleared the title records nothing,
/// because the clear counts as the user's decision.
#[test]
fn a_suggested_title_after_a_user_clear_records_nothing() {
    let mut session = Session::minted();
    session.run(title("mine")).unwrap();
    session.run(title("")).unwrap();
    assert!(session.state().titled);
    assert!(session.run(suggest("late", "r1")).unwrap().is_empty());
    assert_eq!(session.state().title, "");
}

/// A suggestion that is empty or only quotes and whitespace records nothing and
/// leaves the session untitled.
#[test]
fn an_unusable_suggestion_records_nothing() {
    let mut session = Session::minted();
    assert!(session.run(suggest("", "r1")).unwrap().is_empty());
    assert!(session.run(suggest("  \n\"\"  ", "r2")).unwrap().is_empty());
    assert!(!session.state().titled);
}

/// A suggested title on a stream with no session is refused.
#[test]
fn a_suggested_title_on_a_stream_with_no_session_is_refused() {
    assert_eq!(
        Session::new().run(suggest("x", "r1")).unwrap_err(),
        said(&SessionRejection::NoSession)
    );
}

fn retitle(id: &str) -> crate::RequestRetitle {
    crate::RequestRetitle {
        id: id.to_string(),
        requester: None,
    }
}

/// A retitle request lets the next suggestion replace even an explicit title,
/// once; the request is answered once.
#[test]
fn a_retitle_of_a_titled_session_is_replaced_by_the_suggestion() {
    let mut session = Session::minted();
    session.run(title("mine")).unwrap();
    assert!(session.run(suggest("early", "r0")).unwrap().is_empty());
    session.run(retitle("q1")).unwrap();
    assert_eq!(session.state().retitle, "q1");
    let events = session.run(suggest("Fresh title", "r1")).unwrap();
    assert_eq!(events.len(), 1);
    let state = session.state();
    assert_eq!(state.title, "Fresh title");
    assert!(state.title_generated && state.retitle.is_empty());
    assert!(
        session.run(suggest("again", "r2")).unwrap().is_empty(),
        "the request is answered once"
    );
}

/// A rename made after a retitle request cancels the request, so the late
/// suggestion records nothing.
#[test]
fn a_rename_made_after_the_retitle_request_wins_over_its_answer() {
    let mut session = Session::minted();
    session.run(suggest("generated", "r0")).unwrap();
    session.run(retitle("q1")).unwrap();
    session.run(title("mine")).unwrap();
    assert!(session.state().retitle.is_empty());
    assert!(session.run(suggest("late", "r1")).unwrap().is_empty());
    assert_eq!(session.state().title, "mine");
}

/// The same retitle request again records nothing, and one on a stream with no
/// session is refused.
#[test]
fn the_same_retitle_request_again_records_nothing_and_a_dead_stream_refuses() {
    let mut session = Session::minted();
    assert_eq!(session.run(retitle("q1")).unwrap().len(), 1);
    assert!(session.run(retitle("q1")).unwrap().is_empty());
    assert_eq!(
        Session::new().run(retitle("q1")).unwrap_err(),
        said(&SessionRejection::NoSession)
    );
}

/// A mint carrying a title holds it as an explicit title, so a later suggestion
/// records nothing.
#[test]
fn a_mint_with_a_title_holds_it_and_is_titled() {
    let mut session = Session::new();
    session
        .run(MintSession {
            title: Some("init: setup".to_string()),
            ..mint(HARP)
        })
        .unwrap();
    let state = session.state();
    assert_eq!(state.title, "init: setup");
    assert!(state.titled && !state.title_generated);
    assert!(session.run(suggest("later", "r1")).unwrap().is_empty());
}

/// A mint with no title leaves the session untitled.
#[test]
fn a_mint_without_a_title_is_untitled() {
    let session = Session::minted();
    assert!(!session.state().titled);
    assert_eq!(session.state().title, "");
}

/// A stored title-set event from before generated titles existed reads as an
/// explicit title.
#[test]
fn a_legacy_title_set_reads_as_explicit() {
    let mut state = SessionState::default();
    crate::apply(
        &mut state,
        &SessionEvent::TitleSet(crate::TitleSet {
            title: "old".to_string(),
            ..Default::default()
        }),
        at(1),
    );
    assert_eq!(state.title, "old");
    assert!(state.titled && !state.title_generated);
}

// ------------------------------------------------------------------- end

/// Go: MarkEnded sets EndedAt. PROVISIONAL: the importer's record of Go's
/// ended_at (plan 9, open).
#[test]
fn an_end_fact_records_when_the_last_run_ended() {
    let mut session = Session::minted();
    let events = session.run(RecordEnd { at: at(900) }).unwrap();
    assert_eq!(
        events,
        [SessionEvent::EndRecorded(EndRecorded { at: at(900) })]
    );
    assert_eq!(session.state().ended_at, Some(at(900)));
}

// ------------------------------------------------------------------ wire

/// The session state, with its lineage, kept mark and lifeline, survives its
/// wire form.
#[test]
fn the_state_round_trips_through_its_wire_form() {
    // Updated per the owner rulings 2026-11-04 (S5 review Q1, Q2): the wire
    // state now carries the lifeline and the depth the mint records.
    let mut session = Session::minted();
    session.bound(bind("id-1", "/t1")).unwrap();
    session.bound(bind("id-2", "/t2")).unwrap();
    session.run(SetKept { kept: true }).unwrap();
    let state = session.state();
    let wire = sessions_proto::v1::SessionState::from(state.clone());
    assert_eq!(SessionState::try_from(wire).unwrap(), state);
}

/// A stored event is read back by its type URL (the kernel's replay).
#[test]
fn an_event_is_read_back_by_its_type_url() {
    let event = SessionEvent::from(EngineSessionBound {
        native_id: "n".to_string(),
        transcript_path: "/t".to_string(),
        engine_version: String::new(),
        displaced: None,
    });
    let any = event.to_any();
    assert_eq!(SessionEvent::from_any(&any).unwrap(), event);
}

/// Owner ruling 101: the session has no inbox. Mail's arrival, claim,
/// delivery and failure are angzarr's transport, not the session's states, so
/// none of them is a message the session takes: each is refused by the kernel
/// as no type it knows, and records nothing.
#[test]
fn the_session_takes_no_inbox_message() {
    for kind in [
        "RecordMessageArrived",
        "ClaimMessage",
        "DeliverMessage",
        "FailMessage",
    ] {
        let mut session = Session::minted();
        let before = session.pages().len();
        let book = CommandBook {
            cover: Some(cover()),
            page: Some(CommandPage {
                body: Some(command_page::Body::Fact(Fact {
                    payload: Some(Any {
                        type_url: Any::from_msg(&SetKept { kept: true }.to_wire())
                            .unwrap()
                            .type_url
                            .replace("SetKept", kind),
                        value: Vec::new(),
                    }),
                    origin: Some(FactOrigin {
                        external_id: format!("{kind}:m1"),
                        description: String::new(),
                    }),
                })),
                ..CommandPage::default()
            }),
        };
        assert!(
            session.harness.when_book(book).handled().is_err(),
            "{kind} is no message of the session's"
        );
        assert_eq!(session.pages().len(), before, "{kind} recorded nothing");
    }
}

/// What the sibling test modules share.
pub(crate) mod tests_support {
    pub(crate) use super::{mint, said, Session, HARP};
}

#[path = "stable_id.test.rs"]
mod stable_id;

/// The domain event a page carries.
fn event_any(page: &angzarr_embedded::v1::EventPage) -> &angzarr_embedded::Any {
    match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(event)) => event,
        other => panic!("not a domain event: {other:?}"),
    }
}

// ------------------------------------------------------------ hook capture
//
// PROPOSAL (design/hook-capture): the session aggregate decides the engine's
// observations. Each is a FACT (it already happened): never refused, recorded
// as its event on a live session, nothing on a stream with no live session,
// and a redelivery (the same external id) is DUPLICATE. The events' order in
// the stream is the transcript's order.

use crate::{
    AssistantTextShown, CaptureGapped, ClearHanded, Compacted, CompactionPhase,
    ConversationCleared, OneShotHanded, OutboxDraining, OutboxFlushed, OutboxNoticeSaid,
    OutboxPhase, PromptSubmitted, RecordAssistantText, RecordCaptureGap, RecordClearHanded,
    RecordCompaction, RecordConversationCleared, RecordOneShotHanded, RecordOutboxDraining,
    RecordOutboxFlushed, RecordOutboxNoticeSaid, RecordPromptSubmitted, RecordToolCall,
    RecordTurnEnded, SessionEnded, ToolCallStatus, ToolCalled, TurnEnded,
};

fn cleared_fact() -> RecordConversationCleared {
    RecordConversationCleared {
        native_session: "n2".to_string(),
        trigger: "clear".to_string(),
        ..Default::default()
    }
}

/// Owner 2026-11-15 (clears captured, typed): a clear is a
/// capture fact like the rest: recorded on a live session as its event,
/// once (a redelivery, the hook's and the driver's report of one clear, is
/// DUPLICATE), nothing on a stream with no session.
#[test]
fn a_clear_is_recorded_on_a_live_session_once() {
    let mut session = Session::minted();
    assert_eq!(
        session.fact(cleared_fact(), "hook:clear:s:n2"),
        [SessionEvent::ConversationCleared(ConversationCleared {
            native_session: "n2".to_string(),
            trigger: "clear".to_string(),
            ..Default::default()
        })]
    );
    assert!(session.fact(cleared_fact(), "hook:clear:s:n2").is_empty());
    let mut none = Session::new();
    assert!(none.fact(cleared_fact(), "hook:clear:x").is_empty());
}

/// Owner 2026-11-15 (SessionEnded retired in place): a stream
/// that holds a SessionEnded (every interactive session recorded before)
/// still folds, and the session reads as it would without it.
#[test]
fn a_stream_holding_a_retired_session_end_folds_as_before() {
    let mut session = Session::minted();
    let before = session.state();
    session
        .harness
        .given([SessionEvent::SessionEnded(SessionEnded {
            native_session: "n1".to_string(),
            reason: "prompt_input_exit".to_string(),
        })]);
    assert_eq!(session.state(), before);
    assert_eq!(session.fact(prompt_fact(), "hook:prompt:s:p1").len(), 1);
}

fn gap_fact() -> RecordCaptureGap {
    RecordCaptureGap {
        dropped: "hook:turn-end:s:p1".to_string(),
        why: "bound".to_string(),
        dropped_at: angzarr_embedded::Timestamp {
            seconds: 1_700_000_000,
            nanos: 0,
        },
        stamp: "v0.2.0-aaaaaaa".to_string(),
    }
}

/// s4-Q14, H3: a fact a hook dropped is recorded as a gap, in its place, on a
/// live session: which fact, why, when and by which hook; redelivered, it is
/// a DUPLICATE; on a stream with no session it records nothing.
#[test]
fn a_capture_gap_is_recorded_on_a_live_session_once() {
    let mut session = Session::minted();
    let fact = gap_fact();
    assert_eq!(
        session.fact(fact.clone(), "hook:gap:hook:turn-end:s:p1"),
        [SessionEvent::CaptureGapped(CaptureGapped {
            dropped: fact.dropped.clone(),
            why: fact.why.clone(),
            dropped_at: fact.dropped_at,
            stamp: fact.stamp.clone(),
        })]
    );
    assert!(session
        .fact(gap_fact(), "hook:gap:hook:turn-end:s:p1")
        .is_empty());
    let mut none = Session::new();
    assert!(none.fact(gap_fact(), "hook:gap:x").is_empty());
}

fn oldest() -> angzarr_embedded::Timestamp {
    angzarr_embedded::Timestamp {
        seconds: 1_700_000_000,
        nanos: 0,
    }
}

/// The outbox signal's "draining": a flusher about to deliver a held batch
/// says so, as a fact on a live session; a redelivery is a DUPLICATE; on a
/// stream with no session it records nothing.
#[test]
fn an_outbox_draining_fact_is_recorded_on_a_live_session_once() {
    let fact = RecordOutboxDraining {
        entries: 3,
        oldest: Some(oldest()),
        first_key: "k1".to_string(),
    };
    let key = "outbox-draining:r:k1";
    let mut session = Session::minted();
    assert_eq!(
        session.fact(fact.clone(), key),
        [SessionEvent::OutboxDraining(OutboxDraining {
            entries: 3,
            oldest: Some(oldest()),
        })]
    );
    assert!(session.fact(fact.clone(), key).is_empty());
    assert!(Session::new().fact(fact, key).is_empty());
}

/// The outbox signal's "flushed": what became of the batch and what is still
/// held, once per flush (keyed by its last key), nothing on a stream with no
/// session.
#[test]
fn an_outbox_flushed_fact_is_recorded_on_a_live_session_once() {
    let fact = RecordOutboxFlushed {
        delivered: 2,
        duplicate: 1,
        set_aside: 1,
        remaining: 0,
        oldest_remaining: None,
        last_key: "k3".to_string(),
    };
    let key = "outbox-flushed:r:k3";
    let mut session = Session::minted();
    assert_eq!(
        session.fact(fact.clone(), key),
        [SessionEvent::OutboxFlushed(OutboxFlushed {
            delivered: 2,
            duplicate: 1,
            set_aside: 1,
            remaining: 0,
            oldest_remaining: None,
            last_key: "k3".to_string(),
        })]
    );
    assert!(session.fact(fact.clone(), key).is_empty());
    assert!(Session::new().fact(fact, key).is_empty());
}

/// The fold: draining marks the outbox DRAINING with the batch's size; a
/// flush that left nothing makes it CLEAR and names the flush; one that left
/// records held makes it QUEUED again with how many remain. The session's
/// state is exactly this, and an event of neither kind leaves it alone.
#[test]
fn outbox_facts_fold_into_the_sessions_outbox_phase() {
    let mut session = Session::minted();
    assert_eq!(session.state().outbox, None);
    session.fact(
        RecordOutboxDraining {
            entries: 3,
            oldest: Some(oldest()),
            first_key: "k1".to_string(),
        },
        "outbox-draining:r:k1",
    );
    let draining = session.state().outbox.expect("draining recorded");
    assert_eq!(draining.phase, OutboxPhase::Draining);
    assert_eq!(draining.entries, 3);
    assert_eq!(draining.oldest, Some(oldest()));
    session.fact(
        RecordOutboxFlushed {
            delivered: 2,
            duplicate: 0,
            set_aside: 0,
            remaining: 1,
            oldest_remaining: Some(oldest()),
            last_key: "k2".to_string(),
        },
        "outbox-flushed:r:k2",
    );
    let queued = session.state().outbox.expect("flushed recorded");
    assert_eq!(queued.phase, OutboxPhase::Queued);
    assert_eq!(queued.entries, 1);
    assert_eq!(queued.flushed_key, "k2");
    session.fact(
        RecordOutboxFlushed {
            delivered: 1,
            duplicate: 1,
            set_aside: 1,
            remaining: 0,
            oldest_remaining: None,
            last_key: "k3".to_string(),
        },
        "outbox-flushed:r:k3",
    );
    let clear = session.state().outbox.expect("flushed recorded");
    assert_eq!(clear.phase, OutboxPhase::Clear);
    assert_eq!(
        (clear.delivered, clear.duplicate, clear.set_aside),
        (1, 1, 1)
    );
    assert_eq!(clear.entries, 0);
    assert_eq!(clear.oldest, None);
    assert_eq!(clear.flushed_key, "k3");
}

/// The agent was handed the line that its outbox is clear: recorded on a live
/// session once (a redelivery is a DUPLICATE: the gate of rule 6), nothing on a
/// stream with no session; the fold keeps WHICH clear was said, and a later
/// flush, being a new clear, is not yet said.
#[test]
fn an_outbox_notice_said_is_recorded_once_and_folds_which_clear_was_said() {
    let said = || RecordOutboxNoticeSaid {
        flushed_key: "k3".to_string(),
    };
    let key = "outbox-said:s:k3";
    let flushed = |last: &str| RecordOutboxFlushed {
        delivered: 1,
        duplicate: 0,
        set_aside: 0,
        remaining: 0,
        oldest_remaining: None,
        last_key: last.to_string(),
    };
    let mut session = Session::minted();
    session.fact(flushed("k3"), "outbox-flushed:r:k3");
    assert_eq!(session.state().outbox.unwrap().said_key, "");
    assert_eq!(
        session.fact(said(), key),
        [SessionEvent::OutboxNoticeSaid(OutboxNoticeSaid {
            flushed_key: "k3".to_string(),
        })]
    );
    assert!(session.fact(said(), key).is_empty(), "said once");
    let outbox = session.state().outbox.unwrap();
    assert_eq!(
        (outbox.flushed_key.as_str(), outbox.said_key.as_str()),
        ("k3", "k3")
    );
    session.fact(flushed("k4"), "outbox-flushed:r:k4");
    let next = session.state().outbox.unwrap();
    assert_eq!(
        (next.flushed_key.as_str(), next.said_key.as_str()),
        ("k4", "")
    );
    assert!(Session::new().fact(said(), key).is_empty());
}

/// Rule 6, R1 (owner rulings 2026-12-04, Q-R2): the daemon's record that it
/// handed a clear to the engine is recorded on a live session once (a resend
/// is a DUPLICATE, and so no clear is handed twice), keyed by the session and
/// the clear, and nothing on a stream with no session.
#[test]
fn a_clear_handed_is_recorded_once_per_clear() {
    let handed = |id: &str| RecordClearHanded {
        clear_id: id.to_string(),
    };
    let key = |id: &str| crate::clear_handed_key("s", id);
    assert_eq!(key("c1"), "clear-handed:s:c1");
    let mut session = Session::minted();
    assert_eq!(
        session.fact(handed("c1"), &key("c1")),
        [SessionEvent::ClearHanded(ClearHanded {
            clear_id: "c1".to_string(),
        })]
    );
    assert!(session.fact(handed("c1"), &key("c1")).is_empty(), "once");
    assert_eq!(
        session.fact(handed("c2"), &key("c2")).len(),
        1,
        "a later clear is its own"
    );
    assert!(Session::new().fact(handed("c1"), &key("c1")).is_empty());
}

/// Rule 6, D28 (owner ruling 2026-12-05): the daemon's record that it is about
/// to launch a titler one-shot is recorded on a live session once per attempt
/// (a resend is a DUPLICATE, so no second launch), keyed by the session, the
/// retitle id and the attempt, and nothing on a stream with no session.
#[test]
fn a_titler_launch_handed_is_recorded_once_per_attempt() {
    let handed = |retitle: &str, attempt: u32| RecordOneShotHanded {
        retitle: retitle.to_string(),
        attempt,
    };
    let key = |retitle: &str, attempt: u32| crate::title_run_key("s", retitle, attempt);
    assert_eq!(key("", 1), "title-run:s::1");
    assert_eq!(key("r7", 2), "title-run:s:r7:2");
    let mut session = Session::minted();
    assert_eq!(
        session.fact(handed("", 1), &key("", 1)),
        [SessionEvent::OneShotHanded(OneShotHanded {
            retitle: String::new(),
            attempt: 1,
        })]
    );
    assert!(session.fact(handed("", 1), &key("", 1)).is_empty(), "once");
    assert_eq!(
        session.fact(handed("", 2), &key("", 2)).len(),
        1,
        "a later attempt is its own"
    );
    assert!(Session::new().fact(handed("", 1), &key("", 1)).is_empty());
}

fn prompt_fact() -> RecordPromptSubmitted {
    RecordPromptSubmitted {
        prompt_id: "p1".to_string(),
        prompt: "Run the shell command: echo hi".to_string(),
        ..Default::default()
    }
}

fn text_fact(index: u32, is_final: bool, text: &str) -> RecordAssistantText {
    RecordAssistantText {
        prompt_id: "p1".to_string(),
        turn_id: "t1".to_string(),
        message_id: "m1".to_string(),
        index,
        is_final,
        text: text.to_string(),
        ..Default::default()
    }
}

fn tool_fact() -> RecordToolCall {
    RecordToolCall {
        prompt_id: "p1".to_string(),
        tool_use_id: "toolu_1".to_string(),
        tool: "Bash".to_string(),
        input: r#"{"command":"echo hi"}"#.to_string(),
        response_bytes: 2,
        response_sha256: "00".repeat(32),
        status: None,
        ..Default::default()
    }
}

/// Ruling 58: an engine that says how a call ended (opencode) has it recorded;
/// one that does not (claude) leaves it unspecified.
#[test]
fn a_tool_call_records_how_it_ended() {
    for status in [
        Some(ToolCallStatus::Completed),
        Some(ToolCallStatus::Error),
        None,
    ] {
        let mut session = Session::minted();
        let events = session.fact(
            RecordToolCall {
                status,
                ..tool_fact()
            },
            "hook:tool:s:toolu_1",
        );
        let [SessionEvent::ToolCalled(called)] = events.as_slice() else {
            panic!("one tool call, not {events:?}");
        };
        assert_eq!(called.status, status);
    }
}

/// Each engine observation (prompt, text, tool call, turn end, compaction) is
/// recorded as its own event on a live session.
#[test]
fn every_observation_records_its_event_on_a_live_session() {
    let mut session = Session::minted();
    assert_eq!(
        session.fact(prompt_fact(), "hook:prompt:s:p1"),
        [SessionEvent::PromptSubmitted(PromptSubmitted {
            prompt_id: "p1".to_string(),
            prompt: "Run the shell command: echo hi".to_string(),
            ..Default::default()
        })]
    );
    assert_eq!(
        session.fact(text_fact(0, true, "done"), "hook:text:s:m1:0"),
        [SessionEvent::AssistantTextShown(AssistantTextShown {
            prompt_id: "p1".to_string(),
            turn_id: "t1".to_string(),
            message_id: "m1".to_string(),
            index: 0,
            is_final: true,
            text: "done".to_string(),
            ..Default::default()
        })]
    );
    assert_eq!(
        session.fact(tool_fact(), "hook:tool:s:toolu_1"),
        [SessionEvent::ToolCalled(ToolCalled {
            prompt_id: "p1".to_string(),
            tool_use_id: "toolu_1".to_string(),
            tool: "Bash".to_string(),
            input: r#"{"command":"echo hi"}"#.to_string(),
            response_bytes: 2,
            response_sha256: "00".repeat(32),
            status: None,
            ..Default::default()
        })]
    );
    assert_eq!(
        session.fact(
            RecordTurnEnded {
                prompt_id: "p1".to_string(),
                ..Default::default()
            },
            "hook:turn-end:s:p1"
        ),
        [SessionEvent::TurnEnded(TurnEnded {
            prompt_id: "p1".to_string(),
            ..Default::default()
        })]
    );
    assert_eq!(
        session.fact(
            RecordCompaction {
                prompt_id: "p1".to_string(),
                phase: CompactionPhase::Before,
                trigger: "manual".to_string(),
                summary_bytes: 12,
                summary_sha256: "ab".to_string(),
                extra: Default::default()
            },
            "hook:compact:s:p1:manual:before"
        ),
        [SessionEvent::Compacted(Compacted {
            prompt_id: "p1".to_string(),
            phase: CompactionPhase::Before,
            trigger: "manual".to_string(),
            summary_bytes: 12,
            summary_sha256: "ab".to_string(),
            extra: Default::default()
        })]
    );
}

/// A redelivered observation under the same external id records no second page.
#[test]
fn a_redelivered_observation_records_nothing_the_second_time() {
    let mut session = Session::minted();
    assert_eq!(session.fact(prompt_fact(), "hook:prompt:s:p1").len(), 1);
    let pages = session.pages().len();
    assert!(session.fact(prompt_fact(), "hook:prompt:s:p1").is_empty());
    assert_eq!(session.pages().len(), pages, "DUPLICATE writes no page");
}

/// An observation on a stream with no session records nothing and is never
/// refused.
#[test]
fn observations_on_a_stream_with_no_session_record_nothing() {
    let mut session = Session::new();
    assert!(session.fact(prompt_fact(), "hook:prompt:s:p1").is_empty());
    assert!(session.pages().is_empty(), "a fact is never refused");
}

/// Observation events land in the stream in the order they were delivered,
/// which is the transcript's order.
#[test]
fn the_stream_order_of_the_events_is_the_order_they_were_delivered_in() {
    let mut session = Session::minted();
    let before = session.pages().len();
    session.fact(prompt_fact(), "hook:prompt:s:p1");
    session.fact(text_fact(0, false, "a"), "hook:text:s:m1:0");
    session.fact(text_fact(1, true, "b"), "hook:text:s:m1:1");
    session.fact(tool_fact(), "hook:tool:s:toolu_1");
    let recorded: Vec<SessionEvent> = session.pages()[before..]
        .iter()
        .map(|page| SessionEvent::from_any(event_any(page)).unwrap())
        .collect();
    let kinds: Vec<&str> = recorded
        .iter()
        .map(|event| match event {
            SessionEvent::PromptSubmitted(_) => "prompt",
            SessionEvent::AssistantTextShown(_) => "text",
            SessionEvent::ToolCalled(_) => "tool",
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(kinds, ["prompt", "text", "text", "tool"]);
}

/// Observations are transcript only and leave the session's folded state
/// unchanged.
#[test]
fn an_observation_changes_nothing_the_session_holds() {
    let mut session = Session::minted();
    let before = session.state();
    session.fact(prompt_fact(), "hook:prompt:s:p1");
    session.fact(tool_fact(), "hook:tool:s:toolu_1");
    assert_eq!(session.state(), before, "the transcript is the read side's");
}

/// Step 10c U13 (protos.md §2): the re-assembled context a live session's
/// engine was handed is recorded in the session's own record, by size and
/// SHA-256 alone, once per change (its key names the change's cause), and
/// nothing on a stream with no session.
#[test]
fn a_redelivered_context_is_recorded_on_a_live_session_once() {
    let fact = crate::RecordContextRedelivered {
        bundles: vec!["config".to_string(), "demo".to_string()],
        cause: "obs:tree:abc".to_string(),
        size: 120,
        sha256: "ab".repeat(32),
        carried_by: "UserPromptSubmit".to_string(),
        covered: vec![crate::TreePosition {
            tree: "users/me/library".to_string(),
            sequence: 7,
        }],
    };
    let mut session = Session::minted();
    assert_eq!(
        session.fact(fact.clone(), "reinject:s:h1"),
        [SessionEvent::ContextRedelivered(
            crate::ContextRedelivered {
                bundles: fact.bundles.clone(),
                cause: fact.cause.clone(),
                size: 120,
                sha256: fact.sha256.clone(),
                carried_by: fact.carried_by.clone(),
                covered: fact.covered.clone(),
            }
        )]
    );
    assert!(session.fact(fact.clone(), "reinject:s:h1").is_empty());
    let mut none = Session::new();
    assert!(none.fact(fact, "reinject:x:h1").is_empty());
}

/// Step 10c U13: a session's loadout, as its run was planned, is recorded on
/// it; a repeat is a DUPLICATE, and a stream with no session records none.
#[test]
fn a_loadout_is_recorded_on_a_live_session_once() {
    let loadout = crate::SessionLoadout {
        agent: "dev".to_string(),
        profiles: vec!["dev".to_string()],
        bundles: vec!["demo".to_string()],
    };
    let covered = vec![crate::TreePosition {
        tree: "users/me/library".to_string(),
        sequence: 3,
    }];
    let fact = crate::RecordLoadout {
        loadout: loadout.clone(),
        incarnation: 1,
        covered: covered.clone(),
    };
    let mut session = Session::minted();
    assert_eq!(
        session.fact(fact.clone(), "loadout:s:1"),
        [SessionEvent::LoadoutRecorded(crate::LoadoutRecorded {
            loadout,
            incarnation: 1,
            covered,
        })]
    );
    assert!(session.fact(fact.clone(), "loadout:s:1").is_empty());
    let mut none = Session::new();
    assert!(none.fact(fact, "loadout:x:1").is_empty());
}

/// Pins: the session aggregate handles no `RecordContextOwed` fact. The
/// daemon's OwedContexts runner sends `RecordLibraryChanged` and the session
/// decides what is owed; nothing sends a pre-decided owed record, so a book
/// carrying one is not a fact of this domain.
#[test]
fn a_pre_decided_owed_record_is_not_a_fact_of_the_domain() {
    let mut session = Session::minted();
    let book = CommandBook {
        cover: Some(cover()),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(Any {
                    type_url: "type.googleapis.com/ctxloom.sessions.v1.RecordContextOwed"
                        .to_string(),
                    value: Vec::new(),
                }),
                origin: Some(FactOrigin {
                    external_id: "owed:s:t@1".to_string(),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    };
    let handled = session.harness.when_book(book).handled();
    assert!(
        handled.is_err(),
        "a RecordContextOwed fact must be refused as unknown, but it was handled"
    );
}

// Owner ruling 2026-11-27: the SESSION aggregate decides what a library
// change owes it, on its own folded loadout and handed positions; the daemon
// only tells it the change (`RecordLibraryChanged`).
const TREE: &str = "projects/p/checkouts/c/library";
const DEMO: &str = "content/bundles/v2/demo/fragments/a.md";

fn loaded(session: &mut Session, covered: &[(&str, u64)]) {
    let fact = crate::RecordLoadout {
        loadout: crate::SessionLoadout {
            agent: "dev".to_string(),
            profiles: vec!["dev".to_string()],
            bundles: vec!["demo".to_string()],
        },
        incarnation: 1,
        covered: covered
            .iter()
            .map(|(tree, sequence)| crate::TreePosition {
                tree: tree.to_string(),
                sequence: *sequence,
            })
            .collect(),
    };
    assert_eq!(session.fact(fact, "loadout:s:1").len(), 1);
}

fn changed(sequence: u64, paths: &[&str], recorded: i64) -> crate::RecordLibraryChanged {
    crate::RecordLibraryChanged {
        tree: TREE.to_string(),
        sequence,
        paths: paths.iter().map(|path| path.to_string()).collect(),
        recorded: at(recorded),
    }
}

fn owed(sequence: u64, bundles: &[&str], paths: &[&str]) -> SessionEvent {
    SessionEvent::ContextOwed(crate::ContextOwed {
        tree: TREE.to_string(),
        sequence,
        bundles: bundles.iter().map(|b| b.to_string()).collect(),
        paths: paths.iter().map(|p| p.to_string()).collect(),
    })
}

/// A library change owes a session the bundles its loadout draws on, with only
/// the matching paths.
#[test]
fn a_library_change_owes_a_session_whose_loadout_draws_on_it() {
    let mut session = Session::minted();
    loaded(&mut session, &[(TREE, 3)]);
    let key = crate::owed_key("s", TREE, 4);
    assert_eq!(
        session.fact(
            changed(4, &[DEMO, "content/bundles/v2/other/fragments/b.md"], 10),
            &key
        ),
        [owed(4, &["demo"], &[DEMO])]
    );
}

/// A library change that touches nothing the loadout draws on owes nothing.
#[test]
fn a_library_change_the_loadout_does_not_draw_on_owes_nothing() {
    let mut session = Session::minted();
    loaded(&mut session, &[(TREE, 3)]);
    let other = "content/bundles/v2/other/fragments/b.md";
    assert!(session
        .fact(changed(4, &[other], 10), &crate::owed_key("s", TREE, 4))
        .is_empty());
}

/// A config change is owed to every loadout, under the name `config`.
#[test]
fn a_config_change_is_owed_to_every_loadout() {
    let mut session = Session::minted();
    loaded(&mut session, &[(TREE, 3)]);
    let events = session.fact(
        changed(4, &["config.yaml"], 10),
        &crate::owed_key("s", TREE, 4),
    );
    let [SessionEvent::ContextOwed(owed)] = &events[..] else {
        panic!("one owed event: {events:?}");
    };
    assert_eq!(owed.bundles, ["config"]);
}

/// A change at or below the position the handed context covered is already
/// given and owes nothing; one past it is owed.
#[test]
fn a_library_change_the_handed_context_covers_owes_nothing() {
    let mut session = Session::minted();
    loaded(&mut session, &[(TREE, 5)]);
    // At or below the position the context was assembled at: given already.
    assert!(session
        .fact(changed(5, &[DEMO], 10), &crate::owed_key("s", TREE, 5))
        .is_empty());
    assert!(session
        .fact(changed(4, &[DEMO], 10), &crate::owed_key("s", TREE, 4))
        .is_empty());
    // Past it: owed.
    assert_eq!(
        session.fact(changed(6, &[DEMO], 10), &crate::owed_key("s", TREE, 6)),
        [owed(6, &["demo"], &[DEMO])]
    );
}

/// A redelivery moves the covered position, so a change it already covers is no
/// longer owed and a later one is.
#[test]
fn a_redelivery_moves_the_covered_position_a_change_is_judged_against() {
    let mut session = Session::minted();
    loaded(&mut session, &[(TREE, 3)]);
    let redelivered = crate::RecordContextRedelivered {
        bundles: vec!["demo".to_string()],
        cause: "c".to_string(),
        size: 1,
        sha256: "x".to_string(),
        carried_by: "UserPromptSubmit".to_string(),
        covered: vec![crate::TreePosition {
            tree: TREE.to_string(),
            sequence: 8,
        }],
    };
    assert_eq!(session.fact(redelivered, "reinject:s:h").len(), 1);
    assert!(session
        .fact(changed(7, &[DEMO], 10), &crate::owed_key("s", TREE, 7))
        .is_empty());
    assert_eq!(
        session.fact(changed(9, &[DEMO], 10), &crate::owed_key("s", TREE, 9)),
        [owed(9, &["demo"], &[DEMO])]
    );
}

/// For a tree the context covers no position of, a change is owed only if it
/// was recorded after the loadout.
#[test]
fn a_tree_the_context_covers_no_position_of_owes_what_was_recorded_after_the_loadout() {
    let mut session = Session::minted();
    loaded(&mut session, &[]);
    // The loadout was recorded at second ~102 of the harness's clock.
    assert!(session
        .fact(changed(2, &[DEMO], 10), &crate::owed_key("s", TREE, 2))
        .is_empty());
    assert_eq!(
        session.fact(changed(3, &[DEMO], 100_000), &crate::owed_key("s", TREE, 3)),
        [owed(3, &["demo"], &[DEMO])]
    );
}

/// A library change replayed under its key is a DUPLICATE and owes nothing a
/// second time.
#[test]
fn a_replayed_library_change_is_a_duplicate() {
    let mut session = Session::minted();
    loaded(&mut session, &[(TREE, 3)]);
    let key = crate::owed_key("s", TREE, 4);
    assert_eq!(session.fact(changed(4, &[DEMO], 10), &key).len(), 1);
    assert!(session.fact(changed(4, &[DEMO], 10), &key).is_empty());
}

/// A library change owes nothing to a session with no loadout or a stream with
/// no session.
#[test]
fn a_library_change_owes_a_session_with_no_loadout_or_no_session_nothing() {
    let mut session = Session::minted();
    assert!(session
        .fact(changed(4, &[DEMO], 10), &crate::owed_key("s", TREE, 4))
        .is_empty());
    let mut none = Session::new();
    assert!(none
        .fact(changed(4, &[DEMO], 10), &crate::owed_key("x", TREE, 4))
        .is_empty());
}

/// The engine extension point: what an adapter attached to an observation
/// reaches the event, beside the common fields and never in them.
#[test]
fn an_observations_engine_extension_reaches_its_event() {
    let extra: BTreeMap<String, String> =
        BTreeMap::from([("opencode.part_id".to_string(), "prt_1".to_string())]);
    let mut session = Session::minted();
    let [SessionEvent::ToolCalled(called)] = &session.fact(
        RecordToolCall {
            extra: extra.clone(),
            ..tool_fact()
        },
        "hook:tool:s:toolu_x",
    )[..] else {
        panic!("one tool event");
    };
    assert_eq!(called.extra, extra);
    let [SessionEvent::PromptSubmitted(prompt)] = &session.fact(
        RecordPromptSubmitted {
            extra: extra.clone(),
            ..prompt_fact()
        },
        "hook:prompt:s:px",
    )[..] else {
        panic!("one prompt event");
    };
    assert_eq!(prompt.extra, extra);
}

/// A tool call's input size and digest reach its event; a call recorded
/// before them (an input text, no size) is as it was.
#[test]
fn a_tool_calls_input_size_and_digest_reach_its_event() {
    let mut session = Session::minted();
    let [SessionEvent::ToolCalled(called)] = &session.fact(
        RecordToolCall {
            input: String::new(),
            input_bytes: Some(41_000),
            input_sha256: Some("ab".repeat(32)),
            ..tool_fact()
        },
        "hook:tool:s:toolu_big",
    )[..] else {
        panic!("one tool event");
    };
    assert_eq!(called.input, "");
    assert_eq!(called.input_bytes, Some(41_000));
    assert_eq!(called.input_sha256, Some("ab".repeat(32)));
    let [SessionEvent::ToolCalled(old)] = &session.fact(tool_fact(), "hook:tool:s:toolu_old")[..]
    else {
        panic!("one tool event");
    };
    assert_eq!(old.input, r#"{"command":"echo hi"}"#);
    assert_eq!((old.input_bytes, old.input_sha256.clone()), (None, None));
}

/// A tool's start is a capture fact like the rest: its event on a live
/// session, once, nothing on a stream with no session.
#[test]
fn a_tool_start_is_recorded_on_a_live_session_once() {
    use crate::{RecordToolStarted, ToolStarted};
    let fact = || RecordToolStarted {
        prompt_id: "p1".to_string(),
        tool_use_id: "toolu_1".to_string(),
        tool: "Bash".to_string(),
        ..Default::default()
    };
    let mut session = Session::minted();
    assert_eq!(
        session.fact(fact(), "hook:tool-start:s:toolu_1"),
        [SessionEvent::ToolStarted(ToolStarted {
            prompt_id: "p1".to_string(),
            tool_use_id: "toolu_1".to_string(),
            tool: "Bash".to_string(),
            ..Default::default()
        })]
    );
    assert!(session.fact(fact(), "hook:tool-start:s:toolu_1").is_empty());
    let mut none = Session::new();
    assert!(none.fact(fact(), "hook:tool-start:x").is_empty());
}

/// A failed tool is recorded once on a live session and nothing on a stream
/// with no session.
#[test]
fn tool_failed_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordToolFailed {
        tool_use_id: "t".to_string(),
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:tool-failed:s:t");
    assert!(
        matches!(events.as_slice(), [SessionEvent::ToolFailed(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:tool-failed:s:t").is_empty());
    assert!(Session::new().fact(fact(), "hook:tool-failed:x").is_empty());
}

/// A failed turn is recorded once on a live session and nothing on a stream
/// with no session.
#[test]
fn turn_failed_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordTurnFailed {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:turn-failed:s:p1");
    assert!(
        matches!(events.as_slice(), [SessionEvent::TurnFailed(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:turn-failed:s:p1").is_empty());
    assert!(Session::new()
        .fact(fact(), "hook:turn-failed:s:p1")
        .is_empty());
}

/// A subagent start is recorded once on a live session and nothing on a stream
/// with no session.
#[test]
fn subagent_started_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordSubagentStarted {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:subagent-start:s:a1");
    assert!(
        matches!(events.as_slice(), [SessionEvent::SubagentStarted(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:subagent-start:s:a1").is_empty());
    assert!(Session::new()
        .fact(fact(), "hook:subagent-start:s:a1")
        .is_empty());
}

/// A subagent stop is recorded once on a live session and nothing on a stream
/// with no session.
#[test]
fn subagent_stopped_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordSubagentStopped {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:subagent-stop:s:a1");
    assert!(
        matches!(events.as_slice(), [SessionEvent::SubagentStopped(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:subagent-stop:s:a1").is_empty());
    assert!(Session::new()
        .fact(fact(), "hook:subagent-stop:s:a1")
        .is_empty());
}

/// A notification is recorded once on a live session and nothing on a stream
/// with no session.
#[test]
fn notified_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordNotified {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:notify:s:p1:x");
    assert!(
        matches!(events.as_slice(), [SessionEvent::Notified(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:notify:s:p1:x").is_empty());
    assert!(Session::new().fact(fact(), "hook:notify:s:p1:x").is_empty());
}

/// A denied tool is recorded once on a live session and nothing on a stream
/// with no session.
#[test]
fn tool_denied_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordToolDenied {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:tool-denied:s:t");
    assert!(
        matches!(events.as_slice(), [SessionEvent::ToolDenied(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:tool-denied:s:t").is_empty());
    assert!(Session::new()
        .fact(fact(), "hook:tool-denied:s:t")
        .is_empty());
}

/// The engine's own session end is recorded once on a live session and nothing
/// on a stream with no session.
#[test]
fn engine_session_ended_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordEngineSessionEnded {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:engine-end:s:n:r");
    assert!(
        matches!(events.as_slice(), [SessionEvent::EngineSessionEnded(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:engine-end:s:n:r").is_empty());
    assert!(Session::new()
        .fact(fact(), "hook:engine-end:s:n:r")
        .is_empty());
}

/// Owner ruling 2026-11-15: a session's end is its run's. The engine's own
/// SessionEnd, recorded, changes nothing of the session: it is as live after it.
#[test]
fn engine_session_ended_leaves_the_session_live_and_recording() {
    let mut session = Session::minted();
    let ended = crate::RecordEngineSessionEnded {
        native_session: "n1".to_string(),
        reason: "clear".to_string(),
        ..Default::default()
    };
    assert_eq!(session.fact(ended, "hook:engine-end:s:n1:clear").len(), 1);
    assert_eq!(session.fact(prompt_fact(), "hook:prompt:s:after").len(), 1);
}

/// An elicitation question is recorded once on a live session and nothing on a
/// stream with no session.
#[test]
fn elicitation_asked_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordElicitationAsked {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:elicit:s:e");
    assert!(
        matches!(events.as_slice(), [SessionEvent::ElicitationAsked(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:elicit:s:e").is_empty());
    assert!(Session::new().fact(fact(), "hook:elicit:s:e").is_empty());
}

/// An elicitation answer is recorded once on a live session and nothing on a
/// stream with no session.
#[test]
fn elicitation_answered_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordElicitationAnswered {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:elicit-result:s:e");
    assert!(
        matches!(events.as_slice(), [SessionEvent::ElicitationAnswered(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:elicit-result:s:e").is_empty());
    assert!(Session::new()
        .fact(fact(), "hook:elicit-result:s:e")
        .is_empty());
}

/// A prompt expansion is recorded once on a live session and nothing on a
/// stream with no session.
#[test]
fn prompt_expanded_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordPromptExpanded {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:expand:s:p:c");
    assert!(
        matches!(events.as_slice(), [SessionEvent::PromptExpanded(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:expand:s:p:c").is_empty());
    assert!(Session::new().fact(fact(), "hook:expand:s:p:c").is_empty());
}

/// Loaded instructions are recorded once on a live session and nothing on a
/// stream with no session.
#[test]
fn instructions_loaded_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordInstructionsLoaded {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:instructions:s:p:r:f");
    assert!(
        matches!(events.as_slice(), [SessionEvent::InstructionsLoaded(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:instructions:s:p:r:f").is_empty());
    assert!(Session::new()
        .fact(fact(), "hook:instructions:s:p:r:f")
        .is_empty());
}

/// A created task is recorded once on a live session and nothing on a stream
/// with no session.
#[test]
fn task_created_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordTaskCreated {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:task-created:s:t1");
    assert!(
        matches!(events.as_slice(), [SessionEvent::TaskCreated(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:task-created:s:t1").is_empty());
    assert!(Session::new()
        .fact(fact(), "hook:task-created:s:t1")
        .is_empty());
}

/// A completed task is recorded once on a live session and nothing on a stream
/// with no session.
#[test]
fn task_completed_is_recorded_on_a_live_session_once() {
    let fact = || crate::RecordTaskCompleted {
        ..Default::default()
    };
    let mut session = Session::minted();
    let events = session.fact(fact(), "hook:task-completed:s:t1");
    assert!(
        matches!(events.as_slice(), [SessionEvent::TaskCompleted(_)]),
        "{events:?}"
    );
    assert!(session.fact(fact(), "hook:task-completed:s:t1").is_empty());
    assert!(Session::new()
        .fact(fact(), "hook:task-completed:s:t1")
        .is_empty());
}

/// On a bound session a bind that names no id, or an id with no transcript,
/// displaces nothing: only an id AND a transcript rotate the binding.
#[test]
fn a_bind_on_a_bound_session_rotates_only_with_a_new_id_and_a_transcript() {
    let mut session = Session::minted();
    session.bound(bind("id-1", "/t1")).unwrap();
    assert!(
        session.bound(bind("", "/t2")).unwrap().is_empty(),
        "a transcript with no id rotates nothing"
    );
    assert!(
        session.bound(bind("id-2", "")).unwrap().is_empty(),
        "an id with no transcript rotates nothing"
    );
    assert_eq!(session.state().native_id, "id-1");
    assert_eq!(session.state().transcript_path, "/t1");
    assert_eq!(session.bound(bind("id-3", "/t3")).unwrap().len(), 1);
    assert_eq!(session.state().native_id, "id-3");
}

/// A bind that names no id on a session not yet bound is a change only when
/// something it carries differs: the engine's version alone is one, the same
/// again is none.
#[test]
fn a_bind_on_an_unbound_session_records_a_new_engine_version_alone() {
    let held = crate::SessionState {
        harp: "kid".to_string(),
        transcript_path: "/t0".to_string(),
        engine_version: "1.0".to_string(),
        ..Default::default()
    };
    let bind = |version: Option<&str>| BindEngineSession {
        engine_version: version.map(str::to_string),
        ..bind("", "/t0")
    };
    assert!(crate::engine_bound(&held, &bind(None)).unwrap().is_none());
    assert!(crate::engine_bound(&held, &bind(Some("1.0")))
        .unwrap()
        .is_none());
    let changed = crate::engine_bound(&held, &bind(Some("2.0"))).unwrap();
    assert_eq!(changed.unwrap().engine_version, "2.0");
}

fn title_failed(
    retitle: &str,
    attempt: u32,
    kind: crate::TitleFailureKind,
) -> crate::RecordTitleFailed {
    crate::RecordTitleFailed {
        retitle: retitle.to_string(),
        reason: "runs-no-credential".to_string(),
        attempt,
        kind,
        inputs: "agent=small".to_string(),
    }
}

const RETRYABLE: crate::TitleFailureKind = crate::TitleFailureKind::Retryable;
const NEEDS_CHANGE: crate::TitleFailureKind = crate::TitleFailureKind::NeedsChange;

/// A failed titler is recorded with its attempt, kind, reason and inputs, and
/// the fold holds the failure.
#[test]
fn a_failed_titler_is_recorded_with_its_attempt_kind_and_inputs() {
    let mut session = Session::minted();
    let recorded = session.fact(title_failed("", 1, NEEDS_CHANGE), "title-failed:s::1");
    assert_eq!(
        recorded,
        vec![SessionEvent::TitleFailed(crate::TitleFailed {
            retitle: String::new(),
            reason: "runs-no-credential".to_string(),
            attempt: 1,
            kind: NEEDS_CHANGE,
            inputs: "agent=small".to_string(),
        })]
    );
    let state = session.state();
    assert_eq!(state.title_failed_for.as_deref(), Some(""));
    assert_eq!(state.title_failures, 1);
    assert_eq!(state.title_failure, "runs-no-credential");
    assert_eq!(state.title_failure_kind, i32::from(NEEDS_CHANGE));
    assert_eq!(state.title_failure_inputs, "agent=small");
    assert!(state.title_failed_at.is_some());
}

/// A title failure is recorded only for the attempt after the failures so far,
/// so a skipped or repeated attempt, as from a racing daemon, counts once.
#[test]
fn a_failure_is_refused_unless_its_attempt_is_the_failures_so_far_plus_one() {
    let mut session = Session::minted();
    assert!(session
        .fact(title_failed("", 2, RETRYABLE), "title-failed:s::2")
        .is_empty());
    assert_eq!(
        session
            .fact(title_failed("", 1, RETRYABLE), "title-failed:s::1")
            .len(),
        1
    );
    // The same attempt again (a racing second daemon, a late resend) counts once.
    assert!(session
        .fact(title_failed("", 1, RETRYABLE), "title-failed:s::1:again")
        .is_empty());
    assert_eq!(
        session
            .fact(title_failed("", 2, RETRYABLE), "title-failed:s::2")
            .len(),
        1
    );
    assert!(session
        .fact(title_failed("", 4, RETRYABLE), "title-failed:s::4")
        .is_empty());
    assert_eq!(session.state().title_failures, 2);
}

/// Each retitle counts its own failures from one, setting a title ends them,
/// and a stream with no session records none.
#[test]
fn a_retitle_counts_its_own_failures_and_a_title_ends_them() {
    let mut session = Session::minted();
    session.fact(title_failed("", 1, RETRYABLE), "title-failed:s::1");
    // Another retitle id starts the count again at 1.
    assert_eq!(
        session
            .fact(title_failed("q1", 1, RETRYABLE), "title-failed:s:q1:1")
            .len(),
        1
    );
    assert_eq!(session.state().title_failures, 1);
    session.run(title("mine")).unwrap();
    let state = session.state();
    assert_eq!(state.title_failed_for, None);
    assert_eq!(state.title_failures, 0);
    assert!(state.title_failure.is_empty());
    // A stream holding no session records nothing.
    assert!(Session::new()
        .fact(title_failed("", 1, RETRYABLE), "title-failed:s::1")
        .is_empty());
}

// ------------------------------------------------ the context epoch

/// A compaction's fact in `phase`.
fn compaction_fact(phase: CompactionPhase, prompt: &str) -> RecordCompaction {
    RecordCompaction {
        prompt_id: prompt.to_string(),
        phase,
        trigger: "auto".to_string(),
        summary_bytes: 0,
        summary_sha256: String::new(),
        extra: Default::default(),
    }
}

/// Tests that the context epoch (what a hook's delivery of messages is keyed
/// by) starts at 0, grows by one for each clear and for each compaction that
/// has finished, and does not move for a compaction that has only begun.
#[test]
fn the_context_epoch_counts_clears_and_finished_compactions() {
    let mut session = Session::minted();
    assert_eq!(session.state().context_epoch, 0);
    session.fact(cleared_fact(), "hook:clear:s:n2");
    assert_eq!(session.state().context_epoch, 1, "a clear is a new context");
    session.fact(
        compaction_fact(CompactionPhase::Before, "p1"),
        "hook:compact:s:p1:auto:before",
    );
    assert_eq!(
        session.state().context_epoch,
        1,
        "a compaction that has only begun leaves the context as it was"
    );
    session.fact(
        compaction_fact(CompactionPhase::After, "p1"),
        "hook:compact:s:p1:auto:after",
    );
    assert_eq!(session.state().context_epoch, 2, "a finished compaction");
}

/// Tests that a hook's delivery key names the session, the epoch, the wake
/// and the ids, so the same messages in a new context epoch are a different
/// delivery, and a repeat in the same epoch is the same one.
#[test]
fn a_hook_delivery_key_differs_by_context_epoch_and_repeats_within_one() {
    use crate::hook_delivery_key;
    let ids = vec!["m1".to_string(), "m2".to_string()];
    let first = hook_delivery_key("s", 0, "", &ids);
    assert_eq!(first, hook_delivery_key("s", 0, "", &ids));
    assert_ne!(first, hook_delivery_key("s", 1, "", &ids));
    assert_ne!(first, hook_delivery_key("t", 0, "", &ids));
    assert_ne!(first, hook_delivery_key("s", 0, "0123456789abcdef", &ids));
    assert_ne!(first, hook_delivery_key("s", 0, "", &ids[..1]));
}
