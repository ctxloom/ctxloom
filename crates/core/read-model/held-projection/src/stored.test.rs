//! A held model kept in a projection: each fold commits with its mark, a start
//! restores the model and where it was, and nothing is refolded.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_proto::v1::EventMeta;
use angzarr_embedded::angzarr_proto::v1::{AngzarrReason, Sequence};
use angzarr_embedded::angzarr_router::cpb::{
    AdvanceRequest, ClearRequest, ListPositionsRequest, PositionsRequest, ProjectRequest,
};
use angzarr_embedded::angzarr_router::error::GrpcCode;
use angzarr_embedded::testing::block_on_ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Any, PayloadError, ProjectorHandler, Timestamp};
use projection_ports::{
    Adopted, Cell, Collection, ColumnKind, Commit, Doc, IndexColumn, Op, Projection,
    ProjectionError, Query, Shape, Snapshot, StreamMark,
};

use crate::{Held, Model};

const PAGES: Collection = Collection {
    name: "pages",
    index: &[IndexColumn {
        name: "root",
        kind: ColumnKind::Integer,
    }],
};

/// A model that keeps the sequences it folded on each stream (by the root's
/// first byte) and persists them, one document per stream.
#[derive(Default)]
struct Kept {
    pages: std::collections::BTreeMap<u8, Vec<u64>>,
    dirty: BTreeSet<u8>,
    /// How many pages it folded, for "nothing is refolded".
    folded: usize,
}

impl Model for Kept {
    const NAME: &'static str = "kept";
    const SHAPE: Option<Shape> = Some(Shape {
        schema: 1,
        state_types: &[],
        collections: &[PAGES],
    });

    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError> {
        let root = book.cover.as_ref().unwrap().root.as_ref().unwrap().value[0];
        for page in &book.pages {
            if tombstone::is(page) {
                self.pages.remove(&root);
            } else {
                self.pages
                    .entry(root)
                    .or_default()
                    .push(page.sequence.map_or(0, |at| at.sequence));
                self.folded += 1;
            }
        }
        self.dirty.insert(root);
        Ok(())
    }

    fn view(&self, _: &Cover) -> Option<Any> {
        None
    }

    fn row_changes(&self) -> Vec<Op> {
        self.dirty
            .iter()
            .map(|root| match self.pages.get(root) {
                Some(sequences) => Op::Put(Doc {
                    collection: "pages",
                    key: root.to_string(),
                    index: vec![Cell::Integer(i64::from(*root))],
                    body: sequences
                        .iter()
                        .flat_map(|s| s.to_be_bytes())
                        .collect::<Vec<u8>>(),
                }),
                None => Op::Delete {
                    collection: "pages",
                    key: root.to_string(),
                },
            })
            .collect()
    }

    fn rows_saved(&mut self) {
        self.dirty.clear();
    }

    fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        for doc in docs {
            let root: u8 = doc.key.parse().unwrap();
            let sequences = doc
                .body
                .chunks(8)
                .map(|chunk| u64::from_be_bytes(chunk.try_into().unwrap()))
                .collect();
            self.pages.insert(root, sequences);
        }
        Ok(())
    }
}

/// A projection in memory: documents by key, marks by stream, and a switch that
/// makes the next commits fail, as a disk that is full does.
#[derive(Default)]
struct Memory {
    docs: Mutex<std::collections::BTreeMap<String, Doc>>,
    marks: Mutex<Vec<StreamMark>>,
    failing: AtomicBool,
    commits: AtomicUsize,
    identity: Mutex<Option<Vec<u8>>>,
}

impl Projection for Memory {
    fn load(&self) -> Result<Snapshot, ProjectionError> {
        Ok(Snapshot {
            docs: self.docs.lock().unwrap().values().cloned().collect(),
            marks: self.marks.lock().unwrap().clone(),
        })
    }

    fn marks(&self) -> Result<Vec<StreamMark>, ProjectionError> {
        Ok(self.marks.lock().unwrap().clone())
    }

