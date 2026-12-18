//! The timeline folded from session and approvals pages: typed log entries
//! (lifecycle, asks, the transcript's), all in time order.

use angzarr_embedded::angzarr_proto::v1::EventMeta;
use angzarr_embedded::v1::{event_page, Cover, EventBook, EventPage, Uuid};
use angzarr_embedded::{Payload, Timestamp};
use runs::{
    claude_options, AskAnswered, AskExpired, AskWithdrawn, OptionKind, Requester as SessionRef,
    RunAskSettled, RunAskSettledOutcome, RunAsked, RunEvent, RUN_DOMAIN,
};
use sessions::{
    IncarnationEnded, IncarnationOwed, Origin, SessionClosed, SessionEvent, SessionMinted,
    SESSION_DOMAIN,
};

use daemon_proto::v1::{log_ask, log_entry::Entry as Arm, log_lifecycle, LogEntry};

use crate::{Entry, LogIndex, CLONES};

fn session_id(n: u8) -> String {
    uuid::Uuid::from_bytes([n; 16]).hyphenated().to_string()
}

fn at(seconds: i64) -> Timestamp {
    Timestamp { seconds, nanos: 0 }
}

fn book<E: Into<Ev>>(domain: &str, n: u8, first: u64, events: Vec<(i64, E)>) -> EventBook {
    let pages: Vec<EventPage> = (first..)
        .zip(events)
        .map(|(sequence, (seconds, event))| EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(sequence)),
            body: Some(event_page::Body::Event(event.into().to_any())),
            meta: Some(EventMeta {
                recorded_at: Some(at(seconds)),
                ..EventMeta::default()
            }),
        })
        .collect();
    let next = pages
        .last()
        .map_or(0, |page| page.sequence.map_or(0, |at| at.sequence) + 1);
    EventBook {
        cover: Some(Cover {
            aggregate: domain.to_string(),
            root: Some(Uuid::from_bytes([n; 16])),
            edition: None,
        }),
        pages,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(next)),
        snapshot: None,
    }
}

/// An event of the session's stream or of its run's: the transcript is the
/// run's (ruling "Capture"), the lifecycle the session's.
#[derive(Clone)]
enum Ev {
    Session(Box<SessionEvent>),
    Run(Box<RunEvent>),
}

impl Ev {
    fn to_any(&self) -> angzarr_embedded::Any {
        match self {
            Ev::Session(event) => event.to_any(),
            Ev::Run(event) => event.to_any(),
        }
    }
}

impl From<SessionEvent> for Ev {
    fn from(event: SessionEvent) -> Ev {
        Ev::Session(Box::new(event))
    }
}

impl From<RunEvent> for Ev {
    fn from(event: RunEvent) -> Ev {
        Ev::Run(Box::new(event))
    }
}

/// Fold `events` of session 1, those of its stream and those of its first
/// run's stream, each beginning at page `first` of its stream (the run's
/// stream begins with its enqueue when `first` is 0).
fn feed(timeline: &mut LogIndex, first: u64, events: Vec<(i64, Ev)>) {
    let mut own = Vec::new();
    let mut runs_events: Vec<(i64, RunEvent)> = Vec::new();
    for (seconds, event) in events {
        match event {
            Ev::Session(event) => own.push((seconds, *event)),
            Ev::Run(event) => runs_events.push((seconds, *event)),
        }
    }
    if !own.is_empty() {
        timeline
            .project(&book(SESSION_DOMAIN, 1, first, own))
            .unwrap();
    }
    if !runs_events.is_empty() {
        // The run's first page tells whose run it is; said again, it changes
        // nothing.
        timeline
            .project(&book(RUN_DOMAIN, 7, 0, vec![(99, enqueued())]))
            .unwrap();
        timeline
            .project(&book(RUN_DOMAIN, 7, first.max(1), runs_events))
            .unwrap();
    }
}

/// The enqueue of session 1's run, which tells the timeline whose run it is.
fn enqueued() -> RunEvent {
    RunEvent::RunEnqueued(runs::RunEnqueued {
        face: None,
        session: session_id(1),
        incarnation: 1,
        mode: runs::RunMode::Interactive,
        grant: None,
        spec: None,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    })
}

fn minted() -> Ev {
    Ev::from(SessionEvent::SessionMinted(SessionMinted {
        harp: "brisk-copper-moth".to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/work/proj".to_string(),
        output_dir: "/out".to_string(),
        engine: "claude-code".to_string(),
        origin: Origin::Session,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: "none".to_string(),
        title: None,
        runtime: String::new(),
    }))
}

/// A prompt the engine's hooks observed, on the session's run.
fn prompt(text: &str) -> Ev {
    Ev::from(RunEvent::PromptSubmitted(runs::PromptSubmitted {
        prompt_id: "p1".to_string(),
        prompt: text.to_string(),
        ..Default::default()
    }))
}

fn owed(reason: &str) -> Ev {
    Ev::from(SessionEvent::IncarnationOwed(IncarnationOwed {
        incarnation: 2,
        reason: reason.to_string(),
        runtime: String::new(),
    }))
}

fn ended(cause: &str) -> Ev {
    Ev::from(SessionEvent::IncarnationEnded(IncarnationEnded {
        incarnation: 1,
        cause: cause.to_string(),
        notice_parent: false,
        ..Default::default()
    }))
}

