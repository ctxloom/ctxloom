//! The daemon's board (D18, S-d): sessions and runs folded as their
//! aggregates fold them, in whatever order a catch-up hands their streams.

use angzarr_embedded::angzarr_router::hpb::ProjectRequest;
use angzarr_embedded::testing::block_on_ready as ready;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::Timestamp;
use angzarr_embedded::{Any, Payload, ProjectorHandler};
use runs::{
    run_root, RunEnqueued, RunEvent, RunMode, TurnCompletedRecorded, TurnDelivery,
    TurnFailedRecorded, TurnFailureClass, TurnQueued, RUN_DOMAIN,
};
use sessions::{
    AgentLaunch, AgentLaunched, ChildAdmitted, ClearHanded, ClearRequested, Delivery,
    IncarnationOwed, MessageSent, Origin, SenderTurn, SessionClosed, SessionEvent, SessionMinted,
    SessionRef, SESSION_DOMAIN,
};

use crate::{catch_up, run_text, Admission, Board, Boards, EndedTurn, Interruption, TurnFailure};

pub(crate) const ID: &str = "0b0b0b0b-0b0b-0b0b-0b0b-0b0b0b0b0b0b";

pub(crate) fn root() -> Uuid {
    Uuid::from_bytes([0x0b; 16])
}

pub(crate) fn page(sequence: u64, any: Any) -> EventPage {
    EventPage {
        sequence,
        body: Some(event_page::Body::Event(any)),
        meta: None,
    }
}

pub(crate) fn book(domain: &str, root: Uuid, first: u64, events: Vec<Any>) -> EventBook {
    let pages: Vec<EventPage> = (first..)
        .zip(events)
        .map(|(sequence, any)| page(sequence, any))
        .collect();
    let next = pages.last().map_or(0, |p| p.sequence + 1);
    EventBook {
        cover: Some(Cover {
            domain: domain.to_string(),
            root: Some(root),
            edition: None,
        }),
        pages,
        next_sequence: next,
        snapshot: None,
        ..Default::default()
    }
}

/// A book a purge's tombstone at `at` opens, then `events` after it: what a
/// stream purged and written again hands a reader.
pub(crate) fn after_tombstone(domain: &str, root: Uuid, at: u64, events: Vec<Any>) -> EventBook {
    let mut after = book(domain, root, at + 1, events);
    after
        .pages
        .insert(0, angzarr_embedded::angzarr_ports::tombstone::page(at));
    after.next_sequence = after.pages.last().map_or(at + 1, |p| p.sequence + 1);
    after
}

pub(crate) fn minted(owner: Option<&str>) -> Vec<Any> {
    vec![
        SessionEvent::SessionMinted(SessionMinted {
            harp: "kid-harp".to_string(),
            project_id: "calm-otter".to_string(),
            project_dir: "/work".to_string(),
            output_dir: "/work/out".to_string(),
            engine: "claude-code".to_string(),
            origin: Origin::Agent,
            started_at: None,
            depth: 1,
            owner: owner.map(|session| SessionRef {
                project_id: "calm-otter".to_string(),
                session: session.to_string(),
            }),
            workspace: "none".to_string(),
            title: None,
            runtime: String::new(),
        })
        .to_any(),
        SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 1,
            reason: "first".to_string(),
            runtime: String::new(),
        })
        .to_any(),
    ]
}

fn run_events() -> Vec<Any> {
    vec![
        RunEvent::RunEnqueued(RunEnqueued {
            face: None,
            session: ID.to_string(),
            incarnation: 1,
            mode: RunMode::Structured,
            grant: None,
            spec: None,
            harp: String::new(),
            owner: None,
            engine: String::new(),
            location: None,
        })
        .to_any(),
        RunEvent::TurnQueued(TurnQueued {
            session: String::new(),
            prompt_ref: String::new(),
            resume: true,
            message_ids: vec!["m1".to_string()],
            delivery: TurnDelivery::Wake,

            requester: None,
        })
        .to_any(),
        RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
            turn: 1,
            native_key: String::new(),
            exit_code: 0,
            message_ids: vec!["m1".to_string()],
            ..Default::default()
        })
        .to_any(),
        RunEvent::TurnQueued(TurnQueued {
            session: String::new(),
            prompt_ref: String::new(),
            resume: true,
            message_ids: vec!["m2".to_string()],
            delivery: TurnDelivery::Wake,

            requester: None,
        })
        .to_any(),
        RunEvent::TurnInterrupted(runs::TurnInterrupted {
            turn: 3,
            message_ids: vec!["m2".to_string()],
            requester: None,
            cause: "stopped".to_string(),
            output: "cut".to_string(),
            harp: String::new(),
            owner: None,
            session: String::new(),
            engine: String::new(),
        })
        .to_any(),
    ]
}

/// A session on the board has the state its aggregate folds: harp, open
/// incarnation and owner, findable by harp and counted.
#[test]
fn a_session_is_folded_as_its_aggregate_folds_it() {
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(Some("owner"))))
        .unwrap();
    let state = board.session(ID).expect("the session is on the board");
    assert_eq!(state.harp, "kid-harp");
    assert_eq!(state.open_incarnation, Some(1));
    assert_eq!(state.owner.as_ref().unwrap().session, "owner");
    assert_eq!(board.find("kid-harp").unwrap().0, ID);
    assert!(board.find("nobody").is_none());
    assert_eq!(board.sessions().count(), 1);
}

/// A later book continues the session's stream, while one opened by a purge
/// tombstone starts the fold afresh.
#[test]
fn a_later_book_continues_the_stream_and_one_after_a_tombstone_starts_it_afresh() {
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(None)))
        .unwrap();
    let closed = SessionEvent::SessionClosed(SessionClosed {
        cause: "done".to_string(),
        requester: None,
        ..Default::default()
    })
    .to_any();
    board
        .project(&book(SESSION_DOMAIN, root(), 2, vec![closed]))
        .unwrap();
    let state = board.session(ID).unwrap();
    assert!(state.closed);
    assert_eq!(state.harp, "kid-harp", "the earlier events still hold");
    board
        .project(&after_tombstone(SESSION_DOMAIN, root(), 3, minted(None)))
        .unwrap();
    assert!(
        !board.session(ID).unwrap().closed,
        "folded afresh after the tombstone"
    );
}

/// A run keeps its state across books and the turns it ended, in order, with
/// the interruption of the one cut short.
#[test]
fn a_run_keeps_its_state_and_the_turns_it_ended() {
    let mut board = Board::new();
    let run = run_root(ID, 1);
    let events = run_events();
    board
        .project(&book(RUN_DOMAIN, run.clone(), 0, events[..3].to_vec()))
        .unwrap();
    board
        .project(&book(RUN_DOMAIN, run, 3, events[3..].to_vec()))
        .unwrap();
    let fold = board.run(ID, 1).expect("the run is on the board");
    assert!(fold.live());
    assert_eq!(fold.state.session, ID);
    assert!(fold.state.turns.is_empty(), "both turns ended");
    assert_eq!(
        fold.ended_turns,
        vec![
            EndedTurn {
                turn: 1,
                message_ids: vec!["m1".to_string()],
                failed: false,
                interruption: None,
            },
            EndedTurn {
                turn: 3,
                message_ids: vec!["m2".to_string()],
                failed: false,
                interruption: Some(Interruption {
                    by: None,
                    cause: "stopped".to_string(),
                    output: "cut".to_string(),
                }),
            },
        ]
    );
    assert!(board.run(ID, 2).is_none());
    assert_eq!(
        run_text(ID, 1),
        uuid::Uuid::from_slice(&run_root(ID, 1).value)
            .unwrap()
            .to_string()
    );
}

/// A turn deliberately cut is folded with who asked, why, and the engine's
/// output in full; it is no failure and sets no last failure.
#[test]
fn a_turn_interrupted_is_folded_with_who_why_and_the_engines_output() {
    let cut = RunEvent::TurnInterrupted(runs::TurnInterrupted {
        turn: 1,
        message_ids: vec!["m1".to_string()],
        requester: Some(runs::Requester {
            project_id: "p".to_string(),
            session: "owner".to_string(),
        }),
        cause: "interrupted".to_string(),
        output: "STOP what you are doing".to_string(),
        harp: String::new(),
        owner: None,
        session: String::new(),
        engine: String::new(),
    })
    .to_any();
    let mut board = Board::new();
    let mut all = run_events()[..2].to_vec();
    all.push(cut);
    board
        .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, all))
        .unwrap();
    let fold = board.run(ID, 1).unwrap();
    assert_eq!(
        fold.ended_turns[0],
        EndedTurn {
            turn: 1,
            message_ids: vec!["m1".to_string()],
            failed: false,
            interruption: Some(Interruption {
                by: Some(("p".to_string(), "owner".to_string())),
                cause: "interrupted".to_string(),
                output: "STOP what you are doing".to_string(),
            }),
        }
    );
    assert_eq!(fold.last_failure, None, "an interruption is no failure");
}