    fn commit(&self, commit: Commit) -> Result<(), ProjectionError> {
        if self.failing.load(Ordering::SeqCst) {
            return Err(ProjectionError::Unavailable {
                projection: "kept".to_string(),
                ext_err_txt: "disk full".to_string(),
            });
        }
        self.commits.fetch_add(1, Ordering::SeqCst);
        let mut docs = self.docs.lock().unwrap();
        for op in commit.ops {
            match op {
                Op::Put(doc) => {
                    docs.insert(doc.key.clone(), doc);
                }
                Op::Delete { key, .. } => {
                    docs.remove(&key);
                }
                Op::DeleteWhere { .. } => unreachable!("the test model deletes by key"),
                Op::Unmark {
                    domain,
                    root,
                    edition,
                } => self.marks.lock().unwrap().retain(|held| {
                    (&held.domain, &held.root, &held.edition) != (&domain, &root, &edition)
                }),
            }
        }
        if let Some(mark) = commit.mark {
            let mut marks = self.marks.lock().unwrap();
            marks.retain(|held| (&held.domain, &held.root) != (&mark.domain, &mark.root));
            marks.push(mark);
        }
        Ok(())
    }

    fn query(&self, _: &Query) -> Result<Vec<Doc>, ProjectionError> {
        Ok(Vec::new())
    }

    fn adopt(&self, store: &[u8]) -> Result<Adopted, ProjectionError> {
        let mut identity = self.identity.lock().unwrap();
        let ours = identity.as_deref() == Some(store);
        let empty = self.marks.lock().unwrap().is_empty();
        *identity = Some(store.to_vec());
        if ours || empty {
            return Ok(Adopted::Kept);
        }
        self.clear()?;
        Ok(Adopted::Cleared)
    }

    fn clear(&self) -> Result<(), ProjectionError> {
        self.docs.lock().unwrap().clear();
        self.marks.lock().unwrap().clear();
        Ok(())
    }

    fn was_cleared(&self) -> bool {
        false
    }
}

fn cover(root: u8) -> Cover {
    Cover {
        aggregate: "d".to_string(),
        root: Some(Uuid::from_bytes([root; 16])),
        edition: None,
    }
}

fn page(sequence: u64) -> EventPage {
    EventPage {
        sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
        body: Some(event_page::Body::Event(Any::default())),
        meta: Some(EventMeta {
            recorded_at: Some(Timestamp {
                seconds: 100 + i64::try_from(sequence).unwrap(),
                nanos: 7,
            }),
            ..EventMeta::default()
        }),
    }
}

fn book(root: u8, sequences: std::ops::Range<u64>) -> EventBook {
    let next = sequences.end;
    EventBook {
        cover: Some(cover(root)),
        pages: sequences.map(page).collect(),
        snapshot: None,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
    }
}

fn hand(held: &Held<Kept>, book: EventBook) {
    block_on_ready(held.dispatch(&ProjectRequest {
        events: Some(book),
        resequenced: false,
    }))
    .unwrap();
}

fn started(store: &Arc<Memory>) -> Held<Kept> {
    Held::<Kept>::stored(None, store.clone()).unwrap()
}

/// A fold commits what it changed with the mark of the stream it folded, so
/// the rows and the position are the same moment.
#[test]
fn test_a_fold_commits_its_documents_with_the_streams_mark() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..3));
    let loaded = store.load().unwrap();
    assert_eq!(loaded.docs.len(), 1);
    assert_eq!(loaded.docs[0].key, "1");
    assert_eq!(
        loaded.marks,
        vec![StreamMark {
            domain: "d".to_string(),
            root: vec![1; 16],
            edition: None,
            next: 3,
            at: Some((102, 7)),
        }]
    );
    assert!(held.unpersisted().is_none());
}

/// A start over a projection restores the model and where it was on each
/// stream: pages it folded before are passed over, not folded again, and the
/// pages after them fold as they come.
#[test]
fn test_a_restart_restores_the_model_and_refolds_nothing() {
    let store = Arc::new(Memory::default());
    hand(&started(&store), book(1, 0..3));

    let held = started(&store);
    assert_eq!(held.lock().pages[&1], [0, 1, 2], "restored from its rows");
    hand(&held, book(1, 0..3));
    assert_eq!(
        held.lock().folded,
        0,
        "what was folded before is not folded again"
    );
    hand(&held, book(1, 3..5));
    assert_eq!(held.lock().pages[&1], [0, 1, 2, 3, 4]);
    assert_eq!(held.lock().folded, 2);
}

