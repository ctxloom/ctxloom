//! The session index kept in a projection of its own: a start restores it from its rows and its
//! catch-up resumes from the stored marks, so nothing refolds from sequence 0.

use std::sync::Arc;

use projection_ports::{MemoryProjection, Projection as _, Query};

use super::*;
use crate::{ProjectRow, SessionRow};

const TREE: &str = "projects/p/checkouts/c/library";
const PATH: &str = "content/bundles/v2/review/fragments/a.md";

fn projection() -> Arc<MemoryProjection> {
    Arc::new(MemoryProjection::new(
        <SessionIndex as held_projection::Model>::SHAPE
            .expect("the session index keeps a projection"),
    ))
}

/// The index started over `store`, its catch-up resuming from the stored marks: what a daemon
/// start does.
fn opened(store: &Arc<MemoryProjection>) -> Index {
    SessionIndex::caught_up(SessionIndexes::stored(None, store.clone()).unwrap())
}

/// Everything a reader of the index asks of it.
#[derive(Debug, PartialEq)]
struct Answers {
    records: Vec<SessionRecord>,
    rows: Vec<(String, SessionRow)>,
    projects: Vec<ProjectRow>,
}

fn answers(index: &Index) -> Answers {
    let held = index.projector().index();
    Answers {
        records: held.records(),
        rows: held
            .rows()
            .iter()
            .map(|(id, row)| (id.clone(), (**row).clone()))
            .collect(),
        projects: held.projects(),
    }
}

/// The project that names the sessions' project, handed as the projector port hands it.
fn name_project(index: &Index) {
    hand(index.projector(), project_book(Some("river"), 1));
}

fn loadout() -> runs::Loadout {
    run_loadout("review", &[(TREE, PATH, "v1")])
}

/// Two sessions: the first bound, kept, with a loadout recorded, told a change it is owed, its
/// runner placed and a transcript of a prompt, words and a turn's end; the second with a prompt.
fn story(project: &mut Project, index: &mut Index) {
    name_project(index);
    project.run(index, FIRST, mint("amber-swift-owl"));
    project.run(index, SECOND, mint("calm-fox"));
    project.bound(index, FIRST, bind("n1", "/t/1.jsonl"));
    project.run(index, FIRST, SetKept { kept: true });
    project.loaded(index, FIRST, 0, loadout());
    project.run_book(index, runner_started(FIRST, 1, "/work/ws"));
    project.run_book(index, prompt(FIRST, "p1", "Fix the build"));
    project.run_book(index, words(FIRST, "p1", 0, "Done."));
    project.run_book(index, turn_end(FIRST, "p1"));
    project.run_book(index, owed(TREE, &loadout(), &[(PATH, "v2")]));
    project.run_book(index, owed(TREE, &loadout(), &[(PATH, "v3")]));
    project.run_book(index, prompt(SECOND, "p1", "Other work"));
}

/// What comes after, which needs the restored fold to go on from: a second run whose lines fold
/// in between the first's (its transcript renumbered), a late line of the first, a clear, and
/// the owed change delivered.
fn afterwards(project: &mut Project, index: &mut Index) {
    project.run_on_run(index, enqueue_run_at(FIRST, 2, Some(at("/second"))));
    let [second, clear] = second_runs_lines(FIRST, 2);
    project.run_on_run(index, second);
    project.run_book(index, words(FIRST, "p1", 1, "More of the first run"));
    project.run_on_run(index, clear);
    project.run(index, SECOND, SetKept { kept: true });
    project.run_book(
        index,
        fact(
            FIRST,
            wire(&sessions::RecordContextRedelivered {
                bundles: vec!["review-bundle".to_string()],
                cause: String::new(),
                size: 1,
                sha256: String::new(),
                carried_by: "UserPromptSubmit".to_string(),
                files: vec![sessions::LoadedFile {
                    tree: TREE.to_string(),
                    path: PATH.to_string(),
                    content_id: "v2".to_string(),
                }],
            }),
            "redelivered:1",
        ),
    );
}