/// A failed turn is never an interruption, whatever its failure class; only a
/// recorded TurnInterrupted is one.
#[test]
fn a_failed_turn_is_no_interruption_whatever_its_class() {
    let interruption_of = |class| {
        let failed = RunEvent::TurnFailedRecorded(TurnFailedRecorded {
            turn: 1,
            class,
            detail: String::new(),
            message_ids: vec!["m1".to_string()],
            harp: String::new(),
            owner: None,
            session: String::new(),
            engine: String::new(),
        })
        .to_any();
        let mut board = Board::new();
        let mut all = run_events()[..2].to_vec();
        all.push(failed);
        board
            .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, all))
            .unwrap();
        let turn = board.run(ID, 1).unwrap().ended_turns[0].clone();
        (turn.failed, turn.interruption)
    };
    assert_eq!(interruption_of(TurnFailureClass::Interrupted), (true, None));
    assert_eq!(interruption_of(TurnFailureClass::EngineError), (true, None));
}

/// A run whose enqueue is not recorded is not live.
#[test]
fn an_unenqueued_run_is_not_live() {
    let mut board = Board::new();
    let queued = run_events()[1].clone();
    board
        .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, vec![queued]))
        .unwrap();
    assert!(!board.run(ID, 1).unwrap().live());
}

/// A session or run whose stream was purged (a tombstone with nothing after it)
/// leaves the board.
#[test]
fn a_purged_stream_leaves_the_board() {
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(None)))
        .unwrap();
    board
        .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, run_events()))
        .unwrap();
    board
        .project(&after_tombstone(SESSION_DOMAIN, root(), 3, Vec::new()))
        .unwrap();
    board
        .project(&after_tombstone(RUN_DOMAIN, run_root(ID, 1), 5, Vec::new()))
        .unwrap();
    assert!(board.session(ID).is_none());
    assert!(board.run(ID, 1).is_none());
}

/// An empty book later in a stream leaves the folded state as it was.
#[test]
fn an_empty_book_later_in_a_stream_changes_nothing() {
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(None)))
        .unwrap();
    let mut later = book(SESSION_DOMAIN, root(), 0, Vec::new());
    later.next_sequence = 2;
    board.project(&later).unwrap();
    assert!(board.session(ID).is_some());
}

/// A book of another domain is ignored, while an event the board cannot read is
/// an error rather than silently dropped.
#[test]
fn another_domain_is_passed_over_and_garble_is_an_error() {
    let mut board = Board::new();
    board
        .project(&book("trees", root(), 0, minted(None)))
        .unwrap();
    assert!(board.session(ID).is_none());
    let garbled = Any {
        type_url: "type.googleapis.com/nothing.Known".to_string(),
        value: vec![1, 2, 3],
    };
    assert!(board
        .project(&book(SESSION_DOMAIN, root(), 0, vec![garbled]))
        .is_err());
}

/// The projector port folds a catch-up's books, and an unreadable event is
/// refused with an error that names the type it could not read.
#[test]
fn the_port_folds_what_a_catch_up_hands_it() {
    let boards = Boards::default();
    assert_eq!(boards.name(), "daemon-board");
    let request = ProjectRequest {
        events: Some(book(SESSION_DOMAIN, root(), 0, minted(None))),
    };
    ready(boards.dispatch(&request)).unwrap();
    assert!(boards.board().session(ID).is_some());
    let garbled = ProjectRequest {
        events: Some(book(
            SESSION_DOMAIN,
            root(),
            u64::try_from(minted(None).len()).unwrap(),
            vec![Any {
                type_url: "type.googleapis.com/nothing.Known".to_string(),
                value: vec![1],
            }],
        )),
    };
    let error = ready(boards.dispatch(&garbled)).unwrap_err();
    assert!(!error.code.is_empty());
    // The bug names the type it could not read, among its args.
    assert!(
        error.extras.values().any(|v| v.contains("nothing.Known")),
        "{:?}",
        error.extras
    );
    let _ = catch_up();
}

/// A clear is owed until the daemon records that it handed it, then retired: a
/// refold does not owe it again, and a later clear is still owed (owner rulings
/// 2026-12-04, rule 6, R1 Q-R2).
#[test]
fn a_clear_handed_is_retired_and_a_later_clear_is_still_owed() {
    let asked = |id: &str| {
        SessionEvent::ClearRequested(ClearRequested {
            clear_id: id.to_string(),
        })
        .to_any()
    };
    let mut events = minted(None);
    events.extend([
        asked("c1"),
        SessionEvent::ClearHanded(ClearHanded {
            clear_id: "c1".to_string(),
        })
        .to_any(),
        asked("c2"),
    ]);
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, events))
        .unwrap();
    assert_eq!(board.clears(ID), ["c2".to_string()]);
}

/// A session keeps its child admissions in order and its owed clears, and a purge starts them afresh.
#[test]
fn a_session_keeps_its_admissions_and_clears() {
    let admitted = ChildAdmitted {
        child: Some(SessionRef {
            project_id: "calm-otter".to_string(),
            session: "kid".to_string(),
        }),
        child_root: "/work".to_string(),
        depth: 1,
        ..Default::default()
    };
    let mut events = minted(None);
    events.extend([
        SessionEvent::ChildAdmitted(admitted.clone()).to_any(),
        SessionEvent::MessageSent(MessageSent {
            run: 0,
            face: sessions::Face::Driven,
            engine: String::new(),
            message_id: "m1".to_string(),
            delivery: Delivery::Wake,
            text: "hello".to_string(),
            sender: None,
            in_reply_to: None,
            sender_turn: None,
        })
        .to_any(),
        SessionEvent::ClearRequested(ClearRequested {
            clear_id: "c1".to_string(),
        })
        .to_any(),
    ]);
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, events))
        .unwrap();
    assert_eq!(
        board.admitted(ID),
        [Admission {
            child: admitted.child.clone().unwrap(),
            child_root: "/work".to_string(),
            depth: 1
        },],
        "an admission, in order"
    );
    assert_eq!(board.clears(ID), ["c1".to_string()]);
    assert!(board.clears("nobody").is_empty());
    assert!(board.admitted("nobody").is_empty());
    board
        .project(&after_tombstone(SESSION_DOMAIN, root(), 9, minted(None)))
        .unwrap();
    assert!(
        board.admitted(ID).is_empty(),
        "folded afresh after the tombstone"
    );
}

/// The board's projection of a session stream is the state the session
/// aggregate folds, as its wire message (S32).
#[test]
fn the_projection_of_a_session_stream_is_its_state() {
    use prost::Message as _;
    let boards = Boards::default();
    let request = ProjectRequest {
        events: Some(book(SESSION_DOMAIN, root(), 0, minted(None))),
    };
    let view = ready(boards.dispatch(&request))
        .unwrap()
        .projection
        .expect("a view");
    let state = sessions_proto::v1::SessionState::decode(view.value.as_slice()).unwrap();
    assert_eq!(state.harp, boards.board().session(ID).unwrap().harp);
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

/// A model built with a fill reads a gap through it: a session book starting
/// past where the model is asks for the pages before it (S32).
#[test]
fn a_filled_model_reads_a_gap_through_its_fill() {
    use angzarr_embedded::angzarr_router::hpb::ProjectRequest;
    use angzarr_embedded::ProjectorHandler;
    let fill = std::sync::Arc::new(Recording::default());
    let model = crate::Boards::filled(fill.clone());
    let late = angzarr_embedded::v1::EventBook {
        cover: Some(angzarr_embedded::v1::Cover {
            domain: sessions::SESSION_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes([7; 16])),
            edition: None,
        }),
        pages: vec![angzarr_embedded::v1::EventPage {
            sequence: 2,
            body: None,
            meta: None,
        }],
        snapshot: None,
        next_sequence: 3,
        ..Default::default()
    };
    angzarr_embedded::testing::block_on_ready(
        model.dispatch(&ProjectRequest { events: Some(late) }),
    )
    .unwrap();
    assert_eq!(*fill.0.lock().unwrap(), [(0, 2)]);
}