/// The restored position is what a book past it is judged by: a book starting
/// beyond the restored mark is a gap, not folded out of order.
#[test]
fn test_a_restored_position_still_tells_a_gap() {
    let store = Arc::new(Memory::default());
    hand(&started(&store), book(1, 0..3));
    let held = started(&store);
    hand(&held, book(1, 6..7));
    assert_eq!(held.lock().pages[&1], [0, 1, 2], "nothing out of order");
}

/// The catch-up resumes where the stored marks say: its positions are the projector's own,
/// listed through its keeper, and recording one moves nothing (the commit already did).
#[test]
fn test_the_catch_up_resumes_from_the_stored_marks() {
    let store = Arc::new(Memory::default());
    hand(&started(&store), book(1, 0..3));
    hand(&started(&store), book(2, 0..1));

    let positions = started(&store).positions().expect("a kept model has them");
    assert!(!positions.atomic_with_outputs());
    let mut marks = block_on_ready(positions.marks("kept")).unwrap();
    marks.sort_by_key(|(cover, _)| cover.root.as_ref().unwrap().value[0]);
    assert_eq!(marks, vec![(cover(1), 3), (cover(2), 1)]);
}

/// The bus records an event its handler did not handle (dead-lettered and passed) through the
/// tracker; for a keeper that is an advance from the mark the bus read: the mark moves, and no
/// other stream's does.
#[test]
fn test_the_trackers_record_of_a_passed_event_advances_the_stored_mark() {
    let store = Arc::new(Memory::default());
    hand(&started(&store), book(1, 0..3));
    hand(&started(&store), book(2, 0..1));
    let positions = started(&store).positions().expect("a kept model has them");
    assert!(positions.self_recorded());
    block_on_ready(positions.record("kept", &cover(1), (3, 9))).unwrap();
    let next_of = |root: u8| {
        store
            .marks()
            .unwrap()
            .into_iter()
            .find(|mark| mark.root == [root; 16])
            .map(|mark| mark.next)
    };
    assert_eq!((next_of(1), next_of(2)), (Some(9), Some(1)));
}

/// The identity of the event store as a position ask carries it.
fn identity(of: u8) -> Uuid {
    Uuid::from_bytes([of; 16])
}

/// A positions ask for `streams`, under the store `under`.
fn ask(streams: &[u8], under: Option<u8>) -> PositionsRequest {
    PositionsRequest {
        streams: streams.iter().copied().map(cover).collect(),
        store: under.map(identity),
    }
}

/// The streams (by root byte) a positions answer names, with the last sequence it says applied.
fn answered(held: &Held<Kept>, request: &PositionsRequest) -> Vec<(u8, u64)> {
    let keeper = ProjectorHandler::keeper(held).expect("a kept model keeps its own position");
    let mut found: Vec<(u8, u64)> = block_on_ready(keeper.positions(request))
        .unwrap()
        .positions
        .into_iter()
        .map(|held| {
            (
                held.stream.unwrap().root.unwrap().value[0],
                held.sequence.unwrap().sequence,
            )
        })
        .collect();
    found.sort();
    found
}

/// A held model over a projection opts in to keeping its own position: angzarr keeps none for it
/// and asks. A model held in memory keeps none and is tracked.
#[test]
fn test_a_stored_model_keeps_its_own_position_and_a_memory_model_does_not() {
    let store = Arc::new(Memory::default());
    assert!(ProjectorHandler::keeper(&started(&store)).is_some());
    assert!(ProjectorHandler::keeper(&Held::<Kept>::default()).is_none());
}

/// It answers where it is from its own file: the last sequence it applied on each stream asked,
/// and nothing for a stream it has not seen.
#[test]
fn test_the_keeper_answers_the_last_applied_sequence_from_the_file() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..3));
    hand(&held, book(2, 0..1));
    assert_eq!(answered(&held, &ask(&[1, 2, 3], None)), [(1, 2), (2, 0)]);
    assert_eq!(answered(&held, &ask(&[2], None)), [(2, 0)]);
}