/// What an entry is, in a word: a lifecycle's kind (`started`, `exited`,
/// ...), an ask's state (`asked`, `answered`, ...), else its arm.
fn word_of(entry: &Entry) -> String {
    match &entry.log.entry {
        Some(Arm::Lifecycle(l)) => log_lifecycle::Kind::try_from(l.kind)
            .map_or("?", |k| k.as_str_name())
            .to_lowercase(),
        Some(Arm::Ask(a)) => log_ask::State::try_from(a.state)
            .map_or("?", |s| s.as_str_name())
            .to_lowercase(),
        Some(Arm::Prompt(_)) => "prompt".to_string(),
        other => format!("{other:?}"),
    }
}

fn words(entries: &[Entry]) -> Vec<String> {
    entries.iter().map(word_of).collect()
}

fn lifecycle(entry: &Entry) -> &daemon_proto::v1::LogLifecycle {
    match &entry.log.entry {
        Some(Arm::Lifecycle(l)) => l,
        other => panic!("not a lifecycle entry: {other:?}"),
    }
}

fn ask_of(entry: &Entry) -> &daemon_proto::v1::LogAsk {
    match &entry.log.entry {
        Some(Arm::Ask(a)) => a,
        other => panic!("not an ask entry: {other:?}"),
    }
}

fn ask(child: u8) -> RunEvent {
    RunEvent::RunAsked(RunAsked {
        request_id: "toolu-a".to_string(),
        ask_id: "ask-a".to_string(),
        child: SessionRef {
            project_id: "p".to_string(),
            session: session_id(child),
        },
        engine: "claude-code".to_string(),
        root: SessionRef {
            project_id: "p".to_string(),
            session: session_id(child),
        },
        tool_name: "Bash".to_string(),
        input_excerpt: "rm -rf build/".to_string(),
        input_bytes: 13,
        input_sha256: "abc".to_string(),
        timeout_seconds: 300,
        options: claude_options("Bash", "{}"),
        name: "projects/amber/approvals/ask-a".to_string(),
        child_name: "projects/amber/sessions/brisk".to_string(),
        root_name: "projects/amber/sessions/root".to_string(),
        grant: None,
    })
}

/// A minted session logs a `started` lifecycle entry carrying its engine, dated as its event, whose log sequence follows the timeline's order.
#[test]
fn a_session_that_started_says_started() {
    let mut timeline = LogIndex::default();
    feed(&mut timeline, 0, vec![(100, minted())]);
    let entries = timeline.entries(&session_id(1));
    assert_eq!(words(&entries), ["started"]);
    assert_eq!(lifecycle(&entries[0]).engine, "claude-code");
    assert_eq!(entries[0].time, at(100));
    // The entry is dated as its event, and its seq is the timeline's order.
    assert_eq!(entries[0].log.time.as_ref().map(|t| t.seconds), Some(100));
    assert_eq!(entries[0].log.seq, entries[0].n - 1);
}

/// A run's end is logged as `exited` with its cause and run number, and an owed incarnation is logged as rehosted, restarted or rehosted by its reason.
#[test]
fn the_end_of_a_run_is_exited_with_its_cause_and_a_rehost_is_rehosted() {
    let mut timeline = LogIndex::default();
    feed(
        &mut timeline,
        0,
        vec![
            (100, minted()),
            (110, ended("runner-exit")),
            (120, owed("rehost")),
            (130, owed("restart")),
            (140, owed("drain")),
        ],
    );
    let said = timeline.entries(&session_id(1));
    assert_eq!(
        words(&said),
        ["started", "exited", "rehosted", "restarted", "rehosted"]
    );
    assert_eq!(lifecycle(&said[1]).cause, "runner-exit");
    assert_eq!(lifecycle(&said[1]).run, 1);
    assert_eq!(lifecycle(&said[2]).run, 2);
}

/// A submitted prompt is a transcript entry placed between the lifecycle entries around it, carrying its text.
#[test]
fn a_prompt_is_a_transcript_line_between_the_events_around_it() {
    let mut timeline = LogIndex::default();
    feed(
        &mut timeline,
        0,
        vec![
            (100, minted()),
            (105, prompt("review the migration")),
            (110, ended("runner-exit")),
        ],
    );
    let entries = timeline.entries(&session_id(1));
    assert_eq!(words(&entries), ["started", "prompt", "exited"]);
    let Some(Arm::Prompt(prompt)) = &entries[1].log.entry else {
        panic!("{entries:?}")
    };
    assert_eq!(prompt.text, "review the migration");
}

/// An approval ask and its answer become entries of the asking session's timeline, carrying the ask, tool and option, and no other session gets them.
#[test]
fn an_ask_and_its_settling_are_entries_of_the_asking_session() {
    let mut timeline = LogIndex::default();
    feed(&mut timeline, 0, vec![(100, minted())]);
    timeline
        .project(&book(RUN_DOMAIN, 9, 0, vec![(120, ask(1))]))
        .unwrap();
    timeline
        .project(&book(
            RUN_DOMAIN,
            9,
            1,
            vec![(
                130,
                RunEvent::RunAskSettled(RunAskSettled {
                    request_id: "toolu-a".to_string(),
                    outcome: RunAskSettledOutcome::Answered(AskAnswered {
                        option: "allow-once".to_string(),
                        kind: OptionKind::AllowOnce,
                        message: String::new(),
                    }),
                }),
            )],
        ))
        .unwrap();
    let said = timeline.entries(&session_id(1));
    assert_eq!(words(&said), ["started", "asked", "answered"]);
    let asked = ask_of(&said[1]);
    assert_eq!(asked.ask, "ask-a");
    assert_eq!(asked.tool, "Bash");
    assert_eq!(asked.input_excerpt, "rm -rf build/");
    let settled = ask_of(&said[2]);
    assert_eq!(settled.ask, "ask-a");
    assert_eq!(settled.option, "allow-once");
    assert!(timeline.entries(&session_id(2)).is_empty());
}