/// The board keeps each session's last incarnation end and its cause, which the
/// re-host step plans from; a later end replaces it (T19).
#[test]
fn a_session_keeps_its_last_incarnations_end() {
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(Some("owner"))))
        .unwrap();
    assert_eq!(board.last_end(ID), None);
    let ended = |incarnation, cause: &str| {
        SessionEvent::IncarnationEnded(sessions::IncarnationEnded {
            incarnation,
            cause: cause.to_string(),
            notice_parent: true,
            ..Default::default()
        })
        .to_any()
    };
    board
        .project(&book(SESSION_DOMAIN, root(), 2, vec![ended(1, "orphaned")]))
        .unwrap();
    assert_eq!(board.last_end(ID), Some((1, "orphaned")));
    board
        .project(&book(
            SESSION_DOMAIN,
            root(),
            3,
            vec![
                SessionEvent::IncarnationOwed(IncarnationOwed {
                    incarnation: 2,
                    reason: "rehost".to_string(),
                    runtime: String::new(),
                })
                .to_any(),
                ended(2, "runner-exit"),
            ],
        ))
        .unwrap();
    assert_eq!(board.last_end(ID), Some((2, "runner-exit")));
    assert_eq!(board.last_end("nobody"), None);
}

/// A run keeps how its last turn failed, in class and the engine's words, until
/// a later turn completes, and keeps the words its end was recorded with (owner
/// ruling 2026-11-17, step 9).
#[test]
fn a_run_keeps_how_its_last_turn_failed_until_one_completes_and_its_ends_words() {
    let mut board = Board::new();
    let run = run_root(ID, 1);
    let mut events = run_events()[..4].to_vec();
    events.push(
        RunEvent::TurnFailedRecorded(TurnFailedRecorded {
            turn: 3,
            class: TurnFailureClass::EngineError,
            detail: "boom".to_string(),
            message_ids: vec!["m2".to_string()],
            harp: String::new(),
            owner: None,
            session: String::new(),
            engine: String::new(),
        })
        .to_any(),
    );
    board
        .project(&book(RUN_DOMAIN, run.clone(), 0, events))
        .unwrap();
    assert_eq!(
        board.run(ID, 1).unwrap().last_failure,
        Some(TurnFailure {
            class: TurnFailureClass::EngineError,
            detail: "boom".to_string(),
        })
    );
    let later = vec![
        RunEvent::TurnQueued(TurnQueued {
            session: String::new(),
            prompt_ref: String::new(),
            resume: true,
            message_ids: vec!["m3".to_string()],
            delivery: TurnDelivery::Wake,

            requester: None,
        })
        .to_any(),
        RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
            turn: 5,
            native_key: String::new(),
            exit_code: 0,
            message_ids: vec!["m3".to_string()],
            ..Default::default()
        })
        .to_any(),
        RunEvent::RunEnded(runs::RunEnded {
            cause: runs::EndCause::LaunchFailed,
            exit_code: None,
            detail: "program not found: claude".to_string(),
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

            unfinished_messages: Vec::new(),
        })
        .to_any(),
    ];
    board.project(&book(RUN_DOMAIN, run, 5, later)).unwrap();
    let fold = board.run(ID, 1).unwrap();
    assert_eq!(fold.last_failure, None, "a later turn completed");
    assert_eq!(fold.end_detail, "program not found: claude");
}

const KID: &str = "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c";

fn kid_root() -> Uuid {
    Uuid::from_bytes([0x0c; 16])
}

fn agent_launched(agent: &str) -> Any {
    SessionEvent::AgentLaunched(AgentLaunched {
        launch: Some(AgentLaunch {
            harp: "kid-harp".to_string(),
            agent: agent.to_string(),
            ..AgentLaunch::default()
        }),
    })
    .to_any()
}

/// A session's launch is the AgentLaunched on its own stream, owned or not (R9).
#[test]
fn a_sessions_launch_is_the_one_its_own_stream_recorded() {
    let mut board = Board::new();
    let mut own = vec![agent_launched("own")];
    own.extend(minted(Some(ID)));
    board
        .project(&book(SESSION_DOMAIN, kid_root(), 0, own))
        .unwrap();
    assert_eq!(
        board.launch_of(KID).map(|l| l.agent),
        Some("own".to_string())
    );
    let ownerless = {
        let mut events = vec![agent_launched("alone")];
        events.extend(minted(None));
        events
    };
    board
        .project(&book(
            SESSION_DOMAIN,
            Uuid::from_bytes([0x0d; 16]),
            0,
            ownerless,
        ))
        .unwrap();
    assert_eq!(
        board
            .launch_of("0d0d0d0d-0d0d-0d0d-0d0d-0d0d0d0d0d0d")
            .map(|l| l.agent),
        Some("alone".to_string()),
        "an ownerless session has its launch too"
    );
}

/// A hand-off records the launch before the mint, so a stream holding only its
/// launch is no session until it is minted (R9).
#[test]
fn a_stream_holding_only_its_launch_is_no_session() {
    let mut board = Board::new();
    board
        .project(&book(
            SESSION_DOMAIN,
            kid_root(),
            0,
            vec![agent_launched("x")],
        ))
        .unwrap();
    assert!(board.session(KID).is_none());
    assert_eq!(board.sessions().count(), 0);
    assert!(board.find("kid-harp").is_none());
    assert!(board.launch_of(KID).is_some(), "the launch is known");
    board
        .project(&book(SESSION_DOMAIN, kid_root(), 1, minted(Some(ID))))
        .unwrap();
    assert!(board.session(KID).is_some());
    assert_eq!(board.sessions().count(), 1);
}

fn distilling(answer: Option<&str>, written: bool) -> Board {
    let mut events = vec![RunEvent::RunEnqueued(RunEnqueued {
        engine: String::new(),
        face: None,
        session: ID.to_string(),
        incarnation: 1,
        mode: RunMode::OneShot,
        grant: None,
        spec: Some(runs::LaunchSpec {
            distill: Some(runs::DistillPurpose {
                reference: "demo#fragments/x".to_string(),
                kind: "fragment".to_string(),
                digest: "d".to_string(),
                etag: "1".to_string(),
                cwd: "/work".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        }),
        harp: String::new(),
        owner: None,
        location: None,
    })
    .to_any()];
    if let Some(answer) = answer {
        events.push(
            RunEvent::TurnQueued(TurnQueued {
                session: String::new(),
                prompt_ref: String::new(),
                resume: false,
                message_ids: Vec::new(),
                delivery: TurnDelivery::Wake,

                requester: None,
            })
            .to_any(),
        );
        events.push(
            RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
                turn: 1,
                answer: answer.to_string(),
                ..Default::default()
            })
            .to_any(),
        );
    }
    if written {
        events.push(
            RunEvent::DistillWritten(runs::DistillWritten {
                end: Vec::new(),
                notices: Vec::new(),
                ..Default::default()
            })
            .to_any(),
        );
    }
    let mut board = Board::new();
    board
        .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, events))
        .unwrap();
    board
}

/// A distill run with its answer recorded and no outcome is due its write; one
/// with no answer yet, one already written and an ordinary run are not (owner
/// 2026-11-28).
#[test]
fn a_distill_run_is_due_its_write_once_answered_and_until_its_outcome_is_recorded() {
    assert!(
        distilling(None, false).distills_owed().is_empty(),
        "no answer"
    );
    let due = distilling(Some("SHORT"), false).distills_owed();
    let [one] = due.as_slice() else {
        panic!("one due: {due:?}");
    };
    assert_eq!(one.answer, "SHORT");
    assert_eq!(one.purpose.reference, "demo#fragments/x");
    assert_eq!(one.session, ID);
    assert!(
        distilling(Some("SHORT"), true).distills_owed().is_empty(),
        "written"
    );
    let mut plain = Board::new();
    plain
        .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, run_events()))
        .unwrap();
    assert!(plain.distills_owed().is_empty());
}