/// A restart over the same store asks its keeper and refolds nothing: the positions are the
/// file's, the rows are restored, and what is handed again is passed over.
#[test]
fn test_a_restart_asks_the_keeper_and_refolds_nothing() {
    let store = Arc::new(Memory::default());
    let first = started(&store);
    answered(&first, &ask(&[1], Some(7)));
    hand(&first, book(1, 0..3));
    drop(first);

    let held = started(&store);
    assert_eq!(answered(&held, &ask(&[1], Some(7))), [(1, 2)]);
    assert_eq!(held.lock().pages[&1], [0, 1, 2], "restored from its file");
    hand(&held, book(1, 0..3));
    assert_eq!(held.lock().folded, 0, "nothing is folded again");
}

/// A projection opened over a store with another identity (the history under it was replaced) is
/// cleared when it is first asked under that identity: its rows and positions are gone, the model
/// is empty, and what the new store holds folds from the start.
#[test]
fn test_a_projection_over_a_different_store_is_cleared_and_refolds() {
    let store = Arc::new(Memory::default());
    let first = started(&store);
    answered(&first, &ask(&[1], Some(7)));
    hand(&first, book(1, 0..3));
    drop(first);

    let held = started(&store);
    assert_eq!(
        held.lock().pages[&1],
        [0, 1, 2],
        "restored before it is asked"
    );
    assert_eq!(
        answered(&held, &ask(&[1], Some(8))),
        [],
        "another store's history is not its own"
    );
    assert!(held.lock().pages.is_empty(), "the model is cleared");
    assert!(store.load().unwrap().docs.is_empty());
    assert!(store.marks().unwrap().is_empty());
    hand(&held, book(1, 0..2));
    assert_eq!(held.lock().pages[&1], [0, 1], "it refolds from the start");
    assert_eq!(answered(&held, &ask(&[1], Some(8))), [(1, 1)]);
}

/// A position asked under no identity (a bus's tracker holds no store) clears nothing.
#[test]
fn test_an_ask_under_no_identity_clears_nothing() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    answered(&held, &ask(&[1], Some(7)));
    hand(&held, book(1, 0..3));
    assert_eq!(answered(&held, &ask(&[1], None)), [(1, 2)]);
    assert_eq!(held.lock().pages[&1], [0, 1, 2]);
}

/// Every position it holds is listed, a page at a time.
#[test]
fn test_the_keeper_lists_every_position_a_page_at_a_time() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    for root in 1..=3 {
        hand(&held, book(root, 0..root.into()));
    }
    let keeper = ProjectorHandler::keeper(&held).unwrap();
    let mut listed = Vec::new();
    let mut token = String::new();
    let mut pages = 0;
    loop {
        let page = block_on_ready(keeper.list_positions(&ListPositionsRequest {
            page_token: token.clone(),
            page_size: 2,
            store: None,
        }))
        .unwrap();
        assert!(page.positions.len() <= 2);
        listed.extend(page.positions.into_iter().map(|held| {
            (
                held.stream.unwrap().root.unwrap().value[0],
                held.sequence.unwrap().sequence,
            )
        }));
        pages += 1;
        if page.next_page_token.is_empty() {
            break;
        }
        token = page.next_page_token;
    }
    listed.sort();
    assert_eq!(listed, [(1, 0), (2, 1), (3, 2)]);
    assert_eq!(pages, 2);
}

/// A clear of named streams removes their rows and positions, and leaves every other stream's.
#[test]
fn test_a_clear_of_named_streams_removes_their_rows_and_positions() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..3));
    hand(&held, book(2, 0..2));
    let keeper = ProjectorHandler::keeper(&held).unwrap();
    block_on_ready(keeper.clear(&ClearRequest {
        streams: vec![cover(1)],
        all: false,
        store: None,
    }))
    .unwrap();
    assert_eq!(answered(&held, &ask(&[1, 2], None)), [(2, 1)]);
    assert!(!held.lock().pages.contains_key(&1));
    assert_eq!(held.lock().pages[&2], [0, 1]);
    let docs: Vec<String> = store
        .load()
        .unwrap()
        .docs
        .into_iter()
        .map(|d| d.key)
        .collect();
    assert_eq!(docs, ["2"]);
    hand(&held, book(1, 0..1));
    assert_eq!(
        held.lock().pages[&1],
        [0],
        "the cleared stream folds from its start"
    );
}