/// An ask that expires or is withdrawn is logged as `expired` or `withdrawn` against the same ask.
#[test]
fn an_ask_that_expires_or_is_withdrawn_says_how() {
    for (settle, word) in [
        (
            RunEvent::RunAskSettled(RunAskSettled {
                request_id: "toolu-a".to_string(),
                outcome: RunAskSettledOutcome::Expired(AskExpired {}),
            }),
            "expired",
        ),
        (
            RunEvent::RunAskSettled(RunAskSettled {
                request_id: "toolu-a".to_string(),
                outcome: RunAskSettledOutcome::Withdrawn(AskWithdrawn {
                    reason: "remote-cancel".to_string(),
                }),
            }),
            "withdrawn",
        ),
    ] {
        let mut timeline = LogIndex::default();
        timeline
            .project(&book(RUN_DOMAIN, 9, 0, vec![(120, ask(1))]))
            .unwrap();
        timeline
            .project(&book(RUN_DOMAIN, 9, 1, vec![(130, settle)]))
            .unwrap();
        let said = timeline.entries(&session_id(1));
        assert_eq!(word_of(&said[1]), word, "{said:?}");
        assert_eq!(ask_of(&said[1]).ask, "ask-a");
    }
}

/// Entries are ordered by their recorded time whichever stream's book arrives first.
#[test]
fn entries_are_in_time_order_whichever_stream_they_arrive_from() {
    let mut timeline = LogIndex::default();
    feed(&mut timeline, 0, vec![(100, minted()), (140, ended("x"))]);
    timeline
        .project(&book(RUN_DOMAIN, 9, 0, vec![(120, ask(1))]))
        .unwrap();
    let entries = timeline.entries(&session_id(1));
    assert_eq!(words(&entries), ["started", "asked", "exited"]);
    let times: Vec<i64> = entries.iter().map(|e| e.time.seconds).collect();
    assert!(times.windows(2).all(|pair| pair[0] <= pair[1]), "{times:?}");
}

/// Asking for entries after a told entry returns only what arrived since, and nothing once caught up.
#[test]
fn after_gives_what_arrived_since_the_last_told_entry() {
    let mut timeline = LogIndex::default();
    feed(&mut timeline, 0, vec![(100, minted())]);
    let told = timeline.entries(&session_id(1)).last().unwrap().n;
    feed(
        &mut timeline,
        1,
        vec![(
            150,
            Ev::from(SessionEvent::SessionClosed(SessionClosed {
                cause: "user".to_string(),
                requester: None,
                ..Default::default()
            })),
        )],
    );
    let later = timeline.after(&session_id(1), told);
    assert_eq!(words(&later), ["closed"]);
    assert!(timeline.after(&session_id(1), later[0].n).is_empty());
}

/// A read after `n` clones only the entries newer than `n`, not the whole
/// timeline to filter it: what the open deck's refresh costs under the lock
/// every hook's projector update also needs.
#[test]
fn after_clones_only_the_entries_newer_than_the_told_one() {
    let mut timeline = LogIndex::default();
    let many: Vec<(i64, Ev)> = (0..50).map(|i| (100 + i, ended("x"))).collect();
    feed(&mut timeline, 0, many);
    let all = timeline.entries(&session_id(1));
    let told = all[all.len() - 3].n;
    let before = CLONES.with(|count| count.get());
    let later = timeline.after(&session_id(1), told);
    let cloned = CLONES.with(|count| count.get()) - before;
    assert_eq!(later, all[all.len() - 2..]);
    assert_eq!(cloned, 2, "cloned {cloned} entries for 2 newer ones");
}

/// A tombstone on a session's stream removes the session's timeline.
#[test]
fn a_stream_purged_takes_its_session_out() {
    let mut timeline = LogIndex::default();
    feed(&mut timeline, 0, vec![(100, minted())]);
    let gone = EventBook {
        cover: Some(Cover {
            aggregate: SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([1; 16])),
            edition: None,
        }),
        pages: vec![angzarr_embedded::angzarr_ports::tombstone::page(1)],
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(2)),
        snapshot: None,
    };
    timeline.project(&gone).unwrap();
    assert!(timeline.entries(&session_id(1)).is_empty());
}

/// The log keeps everything past the view: a session with more entries than the top view shows
/// still holds every one of them (nothing is evicted), and the view shows its newest.
#[test]
fn the_log_keeps_everything_past_the_view_and_the_view_shows_the_newest() {
    let mut timeline = LogIndex::default();
    let many: Vec<(i64, Ev)> = std::iter::once((1, minted()))
        .chain((0..crate::VIEW as i64 + 10).map(|i| (10 + i, prompt("x"))))
        .collect();
    feed(&mut timeline, 0, many);
    assert_eq!(
        timeline.len(&session_id(1)),
        crate::VIEW + 11,
        "the log keeps all"
    );
    let entries = timeline.entries(&session_id(1));
    assert_eq!(entries.len(), crate::VIEW, "the view shows 2000");
    assert_eq!(
        entries.last().unwrap().time.seconds,
        10 + crate::VIEW as i64 + 9
    );
    // The view limit applies to the entries a watch is told after a point, too.
    assert_eq!(timeline.after(&session_id(1), 0).len(), crate::VIEW);
    // And the transcript is whole: every prompt line, none of the lifecycle.
    assert_eq!(
        timeline.transcript(&session_id(1)).unwrap().len(),
        crate::VIEW + 10
    );
}