/// The live runs of a mode are those enqueued and not ended, each as its
/// session and run root; none once ended, and none of another mode.
#[test]
fn the_live_runs_of_a_mode_are_those_enqueued_and_not_ended() {
    let board = Boards::default();
    let enqueued = |mode| {
        RunEvent::RunEnqueued(RunEnqueued {
            face: None,
            session: ID.to_string(),
            incarnation: 1,
            mode,
            grant: None,
            spec: None,
            harp: String::new(),
            owner: None,
            engine: String::new(),
            location: None,
        })
        .to_any()
    };
    let hand = |root: Uuid, events: Vec<Any>| {
        angzarr_embedded::testing::block_on_ready(board.dispatch(
            &angzarr_embedded::angzarr_router::hpb::ProjectRequest {
                events: Some(book(RUN_DOMAIN, root, 0, events)),
            },
        ))
        .unwrap();
    };
    hand(Uuid::from_bytes([1; 16]), vec![enqueued(RunMode::OneShot)]);
    hand(
        Uuid::from_bytes([2; 16]),
        vec![enqueued(RunMode::Interactive)],
    );
    hand(
        Uuid::from_bytes([3; 16]),
        vec![
            enqueued(RunMode::OneShot),
            RunEvent::RunEnded(runs::RunEnded {
                cause: runs::EndCause::RunnerExit,
                exit_code: Some(0),
                detail: String::new(),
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

                unfinished_messages: Vec::new(),
            })
            .to_any(),
        ],
    );
    let one = uuid::Uuid::from_bytes([1; 16]).to_string();
    assert_eq!(
        board.board().live_runs(RunMode::OneShot),
        vec![(ID.to_string(), one)]
    );
    assert_eq!(board.board().live_runs(RunMode::Interactive).len(), 1);
}

fn lapse(cause: runs::EndCause, detail: &str) -> Vec<Any> {
    vec![
        run_events().remove(0),
        RunEvent::RunEnded(runs::RunEnded {
            cause,
            exit_code: None,
            detail: detail.to_string(),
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

            unfinished_messages: Vec::new(),
        })
        .to_any(),
    ]
}

fn lapsed_of(events: Vec<Any>, ended_incarnation: Option<u32>) -> Vec<crate::Lapsed> {
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(None)))
        .unwrap();
    if let Some(incarnation) = ended_incarnation {
        board
            .project(&book(
                SESSION_DOMAIN,
                root(),
                2,
                vec![SessionEvent::IncarnationEnded(sessions::IncarnationEnded {
                    incarnation,
                    cause: "orphaned".to_string(),
                    notice_parent: false,
                    ..Default::default()
                })
                .to_any()],
            ))
            .unwrap();
    }
    board
        .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, events))
        .unwrap();
    board.lapsed()
}

/// A run ended because its lease lapsed is listed as lapsed until its own
/// incarnation ends; another incarnation's end leaves it owed.
#[test]
fn a_run_ended_by_its_lapsed_lease_is_lapsed_until_its_incarnation_ends() {
    let expected = crate::Lapsed {
        run: run_text(ID, 1),
        session: ID.to_string(),
        incarnation: 1,
        started: false,
    };
    assert_eq!(
        lapsed_of(lapse(runs::EndCause::RunnerLoss, runs::LEASE_EXPIRED), None),
        std::slice::from_ref(&expected)
    );
    assert_eq!(
        lapsed_of(
            lapse(runs::EndCause::LaunchOrphaned, runs::LEASE_EXPIRED),
            None
        ),
        [expected]
    );
    // Another incarnation's end leaves this one owed; its own does not.
    assert_eq!(
        lapsed_of(
            lapse(runs::EndCause::RunnerLoss, runs::LEASE_EXPIRED),
            Some(2)
        )
        .len(),
        1
    );
    assert!(lapsed_of(
        lapse(runs::EndCause::RunnerLoss, runs::LEASE_EXPIRED),
        Some(1)
    )
    .is_empty());
}

/// A run is lapsed only when ended by a lost runner or orphaned launch with the
/// lease-expired detail; other causes, other details and a run not ended are
/// not.
#[test]
fn a_run_that_ended_for_another_reason_is_not_lapsed() {
    assert!(lapsed_of(lapse(runs::EndCause::RunnerLoss, "some other detail"), None).is_empty());
    assert!(lapsed_of(lapse(runs::EndCause::RunnerExit, runs::LEASE_EXPIRED), None).is_empty());
    assert!(lapsed_of(run_events()[..1].to_vec(), None).is_empty());
}

/// A session lists the incarnations that ended, none before any ends, and an
/// unknown session lists none.
#[test]
fn a_session_lists_the_incarnations_that_ended() {
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(None)))
        .unwrap();
    assert!(board.ends(ID).is_empty());
    board
        .project(&book(
            SESSION_DOMAIN,
            root(),
            2,
            vec![SessionEvent::IncarnationEnded(sessions::IncarnationEnded {
                incarnation: 1,
                cause: "runner-exit".to_string(),
                notice_parent: false,
                ..Default::default()
            })
            .to_any()],
        ))
        .unwrap();
    let ends = board.ends(ID);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].incarnation, 1);
    assert!(board.ends("no-such-session").is_empty());
}

struct Down;

impl held_projection::Fill for Down {
    fn pages<'a>(
        &'a self,
        _: &'a angzarr_embedded::v1::Cover,
        _: u64,
        _: u64,
    ) -> angzarr_embedded::angzarr_ports::BoxFuture<
        'a,
        Result<Vec<angzarr_embedded::v1::EventPage>, angzarr_embedded::StoreError>,
    > {
        Box::pin(async {
            Err(angzarr_embedded::StoreError::Unavailable(
                angzarr_embedded::angzarr_ports::Cause::new("down", []),
            ))
        })
    }
}

/// The projector port reports its position and what awaits it, and names a
/// stream it is behind on when the fill cannot supply the gap.
#[test]
fn the_port_reports_its_position_what_awaits_it_and_where_it_is_behind() {
    use held_projection::Behindness;
    let boards = Boards::filled(std::sync::Arc::new(Down));
    assert_eq!(boards.position(), 0);
    assert_eq!(boards.awaiting(), 0);
    assert!(boards.behind().is_empty());
    ready(boards.dispatch(&ProjectRequest {
        events: Some(book(SESSION_DOMAIN, root(), 0, minted(None))),
    }))
    .unwrap();
    assert_eq!(boards.position(), 1);
    ready(boards.dispatch(&ProjectRequest {
        events: Some(book(SESSION_DOMAIN, root(), 5, minted(None))),
    }))
    .unwrap_err();
    assert_eq!(Behindness::behind(&boards).len(), 1);
}

/// A run is found by the text of its stream root; an unknown root finds none.
#[test]
fn a_run_is_found_by_its_stream_root_text() {
    let mut board = Board::new();
    board
        .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, run_events()))
        .unwrap();
    assert!(board.run_of_root(&run_text(ID, 1)).is_some());
    assert!(board.run_of_root("no-such-root").is_none());
}

// ------------------------------------------------------------ generated titles

const TITLER: &str = "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c";

/// A session on a board: minted as `origin` (titled `launch`), owed its first
/// incarnation, and told each of `prompts`.
fn prompted(origin: Origin, launch: Option<&str>, prompts: &[&str]) -> Board {
    let mut events = minted(None);
    if let SessionEvent::SessionMinted(mint) = SessionEvent::from_any(&events[0]).unwrap() {
        events[0] = SessionEvent::SessionMinted(SessionMinted {
            origin,
            title: launch.map(str::to_string),
            ..mint
        })
        .to_any();
    }
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, events))
        .unwrap();
    // What the engine's hooks observed is the run's: its first run, enqueued,
    // then each prompt told.
    let mut run = vec![RunEvent::RunEnqueued(RunEnqueued {
        face: None,
        session: ID.to_string(),
        incarnation: 1,
        mode: RunMode::Structured,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    })
    .to_any()];
    for (n, prompt) in prompts.iter().enumerate() {
        run.push(
            RunEvent::PromptSubmitted(runs::PromptSubmitted {
                prompt_id: format!("p{n}"),
                prompt: (*prompt).to_string(),
                extra: Default::default(),
            })
            .to_any(),
        );
    }
    board
        .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, run))
        .unwrap();
    board
}

fn more(board: &mut Board, first: u64, events: Vec<SessionEvent>) {
    let events = events.iter().map(SessionEvent::to_any).collect();
    board
        .project(&book(SESSION_DOMAIN, root(), first, events))
        .unwrap();
}