/// A clear of every stream empties the model and the file, as a rebuild starts.
#[test]
fn test_a_clear_of_every_stream_empties_the_model_and_the_file() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..3));
    hand(&held, book(2, 0..2));
    let keeper = ProjectorHandler::keeper(&held).unwrap();
    block_on_ready(keeper.clear(&ClearRequest {
        streams: Vec::new(),
        all: true,
        store: Some(identity(7)),
    }))
    .unwrap();
    assert!(held.lock().pages.is_empty());
    assert!(store.load().unwrap().docs.is_empty());
    assert_eq!(answered(&held, &ask(&[1, 2], Some(7))), []);
}

/// A purge's tombstone is the self-positioned projector's notice: its fold removes the stream's
/// rows and the position the keeper then answers is the tombstone's.
#[test]
fn test_a_tombstone_removes_the_streams_rows_and_moves_the_answered_position() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..2));
    let mut closed = book(1, 2..2);
    closed.pages.push(tombstone::page(2));
    closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(3));
    hand(&held, closed);
    assert!(store.load().unwrap().docs.is_empty());
    assert!(!held.lock().pages.contains_key(&1));
    assert_eq!(answered(&held, &ask(&[1], None)), [(1, 2)]);
}

/// A tombstone's fold deletes the stream's document in the same commit.
#[test]
fn test_a_tombstone_deletes_the_streams_document() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..2));
    let mut closed = book(1, 2..2);
    closed.pages.push(tombstone::page(2));
    closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(3));
    hand(&held, closed);
    assert!(store.load().unwrap().docs.is_empty());
    assert_eq!(store.load().unwrap().marks[0].next, 3);
}

/// A commit that fails is SAID (the held model says it is not persisted), the
/// model still folds, and the next fold's commit carries what the failed one
/// left: the rows catch up, and the mark is never ahead of them.
#[test]
fn test_a_failed_commit_is_said_and_the_next_one_carries_its_documents() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    store.failing.store(true, Ordering::SeqCst);
    hand(&held, book(1, 0..2));
    assert!(held.unpersisted().is_some_and(|why| !why.is_empty()));
    assert!(
        store.load().unwrap().marks.is_empty(),
        "no mark without its rows"
    );
    assert_eq!(
        held.lock().pages[&1],
        [0, 1],
        "the model folded all the same"
    );

    store.failing.store(false, Ordering::SeqCst);
    hand(&held, book(2, 0..1));
    assert!(held.unpersisted().is_none());
    let keys: Vec<_> = store
        .load()
        .unwrap()
        .docs
        .iter()
        .map(|d| d.key.clone())
        .collect();
    assert_eq!(
        keys,
        ["1", "2"],
        "the failed fold's document rode the next commit"
    );
}

/// A model with no shape (the default) is held in memory: nothing is stored.
#[test]
fn test_a_model_with_no_shape_stores_nothing() {
    #[derive(Default)]
    struct Plain;
    impl Model for Plain {
        const NAME: &'static str = "plain";
        fn project(&mut self, _: &EventBook) -> Result<(), PayloadError> {
            Ok(())
        }
        fn view(&self, _: &Cover) -> Option<Any> {
            None
        }
    }
    assert!(Held::<Plain>::default().positions().is_none());
    let store = Arc::new(Memory::default());
    assert!(Held::<Plain>::stored(None, store.clone()).is_err());
}

/// A held model over a projection tells the catch-up where to resume; one in
/// memory tells it nothing.
#[test]
fn test_a_stored_held_offers_its_positions() {
    let store = Arc::new(Memory::default());
    assert!(started(&store).positions().is_some());
    assert!(Held::<Kept>::default().positions().is_none());
}

/// An advance of stream `root` to `past`, from the position `held` the caller read (None: it read
/// none).
fn advance_of(root: u8, past: u64, held: Option<u64>) -> AdvanceRequest {
    AdvanceRequest {
        stream: Some(cover(root)),
        past: Some(Sequence::at(past)),
        held: held.map(Sequence::at),
        store: None,
    }
}

fn advanced(
    held: &Held<Kept>,
    request: &AdvanceRequest,
) -> Result<(), angzarr_embedded::angzarr_router::error::CodedError> {
    let keeper = ProjectorHandler::keeper(held).expect("a kept model keeps its own position");
    block_on_ready(keeper.advance(request)).map(|_| ())
}