/// Resume, restart-owed, close, reopen and launch-failure events are each logged as their own lifecycle kind with the run and cause they carry.
#[test]
fn the_other_lifecycle_events_are_typed_with_their_run_and_cause() {
    let mut timeline = LogIndex::default();
    feed(
        &mut timeline,
        0,
        vec![
            (100, minted()),
            (110, owed("resume")),
            (
                120,
                Ev::from(SessionEvent::RestartOwed(sessions::RestartOwed {
                    reason: sessions::RestartReason::Operator,
                    incarnation: 2,
                    note: String::new(),
                })),
            ),
            (
                130,
                Ev::from(SessionEvent::SessionClosed(SessionClosed {
                    cause: "user".to_string(),
                    requester: None,
                    ..Default::default()
                })),
            ),
            (
                140,
                Ev::from(SessionEvent::SessionReopened(sessions::SessionReopened {
                    cause: "resume".to_string(),
                })),
            ),
            (
                150,
                Ev::from(SessionEvent::ChildReleased(sessions::ChildReleased {
                    child: None,
                    cause: sessions::ReleaseCause::LaunchFailed,
                    detail: String::new(),
                    notice: Some(sessions::CodedNotice {
                        code: "runs-no-credential".to_string(),
                        args: vec![sessions::CodedNoticeArg {
                            name: "engine".to_string(),
                            text: "claude-code".to_string(),
                        }],
                    }),
                    child_harp: "brisk-copper-moth".to_string(),
                })),
            ),
        ],
    );
    let said = timeline.entries(&session_id(1));
    assert_eq!(
        words(&said),
        [
            "started",
            "resumed",
            "restart_owed",
            "closed",
            "reopened",
            "launch_failed"
        ]
    );
    assert_eq!(lifecycle(&said[1]).run, 2);
    assert_eq!(lifecycle(&said[2]).run, 2);
    assert_eq!(lifecycle(&said[3]).cause, "user");
    assert_eq!(lifecycle(&said[4]).cause, "resume");
    // The owner's entry names the child and carries the refusal whole.
    let failed = lifecycle(&said[5]);
    assert_eq!(failed.cause, "runs-no-credential");
    assert_eq!(failed.child, "brisk-copper-moth");
    let notice = failed.notice.as_ref().expect("the refusal is carried");
    assert_eq!(notice.code, "runs-no-credential");
    assert_eq!(
        notice
            .args
            .iter()
            .map(|arg| (arg.name.as_str(), arg.value.as_str()))
            .collect::<Vec<_>>(),
        [("engine", "claude-code")]
    );
}

/// A log entry names no session, harp or engine of its own, because the log is one session's; the started entry's engine is the fact it records, not a stamp.
#[test]
fn an_entry_carries_the_log_and_nothing_that_names_the_session() {
    let mut timeline = LogIndex::default();
    feed(&mut timeline, 0, vec![(100, minted()), (105, prompt("hi"))]);
    let entries = timeline.entries(&session_id(1));
    let json: Vec<LogEntry> = entries.iter().map(|e| e.log.clone()).collect();
    let text = serde_json::to_string(&json[1]).unwrap();
    assert!(!text.contains("brisk-copper-moth"), "{text}");
    assert!(!text.contains("claude-code"), "{text}");
}

fn turn_end() -> Ev {
    Ev::from(RunEvent::TurnEnded(runs::TurnEnded::default()))
}

/// A session's last activity is the time of its newest entry of any kind.
#[test]
fn test_last_activity_at_is_the_newest_entry_of_any_kind() {
    let mut timeline = LogIndex::default();
    feed(
        &mut timeline,
        0,
        vec![(100, minted()), (150, prompt("hello")), (300, turn_end())],
    );
    assert_eq!(timeline.last_activity_at(&session_id(1)), Some(at(300)));
}

/// Last activity moves when an ask is raised and again when it is settled.
#[test]
fn test_last_activity_at_follows_an_ask_asked_and_settled() {
    let mut timeline = LogIndex::default();
    feed(&mut timeline, 0, vec![(100, minted())]);
    timeline
        .project(&book(RUN_DOMAIN, 9, 0, vec![(120, ask(1))]))
        .unwrap();
    assert_eq!(timeline.last_activity_at(&session_id(1)), Some(at(120)));
    timeline
        .project(&book(
            RUN_DOMAIN,
            9,
            1,
            vec![(
                130,
                RunEvent::RunAskSettled(RunAskSettled {
                    request_id: "toolu-a".to_string(),
                    outcome: RunAskSettledOutcome::Expired(AskExpired {}),
                }),
            )],
        ))
        .unwrap();
    assert_eq!(timeline.last_activity_at(&session_id(1)), Some(at(130)));
}

/// A session with no entries has no last activity.
#[test]
fn test_last_activity_at_is_none_for_a_session_with_no_entry() {
    let timeline = LogIndex::default();
    assert_eq!(timeline.last_activity_at(&session_id(7)), None);
}