/// An untitled live session with a prompt is owed a generated title carrying
/// its session, project, harp, directory and first prompt, whether human-
/// started or a delegated child.
#[test]
fn an_untitled_live_human_session_with_a_prompt_is_owed_a_title() {
    let board = prompted(Origin::Session, None, &["fix the build"]);
    let owed = board.titles_owed(NOW);
    assert_eq!(owed.len(), 1);
    let owed: &crate::TitleOwed = &owed[0];
    assert_eq!(owed.session, ID);
    assert_eq!(owed.project_id, "calm-otter");
    assert_eq!(owed.harp, "kid-harp");
    assert_eq!(owed.project_dir, "/work");
    assert_eq!(owed.prompt, "fix the build");
    // A delegated child's session is owed one as well.
    assert_eq!(
        prompted(Origin::Agent, None, &["x"]).titles_owed(NOW).len(),
        1
    );
}

/// A session with no prompt, or only a blank one, has nothing to title and is
/// not owed a title.
#[test]
fn a_session_with_no_prompt_yet_is_not_owed_a_title() {
    assert!(prompted(Origin::Session, None, &[])
        .titles_owed(NOW)
        .is_empty());
    assert!(prompted(Origin::Session, None, &["  \n "])
        .titles_owed(NOW)
        .is_empty());
}

/// A one-shot session is never owed a generated title.
#[test]
fn a_oneshot_session_is_never_owed_a_title() {
    assert!(prompted(Origin::Oneshot, None, &["x"])
        .titles_owed(NOW)
        .is_empty());
}

/// A session titled at launch, titled by hand, or whose title was cleared is
/// not owed a generated one; a clear counts as a title given.
#[test]
fn a_titled_or_launch_titled_session_is_not_owed() {
    assert!(prompted(Origin::Agent, Some("planning"), &["x"])
        .titles_owed(NOW)
        .is_empty());
    let mut board = prompted(Origin::Session, None, &["x"]);
    more(
        &mut board,
        3,
        vec![SessionEvent::TitleSet(sessions::TitleSet {
            title: "mine".to_string(),
            generated: false,
        })],
    );
    assert!(board.titles_owed(NOW).is_empty());
    // A clear is a title given: nothing generates one after it.
    more(
        &mut board,
        4,
        vec![SessionEvent::TitleSet(sessions::TitleSet {
            title: String::new(),
            generated: false,
        })],
    );
    assert!(board.titles_owed(NOW).is_empty());
}

/// A closed session is not owed a title.
#[test]
fn an_ended_session_is_not_owed() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    more(
        &mut board,
        3,
        vec![SessionEvent::SessionClosed(SessionClosed {
            cause: "done".to_string(),
            requester: None,
            ..Default::default()
        })],
    );
    assert!(board.titles_owed(NOW).is_empty());
}

/// The prompt a title is owed for is the first non-blank prompt, cut to the
/// excerpt size without splitting a character.
#[test]
fn the_owed_prompt_is_the_first_nonblank_prompt_cut_to_the_excerpt() {
    let long = "\u{e9}".repeat(crate::TITLE_EXCERPT_BYTES);
    let board = prompted(Origin::Session, None, &["  ", "first real", &long]);
    assert_eq!(board.titles_owed(NOW)[0].prompt, "first real");
    let board = prompted(Origin::Session, None, &[&long]);
    let cut = &board.titles_owed(NOW)[0].prompt;
    assert!(cut.len() <= crate::TITLE_EXCERPT_BYTES);
    assert!(
        cut.len() >= crate::TITLE_EXCERPT_BYTES - 1,
        "a whole character at most is lost"
    );
    assert_eq!(crate::TITLE_EXCERPT_BYTES, 2048);
}

/// A retitle request owes even a titled session a new title until the titler
/// run for that request is enqueued.
#[test]
fn a_retitle_owes_a_titled_session_a_title_until_its_titler_run_is_enqueued() {
    let mut board = prompted(Origin::Session, Some("mine"), &["x"]);
    assert!(board.titles_owed(NOW).is_empty());
    more(
        &mut board,
        3,
        vec![SessionEvent::RetitleRequested(sessions::RetitleRequested {
            id: "q1".to_string(),
        })],
    );
    let owed = board.titles_owed(NOW);
    assert_eq!(owed.len(), 1);
    assert_eq!(owed[0].retitle, "q1");
    let mut run = titling(None, false);
    if let RunEvent::RunEnqueued(enqueued) = RunEvent::from_any(&run[0]).unwrap() {
        let mut spec = enqueued.spec.clone().unwrap();
        spec.title.as_mut().unwrap().retitle = "q1".to_string();
        run[0] = RunEvent::RunEnqueued(RunEnqueued {
            spec: Some(spec),
            ..enqueued
        })
        .to_any();
    }
    board
        .project(&book(RUN_DOMAIN, run_root(TITLER, 1), 0, run))
        .unwrap();
    assert!(board.titles_owed(NOW).is_empty(), "its run is enqueued");
}

/// A prompted, untitled, live session awaits a titler; one with no prompt has
/// nothing to title.
#[test]
fn a_prompted_untitled_live_session_awaits_a_titler_and_one_without_a_prompt_does_not() {
    let board = prompted(Origin::Session, None, &["fix the build"]);
    assert_eq!(board.awaiting_titler().len(), 1);
    let board = prompted(Origin::Session, None, &[]);
    assert!(board.awaiting_titler().is_empty(), "no prompt to title");
}

/// A session titled at launch and a one-shot session await no titler.
#[test]
fn a_session_titled_at_its_launch_or_a_one_shot_awaits_no_titler() {
    let launched = prompted(Origin::Session, Some("a launch title"), &["x"]);
    assert!(launched.awaiting_titler().is_empty());
    let oneshot = prompted(Origin::Oneshot, None, &["x"]);
    assert!(oneshot.awaiting_titler().is_empty());
}

/// A session whose titler failed no longer awaits one, because its failure
/// record says why.
#[test]
fn a_session_whose_titler_failed_awaits_none_for_its_failure_says_why() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    more(
        &mut board,
        3,
        vec![SessionEvent::TitleFailed(sessions::TitleFailed {
            retitle: String::new(),
            reason: "no credential".to_string(),
            attempt: 1,
            kind: sessions::TitleFailureKind::NeedsChange,
            inputs: "agent=a".to_string(),
        })],
    );
    assert!(board.awaiting_titler().is_empty());
}

/// After a failed titler attempt the next attempt is owed (with the inputs it
/// failed on), and a retitle request starts a new attempt count.
#[test]
fn a_session_whose_titler_failed_is_not_owed_that_attempt_again_but_a_retitle_is_new() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    assert_eq!(board.titles_owed(NOW).len(), 1);
    more(
        &mut board,
        3,
        vec![SessionEvent::TitleFailed(sessions::TitleFailed {
            retitle: String::new(),
            reason: "no credential".to_string(),
            attempt: 1,
            kind: sessions::TitleFailureKind::NeedsChange,
            inputs: "agent=a".to_string(),
        })],
    );
    let owed = board.titles_owed(NOW);
    assert_eq!(owed.len(), 1, "the next attempt, for its caller to judge");
    assert_eq!(owed[0].attempt, 2);
    assert_eq!(owed[0].needs_change_since.as_deref(), Some("agent=a"));
    more(
        &mut board,
        4,
        vec![SessionEvent::RetitleRequested(sessions::RetitleRequested {
            id: "q1".to_string(),
        })],
    );
    let owed = board.titles_owed(NOW);
    assert_eq!(owed.len(), 1, "a retitle is a new attempt");
    assert_eq!(
        (owed[0].attempt, owed[0].needs_change_since.clone()),
        (1, None)
    );
    more(
        &mut board,
        5,
        vec![SessionEvent::TitleFailed(sessions::TitleFailed {
            retitle: "q1".to_string(),
            reason: "no credential".to_string(),
            attempt: 1,
            kind: sessions::TitleFailureKind::NeedsChange,
            inputs: "agent=a".to_string(),
        })],
    );
    let owed = board.titles_owed(NOW);
    assert_eq!((owed[0].attempt, owed[0].retitle.as_str()), (2, "q1"));
}