/// A keeper at `held` records `past` as applied in one commit, and the view is unchanged: an
/// event passed over without being handed (a deleted letter) still moves the position.
#[test]
fn test_advance_at_the_held_position_records_past() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..3));
    let commits = store.commits.load(Ordering::SeqCst);
    advanced(&held, &advance_of(1, 3, Some(2))).unwrap();
    assert_eq!(answered(&held, &ask(&[1], None)), [(1, 3)]);
    assert_eq!(store.commits.load(Ordering::SeqCst), commits + 1);
    assert_eq!(held.lock().pages[&1].clone(), [0, 1, 2]);
}

/// A stream never seen is held at nothing: an advance from no position records `past`.
#[test]
fn test_advance_of_an_unseen_stream_from_no_position_records_past() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    advanced(&held, &advance_of(1, 0, None)).unwrap();
    assert_eq!(answered(&held, &ask(&[1], None)), [(1, 0)]);
}

/// A recorded advance holds across a restart: the mark is the file's.
#[test]
fn test_an_advanced_position_survives_a_restart() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..1));
    advanced(&held, &advance_of(1, 1, Some(0))).unwrap();
    let restarted = started(&store);
    assert_eq!(answered(&restarted, &ask(&[1], None)), [(1, 1)]);
}

/// At `past` or beyond, nothing changes and nothing is committed.
#[test]
fn test_advance_at_or_past_past_changes_nothing() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..5));
    let commits = store.commits.load(Ordering::SeqCst);
    advanced(&held, &advance_of(1, 4, Some(2))).unwrap();
    advanced(&held, &advance_of(1, 2, Some(0))).unwrap();
    assert_eq!(answered(&held, &ask(&[1], None)), [(1, 4)]);
    assert_eq!(store.commits.load(Ordering::SeqCst), commits);
}

/// Anywhere else is refused POSITION_MOVED, naming the position the caller read and the one held,
/// and the position stays where it was.
#[test]
fn test_advance_from_any_other_position_is_refused_position_moved() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..3));
    let commits = store.commits.load(Ordering::SeqCst);
    let refused = advanced(&held, &advance_of(1, 9, Some(0))).unwrap_err();
    assert_eq!(refused.code, AngzarrReason::PositionMoved.as_str_name());
    assert_eq!(refused.extras["expected"], "1");
    assert_eq!(refused.extras["actual"], "3");
    assert_eq!(
        refused.grpc,
        GrpcCode::FailedPrecondition,
        "the status angzarr declares"
    );
    assert_eq!(answered(&held, &ask(&[1], None)), [(1, 2)]);
    assert_eq!(store.commits.load(Ordering::SeqCst), commits);
}

/// A caller that read no position, against a stream the keeper has seen, is refused too.
#[test]
fn test_advance_from_no_position_against_a_seen_stream_is_refused() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..1));
    let refused = advanced(&held, &advance_of(1, 5, None)).unwrap_err();
    assert_eq!(refused.code, AngzarrReason::PositionMoved.as_str_name());
    assert_eq!(refused.extras["expected"], "0");
    assert_eq!(refused.extras["actual"], "1");
}

/// After an advance the stream resumes from `past`: a page at `past` is passed over, the next folds.
#[test]
fn test_a_fold_after_an_advance_resumes_past_it() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..2));
    advanced(&held, &advance_of(1, 2, Some(1))).unwrap();
    hand(&held, book(1, 2..4));
    assert_eq!(held.lock().pages[&1].clone(), [0, 1, 3]);
    assert_eq!(answered(&held, &ask(&[1], None)), [(1, 3)]);
}

/// A commit that fails is said, and the position does not move.
#[test]
fn test_a_failed_advance_commit_is_said_and_moves_nothing() {
    let store = Arc::new(Memory::default());
    let held = started(&store);
    hand(&held, book(1, 0..1));
    store.failing.store(true, Ordering::SeqCst);
    advanced(&held, &advance_of(1, 1, Some(0))).unwrap_err();
    store.failing.store(false, Ordering::SeqCst);
    assert_eq!(answered(&held, &ask(&[1], None)), [(1, 0)]);
}
