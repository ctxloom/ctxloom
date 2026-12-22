//! The board kept in a projection of its own: a start restores it from its rows and its catch-up
//! resumes from the stored marks, so nothing refolds from sequence 0.

use std::sync::Arc;

use projection_ports::{MemoryProjection, Projection as _, Query};

use super::*;

const SECOND: &str = KID;

fn projection() -> Arc<MemoryProjection> {
    Arc::new(MemoryProjection::new(
        <Board as held_projection::Model>::SHAPE.expect("the board keeps a projection"),
    ))
}

/// The board started over `store`: what a daemon start does.
fn opened(store: &Arc<MemoryProjection>) -> Boards {
    Boards::stored(None, store.clone()).unwrap()
}

fn hand(boards: &Boards, books: &[EventBook]) {
    for one in books {
        ready(boards.dispatch(&ProjectRequest {
            resequenced: false,
            events: Some(one.clone()),
        }))
        .unwrap();
    }
}

fn ended(incarnation: u32, cause: &str) -> Any {
    SessionEvent::IncarnationEnded(sessions::IncarnationEnded {
        incarnation,
        cause: cause.to_string(),
        notice_parent: true,
        harp: "kid-harp".to_string(),
        owner: Some(SessionRef {
            project_id: "calm-otter".to_string(),
            session: "owner".to_string(),
        }),
        engine: "claude-code".to_string(),
        ..Default::default()
    })
    .to_any()
}

fn queued(id: &str) -> Any {
    RunEvent::TurnQueued(TurnQueued {
        session: String::new(),
        prompt_ref: String::new(),
        resume: true,
        message_ids: vec![id.to_string()],
        delivery: TurnDelivery::Wake,
        requester: None,
        retry: false,
    })
    .to_any()
}

/// Two sessions and a run: the first minted with an owner, a child admitted, a clear asked, its
/// own launch, two incarnations' ends and a titler attempt handed; its run enqueued, with turns
/// completed, interrupted and failed, a first prompt, and an end with its words.
fn story() -> Vec<EventBook> {
    let admitted = ChildAdmitted {
        child: Some(SessionRef {
            project_id: "calm-otter".to_string(),
            session: "kid".to_string(),
        }),
        child_root: "/work".to_string(),
        output_dir: "/work/out".to_string(),
        depth: 1,
        ..Default::default()
    };
    let mut first = minted(Some("owner"));
    first.extend([
        SessionEvent::ChildAdmitted(admitted).to_any(),
        SessionEvent::ClearRequested(ClearRequested {
            clear_id: "c1".to_string(),
        })
        .to_any(),
        agent_launched("a1"),
        ended(1, "orphaned"),
        handed(1).to_any(),
    ]);
    let mut run = run_events();
    run.insert(
        1,
        RunEvent::PromptSubmitted(runs::PromptSubmitted {
            prompt_id: "p0".to_string(),
            prompt: "Fix the build".to_string(),
            extra: Default::default(),
        })
        .to_any(),
    );
    run.push(
        RunEvent::TurnConcluded(runs::TurnConcluded {
            turn: 6,
            message_ids: vec!["m9".to_string()],
            harp: String::new(),
            owner: None,
            session: String::new(),
            incarnation: 0,
            outcome: runs::TurnConcludedOutcome::Failed(runs::TurnConcludedFailed {
                class: TurnFailureClass::EngineError,
                detail: "boom".to_string(),
            }),
        })
        .to_any(),
    );
    vec![
        book(SESSION_DOMAIN, root(), 0, first),
        book(RUN_DOMAIN, run_root(ID, 1), 0, run),
        book(SESSION_DOMAIN, kid_root(), 0, minted(None)),
    ]
}