/// An automatic titler run does not satisfy a retitle requested later; the
/// retitle is still owed.
#[test]
fn an_automatic_titler_run_does_not_answer_a_later_retitle() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    board
        .project(&book(
            RUN_DOMAIN,
            run_root(TITLER, 1),
            0,
            titling(None, false),
        ))
        .unwrap();
    more(
        &mut board,
        3,
        vec![SessionEvent::RetitleRequested(sessions::RetitleRequested {
            id: "q1".to_string(),
        })],
    );
    assert_eq!(board.titles_owed(NOW).len(), 1);
}

/// The titler run's events for `ID`'s title: enqueued under its own session,
/// answered when `answer` is.
fn titling(answer: Option<&str>, written: bool) -> Vec<Any> {
    let mut events = vec![RunEvent::RunEnqueued(RunEnqueued {
        engine: String::new(),
        face: None,
        session: TITLER.to_string(),
        incarnation: 1,
        mode: RunMode::OneShot,
        grant: None,
        spec: Some(runs::LaunchSpec {
            title: Some(runs::TitlePurpose {
                session: ID.to_string(),
                project_id: "calm-otter".to_string(),
                retitle: String::new(),
                attempt: 1,
                inputs: String::new(),
            }),
            ..Default::default()
        }),
        harp: String::new(),
        owner: None,
        location: None,
    })
    .to_any()];
    if let Some(answer) = answer {
        events.push(
            RunEvent::TurnQueued(TurnQueued {
                session: String::new(),
                prompt_ref: String::new(),
                resume: false,
                message_ids: Vec::new(),
                delivery: TurnDelivery::Wake,

                requester: None,
            })
            .to_any(),
        );
        events.push(
            RunEvent::TurnCompletedRecorded(TurnCompletedRecorded {
                turn: 1,
                answer: answer.to_string(),
                ..Default::default()
            })
            .to_any(),
        );
    }
    if written {
        events.push(RunEvent::TitleWritten(runs::TitleWritten { applied: true }).to_any());
    }
    events
}

/// Once a titler run is enqueued for a session, it is no longer owed a title.
#[test]
fn a_session_with_a_title_run_enqueued_is_no_longer_owed() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    assert_eq!(board.titles_owed(NOW).len(), 1);
    board
        .project(&book(
            RUN_DOMAIN,
            run_root(TITLER, 1),
            0,
            titling(None, false),
        ))
        .unwrap();
    assert!(board.titles_owed(NOW).is_empty());
}

/// A titler run with an answer is due its title written until the write is
/// recorded; with no answer it is not due.
#[test]
fn a_title_run_is_due_until_title_written() {
    let due_of = |answer: Option<&str>, written: bool| {
        let mut board = Board::new();
        board
            .project(&book(
                RUN_DOMAIN,
                run_root(TITLER, 1),
                0,
                titling(answer, written),
            ))
            .unwrap();
        board.titles_due()
    };
    assert!(due_of(None, false).is_empty(), "no answer");
    let due = due_of(Some("A title"), false);
    let [one] = due.as_slice() else {
        panic!("one due: {due:?}");
    };
    assert_eq!(one.session, ID);
    assert_eq!(one.project_id, "calm-otter");
    assert_eq!(one.answer, "A title");
    assert_eq!(one.run, run_text(TITLER, 1));
    assert!(due_of(Some("A title"), true).is_empty(), "written");
}

const NOW: Timestamp = Timestamp {
    seconds: 30,
    nanos: 0,
};

fn later(seconds: i64) -> Timestamp {
    Timestamp { seconds, nanos: 0 }
}

fn failed(attempt: u32, kind: sessions::TitleFailureKind) -> SessionEvent {
    SessionEvent::TitleFailed(sessions::TitleFailed {
        retitle: String::new(),
        reason: "ended-without-answer".to_string(),
        attempt,
        kind,
        inputs: "agent=a".to_string(),
    })
}

/// A titler run for `ID`'s automatic title, attempt `attempt`, ended by `end`.
fn attempt_run(attempt: u32, end: Option<runs::EndCause>, answered: bool) -> Vec<Any> {
    let mut events = titling(answered.then_some("A title"), false);
    if let RunEvent::RunEnqueued(enqueued) = RunEvent::from_any(&events[0]).unwrap() {
        let mut spec = enqueued.spec.clone().unwrap();
        spec.title.as_mut().unwrap().attempt = attempt;
        events[0] = RunEvent::RunEnqueued(RunEnqueued {
            spec: Some(spec),
            ..enqueued
        })
        .to_any();
    }
    if let Some(cause) = end {
        events.push(
            RunEvent::RunEnded(runs::RunEnded {
                cause,
                exit_code: None,
                detail: String::new(),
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

                unfinished_messages: Vec::new(),
            })
            .to_any(),
        );
    }
    events
}

/// A retryable titler failure owes the next attempt only after its backoff,
/// which grows with each attempt.
#[test]
fn a_retryable_failure_owes_the_next_attempt_after_its_backoff_and_not_before() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    more(
        &mut board,
        3,
        vec![failed(1, sessions::TitleFailureKind::Retryable)],
    );
    assert!(
        board.titles_owed(later(59)).is_empty(),
        "inside the first minute"
    );
    let owed = board.titles_owed(later(60));
    assert_eq!(owed.len(), 1);
    assert_eq!(owed[0].attempt, 2);
    assert_eq!(owed[0].needs_change_since, None);
    more(
        &mut board,
        4,
        vec![failed(2, sessions::TitleFailureKind::Retryable)],
    );
    // The books here carry no recording time, so each failure is at 0.
    assert!(board.titles_owed(later(599)).is_empty());
    assert_eq!(board.titles_owed(later(600))[0].attempt, 3);
}

/// The third retryable titler failure ends the retries for good, however long
/// the wait.
#[test]
fn a_third_retryable_failure_ends_the_retries_for_good() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    more(
        &mut board,
        3,
        (1..=3)
            .map(|n| failed(n, sessions::TitleFailureKind::Retryable))
            .collect(),
    );
    assert!(board.titles_owed(later(i64::MAX / 2)).is_empty());
}

/// A needs-change failure has no backoff clock: the next attempt is owed at
/// once, carrying the inputs it failed on so a caller can tell whether they
/// changed.
#[test]
fn a_needs_change_failure_has_no_clock_and_carries_the_inputs_it_failed_on() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    more(
        &mut board,
        3,
        vec![failed(1, sessions::TitleFailureKind::NeedsChange)],
    );
    let owed = board.titles_owed(later(1_000_000));
    assert_eq!(owed.len(), 1);
    assert_eq!(owed[0].attempt, 2);
    assert_eq!(owed[0].needs_change_since.as_deref(), Some("agent=a"));
}

/// An attempt whose run is enqueued is asked and not owed again; after its
/// failure the next attempt is owed and, once its run is enqueued, asked in
/// turn.
#[test]
fn an_attempts_run_enqueued_is_asked_and_the_next_attempt_is_its_own() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    board
        .project(&book(
            RUN_DOMAIN,
            run_root(TITLER, 1),
            0,
            attempt_run(1, None, false),
        ))
        .unwrap();
    assert!(board.titles_owed(later(100_000)).is_empty());
    more(
        &mut board,
        3,
        vec![failed(1, sessions::TitleFailureKind::Retryable)],
    );
    assert_eq!(board.titles_owed(later(60))[0].attempt, 2);
    board
        .project(&book(
            RUN_DOMAIN,
            run_root(TITLER, 2),
            0,
            attempt_run(2, None, false),
        ))
        .unwrap();
    assert!(board.titles_owed(later(100_000)).is_empty());
}

/// A titler run asked and then lost (stopped, runner lost, drained, orphaned)
/// is never launched again as the same attempt, since that would be a second
/// paid LLM call; it is a failed attempt for the daemon to record (owner ruling
/// 2026-12-05, D28).
#[test]
fn a_run_lost_to_a_stop_is_not_owed_again_as_the_same_attempt() {
    for cause in [
        runs::EndCause::Stopped,
        runs::EndCause::RunnerLoss,
        runs::EndCause::Drained,
        runs::EndCause::DrainInterrupted,
        runs::EndCause::LaunchOrphaned,
    ] {
        let mut board = prompted(Origin::Session, None, &["x"]);
        board
            .project(&book(
                RUN_DOMAIN,
                run_root(TITLER, 1),
                0,
                attempt_run(1, Some(cause), false),
            ))
            .unwrap();
        assert!(board.titles_owed(NOW).is_empty(), "{cause:?}");
    }
}