/// A session is working from a submitted prompt until its turn ends, and again from the next prompt.
#[test]
fn test_a_session_is_working_from_its_prompt_until_its_turn_ends() {
    let mut timeline = LogIndex::default();
    let id = session_id(1);
    assert!(!timeline.is_working(&id));
    feed(&mut timeline, 0, vec![(100, minted())]);
    assert!(!timeline.is_working(&id));
    feed(&mut timeline, 1, vec![(110, prompt("go"))]);
    assert!(timeline.is_working(&id));
    feed(&mut timeline, 2, vec![(120, turn_end())]);
    assert!(!timeline.is_working(&id));
    feed(&mut timeline, 3, vec![(130, prompt("again"))]);
    assert!(timeline.is_working(&id));
}

/// A run's exit ends the turn in flight, so the session is no longer working.
#[test]
fn test_the_exit_of_a_run_ends_the_turn_in_flight() {
    let mut timeline = LogIndex::default();
    feed(
        &mut timeline,
        0,
        vec![
            (100, minted()),
            (110, prompt("go")),
            (120, ended("runner-exit")),
        ],
    );
    assert!(!timeline.is_working(&session_id(1)));
}

fn started(id: &str, tool: &str) -> Ev {
    Ev::from(RunEvent::ToolStarted(runs::ToolStarted {
        prompt_id: "p1".to_string(),
        tool_use_id: id.to_string(),
        tool: tool.to_string(),
        ..Default::default()
    }))
}

fn called(id: &str, tool: &str) -> Ev {
    Ev::from(RunEvent::ToolCalled(runs::ToolCalled {
        prompt_id: "p1".to_string(),
        tool_use_id: id.to_string(),
        tool: tool.to_string(),
        ..Default::default()
    }))
}

fn timeline_of(events: Vec<(i64, Ev)>) -> LogIndex {
    let mut timeline = LogIndex::default();
    feed(&mut timeline, 0, events);
    timeline
}

fn waiting(timeline: &LogIndex) -> Option<(String, i64)> {
    timeline
        .waiting_on(&session_id(1))
        .map(|(tool, since)| (tool, since.seconds))
}

/// A tool that started in a turn in flight is a wait from the tool's start, and recording the call ends the wait while the turn stays in flight.
#[test]
fn test_a_started_tool_is_a_wait_until_its_call_is_recorded() {
    let mut timeline = timeline_of(vec![
        (100, minted()),
        (110, prompt("go")),
        (120, started("t1", "Bash")),
    ]);
    assert_eq!(waiting(&timeline), Some(("Bash".to_string(), 120)));
    feed(&mut timeline, 3, vec![(150, called("t1", "Bash"))]);
    assert_eq!(waiting(&timeline), None);
    assert!(timeline.is_working(&session_id(1)));
}

/// With parallel tool calls the session waits on the oldest call still in flight, and on the next oldest once that one is recorded.
#[test]
fn test_a_parallel_batch_waits_on_the_oldest_call_still_in_flight() {
    let timeline = timeline_of(vec![
        (100, minted()),
        (110, prompt("go")),
        (120, started("t1", "Bash")),
        (121, started("t2", "WebFetch")),
        (130, called("t1", "Bash")),
    ]);
    assert_eq!(waiting(&timeline), Some(("WebFetch".to_string(), 121)));
    let both = timeline_of(vec![
        (100, minted()),
        (110, prompt("go")),
        (120, started("t1", "Bash")),
        (121, started("t2", "WebFetch")),
    ]);
    assert_eq!(waiting(&both), Some(("Bash".to_string(), 120)));
}

/// A turn's end, a new prompt or a run's exit leaves no tool in flight, so a dropped batch-end record cannot strand the wait state.
#[test]
fn test_nothing_is_in_flight_past_the_turns_end_a_new_prompt_or_the_runs_exit() {
    for closer in [turn_end(), ended("runner-exit")] {
        let timeline = timeline_of(vec![
            (100, minted()),
            (110, prompt("go")),
            (120, started("t1", "Bash")),
            (130, closer),
        ]);
        assert_eq!(waiting(&timeline), None);
    }
    let timeline = timeline_of(vec![
        (100, minted()),
        (110, prompt("go")),
        (120, started("t1", "Bash")),
        (130, turn_end()),
        (140, prompt("again")),
    ]);
    assert_eq!(waiting(&timeline), None);
    assert!(timeline.is_working(&session_id(1)));
}

/// A tool start delivered late, landing after its call in time order, still pairs with the call by id and waits on nothing.
#[test]
fn test_a_start_that_arrives_after_its_call_waits_on_nothing() {
    let timeline = timeline_of(vec![
        (100, minted()),
        (110, prompt("go")),
        (130, called("t1", "Bash")),
        (140, started("t1", "Bash")),
    ]);
    assert_eq!(waiting(&timeline), None);
}

/// A session with no turn in flight, or an unknown session, waits on nothing even if a tool started.
#[test]
fn test_a_session_that_is_not_working_waits_on_nothing() {
    let timeline = timeline_of(vec![(100, minted()), (120, started("t1", "Bash"))]);
    assert_eq!(waiting(&timeline), None);
    assert_eq!(waiting(&LogIndex::default()), None);
}