/// A restart restores the index from the rows (the store is not asked) and its catch-up resumes
/// from the marks, not from 0.
#[test]
fn test_a_restart_restores_the_index_without_a_refold_from_0() {
    let store = projection();
    let mut project = Project::new();
    let mut live = opened(&store);
    story(&mut project, &mut live);
    let before = answers(&live);
    assert_eq!(before.records.len(), 2);
    drop(live);

    let mut restarted = opened(&store);
    assert_eq!(answers(&restarted), before, "restored from the rows alone");
    let marks = ready(
        restarted
            .projector()
            .positions()
            .expect("a stored index has positions")
            .marks("session-index"),
    )
    .unwrap();
    assert!(
        marks.len() >= 3,
        "the sessions' and the run's streams have marks: {marks:?}"
    );
    // A catch-up over the whole store hands the restarted index only what it is owed: nothing.
    let at = restarted.projector().position();
    project.catch_up(&mut restarted);
    assert_eq!(restarted.projector().position(), at, "nothing was folded");
    assert_eq!(answers(&restarted), before);
}

/// A restored index answers as a fold from 0 does, and goes on folding as one: the second run's
/// lines find their session, the transcript renumbers, the owed change is delivered.
#[test]
fn test_a_restored_index_equals_a_refold_from_0_and_folds_on_as_it_does() {
    let store = projection();
    let mut project = Project::new();
    let mut live = opened(&store);
    story(&mut project, &mut live);
    drop(live);
    let mut restored = opened(&store);
    let mut refolded = project.rebuilt();
    name_project(&refolded);
    assert_eq!(answers(&restored), answers(&refolded));

    // Both go on from here, through the one store.
    afterwards(&mut project, &mut restored);
    project.catch_up(&mut refolded);
    assert_eq!(answers(&restored), answers(&refolded));

    // And what that left is what a second restart restores.
    drop(restored);
    assert_eq!(answers(&opened(&store)), answers(&refolded));
}

/// An index that folded from the store out of order (a later run's lines before an earlier
/// run's late ones) keeps its transcript in the order its lines happened.
#[test]
fn test_a_transcript_folded_out_of_order_is_restored_in_time_order() {
    let mut project = Project::new();
    let mut scratch = SessionIndex::catch_up();
    story(&mut project, &mut scratch);
    afterwards(&mut project, &mut scratch);
    let store = projection();
    let mut started = opened(&store);
    project.catch_up(&mut started);
    name_project(&started);
    let before = answers(&started);
    drop(started);
    let restored = opened(&store);
    assert_eq!(answers(&restored), before);
    let mut refolded = project.rebuilt();
    name_project(&refolded);
    project.catch_up(&mut refolded);
    assert_eq!(answers(&restored), answers(&refolded));
}

/// The same books handed again (a restart's catch-up can overlap by a book) fold nothing twice,
/// live and after a restart.
#[test]
fn test_books_handed_again_fold_nothing_twice() {
    let store = projection();
    let mut project = Project::new();
    let mut live = opened(&store);
    story(&mut project, &mut live);
    afterwards(&mut project, &mut live);
    let once = answers(&live);

    // A catch-up that starts from 0 over the same index meets every page again.
    let mut again = SessionIndex::caught_up(live.projector().clone());
    let at = live.projector().position();
    project.catch_up(&mut again);
    assert_eq!(answers(&live), once, "handed again live");
    assert_eq!(live.projector().position(), at);
    drop((live, again));

    let restarted = SessionIndexes::stored(None, store.clone()).unwrap();
    let mut from_0 = CatchUp::new(&crate::SOURCES, restarted.clone()).unwrap();
    project.catch_up(&mut from_0);
    let after = answers(&SessionIndex::caught_up(restarted));
    assert_eq!(after, once, "handed again after a restart");
    assert_eq!(answers(&opened(&store)), once, "and the rows say the same");
}