fn handed(attempt: u32) -> SessionEvent {
    SessionEvent::OneShotHanded(sessions::OneShotHanded {
        retitle: String::new(),
        attempt,
    })
}

/// The launch is recorded before it is made, so a handed attempt is asked even
/// with no run enqueued, and a restarted daemon does not launch it again.
#[test]
fn a_handed_attempt_is_asked_and_never_owed_again() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    assert_eq!(board.titles_owed(NOW).len(), 1);
    more(&mut board, 3, vec![handed(1)]);
    assert!(board.titles_owed(NOW).is_empty());
    assert!(board.titles_owed(later(1_000_000)).is_empty());
}

/// A lost titler run is listed as a failed attempt until the session records
/// its failure, which retires it and lets the next attempt follow the backoff.
#[test]
fn a_lost_run_is_a_failed_attempt_until_its_failure_is_recorded() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    board
        .project(&book(
            RUN_DOMAIN,
            run_root(TITLER, 1),
            0,
            attempt_run(1, Some(runs::EndCause::RunnerLoss), false),
        ))
        .unwrap();
    let lost = board.titles_lost();
    let [one] = lost.as_slice() else {
        panic!("one lost: {lost:?}");
    };
    assert_eq!(
        (one.session.as_str(), one.retitle.as_str(), one.attempt),
        (ID, "", 1)
    );
    more(
        &mut board,
        3,
        vec![failed(1, sessions::TitleFailureKind::Retryable)],
    );
    assert!(board.titles_lost().is_empty(), "recorded");
    assert!(board.titles_owed(NOW).is_empty(), "inside the backoff");
    assert_eq!(
        board.titles_owed(later(1_000_000))[0].attempt,
        2,
        "then the next"
    );
}

/// A titler run that ended with its answer, or is still live, is not a lost
/// attempt.
#[test]
fn a_run_with_an_answer_or_still_live_is_not_a_lost_attempt() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    board
        .project(&book(
            RUN_DOMAIN,
            run_root(TITLER, 1),
            0,
            attempt_run(1, Some(runs::EndCause::Stopped), true),
        ))
        .unwrap();
    assert!(board.titles_lost().is_empty(), "answered");
    let mut board = prompted(Origin::Session, None, &["x"]);
    board
        .project(&book(
            RUN_DOMAIN,
            run_root(TITLER, 1),
            0,
            attempt_run(1, None, false),
        ))
        .unwrap();
    assert!(board.titles_lost().is_empty(), "live");
}

/// A handed attempt with no run (the daemon died between the record and the
/// launch) is listed for a starting daemon, and is dropped from the list once
/// its run is enqueued.
#[test]
fn a_handed_attempt_with_no_run_is_listed_for_a_daemon_at_its_start() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    more(&mut board, 3, vec![handed(1)]);
    let unrun = board.titles_handed_unrun();
    let [one] = unrun.as_slice() else {
        panic!("one unrun: {unrun:?}");
    };
    assert_eq!((one.session.as_str(), one.attempt), (ID, 1));
    board
        .project(&book(
            RUN_DOMAIN,
            run_root(TITLER, 1),
            0,
            attempt_run(1, None, false),
        ))
        .unwrap();
    assert!(
        board.titles_handed_unrun().is_empty(),
        "its run was enqueued"
    );
}

/// A titler run that ended with its answer leaves the session owed nothing
/// further.
#[test]
fn a_run_that_ended_with_its_answer_is_not_lost() {
    let mut board = prompted(Origin::Session, None, &["x"]);
    board
        .project(&book(
            RUN_DOMAIN,
            run_root(TITLER, 1),
            0,
            attempt_run(1, Some(runs::EndCause::Stopped), true),
        ))
        .unwrap();
    assert!(board.titles_owed(NOW).is_empty());
}

/// When the excerpt bound falls inside a multi-byte character, the character is
/// dropped whole rather than split.
#[test]
fn the_excerpt_never_splits_a_character_at_the_bound() {
    // One ASCII byte shifts every two-byte character, so the bound falls
    // inside one.
    let long = format!("a{}", "\u{e9}".repeat(crate::TITLE_EXCERPT_BYTES));
    let cut = crate::excerpt(&long);
    assert_eq!(cut.len(), crate::TITLE_EXCERPT_BYTES - 1);
    assert!(cut.starts_with("a\u{e9}"));
}

/// A session has a run open from the incarnation it owes until its run ends: owed and not yet
/// enqueued, enqueued, and (the lapse and the exit both end it) no longer once the run ended;
/// a session the board does not hold is none. The record decides it, with no lock file read.
#[test]
fn a_session_has_a_run_open_from_the_incarnation_owed_until_its_run_ends() {
    let mut board = Board::new();
    assert_eq!(board.run_open("calm-otter", "kid-harp"), None, "unknown");
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(None)))
        .unwrap();
    assert_eq!(
        board.run_open("calm-otter", "kid-harp"),
        None,
        "owed, its run not enqueued: nothing proves it live or ended"
    );
    assert_eq!(board.run_open("another-project", "kid-harp"), None);
    let run = run_root(ID, 1);
    let events = run_events();
    board
        .project(&book(RUN_DOMAIN, run.clone(), 0, events[..1].to_vec()))
        .unwrap();
    assert_eq!(
        board.run_open("calm-otter", "kid-harp"),
        Some(true),
        "enqueued"
    );
    assert_eq!(board.unsettled("calm-otter"), vec!["kid-harp".to_string()]);
    assert!(board.unsettled("other").is_empty());
    let ended = RunEvent::RunEnded(runs::RunEnded {
        cause: runs::EndCause::RunnerExit,
        exit_code: Some(0),
        detail: String::new(),
        code: String::new(),
        args: Vec::new(),
        refusals: Vec::new(),
        notices: Vec::new(),
        unfinished_messages: Vec::new(),
        exit_status: 0,
        session: ID.to_string(),
        stop_cause: String::new(),
        native_bound: false,
        incarnation: 1,
        unfinished: Vec::new(),
        viewed_trees: Vec::new(),
    })
    .to_any();
    board
        .project(&book(RUN_DOMAIN, run, 1, vec![ended]))
        .unwrap();
    assert_eq!(
        board.run_open("calm-otter", "kid-harp"),
        Some(false),
        "its run ended: the run record says so before the session has recorded the end"
    );
    assert!(board.unsettled("calm-otter").is_empty());
}

/// A session whose record shows neither an open run nor an end is unproven, not ended: a
/// session started by hand through hooks has no run until it is given one, and reading its
/// silence as an end would let a destroying verb take a live session. It is unproven while its
/// incarnation is owed and no run exists, and again for a minted session with no incarnation owed
/// and no end.
#[test]
fn a_session_with_no_run_and_no_end_on_record_is_unproven() {
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(None)))
        .unwrap();
    assert_eq!(
        board.run_open("calm-otter", "kid-harp"),
        None,
        "owed, no run"
    );

    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, minted(None)[..1].to_vec()))
        .unwrap();
    assert_eq!(
        board.run_open("calm-otter", "kid-harp"),
        None,
        "minted, no incarnation owed, no end"
    );
}

/// A session that ended once and is owed its next run (resumed or woken, the launch not yet
/// enqueued) is unproven, not ended: the end it holds is the earlier run's, and nothing on the
/// record proves the next one's. A move of its project waits for it, and the listing does not read
/// it ended.
#[test]
fn a_session_that_ended_once_and_is_owed_its_next_run_is_unproven() {
    let mut events = minted(None);
    events.push(
        SessionEvent::EndRecorded(sessions::EndRecorded {
            at: Timestamp {
                seconds: 1_700_000_000,
                nanos: 0,
            },
        })
        .to_any(),
    );
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, events.clone()))
        .unwrap();
    assert_eq!(
        board.run_open("calm-otter", "kid-harp"),
        None,
        "the first incarnation is owed and has no run: unproven even with an end on record"
    );
    events.push(
        SessionEvent::IncarnationOwed(IncarnationOwed {
            incarnation: 2,
            reason: "resume".to_string(),
            runtime: String::new(),
        })
        .to_any(),
    );
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, events))
        .unwrap();
    assert_eq!(
        board.run_open("calm-otter", "kid-harp"),
        None,
        "the next incarnation is owed and has no run: the earlier end proves nothing"
    );
    assert_eq!(board.unsettled("calm-otter"), ["kid-harp"]);
}