/// A tool start is a timeline entry naming the tool and counts as the session's latest activity.
#[test]
fn test_a_tool_start_is_an_entry_of_the_timeline() {
    let timeline = timeline_of(vec![
        (100, minted()),
        (110, prompt("go")),
        (120, started("t1", "Bash")),
    ]);
    let entries = timeline.entries(&session_id(1));
    assert!(matches!(
        entries.last().and_then(|e| e.log.entry.as_ref()),
        Some(Arm::ToolStarted(s)) if s.name == "Bash"
    ));
    assert_eq!(
        timeline.last_activity_at(&session_id(1)).map(|t| t.seconds),
        Some(120)
    );
}

/// A failed tool ends its wait by its call id just as a recorded call does.
#[test]
fn test_a_failed_tool_ends_its_wait() {
    let failed = Ev::from(RunEvent::ToolFailed(runs::ToolFailed {
        tool_use_id: "t1".to_string(),
        tool: "Bash".to_string(),
        ..Default::default()
    }));
    let timeline = timeline_of(vec![
        (100, minted()),
        (110, prompt("go")),
        (120, started("t1", "Bash")),
        (121, started("t2", "WebFetch")),
        (130, failed),
    ]);
    assert_eq!(waiting(&timeline), Some(("WebFetch".to_string(), 121)));
}

/// A failed turn ends the turn in the fold, so the session is no longer working and waits on nothing.
#[test]
fn test_a_failed_turn_ends_the_turn_in_flight_and_its_wait() {
    let failed = Ev::from(RunEvent::TurnFailed(runs::TurnFailed {
        prompt_id: "p1".to_string(),
        error: "rate_limit".to_string(),
        ..Default::default()
    }));
    let timeline = timeline_of(vec![
        (100, minted()),
        (110, prompt("go")),
        (120, started("t1", "Bash")),
        (130, failed),
    ]);
    assert!(!timeline.is_working(&session_id(1)));
    assert_eq!(waiting(&timeline), None);
}

/// A lifecycle event that is not an exit, such as a rehost, leaves the turn in flight.
#[test]
fn test_a_lifecycle_that_is_not_an_exit_leaves_the_turn_in_flight() {
    let mut timeline = LogIndex::default();
    feed(
        &mut timeline,
        0,
        vec![(100, minted()), (110, prompt("go")), (120, owed("rehost"))],
    );
    assert!(timeline.is_working(&session_id(1)));
}

/// The projector port folds the book it is handed, moves its position, reports nothing behind, and answers no view since a timeline has none.
#[test]
fn test_the_port_folds_what_it_is_handed_and_reports_its_position() {
    use crate::SessionLogs;
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::testing::block_on_ready;
    use angzarr_embedded::ProjectorHandler;
    use held_projection::Behindness;
    let timelines = SessionLogs::default();
    assert_eq!(timelines.position(), 0);
    assert!(timelines.behind().is_empty());
    let response = block_on_ready(timelines.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(SESSION_DOMAIN, 1, 0, vec![(100, minted())])),
    }))
    .unwrap();
    assert!(response.projection.is_none(), "a timeline has no view");
    assert_eq!(timelines.position(), 1);
    assert!(!timelines.index().entries(&session_id(1)).is_empty());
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
        Result<Vec<EventPage>, angzarr_embedded::StoreError>,
    > {
        Box::pin(async {
            Err(angzarr_embedded::StoreError::transient(
                angzarr_embedded::angzarr_ports::Cause::new("down", []),
            ))
        })
    }
}

/// A timeline whose gap cannot be filled from the store fails the dispatch and reports itself behind.
#[test]
fn test_a_timeline_whose_gap_cannot_be_filled_says_it_is_behind() {
    use crate::SessionLogs;
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::testing::block_on_ready;
    use angzarr_embedded::ProjectorHandler;
    use held_projection::Behindness;
    let timelines = SessionLogs::filled(std::sync::Arc::new(Down));
    block_on_ready(timelines.dispatch(&ProjectRequest {
        resequenced: false,
        events: Some(book(SESSION_DOMAIN, 1, 5, vec![(100, minted())])),
    }))
    .unwrap_err();
    assert_eq!(timelines.behind().len(), 1);
}

// ------------------------------------------------------ the timelines kept in their projection

mod kept {
    use std::sync::Arc;

    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::testing::block_on_ready;
    use angzarr_embedded::ProjectorHandler;
    use projection_ports::MemoryProjection;

    use super::*;
    use crate::SessionLogs;

    pub(super) fn projection() -> Arc<MemoryProjection> {
        Arc::new(MemoryProjection::new(
            <LogIndex as held_projection::Model>::SHAPE.expect("the timelines keep a projection"),
        ))
    }

    /// The timelines started over `store`: what a daemon start does.
    pub(super) fn opened(store: &Arc<MemoryProjection>) -> SessionLogs {
        SessionLogs::stored(None, store.clone()).unwrap()
    }

    pub(super) fn hand(timelines: &SessionLogs, books: &[EventBook]) {
        for one in books {
            block_on_ready(timelines.dispatch(&ProjectRequest {
                resequenced: false,
                events: Some(one.clone()),
            }))
            .unwrap();
        }
    }

    fn settled() -> RunEvent {
        RunEvent::RunAskSettled(RunAskSettled {
            request_id: "toolu-a".to_string(),
            outcome: RunAskSettledOutcome::Answered(AskAnswered {
                option: "allow-once".to_string(),
                kind: OptionKind::AllowOnce,
                message: String::new(),
            }),
        })
    }