/// A purged session's rows go with it: its stream, transcript, loadout and what it was owed, and
/// a session minted again over the same root starts afresh.
#[test]
fn test_a_purged_session_leaves_no_rows_and_is_not_restored() {
    let store = projection();
    let mut project = Project::new();
    let mut live = opened(&store);
    story(&mut project, &mut live);
    let rows_of = |root: &str| -> usize {
        ["streams", "context"]
            .iter()
            .map(|collection| {
                store
                    .query(&Query::all(collection))
                    .unwrap()
                    .into_iter()
                    .filter(|doc| doc.key.starts_with(root))
                    .count()
            })
            .sum()
    };
    let first = hex::encode([FIRST; 16]);
    assert!(rows_of(&first) >= 2, "the first session has its rows");

    project.purge(FIRST);
    project.catch_up(&mut live);
    assert_eq!(live.projector().index().find_by_id(&id_text(FIRST)), None);
    assert_eq!(rows_of(&first), 0, "every row of the session is deleted");
    let after = answers(&live);
    drop(live);
    let restarted = opened(&store);
    assert_eq!(answers(&restarted), after);
    assert_eq!(harps(&restarted), ["calm-fox"]);

    // Minted again over the purged root: afresh, owed nothing, no loadout.
    let mut restarted = restarted;
    project.run(&mut restarted, FIRST, mint("amber-swift-owl"));
    let record = restarted
        .projector()
        .index()
        .find_by_id(&id_text(FIRST))
        .unwrap();
    assert_eq!(
        (record.loadout, record.context, record.kept),
        (None, None, false)
    );
}

/// A project stream's registration is kept, and a closed project stream takes its row with it.
#[test]
fn test_a_projects_registration_is_restored_and_a_closed_one_is_forgotten() {
    let store = projection();
    let live = opened(&store);
    hand(live.projector(), project_book(Some("river"), 1));
    assert_eq!(
        live.projector().index().project_harp("calm-otter"),
        Some("calm-otter")
    );
    drop(live);
    let restarted = opened(&store);
    assert_eq!(
        restarted.projector().index().project_harp("calm-otter"),
        Some("calm-otter")
    );
    let mut closed = project_book(None, 2);
    closed
        .pages
        .push(angzarr_embedded::angzarr_ports::tombstone::page(1));
    hand(restarted.projector(), closed);
    assert_eq!(
        restarted.projector().index().project_harp("calm-otter"),
        None
    );
    drop(restarted);
    assert_eq!(
        opened(&store)
            .projector()
            .index()
            .project_harp("calm-otter"),
        None
    );
}

/// Rows that are not the index's are refused at the start, not restored as a default.
#[test]
fn test_rows_that_are_no_session_state_refuse_the_start() {
    let store = projection();
    store
        .commit(projection_ports::Commit {
            ops: vec![projection_ports::Op::Put(projection_ports::Doc {
                collection: "streams",
                key: hex::encode([FIRST; 16]),
                index: Vec::new(),
                body: vec![0xff, 0xff, 0xff],
            })],
            mark: None,
        })
        .unwrap();
    assert!(SessionIndexes::stored(None, store).is_err());
}

/// The shape names the state types the rows hold, so a state package bumped by a change of the
/// fold clears the projection and refolds it.
#[test]
fn test_the_shape_names_the_state_types_the_rows_hold() {
    let fingerprint = <SessionIndex as held_projection::Model>::SHAPE
        .expect("a shape")
        .fingerprint();
    assert!(
        fingerprint.contains("ctxloom.sessions.state.v1.SessionState"),
        "{fingerprint}"
    );
}

/// The index stores no transcript (U4b): a run's capture events fold nothing into a row, and the
/// text of a prompt appears in none of the index's rows (the session log holds the one copy).
#[test]
fn test_the_index_stores_no_transcript() {
    let store = projection();
    let mut project = Project::new();
    let mut live = opened(&store);
    story(&mut project, &mut live);
    let text = "a prompt only the transcript holds";
    project.run_book(&mut live, prompt(FIRST, "px", text));
    for collection in ["streams", "context", "places", "runs", "projects"] {
        for doc in store.query(&Query::all(collection)).unwrap() {
            assert!(
                !String::from_utf8_lossy(&doc.body).contains(text),
                "the {collection} row {} holds the transcript",
                doc.key
            );
        }
    }
    let names: Vec<&str> = <crate::SessionIndex as held_projection::Model>::SHAPE
        .expect("the index keeps a projection")
        .collections
        .iter()
        .map(|collection| collection.name)
        .collect();
    assert!(
        !names.contains(&"entries") && !names.contains(&"transcripts"),
        "{names:?}"
    );
}