/// A session older than the runs aggregate has no incarnation, only an end its own stream
/// records: that reads as ended.
#[test]
fn a_session_whose_own_stream_records_an_end_is_ended_with_no_run() {
    let mut events = minted(None)[..1].to_vec();
    events.push(
        SessionEvent::EndRecorded(sessions::EndRecorded {
            at: Timestamp {
                seconds: 1_700_000_000,
                nanos: 0,
            },
        })
        .to_any(),
    );
    let mut board = Board::new();
    board
        .project(&book(SESSION_DOMAIN, root(), 0, events))
        .unwrap();
    assert_eq!(board.run_open("calm-otter", "kid-harp"), Some(false));
}

/// An end the holder did not report is no proof. A run the daemon ended for want of a heard
/// lease (a sleeping laptop whose terminal still runs), or one whose runner was lost or whose
/// launch was orphaned, reads unproven; one its holder or engine reported, or a stop that was
/// honoured, reads ended.
#[test]
fn a_run_ended_by_lapse_loss_or_orphaning_is_unproven_and_one_the_holder_reported_is_ended() {
    use runs::EndCause;
    for (cause, read) in [
        (EndCause::RunnerLoss, None),
        (EndCause::LaunchOrphaned, None),
        (EndCause::RunnerExit, Some(false)),
        (EndCause::Stopped, Some(false)),
        (EndCause::LaunchFailed, Some(false)),
        (EndCause::IdleReaped, Some(false)),
        (EndCause::Drained, Some(false)),
    ] {
        let mut board = Board::new();
        board
            .project(&book(SESSION_DOMAIN, root(), 0, minted(None)))
            .unwrap();
        let run = run_root(ID, 1);
        let ended = RunEvent::RunEnded(runs::RunEnded {
            cause,
            exit_code: None,
            detail: String::new(),
            code: String::new(),
            args: Vec::new(),
            refusals: Vec::new(),
            notices: Vec::new(),
            unfinished_messages: Vec::new(),
            exit_status: 0,
            session: ID.to_string(),
            stop_cause: String::new(),
            native_bound: false,
            incarnation: 1,
            unfinished: Vec::new(),
            viewed_trees: Vec::new(),
        })
        .to_any();
        let mut events = run_events()[..1].to_vec();
        events.push(ended);
        board.project(&book(RUN_DOMAIN, run, 0, events)).unwrap();
        assert_eq!(board.run_open("calm-otter", "kid-harp"), read, "{cause:?}");
        assert_eq!(
            board.unsettled("calm-otter").is_empty(),
            read.is_some(),
            "{cause:?}: a move waits for an unconfirmed end"
        );
    }
}

/// What a project move must wait for: a session whose run is open, one whose incarnation is
/// owed and whose run is not enqueued yet (the enqueue lands in the directory the move would
/// take), and one whose run ended by a lapse (its terminal may still run there). A session with
/// no run ever, or one whose run ended confirmed, is not waited for.
#[test]
fn a_project_move_waits_for_every_session_not_proven_settled() {
    use runs::EndCause;
    let waits = |board: &Board| board.unsettled("calm-otter") == vec!["kid-harp".to_string()];

    let mut owed = Board::new();
    owed.project(&book(SESSION_DOMAIN, root(), 0, minted(None)))
        .unwrap();
    assert!(waits(&owed), "owed, its run not enqueued");

    let mut hooks = Board::new();
    hooks
        .project(&book(SESSION_DOMAIN, root(), 0, minted(None)[..1].to_vec()))
        .unwrap();
    assert!(!waits(&hooks), "no run ever: nothing is in flight");

    for (cause, waited) in [(EndCause::RunnerExit, false), (EndCause::RunnerLoss, true)] {
        let mut board = Board::new();
        let mut events = minted(None);
        events.push(
            SessionEvent::IncarnationEnded(sessions::IncarnationEnded {
                incarnation: 1,
                cause: "x".to_string(),
                notice_parent: false,
                harp: "kid-harp".to_string(),
                owner: None,
                engine: "claude-code".to_string(),
                closed_by: None,
            })
            .to_any(),
        );
        board
            .project(&book(SESSION_DOMAIN, root(), 0, events))
            .unwrap();
        let ended = RunEvent::RunEnded(runs::RunEnded {
            cause,
            exit_code: None,
            detail: String::new(),
            code: String::new(),
            args: Vec::new(),
            refusals: Vec::new(),
            notices: Vec::new(),
            unfinished_messages: Vec::new(),
            exit_status: 0,
            session: ID.to_string(),
            stop_cause: String::new(),
            native_bound: false,
            incarnation: 1,
            unfinished: Vec::new(),
            viewed_trees: Vec::new(),
        })
        .to_any();
        let mut run_events = run_events()[..1].to_vec();
        run_events.push(ended);
        board
            .project(&book(RUN_DOMAIN, run_root(ID, 1), 0, run_events))
            .unwrap();
        assert_eq!(
            waits(&board),
            waited,
            "{cause:?}: the session's own stream closed its incarnation already"
        );
        let proven = board.run_open("calm-otter", "kid-harp");
        assert_eq!(
            proven.is_none(),
            waited,
            "{cause:?}: unproven iff waited for"
        );
    }
}

/// ENDED is a confirmed end only, so the causes that confirm one are listed and every other
/// reads unproven. The match below names every cause, so a cause added to the run aggregate
/// fails to compile here until someone decides whether its end is confirmed: the holder or the
/// engine reported it, or a requested stop (a drain's included) was honoured.
#[test]
fn only_a_confirmed_cause_reads_ended_and_every_other_reads_unproven() {
    use runs::EndCause;
    let confirmed = |cause: EndCause| match cause {
        EndCause::Stopped
        | EndCause::RunnerExit
        | EndCause::LaunchFailed
        | EndCause::IdleReaped
        | EndCause::Drained => true,
        EndCause::RunnerLoss | EndCause::LaunchOrphaned | EndCause::DrainInterrupted => false,
    };
    for cause in [
        EndCause::Stopped,
        EndCause::RunnerExit,
        EndCause::RunnerLoss,
        EndCause::LaunchFailed,
        EndCause::IdleReaped,
        EndCause::Drained,
        EndCause::DrainInterrupted,
        EndCause::LaunchOrphaned,
    ] {
        assert_eq!(crate::confirmed_end(&cause), confirmed(cause), "{cause:?}");
    }
}

const SENDER: &str = "sender-session";

/// A message a session sent, in `turn` of its incarnation 1 when known.
fn sent_by_sender(id: &str, turn: Option<u64>) -> Any {
    SessionEvent::MessageSent(MessageSent {
        run: 1,
        face: sessions::Face::Driven,
        engine: String::new(),
        message_id: id.to_string(),
        delivery: Delivery::Wake,
        text: "done".to_string(),
        sender: Some(SessionRef {
            project_id: "calm-otter".to_string(),
            session: SENDER.to_string(),
        }),
        in_reply_to: None,
        sender_turn: turn.map(|turn| SenderTurn {
            incarnation: 1,
            turn,
        }),
    })
    .to_any()
}

/// The turns a session sent another are folded from that other's stream: a
/// stamped message names its turn, an unstamped one (written before the stamp
/// existed) names none, and a purge of the recipient forgets them.
#[test]
fn the_turns_that_sent_a_session_something_are_folded_from_its_stream() {
    let mut board = Board::new();
    let mut events = minted(None);
    events.extend([sent_by_sender("m1", Some(3)), sent_by_sender("m2", None)]);
    board
        .project(&book(SESSION_DOMAIN, root(), 0, events))
        .unwrap();
    assert!(board.sent_in_turn(ID, SENDER, 1, 3));
    assert!(!board.sent_in_turn(ID, SENDER, 1, 2), "another turn");
    assert!(!board.sent_in_turn(ID, SENDER, 2, 3), "another incarnation");
    assert!(!board.sent_in_turn(ID, "other", 1, 3), "another sender");
    assert!(
        !board.sent_in_turn("nobody", SENDER, 1, 3),
        "another recipient"
    );
    board
        .project(&after_tombstone(SESSION_DOMAIN, root(), 9, minted(None)))
        .unwrap();
    assert!(
        !board.sent_in_turn(ID, SENDER, 1, 3),
        "forgotten with its stream"
    );
}