    /// A session, its run (a prompt and a started tool) and an ask of another run.
    fn story() -> Vec<EventBook> {
        vec![
            book(SESSION_DOMAIN, 1, 0, vec![(100, minted())]),
            book(RUN_DOMAIN, 7, 0, vec![(99, enqueued())]),
            book(
                RUN_DOMAIN,
                7,
                1,
                vec![(110, prompt("go")), (111, started("t1", "Bash"))],
            ),
            book(RUN_DOMAIN, 9, 0, vec![(120, ask(1))]),
            book(SESSION_DOMAIN, 1, 1, vec![(130, owed("rehost"))]),
        ]
    }

    /// What came after, which needs the run's session, its transcript's fold and the ask
    /// restored.
    fn afterwards() -> Vec<EventBook> {
        vec![
            book(RUN_DOMAIN, 9, 1, vec![(140, settled())]),
            book(RUN_DOMAIN, 7, 3, vec![(150, called("t1", "Bash"))]),
        ]
    }

    fn answers(timelines: &SessionLogs) -> (Vec<Entry>, Option<i64>, bool, Option<String>) {
        let index = timelines.index();
        let session = session_id(1);
        (
            index.entries(&session),
            index.last_activity_at(&session).map(|t| t.seconds),
            index.is_working(&session),
            index.waiting_on(&session).map(|(tool, _)| tool),
        )
    }

    /// A restart restores the timelines from the rows (the store is not asked) and its catch-up
    /// resumes from the marks, not from 0.
    #[test]
    fn test_a_restart_restores_the_timelines_without_a_refold_from_0() {
        let store = projection();
        hand(&opened(&store), &story());
        let restarted = opened(&store);
        let entries = restarted.index().entries(&session_id(1));
        assert_eq!(entries.len(), 5, "{:?}", words(&entries));
        let marks = block_on_ready(
            restarted
                .positions()
                .expect("a stored timeline has positions")
                .marks("session-log"),
        )
        .unwrap();
        let next = |domain: &str, root: u8| {
            marks
                .iter()
                .find(|(cover, _)| {
                    cover.aggregate == domain
                        && cover.root.as_ref().map(|r| r.value.to_vec()) == Some(vec![root; 16])
                })
                .map(|(_, next)| *next)
        };
        assert_eq!(next(SESSION_DOMAIN, 1), Some(2));
        assert_eq!(next(RUN_DOMAIN, 7), Some(3));
        assert_eq!(next(RUN_DOMAIN, 9), Some(1));
    }

    /// A restored timeline answers as a fold from 0 does, and goes on folding as one: the ask
    /// settles against its name, the run's late page keeps its session.
    #[test]
    fn test_a_restored_timeline_equals_a_refold_from_0_and_folds_on_as_it_does() {
        let store = projection();
        hand(&opened(&store), &story());
        let restored = opened(&store);
        let refolded = SessionLogs::default();
        hand(&refolded, &story());
        assert_eq!(answers(&restored), answers(&refolded));
        let after = restored.index().after(&session_id(1), 2);
        assert_eq!(after, refolded.index().after(&session_id(1), 2));

        hand(&restored, &afterwards());
        hand(&refolded, &afterwards());
        assert_eq!(answers(&restored), answers(&refolded));
        let entries = restored.index().entries(&session_id(1));
        assert!(words(&entries).contains(&"answered".to_string()));
        assert_eq!(
            ask_of(entries.iter().find(|e| word_of(e) == "answered").unwrap()).ask,
            "ask-a",
            "the ask's name survived the restart"
        );
    }

    /// The same books handed again (a restart's catch-up can overlap by a book) fold nothing
    /// twice, before and after a restart.
    #[test]
    fn test_books_handed_again_fold_nothing_twice() {
        let store = projection();
        let live = opened(&store);
        hand(&live, &story());
        let once = answers(&live);
        hand(&live, &story());
        assert_eq!(answers(&live), once, "handed again live");
        drop(live);
        let restarted = opened(&store);
        hand(&restarted, &story());
        assert_eq!(answers(&restarted), once, "handed again after a restart");
        let again = opened(&store);
        assert_eq!(answers(&again), once, "and the rows say the same");
    }

    /// Every entry is a row: a restart restores the whole log, and the view of it is the same
    /// newest 2000 live and restored; a purged session's rows go.
    #[test]
    fn test_a_restart_restores_the_whole_log_and_a_purge_forgets_it() {
        let store = projection();
        let live = opened(&store);
        let many: Vec<(i64, Ev)> = std::iter::once((1, minted()))
            .chain((0..crate::VIEW as i64 + 10).map(|i| (10 + i, owed("rehost"))))
            .collect();
        hand(&live, &[book(SESSION_DOMAIN, 1, 0, many)]);
        let restored = opened(&store);
        assert_eq!(restored.index().entries(&session_id(1)).len(), crate::VIEW);
        let live_len = live.index().len(&session_id(1));
        assert_eq!(restored.index().len(&session_id(1)), live_len);
        assert_eq!(live_len, crate::VIEW + 10 + 1, "the rows keep all");
        let live_entries = live.index().entries(&session_id(1));
        let restored_entries = restored.index().entries(&session_id(1));
        assert_eq!(restored_entries, live_entries);

        let mut closed = book(SESSION_DOMAIN, 1, 0, Vec::<(i64, Ev)>::new());
        closed
            .pages
            .push(angzarr_embedded::angzarr_ports::tombstone::page(
                crate::VIEW as u64 + 11,
            ));
        closed.next_sequence = Some(angzarr_embedded::v1::Sequence::at(crate::VIEW as u64 + 12));
        hand(&live, &[closed]);
        assert!(live.index().entries(&session_id(1)).is_empty());
        assert!(opened(&store).index().entries(&session_id(1)).is_empty());
    }
}