/// What comes after, which needs the restored fold to go on from: the clear handed, the second
/// incarnation owed and ended, the run's end, and a second run.
fn afterwards() -> Vec<EventBook> {
    let next = |events: &[EventBook]| events[0].next_sequence.map_or(0, |at| at.sequence);
    let first = story();
    let at_session = next(&first[..1]);
    let at_run = next(&first[1..2]);
    vec![
        book(
            SESSION_DOMAIN,
            root(),
            at_session,
            vec![
                SessionEvent::ClearHanded(ClearHanded {
                    clear_id: "c1".to_string(),
                })
                .to_any(),
                SessionEvent::IncarnationOwed(IncarnationOwed {
                    incarnation: 2,
                    reason: "rehost".to_string(),
                    runtime: String::new(),
                })
                .to_any(),
                ended(2, "runner-exit"),
            ],
        ),
        book(
            RUN_DOMAIN,
            run_root(ID, 1),
            at_run,
            vec![
                queued("m10"),
                RunEvent::RunEnded(runs::RunEnded {
                    cause: runs::EndCause::LaunchFailed,
                    exit_code: None,
                    detail: "program not found".to_string(),
                    code: String::new(),
                    args: Vec::new(),
                    refusals: Vec::new(),
                    notices: Vec::new(),
                    exit_status: 0,
                    session: String::new(),
                    stop_cause: String::new(),
                    native_bound: false,
                    incarnation: 1,
                    unfinished: Vec::new(),
                    viewed_trees: Vec::new(),
                    exit_signal: None,
                    unfinished_messages: Vec::new(),
                })
                .to_any(),
            ],
        ),
        book(
            RUN_DOMAIN,
            run_root(ID, 2),
            0,
            vec![RunEvent::RunEnqueued(RunEnqueued {
                face: None,
                session: ID.to_string(),
                incarnation: 2,
                mode: RunMode::Structured,
                grant: None,
                spec: None,
                harp: String::new(),
                owner: None,
                engine: String::new(),
                location: None,
            })
            .to_any()],
        ),
    ]
}

/// Everything a reader of the board asks of it, as text so the comparison names what differs.
fn answers(boards: &Boards) -> String {
    let board = boards.board();
    let now = Timestamp {
        seconds: 1_000_000,
        nanos: 0,
    };
    let mut out = format!("{:#?}\n", board.sessions().collect::<Vec<_>>());
    for id in [ID, SECOND] {
        out += &format!(
            "{id}: {:?} {:?} {:?} {:?} {:?} {:?} {:?}\n",
            board.admitted(id),
            board.launch_of(id),
            board.clears(id),
            board.last_end(id),
            board.ends(id),
            board.agent(id),
            board.run_open("calm-otter", "kid-harp"),
        );
    }
    for incarnation in [1, 2] {
        out += &format!("{:#?}\n", board.run(ID, incarnation));
    }
    out += &format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        board.unvisited(),
        board.unsettled("calm-otter"),
        board.titles_owed(now),
        board.titles_lost(),
        board.awaiting_titler(),
        board.live_runs(RunMode::Structured),
        board.lapsed(),
        board.restarts_due(),
    );
    out
}

/// A restart restores the board from the rows (the store is not asked) and its catch-up resumes
/// from the marks, not from 0.
#[test]
fn test_a_restart_restores_the_board_without_a_refold_from_0() {
    let store = projection();
    let live = opened(&store);
    hand(&live, &story());
    let before = answers(&live);
    assert!(before.contains("Fix the build"), "{before}");
    drop(live);

    let restarted = opened(&store);
    assert_eq!(answers(&restarted), before, "restored from the rows alone");
    let marks = ready(
        restarted
            .positions()
            .expect("a stored board has positions")
            .marks("daemon-board"),
    )
    .unwrap();
    let next = |domain: &str, root: &Uuid| {
        marks
            .iter()
            .find(|(cover, _)| cover.aggregate == domain && cover.root.as_ref() == Some(root))
            .map(|(_, next)| *next)
    };
    assert_eq!(next(SESSION_DOMAIN, &root()), Some(7));
    assert_eq!(next(RUN_DOMAIN, &run_root(ID, 1)), Some(7));
    assert_eq!(next(SESSION_DOMAIN, &kid_root()), Some(2));
}

/// A restored board answers as a fold from 0 does, and goes on folding as one: the clear is
/// retired, the second incarnation ends, the run's end is recorded, a second run is on the board.
#[test]
fn test_a_restored_board_equals_a_refold_from_0_and_folds_on_as_it_does() {
    let store = projection();
    hand(&opened(&store), &story());
    let restored = opened(&store);
    let refolded = Boards::default();
    hand(&refolded, &story());
    assert_eq!(answers(&restored), answers(&refolded));

    hand(&restored, &afterwards());
    hand(&refolded, &afterwards());
    assert_eq!(answers(&restored), answers(&refolded));
    {
        let board = restored.board();
        assert!(board.clears(ID).is_empty(), "the clear was handed");
        assert_eq!(board.last_end(ID), Some((2, "runner-exit")));
        assert_eq!(board.run(ID, 1).unwrap().end_detail, "program not found");
        assert!(board.run(ID, 2).is_some());
    }
    drop(restored);
    assert_eq!(answers(&opened(&store)), answers(&refolded));
}

/// The same books handed again (a restart's catch-up can overlap by a book) fold nothing twice,
/// before and after a restart.
#[test]
fn test_books_handed_again_fold_nothing_twice() {
    let store = projection();
    let live = opened(&store);
    hand(&live, &story());
    hand(&live, &afterwards());
    let once = answers(&live);
    let at = live.position();
    hand(&live, &story());
    hand(&live, &afterwards());
    assert_eq!(answers(&live), once, "handed again live");
    assert_eq!(live.position(), at, "and nothing was folded");
    drop(live);

    let restarted = opened(&store);
    let at = restarted.position();
    hand(&restarted, &story());
    hand(&restarted, &afterwards());
    assert_eq!(answers(&restarted), once, "handed again after a restart");
    assert_eq!(restarted.position(), at);
    assert_eq!(answers(&opened(&store)), once, "and the rows say the same");
}

/// A purged stream's rows go with it, and one written again over the same root starts afresh.
#[test]
fn test_a_purged_stream_leaves_no_rows_and_is_not_restored() {
    use angzarr_embedded::angzarr_ports::tombstone;
    let store = projection();
    let live = opened(&store);
    hand(&live, &story());
    let rows = |collection: &'static str, key: &str| {
        store
            .query(&Query::all(collection))
            .unwrap()
            .into_iter()
            .filter(|doc| doc.key == key)
            .count()
    };
    let run = run_text(ID, 1);
    assert_eq!((rows("sessions", ID), rows("runs", &run)), (1, 1));

    let purge = |domain: &str, root: Uuid, at: u64| {
        let mut closed = book(domain, root, at, Vec::new());
        closed.pages.push(tombstone::page(at));
        closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(at + 1));
        closed
    };
    hand(&live, &[purge(SESSION_DOMAIN, root(), 7)]);
    hand(&live, &[purge(RUN_DOMAIN, run_root(ID, 1), 7)]);
    assert!(live.board().session(ID).is_none());
    assert_eq!((rows("sessions", ID), rows("runs", &run)), (0, 0));
    let after = answers(&live);
    drop(live);

    let restarted = opened(&store);
    assert_eq!(answers(&restarted), after);
    assert!(restarted.board().session(ID).is_none());
    assert!(restarted.board().run(ID, 1).is_none());
    assert!(
        restarted.board().session(SECOND).is_some(),
        "another's stays"
    );

    // Written again over the purged roots: afresh, nothing of the earlier fold.
    hand(
        &restarted,
        &[after_tombstone(SESSION_DOMAIN, root(), 9, minted(None))],
    );
    assert!(restarted.board().admitted(ID).is_empty());
    assert!(restarted.board().session(ID).is_some());
}

/// Rows that are no state of the board's are refused at the start, not restored as a default.
#[test]
fn test_rows_that_are_no_state_refuse_the_start() {
    for (collection, key) in [
        ("sessions", ID),
        ("runs", "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c"),
    ] {
        let store = projection();
        store
            .commit(projection_ports::Commit {
                ops: vec![projection_ports::Op::Put(projection_ports::Doc {
                    collection,
                    key: key.to_string(),
                    index: Vec::new(),
                    body: b"{\"state\":\"ffffff\"}".to_vec(),
                })],
                mark: None,
            })
            .unwrap();
        assert!(Boards::stored(None, store).is_err(), "{collection}");
    }
}

/// The shape names the state types the rows hold, so a state package bumped by a change of the
/// fold clears the projection and refolds it.
#[test]
fn test_the_shape_names_the_state_types_the_rows_hold() {
    let fingerprint = <Board as held_projection::Model>::SHAPE
        .expect("a shape")
        .fingerprint();
    assert!(
        fingerprint.contains("ctxloom.sessions.state.v1.SessionState"),
        "{fingerprint}"
    );
    assert!(
        fingerprint.contains("ctxloom.runs.state.v1.RunState"),
        "{fingerprint}"
    );
}