// ---------------------------------------------- the transcript the log holds once (U4b)

/// The log answers what the session index used to answer of the transcript: the lines alone, in
/// the order they happened and counted by `seq`; the printed size, the first prompt, the newest
/// line's instant; and no transcript for a session that has only lifecycle entries.
#[test]
fn the_log_answers_the_transcript_its_size_title_and_last_line() {
    let mut log = LogIndex::default();
    feed(&mut log, 0, vec![(1, minted())]);
    assert_eq!(
        log.transcript(&session_id(1)),
        None,
        "a lifecycle entry is no transcript line"
    );
    assert_eq!(log.captured(&session_id(1)), None);
    assert_eq!(log.first_prompt(&session_id(1)), None);
    feed(
        &mut log,
        1,
        vec![
            (5, prompt("  first thing\nsecond line")),
            (9, turn_end()),
            (7, prompt("later")),
        ],
    );
    let lines = log.transcript(&session_id(1)).expect("a transcript");
    assert_eq!(lines.len(), 3, "the lifecycle start is not a line");
    assert_eq!(
        lines.iter().map(|l| l.seq).collect::<Vec<_>>(),
        [0, 1, 2],
        "seq counts the lines, in time order"
    );
    assert_eq!(
        log.first_prompt(&session_id(1)).as_deref(),
        Some("first thing")
    );
    assert_eq!(
        log.last_captured(&session_id(1)).map(|t| t.seconds),
        Some(9)
    );
    let printed = log.captured(&session_id(1)).expect("captured").bytes;
    assert!(printed > 0);
}

/// A clear and a finished compaction each start a new context: the epoch counts them, and the
/// sums survive a restart from the rows.
#[test]
fn the_context_epoch_and_the_sums_survive_a_restart() {
    let store = kept::projection();
    let live = kept::opened(&store);
    kept::hand(&live, &[book(SESSION_DOMAIN, 1, 0, vec![(1, minted())])]);
    let cleared = Ev::from(RunEvent::ConversationCleared(
        runs::ConversationCleared::default(),
    ));
    kept::hand(
        &live,
        &[
            book(RUN_DOMAIN, 7, 0, vec![(99, enqueued())]),
            book(RUN_DOMAIN, 7, 1, vec![(5, prompt("hello")), (6, cleared)]),
        ],
    );
    let (epoch, printed, last) = {
        let index = live.index();
        (
            index.context_epoch(&session_id(1)),
            index.captured(&session_id(1)).map(|c| c.bytes),
            index.last_captured(&session_id(1)),
        )
    };
    assert_eq!(epoch, 1);
    let restored = kept::opened(&store);
    let index = restored.index();
    assert_eq!(index.context_epoch(&session_id(1)), epoch);
    assert_eq!(index.captured(&session_id(1)).map(|c| c.bytes), printed);
    assert_eq!(index.last_captured(&session_id(1)), last);
}

/// The log holds the transcript exactly once in its rows: a prompt's text is in one `entries` row
/// (the index holds none).
#[test]
fn the_transcript_is_stored_once() {
    use projection_ports::{Projection as _, Query};
    let store = kept::projection();
    let live = kept::opened(&store);
    kept::hand(&live, &[book(SESSION_DOMAIN, 1, 0, vec![(1, minted())])]);
    kept::hand(
        &live,
        &[
            book(RUN_DOMAIN, 7, 0, vec![(99, enqueued())]),
            book(
                RUN_DOMAIN,
                7,
                1,
                vec![(5, prompt("a prompt only the transcript holds"))],
            ),
        ],
    );
    let holding = store
        .query(&Query::all("entries"))
        .unwrap()
        .into_iter()
        .filter(|doc| {
            String::from_utf8_lossy(&doc.body).contains("a prompt only the transcript holds")
        })
        .count();
    assert_eq!(holding, 1, "one row holds the prompt");
    let others: usize = ["sessions", "runs"]
        .iter()
        .map(|collection| {
            store
                .query(&Query::all(collection))
                .unwrap()
                .into_iter()
                .filter(|doc| {
                    String::from_utf8_lossy(&doc.body)
                        .contains("a prompt only the transcript holds")
                })
                .count()
        })
        .sum();
    assert_eq!(others, 0, "no other row of the log holds it");
}

/// A late line placed before others moves their `seq` in the transcript the log answers, and the
/// log's receipt numbers do not move.
#[test]
fn a_late_line_renumbers_the_transcript_and_not_the_receipts() {
    let mut log = LogIndex::default();
    feed(&mut log, 0, vec![(1, minted())]);
    feed(
        &mut log,
        1,
        vec![(10, prompt("second")), (3, prompt("first"))],
    );
    let lines = log.transcript(&session_id(1)).unwrap();
    let texts: Vec<String> = lines
        .iter()
        .map(|l| match &l.entry {
            Some(daemon_proto::v1::log_entry::Entry::Prompt(p)) => p.text.clone(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(texts, ["first", "second"]);
    assert_eq!(lines.iter().map(|l| l.seq).collect::<Vec<_>>(), [0, 1]);
    let receipts: Vec<u64> = log.entries(&session_id(1)).iter().map(|e| e.n).collect();
    assert!(
        receipts.contains(&2) && receipts.contains(&3),
        "{receipts:?}"
    );
}
