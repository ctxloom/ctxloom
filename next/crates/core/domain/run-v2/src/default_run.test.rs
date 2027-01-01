//! What a run decides and how its events fold, through the public decisions alone: each test names the row of the page it holds
//! (`runs-design.md`, "The domain `run`"). Given: events. When: a command or a fact. Then: events, or a refusal.

use super::*;
use words_v2::domain::{Kind, Launch, Opening, Piece, Place, Server, StartWhy, Waits};

fn ts(s: i64) -> angzarr_embedded::Timestamp {
    angzarr_embedded::Timestamp::constant(s, 0)
}

const RUN: &str = "brisk-copper-moth.1.1";

fn item(id: &str, urgency: Urgency) -> Item {
    Item {
        from: "alice".to_owned(),
        accepted: ts(0),
        id: id.to_owned(),
        text: format!("words of {id}"),
        urgency,
        guidance: false,
        place: 0,
        passed_before: false,
    }
}

const ALL: [Urgency; 4] = [
    Urgency::Wake,
    Urgency::Steer,
    Urgency::Urgent,
    Urgency::Interrupt,
];

fn bare_launch() -> Launch {
    Launch {
        run: String::new(),
        why: StartWhy::First,
        conversation: String::new(),
        request: String::new(),
        guidance: vec![],
        commands: vec![],
        skills: vec![],
        hooks: vec![],
        denied: vec![],
        servers: vec![],
        program: String::new(),
        model: String::new(),
        effort: String::new(),
        permissions: String::new(),
        resumes_cut_turn: false,
        program_titles: false,
        model_for_titles: false,
        place: Place::default(),
        waits: Waits::default(),
        missing: vec![],
        ways: vec![],
        titled: false,
        trusted: false,
        library_home: String::new(),
        leave_out: vec![],
        project_gave: vec![],
        opening: Opening {
            name: String::new(),
            worker: String::new(),
            kind: Kind::Child,
            role: String::new(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: String::new(),
            directory: String::new(),
            own_directory: false,
            branch: String::new(),
        },
    }
}

fn launch() -> Launch {
    Launch {
        run: "brisk-copper-moth.1.1".to_owned(),
        model: "m".to_owned(),
        effort: "e".to_owned(),
        ways: ALL.to_vec(),
        ..bare_launch()
    }
}

/// The messages that wait in a run that has begun: posted, in this order.
fn posts(ids: &[&str]) -> Vec<RunEvent> {
    ids.iter()
        .map(|id| posted(item(id, Urgency::Wake)))
        .collect()
}

fn over_ev() -> RunEvent {
    RunEnded {
        run: RUN.to_owned(),
        how: Ending::Exited,
        code: 0,
        signal: 0,
        until: ts(0),
        differs: vec![],
        goes_on_as: String::new(),
        turn_completed: false,
        turn_cut: false,
        left: false,
        reason: String::new(),
    }
    .into()
}

fn prepared_fact(servers: Vec<Server>) -> RecordPrepared {
    RecordPrepared {
        servers,
        from_conversation: false,
        from_start: vec![],
        by_hooks: vec![],
        gone: vec![],
    }
}

fn begun(l: Launch) -> RunEvent {
    RunBegun {
        launch: l,
        took_over: TookOver::default(),
    }
    .into()
}

fn typed_clear_begun() -> RunEvent {
    RunBegun {
        launch: Launch {
            guidance: vec![Piece {
                name: "g".into(),
                id: "g1".into(),
                text: "rule g1".into(),
                files: vec![],
            }],
            ..launch()
        },
        took_over: TookOver {
            from_run: "x.1.1".into(),
            pid: 7,
            process_started: "t".into(),
            conversation: "c2".into(),
            old_conversation: "c0".into(),
        },
    }
    .into()
}

#[test]
fn after_a_typed_clear_the_conversations_to_look_in_come_old_first_and_the_present_one_last() {
    // The launch of the run that goes on already names the new conversation; the order of the look is still old, then new.
    let begun = RunBegun {
        launch: Launch {
            conversation: "c2".into(),
            ..launch()
        },
        took_over: TookOver {
            from_run: "x.1.1".into(),
            pid: 7,
            process_started: "t".into(),
            conversation: "c2".into(),
            old_conversation: "c0".into(),
        },
    }
    .into();
    let mut m1 = item("m1", Urgency::Wake);
    m1.passed_before = true;
    let events = run(vec![begun]).post(&post(vec![m1])).unwrap();
    assert!(
        matches!(&events[..], [RunEvent::MessageHandedOver(h)] if h.look == ["c0", "c2"]),
        "{events:?}"
    );
}

fn prepared() -> RunEvent {
    RunPrepared {
        servers: vec![],
        run: RUN.to_owned(),
        launch: launch(),
        from_conversation: false,
        from_start: vec![],
        by_hooks: vec![],
        gone: vec![],
    }
    .into()
}

fn started() -> RunEvent {
    AgentStarted {
        run: RUN.to_owned(),
        conversation: "c1".into(),
        pid: 7,
        process_started: "t".into(),
        empty: false,
        container: String::new(),
    }
    .into()
}

/// A run whose agent is up and idle.
fn idle() -> Vec<RunEvent> {
    vec![begun(launch()), prepared(), started()]
}

fn then(mut given: Vec<RunEvent>, more: Vec<RunEvent>) -> Vec<RunEvent> {
    given.extend(more);
    given
}

fn run(events: Vec<RunEvent>) -> DefaultRun {
    DefaultRun::folded(events)
}

fn handed(i: Item, way: Urgency) -> RunEvent {
    MessageHandedOver {
        item: i,
        way,
        call: String::new(),
        look: vec![],
        directory: String::new(),
        told: vec![],
        parts: Parts::default(),
        servers_told: vec![],
    }
    .into()
}

fn given_ev() -> MessageGiven {
    MessageGiven {
        held: false,
        answered: false,
        id: String::new(),
        run: String::new(),
    }
}

fn posted(i: Item) -> RunEvent {
    MessagePosted { item: i }.into()
}

fn post(items: Vec<Item>) -> PostMessage {
    PostMessage {
        items,
        run: RUN.to_owned(),
    }
}

fn turn_started(turn: u32, took: &[&str]) -> RunEvent {
    TurnStarted {
        run: RUN.to_owned(),
        turn,
        took: took.iter().map(|s| (*s).to_owned()).collect(),
        typed: String::new(),
        beginning: String::new(),
        prompt: String::new(),
    }
    .into()
}

fn fact_turn_ended(how: TurnHow) -> RecordTurnEnded {
    RecordTurnEnded {
        how,
        text: "said".into(),
        names: vec![],
        prompt: String::new(),
        during_execution: false,
    }
}

/// What a child's `result` says: the turn is over, and it names what it answered.
fn ended_naming(how: TurnHow, names: &[&str]) -> RecordTurnEnded {
    RecordTurnEnded {
        names: names.iter().map(|s| (*s).to_owned()).collect(),
        ..fact_turn_ended(how)
    }
}

fn turn_ended(turn: u32, how: TurnHow, settles: &[&str]) -> RunEvent {
    TurnEnded {
        run: RUN.to_owned(),
        turn,
        how,
        settles: settles.iter().map(|s| (*s).to_owned()).collect(),
        text: "said".into(),
        goes_on: false,
        took: vec![],
        on_purpose: false,
        prompt: String::new(),
    }
    .into()
}

fn ask_raised(call: &str) -> RunEvent {
    AskRaised {
        call: call.into(),
        tool: "bash".into(),
        input: "ls".into(),
        options: vec!["yes".into(), "no".into()],
        when: ts(1),
        until: ts(300),
    }
    .into()
}

fn ended_ev(r: &DefaultRun, how: Ending) -> RunEnded {
    r.run_ended(RUN, how, 0, 0, "", Vec::new())
}

fn run_ended_fact(how: Ending) -> RecordRunEnded {
    RecordRunEnded {
        run: RUN.to_owned(),
        how,
        code: 0,
        signal: 0,
        goes_on_as: String::new(),
        reason: String::new(),
        differs: vec![],
        conversation: String::new(),
    }
}

// ---- BeginRun

#[test]
fn begin_records_the_launch_and_what_waits_is_the_request_of_a_one_off_session_and_no_message() {
    let r = run(Vec::new());
    let cmd = BeginRun {
        launch: Launch {
            request: "check the tests".into(),
            ..launch()
        },
        took_over: TookOver::default(),
    };
    let events = r.begin(&cmd).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(run(events).waiting().len(), 1, "the request waits");
    let plain = run(Vec::new()).begin(&BeginRun {
        launch: launch(),
        took_over: TookOver::default(),
    });
    assert_eq!(run(plain.unwrap()).waiting(), Vec::<String>::new());
}

#[test]
fn begin_twice_is_refused_as_already_begun() {
    let r = run(vec![begun(launch())]);
    assert_eq!(
        r.begin(&BeginRun {
            launch: launch(),
            took_over: TookOver::default()
        }),
        Err(AlreadyBegun {}.into())
    );
}

#[test]
fn begin_of_a_run_that_is_over_is_refused_as_over() {
    let r = run(vec![over_ev()]);
    assert_eq!(
        r.begin(&BeginRun {
            launch: launch(),
            took_over: TookOver::default()
        }),
        Err(RunIsOver {}.into())
    );
}

#[test]
fn begin_after_a_stop_that_came_first_also_ends_the_run_as_stopped() {
    let r = run(vec![StopAsked {}.into()]);
    let events = r
        .begin(&BeginRun {
            launch: launch(),
            took_over: TookOver::default(),
        })
        .unwrap();
    assert_eq!(events.len(), 2);
    assert!(matches!(&events[1], RunEvent::RunEnded(e) if e.how == Ending::Stopped));
    assert!(run(then(vec![StopAsked {}.into()], events)).is_over());
}

#[test]
fn begin_after_a_clear_or_a_close_that_came_first_also_ends_the_run_as_that() {
    for how in [Ending::Cleared, Ending::Closed] {
        let r = run(vec![
            EndAsked {
                why: how,
                until: ts(0),
            }
            .into(),
            EndBegun { why: how }.into(),
        ]);
        let events = r
            .begin(&BeginRun {
                launch: launch(),
                took_over: TookOver::default(),
            })
            .unwrap();
        assert_eq!(events.len(), 2, "{how:?}");
        assert!(matches!(&events[1], RunEvent::RunEnded(e) if e.how == how));
    }
}

#[test]
fn what_is_found_prepared_after_an_end_was_asked_ends_the_run_and_starts_no_program() {
    let r = run(vec![
        begun(launch()),
        EndAsked {
            why: Ending::Cleared,
            until: ts(0),
        }
        .into(),
        EndBegun {
            why: Ending::Cleared,
        }
        .into(),
    ]);
    let events = r.prepared(&prepared_fact(vec![]));
    assert_eq!(events.len(), 1);
    assert!(matches!(&events[0], RunEvent::RunEnded(e) if e.how == Ending::Cleared));
}

#[test]
fn what_is_found_prepared_after_a_stop_ends_the_run_as_stopped_and_starts_no_program() {
    let r = run(vec![begun(launch()), StopAsked {}.into()]);
    let events = r.prepared(&prepared_fact(vec![]));
    assert_eq!(events.len(), 1);
    assert!(matches!(&events[0], RunEvent::RunEnded(e) if e.how == Ending::Stopped));
}

#[test]
fn begin_after_a_typed_clear_has_the_agent_there_and_a_message_goes_at_once() {
    let r = run(vec![typed_clear_begun()]);
    // The agent is there, and guidance is no message: nothing waits for it. The first prompt brings what changed.
    let events = r.post(&post(vec![item("m1", Urgency::Wake)])).unwrap();
    assert!(
        matches!(&events[..], [RunEvent::MessageHandedOver(h)] if h.item.id == "m1"),
        "{events:?}"
    );
}

#[test]
fn a_typed_clear_run_keeps_the_model_in_use_and_a_switch_back_records() {
    let l = Launch {
        model: "B".into(),
        ..launch()
    };
    let r = run(vec![RunBegun {
        launch: l,
        took_over: TookOver {
            pid: 1,
            ..TookOver::default()
        },
    }
    .into()]);
    assert_eq!(
        r.model_chosen(&RecordModelChosen {
            model: "B".into(),
            effort: String::new()
        }),
        vec![]
    );
    assert_eq!(
        r.model_chosen(&RecordModelChosen {
            model: "A".into(),
            effort: String::new()
        })
        .len(),
        1
    );
}

// ---- the traces of the reviews (time-4 sections 1, 3 and 4)

#[test]
fn a_run_that_took_over_after_a_typed_clear_has_the_agent_there_so_a_stop_has_one_to_end() {
    let r = run(vec![typed_clear_begun()]);
    // No agent is started for it: what the reporter says of a start records nothing, and the stop is only asked.
    assert_eq!(
        r.agent_started(&RecordAgentStarted {
            conversation: "c".into(),
            pid: 1,
            process_started: "t".into(),
            empty: false,
            container: String::new(),
        }),
        vec![]
    );
    assert_eq!(r.stop(&StopRun {}).unwrap(), vec![StopAsked {}.into()]);
}

#[test]
fn a_text_that_hangs_on_its_way_is_given_up_as_not_taken_and_what_waits_goes_on() {
    // The interrupt does not wait for it; and when the reactor reports "it cannot be told", the next one can be given.
    let given = then(on_its_way(&["a", "b"]), vec![]);
    let events = run(given).message_not_taken(&RecordMessageNotTaken {
        id: "a".into(),
        why: NotTaken::CannotBeTold,
    });
    assert_eq!(names_of(&events), ["MessageNotTaken", "MessageHandedOver"]);
}

fn names_of(events: &[RunEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|e| match e {
            RunEvent::MessageNotTaken(_) => "MessageNotTaken",
            RunEvent::MessageHandedOver(_) => "MessageHandedOver",
            RunEvent::MessagePosted(_) => "MessagePosted",
            RunEvent::MessageGiven(_) => "MessageGiven",
            RunEvent::CutAsked(_) => "CutAsked",
            RunEvent::TurnStarted(_) => "TurnStarted",
            RunEvent::TurnEnded(_) => "TurnEnded",
            RunEvent::EndAsked(_) => "EndAsked",
            RunEvent::EndBegun(_) => "EndBegun",
            RunEvent::RunEnded(_) => "RunEnded",
            RunEvent::AskEnded(_) => "AskEnded",
            _ => "other",
        })
        .collect()
}

// ---- PostMessage

#[test]
fn a_message_goes_at_once_to_an_idle_agent() {
    let r = run(idle());
    let events = r.post(&post(vec![item("m1", Urgency::Wake)])).unwrap();
    assert_eq!(
        events,
        vec![handed(item("m1", Urgency::Wake), Urgency::Wake)]
    );
}

#[test]
fn a_message_waits_until_the_agent_is_started() {
    let r = run(vec![begun(launch()), prepared()]);
    let events = r.post(&post(vec![item("m1", Urgency::Wake)])).unwrap();
    assert_eq!(events, vec![posted(item("m1", Urgency::Wake))]);
}

#[test]
fn a_wake_waits_for_the_turn_that_runs_and_a_steer_joins_it() {
    let r = run(then(idle(), vec![turn_started(1, &[])]));
    assert_eq!(
        r.post(&post(vec![item("w", Urgency::Wake)])).unwrap(),
        vec![posted(item("w", Urgency::Wake))]
    );
    assert_eq!(
        r.post(&post(vec![item("s", Urgency::Steer)])).unwrap(),
        vec![handed(item("s", Urgency::Steer), Urgency::Steer)]
    );
}

#[test]
fn a_message_that_comes_twice_changes_nothing() {
    let r = run(then(
        idle(),
        vec![handed(item("m1", Urgency::Wake), Urgency::Wake)],
    ));
    assert_eq!(
        r.post(&post(vec![item("m1", Urgency::Wake)])).unwrap(),
        vec![]
    );
    let r = run(then(idle(), vec![posted(item("m2", Urgency::Wake))]));
    assert_eq!(
        r.post(&post(vec![item("m2", Urgency::Wake)])).unwrap(),
        vec![]
    );
}

#[test]
fn a_message_to_a_run_that_is_over_is_refused() {
    let r = run(then(idle(), vec![over_ev()]));
    assert_eq!(
        r.post(&post(vec![item("m1", Urgency::Wake)])),
        Err(RunIsOver {})
    );
}

#[test]
fn only_one_is_on_its_way_and_the_next_waits() {
    let r = run(then(
        idle(),
        vec![handed(item("a", Urgency::Wake), Urgency::Wake)],
    ));
    assert_eq!(
        r.post(&post(vec![item("b", Urgency::Steer)])).unwrap(),
        vec![posted(item("b", Urgency::Steer))]
    );
}

#[test]
fn an_interrupt_waits_for_the_one_on_its_way_and_asks_for_no_cut_when_no_turn_runs() {
    let r = run(then(
        idle(),
        vec![handed(item("a", Urgency::Wake), Urgency::Wake)],
    ));
    let events = r.post(&post(vec![item("i", Urgency::Interrupt)])).unwrap();
    assert_eq!(events, vec![posted(item("i", Urgency::Interrupt))]);
}

#[test]
fn the_way_is_lowered_to_what_the_program_has_and_never_below_a_wake() {
    let l = Launch {
        ways: vec![Urgency::Steer],
        ..launch()
    };
    let r = run(vec![begun(l), prepared(), started()]);
    let events = r.post(&post(vec![item("u", Urgency::Urgent)])).unwrap();
    assert_eq!(
        events,
        vec![handed(item("u", Urgency::Urgent), Urgency::Steer)]
    );
    let l = Launch {
        ways: vec![],
        ..launch()
    };
    let r = run(vec![begun(l), prepared(), started()]);
    let events = r.post(&post(vec![item("i", Urgency::Interrupt)])).unwrap();
    assert_eq!(
        events,
        vec![handed(item("i", Urgency::Interrupt), Urgency::Wake)]
    );
}

#[test]
fn what_is_more_urgent_goes_first_then_the_oldest() {
    let r = run(vec![begun(launch()), prepared()]);
    let events = r
        .post(&post(vec![
            item("old", Urgency::Wake),
            item("new", Urgency::Wake),
            item("hot", Urgency::Urgent),
        ]))
        .unwrap();
    let after = run(then(vec![begun(launch()), prepared()], events));
    assert_eq!(after.waiting(), vec!["hot", "old", "new"]);
}

fn placed(id: &str, place: u64, time: i64) -> Item {
    Item {
        place,
        accepted: ts(time),
        ..item(id, Urgency::Wake)
    }
}

#[test]
fn the_oldest_is_the_first_accepted_by_its_place_and_not_by_its_time() {
    let r = run(vec![begun(launch()), prepared()]);
    // m1 was accepted first, and the clock that stamped it was read later than m2's.
    let events = r
        .post(&post(vec![placed("m2", 1, 1), placed("m1", 0, 9)]))
        .unwrap();
    let after = run(then(vec![begun(launch()), prepared()], events));
    assert_eq!(after.waiting(), vec!["m1", "m2"]);
}

#[test]
fn the_oldest_does_not_depend_on_which_of_two_posts_arrives_first() {
    let given = vec![begun(launch()), prepared()];
    let first = run(given.clone())
        .post(&post(vec![placed("m2", 1, 5)]))
        .unwrap();
    let mid = then(given, first);
    let second = run(mid.clone())
        .post(&post(vec![placed("m1", 0, 5)]))
        .unwrap();
    assert_eq!(run(then(mid, second)).waiting(), vec!["m1", "m2"]);
}

#[test]
fn an_item_that_is_more_urgent_still_goes_before_an_older_one() {
    let r = run(vec![begun(launch()), prepared()]);
    let hot = Item {
        place: 5,
        ..item("hot", Urgency::Urgent)
    };
    let events = r.post(&post(vec![placed("old", 0, 1), hot])).unwrap();
    let after = run(then(vec![begun(launch()), prepared()], events));
    assert_eq!(after.waiting(), vec!["hot", "old"]);
}

#[test]
fn several_items_at_once_hand_over_only_the_first_that_can_go() {
    let r = run(idle());
    let events = r
        .post(&post(vec![
            item("a", Urgency::Wake),
            item("b", Urgency::Wake),
        ]))
        .unwrap();
    assert_eq!(
        events,
        vec![
            handed(item("a", Urgency::Wake), Urgency::Wake),
            posted(item("b", Urgency::Wake))
        ]
    );
}

#[test]
fn a_message_is_refused_from_stop_asked_and_end_asked_on_so_that_the_worker_keeps_it_for_the_next_run(
) {
    let r = run(then(idle(), vec![StopAsked {}.into()]));
    assert_eq!(
        r.post(&post(vec![item("m", Urgency::Wake)])),
        Err(RunIsOver {})
    );
    let r = run(then(
        idle(),
        vec![EndAsked {
            why: Ending::Cleared,
            until: ts(0),
        }
        .into()],
    ));
    assert_eq!(
        r.post(&post(vec![item("m", Urgency::Wake)])),
        Err(RunIsOver {})
    );
    // Before that it is taken, also while the agent is not up yet.
    assert!(run(vec![begun(launch())])
        .post(&post(vec![item("m", Urgency::Wake)]))
        .is_ok());
}

#[test]
fn a_message_that_was_passed_to_a_run_before_is_handed_over_marked_so() {
    let mut passed = item("m", Urgency::Wake);
    passed.passed_before = true;
    let events = run(idle()).post(&post(vec![passed.clone()])).unwrap();
    // The conversation that the agent is in is where its record is looked at first.
    assert_eq!(
        events,
        vec![MessageHandedOver {
            look: vec!["c1".into()],
            ..match handed(passed, Urgency::Wake) {
                RunEvent::MessageHandedOver(e) => e,
                _ => unreachable!(),
            }
        }
        .into()]
    );
}

// ---- StopRun, EndRun

#[test]
fn a_stop_is_recorded_once_and_refused_when_the_run_is_over() {
    let r = run(idle());
    assert_eq!(r.stop(&StopRun {}).unwrap(), vec![StopAsked {}.into()]);
    let stopped = run(then(idle(), vec![StopAsked {}.into()]));
    assert_eq!(stopped.stop(&StopRun {}).unwrap(), vec![]);
    let over = run(then(idle(), vec![over_ev()]));
    assert_eq!(over.stop(&StopRun {}), Err(RunIsOver {}));
}

#[test]
fn an_end_with_no_turn_running_begins_at_once() {
    let r = run(idle());
    let events = r
        .end(&EndRun {
            why: Ending::Limit,
            until: ts(900),
        })
        .unwrap();
    assert_eq!(
        events,
        vec![
            EndAsked {
                why: Ending::Limit,
                until: ts(900)
            }
            .into(),
            EndBegun { why: Ending::Limit }.into()
        ]
    );
}

#[test]
fn a_clear_waits_for_the_turn_that_runs_and_begins_when_it_has_ended() {
    let given = then(idle(), vec![turn_started(1, &[])]);
    let r = run(given.clone());
    let events = r
        .end(&EndRun {
            why: Ending::Cleared,
            until: ts(0),
        })
        .unwrap();
    assert_eq!(
        events,
        vec![EndAsked {
            why: Ending::Cleared,
            until: ts(0)
        }
        .into()]
    );
    let waiting = run(then(given, events));
    let ended = waiting.turn_ended(&fact_turn_ended(TurnHow::Completed));
    assert_eq!(
        ended,
        vec![
            turn_ended(1, TurnHow::Completed, &[]),
            EndBegun {
                why: Ending::Cleared
            }
            .into()
        ]
    );
}

#[test]
fn an_end_closes_the_asks_that_are_open() {
    let r = run(then(idle(), vec![ask_raised("c1"), ask_raised("c2")]));
    let events = r
        .end(&EndRun {
            why: Ending::Limit,
            until: ts(1),
        })
        .unwrap();
    assert_eq!(events.len(), 4);
    assert!(
        matches!(&events[1], RunEvent::AskEnded(e) if e.call == "c1" && e.how == AskHow::Closed)
    );
    assert!(matches!(&events[2], RunEvent::AskEnded(e) if e.call == "c2"));
}

#[test]
fn an_end_that_was_asked_or_after_a_stop_records_nothing_more_and_over_is_refused() {
    let asked = run(then(
        idle(),
        vec![EndAsked {
            why: Ending::Cleared,
            until: ts(0),
        }
        .into()],
    ));
    assert_eq!(
        asked
            .end(&EndRun {
                why: Ending::Upgrade,
                until: ts(0)
            })
            .unwrap(),
        vec![]
    );
    let stopped = run(then(idle(), vec![StopAsked {}.into()]));
    assert_eq!(
        stopped
            .end(&EndRun {
                why: Ending::Cleared,
                until: ts(0)
            })
            .unwrap(),
        vec![]
    );
    let over = run(then(idle(), vec![over_ev()]));
    assert_eq!(
        over.end(&EndRun {
            why: Ending::Cleared,
            until: ts(0)
        }),
        Err(RunIsOver {})
    );
}

#[test]
fn an_end_while_the_agent_is_being_started_is_asked_and_begun() {
    // Trace "a clear while the agent is being started": the page records EndBegun; the reactor says that nothing is there yet.
    let r = run(vec![begun(launch()), prepared()]);
    let events = r
        .end(&EndRun {
            why: Ending::Cleared,
            until: ts(0),
        })
        .unwrap();
    assert_eq!(events.len(), 2);
    // The agent that is then reported hands nothing over.
    let after = run(then(vec![begun(launch()), prepared()], events));
    let events = after.agent_started(&RecordAgentStarted {
        conversation: "c".into(),
        pid: 1,
        process_started: "t".into(),
        empty: false,
        container: String::new(),
    });
    assert_eq!(events.len(), 1);
}

// ---- AskPermission, SendMessage

#[test]
fn an_ask_is_raised_once_and_refused_when_over() {
    let r = run(idle());
    let cmd = AskPermission {
        call: "c1".into(),
        tool: "bash".into(),
        input: "ls".into(),
        options: vec!["yes".into()],
        when: ts(1),
        until: ts(9),
    };
    assert_eq!(r.ask(&cmd).unwrap().len(), 1);
    let asked = run(then(idle(), r.ask(&cmd).unwrap()));
    assert_eq!(asked.ask(&cmd).unwrap(), vec![]);
    let over = run(then(idle(), vec![over_ev()]));
    assert_eq!(over.ask(&cmd), Err(RunIsOver {}));
}

#[test]
fn a_message_of_the_agent_is_recorded_and_refused_when_over() {
    let cmd = SendMessage {
        to: "amber-quiet-heron".into(),
        id: "s1".into(),
        text: "done".into(),
        urgency: Urgency::Wake,
    };
    let r = run(idle());
    let events = r.send(&cmd).unwrap();
    assert_eq!(
        events,
        vec![MessageSent {
            run: RUN.to_owned(),
            to: cmd.to.clone(),
            id: "s1".into(),
            text: "done".into(),
            urgency: Urgency::Wake
        }
        .into()]
    );
    // A repeat of the same id is spotted by angzarr, by the command's id: the run keeps no list of what it sent.
    assert_eq!(
        run(then(idle(), vec![over_ev()])).send(&cmd),
        Err(RunIsOver {}.into())
    );
}

#[test]
fn a_message_of_the_agent_over_the_limit_is_refused_at_once_with_its_size_and_the_limit() {
    let limit = worker_rules::MESSAGE_LIMIT;
    let cmd = |n: usize| SendMessage {
        to: "amber-quiet-heron".into(),
        id: "s1".into(),
        text: "x".repeat(n),
        urgency: Urgency::Wake,
    };
    let r = run(idle());
    assert_eq!(r.send(&cmd(limit)).unwrap().len(), 1);
    assert_eq!(
        r.send(&cmd(limit + 1)),
        Err(MessageTooLarge {
            size: limit as u64 + 1,
            limit: limit as u64
        }
        .into())
    );
}

// ---- RecordPrepared

#[test]
fn prepared_records_only_what_was_added_and_takes_nothing_off_what_waits() {
    let begun_with = then(vec![begun(launch())], posts(&["a", "b", "c"]));
    let r = run(begun_with.clone());
    let events = r.prepared(&prepared_fact(vec![Server {
        name: "s".into(),
        id: "x".into(),
    }]));
    assert_eq!(
        events,
        vec![RunPrepared {
            run: RUN.to_owned(),
            servers: vec![Server {
                name: "s".into(),
                id: "x".into()
            }],
            launch: launch(),
            from_conversation: false,
            from_start: vec![],
            by_hooks: vec![],
            gone: vec![],
        }
        .into()]
    );
    let after = run(then(begun_with, events));
    assert_eq!(after.waiting(), vec!["a", "b", "c"]);
    assert!(after.unanswered().is_empty());
}

#[test]
fn an_end_that_names_the_servers_that_differ_carries_them_in_the_run_ended() {
    let fact = RecordRunEnded {
        differs: vec!["db".into()],
        ..run_ended_fact(Ending::ServerDiffers)
    };
    let events = run(vec![begun(launch())]).run_over(&fact);
    assert!(
        matches!(&events[..], [RunEvent::RunEnded(e)] if e.how == Ending::ServerDiffers && e.differs == ["db"]),
        "{events:?}"
    );
}

#[test]
fn prepared_twice_before_the_start_or_after_the_end_records_nothing() {
    let none = prepared_fact(vec![]);
    assert_eq!(run(vec![]).prepared(&none), vec![]);
    assert_eq!(
        run(vec![begun(launch()), prepared()]).prepared(&none),
        vec![]
    );
    assert_eq!(
        run(vec![begun(launch()), over_ev()]).prepared(&none),
        vec![]
    );
}

// ---- RecordAgentStarted

fn agent_fact() -> RecordAgentStarted {
    RecordAgentStarted {
        conversation: "c1".into(),
        pid: 7,
        process_started: "t".into(),
        empty: false,
        container: String::new(),
    }
}

#[test]
fn the_agent_started_is_recorded_and_the_first_waiting_goes() {
    let r = run(then(
        vec![begun(launch()), prepared()],
        posts(&["m1", "m2"]),
    ));
    let events = r.agent_started(&agent_fact());
    assert_eq!(
        events,
        vec![started(), handed(item("m1", Urgency::Wake), Urgency::Wake)]
    );
}

/// An agent in a container is recorded by the container's name, in place of the process number and the start time.
#[test]
fn an_agent_in_a_container_is_recorded_by_the_containers_name_in_place_of_its_process() {
    let r = run(vec![begun(launch()), prepared()]);
    let events = r.agent_started(&RecordAgentStarted {
        conversation: "c1".into(),
        pid: 0,
        process_started: String::new(),
        container: "ctxloom-next-o1-agent".into(),
        empty: false,
    });
    let Some(RunEvent::AgentStarted(started)) = events.first() else {
        panic!("{events:?}")
    };
    assert_eq!(started.container, "ctxloom-next-o1-agent");
    assert_eq!((started.pid, started.process_started.as_str()), (0, ""));
}

#[test]
fn the_agent_started_twice_or_before_the_preparing_or_after_the_end_records_nothing() {
    assert_eq!(
        run(vec![begun(launch())]).agent_started(&agent_fact()),
        vec![]
    );
    assert_eq!(run(idle()).agent_started(&agent_fact()), vec![]);
    assert_eq!(
        run(then(vec![begun(launch()), prepared()], vec![over_ev()])).agent_started(&agent_fact()),
        vec![]
    );
}

#[test]
fn the_agent_that_starts_after_a_stop_is_recorded_and_given_nothing() {
    let r = run(then(
        vec![begun(launch()), prepared()],
        then(posts(&["m1"]), vec![StopAsked {}.into()]),
    ));
    assert_eq!(r.agent_started(&agent_fact()), vec![started()]);
}

// ---- RecordMessageGiven, RecordMessageNotTaken

fn on_its_way(ids: &[&str]) -> Vec<RunEvent> {
    let mut given = then(vec![begun(launch()), prepared()], posts(ids));
    let r = run(given.clone());
    given.extend(r.agent_started(&agent_fact()));
    given
}

#[test]
fn a_message_given_closes_the_hand_over_and_the_next_one_goes() {
    let given = on_its_way(&["a", "b"]);
    let events = run(given.clone()).message_given(&RecordMessageGiven {
        id: "a".into(),
        held: false,
        answered: false,
    });
    assert_eq!(
        events,
        vec![
            given_ev().into(),
            handed(item("b", Urgency::Wake), Urgency::Wake)
        ]
    );
    let after = run(then(given, events));
    assert_eq!(after.where_is("a"), Some(Where::Given));
    assert_eq!(after.where_is("b"), Some(Where::OnItsWay));
}

#[test]
fn a_given_that_is_not_the_one_on_its_way_records_nothing() {
    let r = run(on_its_way(&["a"]));
    assert_eq!(
        r.message_given(&RecordMessageGiven {
            id: "zzz".into(),
            held: false,
            answered: false
        }),
        vec![]
    );
    assert_eq!(
        run(idle()).message_given(&RecordMessageGiven {
            id: "a".into(),
            held: false,
            answered: false
        }),
        vec![]
    );
}

#[test]
fn a_message_not_taken_goes_back_and_another_that_can_go_is_given() {
    let given = on_its_way(&["a", "b"]);
    let events = run(given.clone()).message_not_taken(&RecordMessageNotTaken {
        id: "a".into(),
        why: NotTaken::Refused,
    });
    assert_eq!(
        events,
        vec![
            MessageNotTaken {
                id: "a".into(),
                why: NotTaken::Refused
            }
            .into(),
            handed(item("b", Urgency::Wake), Urgency::Wake)
        ]
    );
    // It is offered again when the agent next ends a turn, not before.
    let after = then(given, events);
    assert!(run(after.clone()).waiting().contains(&"a".to_owned()));
    let mut in_a_turn = after;
    in_a_turn.push(given_ev().into());
    in_a_turn.push(turn_started(1, &["b"]));
    let ended = run(in_a_turn).turn_ended(&ended_naming(TurnHow::Completed, &["b"]));
    assert_eq!(
        ended,
        vec![
            turn_ended(1, TurnHow::Completed, &["b"]),
            handed(item("a", Urgency::Wake), Urgency::Wake)
        ]
    );
}

#[test]
fn a_not_taken_with_nothing_else_to_give_is_alone() {
    let events = run(on_its_way(&["a"])).message_not_taken(&RecordMessageNotTaken {
        id: "a".into(),
        why: NotTaken::CannotBeTold,
    });
    assert_eq!(
        events,
        vec![MessageNotTaken {
            id: "a".into(),
            why: NotTaken::CannotBeTold
        }
        .into()]
    );
    assert_eq!(
        run(idle()).message_not_taken(&RecordMessageNotTaken {
            id: "a".into(),
            why: NotTaken::Refused
        }),
        vec![]
    );
}

// ---- RecordTurnStarted

#[test]
fn a_turn_starts_with_its_number_and_the_first_words_of_an_untitled_new_conversation() {
    let fresh = Launch {
        conversation: String::new(),
        ..launch()
    };
    let r = run(vec![begun(fresh), prepared(), started()]);
    let events = r.turn_started(&RecordTurnStarted {
        took: vec![],
        typed: "fix the build".into(),
        prompt: String::new(),
        joins: false,
    });
    assert_eq!(
        events,
        vec![TurnStarted {
            run: RUN.to_owned(),
            turn: 1,
            took: vec![],
            typed: "fix the build".into(),
            beginning: "fix the build".into(),
            prompt: String::new(),
        }
        .into()]
    );
}

#[test]
fn first_words_are_not_first_for_a_title_a_resumed_conversation_or_a_second_typing() {
    let typed = RecordTurnStarted {
        took: vec![],
        typed: "words".into(),
        prompt: String::new(),
        joins: false,
    };
    let resumed = Launch {
        conversation: "c0".into(),
        ..launch()
    };
    let r = run(vec![begun(resumed), prepared(), started()]);
    assert!(
        matches!(&r.turn_started(&typed)[..], [RunEvent::TurnStarted(e)] if e.beginning.is_empty())
    );
    let titled = then(
        idle(),
        vec![TitleMade {
            run: RUN.to_owned(),
            title: "t".into(),
        }
        .into()],
    );
    assert!(
        matches!(&run(titled).turn_started(&typed)[..], [RunEvent::TurnStarted(e)] if e.beginning.is_empty())
    );
    let twice = then(
        idle(),
        vec![
            TurnStarted {
                run: RUN.to_owned(),
                turn: 1,
                typed: "x".into(),
                ..TurnStarted::default()
            }
            .into(),
            turn_ended(1, TurnHow::Completed, &[]),
        ],
    );
    assert!(
        matches!(&run(twice).turn_started(&typed)[..], [RunEvent::TurnStarted(e)] if e.turn == 2 && e.beginning.is_empty())
    );
    let machine = RecordTurnStarted {
        took: vec![],
        typed: String::new(),
        prompt: String::new(),
        joins: false,
    };
    assert!(
        matches!(&run(idle()).turn_started(&machine)[..], [RunEvent::TurnStarted(e)] if e.beginning.is_empty())
    );
}

#[test]
fn a_turn_that_starts_after_the_end_records_nothing() {
    let r = run(then(idle(), vec![over_ev()]));
    assert_eq!(r.turn_started(&RecordTurnStarted::default()), vec![]);
}

// ---- RecordTurnEnded

fn working(ids: &[&str]) -> Vec<RunEvent> {
    // Agent up, each id handed over and given, the turn took them.
    let mut given = idle();
    for id in ids {
        given.push(handed(item(id, Urgency::Wake), Urgency::Wake));
        given.push(given_ev().into());
    }
    given.push(turn_started(1, ids));
    given
}

#[test]
fn a_childs_completed_turn_settles_the_ids_it_names_and_hands_over_the_next() {
    let mut given = working(&["a", "b"]);
    given.push(posted(item("c", Urgency::Wake)));
    let events = run(given).turn_ended(&ended_naming(TurnHow::Completed, &["a", "b"]));
    assert_eq!(
        events,
        vec![
            turn_ended(1, TurnHow::Completed, &["a", "b"]),
            handed(item("c", Urgency::Wake), Urgency::Wake)
        ]
    );
}

#[test]
fn an_interrupted_turn_settles_and_hands_over_but_a_cut_one_a_failed_one_or_a_limit_settles_none() {
    let events = run(working(&["a"])).turn_ended(&ended_naming(TurnHow::Interrupted, &["a"]));
    assert_eq!(events, vec![turn_ended(1, TurnHow::Interrupted, &["a"])]);
    for how in [TurnHow::Cut, TurnHow::Limit, TurnHow::Failed] {
        let mut given = working(&["a"]);
        given.push(posted(item("c", Urgency::Wake)));
        let r = run(given.clone());
        let events = r.turn_ended(&fact_turn_ended(how));
        // A failed turn is followed by the next message; a cut that nobody asked for is the death of the program, and a limit holds it.
        let mut expected = vec![cut_ev(1, how, &["a"], false)];
        if how == TurnHow::Failed {
            expected.push(handed(item("c", Urgency::Wake), Urgency::Wake));
        }
        assert_eq!(events, expected, "{how:?}");
        assert_eq!(run(then(given, events)).where_is("a"), Some(Where::Known));
    }
}

/// The same end, told as one that the program goes on after, with what it was given.
fn goes_on(event: RunEvent) -> RunEvent {
    match event {
        RunEvent::TurnEnded(e) => TurnEnded { goes_on: true, ..e }.into(),
        other => other,
    }
}

/// A turn that was cut: the ids it had taken, for the policy, and whether it was cut on purpose.
fn cut_ev(turn: u32, how: TurnHow, took: &[&str], on_purpose: bool) -> RunEvent {
    TurnEnded {
        took: took.iter().map(|s| (*s).to_owned()).collect(),
        on_purpose,
        ..match turn_ended(turn, how, &[]) {
            RunEvent::TurnEnded(e) => e,
            _ => unreachable!(),
        }
    }
    .into()
}

#[test]
fn a_turn_that_is_cut_after_a_stop_says_that_it_was_cut_on_purpose_and_what_it_had_taken_is_off() {
    let given = then(working(&["a"]), vec![StopAsked {}.into()]);
    let r = run(given.clone());
    let events = r.turn_ended(&fact_turn_ended(TurnHow::Cut));
    assert_eq!(events, vec![cut_ev(1, TurnHow::Cut, &["a"], true)]);
    let after = run(then(given, events));
    assert!(after.unanswered().is_empty(), "reported, so it is not left");
}

#[test]
fn a_limit_is_never_on_purpose_and_what_the_turn_had_taken_stays_owed() {
    let given = then(working(&["a"]), vec![StopAsked {}.into()]);
    let events = run(given).turn_ended(&fact_turn_ended(TurnHow::Limit));
    assert_eq!(events, vec![cut_ev(1, TurnHow::Limit, &["a"], false)]);
}

#[test]
fn a_cut_turn_names_only_what_a_turn_took_and_not_what_was_given_and_no_turn_took() {
    // "b" is handed over and given, but no turn has taken it.
    let mut given = working(&["a"]);
    given.push(handed(item("b", Urgency::Steer), Urgency::Steer));
    given.push(given_ev().into());
    let events = run(given).turn_ended(&fact_turn_ended(TurnHow::Cut));
    // The program goes on with "b", which it was given.
    assert_eq!(
        events,
        vec![goes_on(cut_ev(1, TurnHow::Cut, &["a"], false))]
    );
}

#[test]
fn a_childs_end_that_does_not_name_what_the_turn_took_gives_it_back_and_the_program_goes_on() {
    let r = run(working(&["a"]));
    let events = r.turn_ended(&RecordTurnEnded {
        text: "t".into(),
        ..fact_turn_ended(TurnHow::Completed)
    });
    assert_eq!(
        events,
        vec![TurnEnded {
            run: RUN.to_owned(),
            turn: 1,
            how: TurnHow::Completed,
            settles: vec![],
            text: "t".into(),
            goes_on: true,
            took: vec![],
            on_purpose: false,
            prompt: String::new(),
        }
        .into()]
    );
    let after = run(then(working(&["a"]), events));
    assert_eq!(after.where_is("a"), Some(Where::Given));
    assert!(
        !after.turn_is_running(),
        "only the program says that a turn runs"
    );
}

#[test]
fn the_end_of_a_turn_closes_the_asks_that_are_open() {
    let r = run(then(working(&[]), vec![ask_raised("c1")]));
    let events = r.turn_ended(&fact_turn_ended(TurnHow::Interrupted));
    assert_eq!(events.len(), 2);
    assert!(
        matches!(&events[1], RunEvent::AskEnded(e) if e.call == "c1" && e.how == AskHow::Closed)
    );
}

#[test]
fn a_turn_end_without_a_turn_or_after_the_run_records_nothing() {
    assert_eq!(
        run(idle()).turn_ended(&fact_turn_ended(TurnHow::Completed)),
        vec![]
    );
    assert_eq!(
        run(then(working(&[]), vec![over_ev()])).turn_ended(&fact_turn_ended(TurnHow::Completed)),
        vec![]
    );
}

#[test]
fn nothing_is_handed_over_after_a_turn_when_an_end_waits_and_the_end_begins() {
    let mut given = working(&["a"]);
    given.push(posted(item("c", Urgency::Wake)));
    given.push(
        EndAsked {
            why: Ending::Cleared,
            until: ts(0),
        }
        .into(),
    );
    let events = run(given).turn_ended(&ended_naming(TurnHow::Completed, &["a"]));
    assert_eq!(
        events,
        vec![
            turn_ended(1, TurnHow::Completed, &["a"]),
            EndBegun {
                why: Ending::Cleared
            }
            .into()
        ]
    );
}

// ---- RecordConversationShortened: see the guidance section below.

// ---- RecordTitle, RecordModelChosen, RecordLimitReached

#[test]
fn a_title_is_recorded_unless_it_is_the_one_on_record() {
    let r = run(idle());
    let fact = RecordTitle {
        title: "Fix".into(),
    };
    assert_eq!(
        r.title(&fact),
        vec![TitleMade {
            run: RUN.to_owned(),
            title: "Fix".into()
        }
        .into()]
    );
    assert_eq!(run(then(idle(), r.title(&fact))).title(&fact), vec![]);
    assert_eq!(
        r.title(&RecordTitle {
            title: String::new()
        }),
        vec![]
    );
}

#[test]
fn a_model_is_recorded_unless_it_is_the_one_in_use_and_an_unsaid_effort_stays() {
    let r = run(idle());
    assert_eq!(
        r.model_chosen(&RecordModelChosen {
            model: "m".into(),
            effort: "e".into()
        }),
        vec![]
    );
    assert_eq!(
        r.model_chosen(&RecordModelChosen {
            model: "m".into(),
            effort: String::new()
        }),
        vec![]
    );
    let events = r.model_chosen(&RecordModelChosen {
        model: "n".into(),
        effort: String::new(),
    });
    assert_eq!(
        events,
        vec![ModelChosen {
            run: RUN.to_owned(),
            model: "n".into(),
            effort: String::new()
        }
        .into()]
    );
    let after = run(then(idle(), events));
    assert_eq!(
        after.model_chosen(&RecordModelChosen {
            model: "n".into(),
            effort: "e".into()
        }),
        vec![]
    );
    assert_eq!(
        after
            .model_chosen(&RecordModelChosen {
                model: "n".into(),
                effort: "high".into()
            })
            .len(),
        1
    );
}

#[test]
fn a_limit_is_recorded_while_the_run_lives() {
    assert_eq!(
        run(idle()).limit_reached(&RecordLimitReached { until: ts(5) }),
        vec![LimitReached { until: ts(5) }.into()]
    );
    assert_eq!(
        run(then(idle(), vec![over_ev()])).limit_reached(&RecordLimitReached { until: ts(5) }),
        vec![]
    );
}

// ---- asks

#[test]
fn an_answer_ends_an_open_ask_once_and_the_door_reads_how_it_ended() {
    let r = run(then(idle(), vec![ask_raised("c1")]));
    let fact = RecordAskAnswered {
        call: "c1".into(),
        option: "yes".into(),
        who: Who::User,
    };
    let events = r.ask_answered(&fact, ts(10));
    assert_eq!(
        events,
        vec![AskEnded {
            call: "c1".into(),
            how: AskHow::Answered,
            option: "yes".into(),
            who: Who::User
        }
        .into()]
    );
    let after = run(then(idle(), then(vec![ask_raised("c1")], events)));
    assert_eq!(after.ask_answered(&fact, ts(10)), vec![]);
    assert_eq!(after.ask_ended("c1").map(|e| e.how), Some(AskHow::Answered));
}

#[test]
fn an_answer_that_is_late_or_for_no_ask_or_after_the_end_records_nothing() {
    let overdue = run(then(
        idle(),
        vec![
            ask_raised("c1"),
            AskEnded {
                call: "c1".into(),
                how: AskHow::Declined,
                option: String::new(),
                who: Who::Process,
            }
            .into(),
        ],
    ));
    let fact = RecordAskAnswered {
        call: "c1".into(),
        option: "yes".into(),
        who: Who::User,
    };
    assert_eq!(overdue.ask_answered(&fact, ts(10)), vec![]);
    assert_eq!(
        overdue.ask_ended("c1").map(|e| e.how),
        Some(AskHow::Declined)
    );
    assert_eq!(run(idle()).ask_answered(&fact, ts(10)), vec![]);
    let over = run(then(idle(), vec![ask_raised("c1"), over_ev()]));
    assert_eq!(over.ask_answered(&fact, ts(10)), vec![]);
}

/// The ask's time is over and the record has not yet declined it (the store was away): an answer that is recorded now is too late, since
/// the agent was told that nobody answered. The answer is recorded when it is in time, and at the very moment the time is over.
#[test]
fn an_answer_recorded_after_the_time_of_the_ask_is_too_late_though_the_ask_is_open() {
    let r = run(then(idle(), vec![ask_raised("c1")]));
    let fact = RecordAskAnswered {
        call: "c1".into(),
        option: "yes".into(),
        who: Who::User,
    };
    assert_eq!(r.ask_answered(&fact, ts(301)), vec![]);
    assert_eq!(r.ask_ended("c1"), None);
    assert_eq!(r.ask_answered(&fact, ts(300)).len(), 1);
}

#[test]
fn an_overdue_ask_is_declined_once() {
    let r = run(then(idle(), vec![ask_raised("c1")]));
    let events = r.ask_overdue(&RecordAskOverdue { call: "c1".into() });
    assert!(matches!(&events[..], [RunEvent::AskEnded(e)] if e.how == AskHow::Declined));
    let after = run(then(then(idle(), vec![ask_raised("c1")]), events));
    assert_eq!(
        after.ask_overdue(&RecordAskOverdue { call: "c1".into() }),
        vec![]
    );
}

// ---- RecordRunEnded

#[test]
fn a_run_that_ends_after_its_cut_turn_says_that_a_turn_was_cut_and_that_something_is_left() {
    // The runner records the cut turn first, and then the end: never the end alone.
    let mut given = working(&["a"]);
    given.push(ask_raised("c1"));
    given.push(handed(item("b", Urgency::Steer), Urgency::Steer));
    let cut = run(given.clone()).turn_ended(&fact_turn_ended(TurnHow::Cut));
    assert_eq!(cut[0], goes_on(cut_ev(1, TurnHow::Cut, &["a"], false)));
    assert!(matches!(&cut[1], RunEvent::AskEnded(e) if e.how == AskHow::Closed));
    let r = run(then(given, cut));
    let events = r.run_over(&run_ended_fact(Ending::Killed));
    assert_eq!(events.len(), 1);
    match &events[0] {
        RunEvent::RunEnded(e) => {
            assert!(
                e.left,
                "a was taken and cut, b is on its way: neither is answered"
            );
            assert!(e.turn_cut, "a turn was cut");
            assert!(!e.turn_completed);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_run_that_ends_after_a_stop_and_its_cut_turn_leaves_nothing_that_was_taken() {
    let stopped = then(working(&["a"]), vec![StopAsked {}.into()]);
    let cut = run(stopped.clone()).turn_ended(&fact_turn_ended(TurnHow::Cut));
    let r = run(then(stopped, cut));
    let events = r.run_over(&run_ended_fact(Ending::Stopped));
    assert!(
        matches!(&events[..], [RunEvent::RunEnded(e)] if !e.left && !e.turn_cut),
        "cut on purpose is no cut turn for the session: {events:?}"
    );
}

#[test]
fn what_is_left_is_what_the_run_was_passed_and_neither_answered_nor_cut_on_purpose() {
    let ended = |given: Vec<RunEvent>| match &run(given).run_over(&run_ended_fact(Ending::Exited))[..]
    {
        [RunEvent::RunEnded(e)] => e.left,
        other => panic!("{other:?}"),
    };
    assert!(!ended(idle()), "nothing was passed");
    // Waiting, on its way, given and not taken, taken: each is left.
    assert!(ended(then(idle(), vec![posted(item("w", Urgency::Wake))])));
    assert!(ended(then(
        idle(),
        vec![handed(item("o", Urgency::Wake), Urgency::Wake)]
    )));
    assert!(ended(then(
        idle(),
        vec![
            handed(item("g", Urgency::Wake), Urgency::Wake),
            given_ev().into()
        ]
    )));
    // Answered: not left.
    let answered = then(
        working(&["a"]),
        vec![turn_ended(1, TurnHow::Completed, &["a"])],
    );
    assert!(!ended(answered));
}

#[test]
fn a_completed_turn_and_a_cut_one_are_both_told_and_a_limit_holds_until() {
    let given = then(
        working(&[]),
        vec![
            turn_ended(1, TurnHow::Completed, &[]),
            turn_started(2, &[]),
            turn_ended(2, TurnHow::Limit, &[]),
            LimitReached { until: ts(77) }.into(),
        ],
    );
    let events = run(given).run_over(&run_ended_fact(Ending::Limit));
    assert!(
        matches!(&events[..], [RunEvent::RunEnded(e)] if e.turn_completed && e.turn_cut && e.until == ts(77))
    );
}

#[test]
fn the_end_after_a_typed_clear_names_the_run_that_goes_on() {
    let fact = RecordRunEnded {
        run: RUN.to_owned(),
        how: Ending::Cleared,
        code: 0,
        signal: 0,
        goes_on_as: "x.2.1".into(),
        reason: String::new(),
        differs: vec![],
        conversation: String::new(),
    };
    assert!(
        matches!(&run(idle()).run_over(&fact)[..], [RunEvent::RunEnded(e)] if e.goes_on_as == "x.2.1")
    );
}

#[test]
fn a_clear_into_the_conversation_that_the_run_is_in_already_records_nothing() {
    let fact = |conversation: &str| RecordRunEnded {
        goes_on_as: "x.3.1".into(),
        conversation: conversation.into(),
        ..run_ended_fact(Ending::Cleared)
    };
    // The run that went on after a clear into c2 is in c2: the same clear told again changes nothing; a clear into another does.
    let r = run(vec![typed_clear_begun()]);
    assert_eq!(r.run_over(&fact("c2")), vec![]);
    assert!(
        matches!(&r.run_over(&fact("c3"))[..], [.., RunEvent::RunEnded(e)] if e.goes_on_as == "x.3.1")
    );
    // A clear that names no conversation (an older sender) is decided as it was.
    assert!(!r.run_over(&fact("")).is_empty());
}

#[test]
fn the_end_is_recorded_once_and_a_run_that_never_began_can_end() {
    let r = run(idle());
    let events = r.run_over(&run_ended_fact(Ending::Exited));
    assert_eq!(
        run(then(idle(), events)).run_over(&run_ended_fact(Ending::Exited)),
        vec![]
    );
    assert_eq!(
        run(vec![])
            .run_over(&run_ended_fact(Ending::RunnerLost))
            .len(),
        1
    );
}

#[test]
fn after_the_end_every_fact_records_nothing_and_every_command_is_refused() {
    let over = run(then(idle(), vec![over_ev()]));
    assert!(over.is_over());
    assert_eq!(over.stop(&StopRun {}), Err(RunIsOver {}));
    assert_eq!(over.agent_started(&agent_fact()), vec![]);
    assert_eq!(over.title(&RecordTitle { title: "x".into() }), vec![]);
    assert_eq!(over.run_over(&run_ended_fact(Ending::Killed)), vec![]);
    assert_eq!(ended_ev(&over, Ending::Killed).how, Ending::Killed);
}

// ---- the generated handlers go the same way as the decisions

#[test]
fn the_generated_trait_returns_what_the_decision_records() {
    let ctx = Context::default();
    let r = run(idle());
    let emits = r
        .post_message(&post(vec![item("m", Urgency::Wake)]), &ctx)
        .unwrap();
    assert!(matches!(emits, PostMessageEmits::Each(v) if v.len() == 1));
    let over = run(then(idle(), vec![over_ev()]));
    assert!(over
        .post_message(&post(vec![item("m", Urgency::Wake)]), &ctx)
        .is_err());
}

// ---- the review of 29 December: each finding by its number

#[test]
fn finding_10_what_is_handed_over_says_who_wrote_it() {
    let r = run(idle());
    let events = r.post(&post(vec![item("m1", Urgency::Wake)])).unwrap();
    assert!(matches!(&events[0], RunEvent::MessageHandedOver(h) if h.item.from == "alice"));
}

#[test]
fn finding_15_a_message_that_the_agent_refused_is_offered_when_it_next_ends_a_turn() {
    let given = then(
        on_its_way(&["a"]),
        vec![
            MessageNotTaken {
                id: "a".into(),
                why: NotTaken::Refused,
            }
            .into(),
            turn_started(1, &[]),
        ],
    );
    let events = run(given).turn_ended(&fact_turn_ended(TurnHow::Completed));
    assert_eq!(
        events,
        vec![
            turn_ended(1, TurnHow::Completed, &[]),
            handed(item("a", Urgency::Wake), Urgency::Wake)
        ]
    );
}

#[test]
fn finding_15_a_message_that_could_not_be_told_and_was_taken_by_the_turn_is_settled_by_it() {
    let given = then(
        on_its_way(&["a"]),
        vec![
            MessageNotTaken {
                id: "a".into(),
                why: NotTaken::CannotBeTold,
            }
            .into(),
            turn_started(1, &["a"]),
        ],
    );
    let r = run(given.clone());
    assert!(r.waiting().is_empty());
    assert_eq!(r.unanswered(), ["a"]);
    let events = r.turn_ended(&ended_naming(TurnHow::Completed, &["a"]));
    assert_eq!(events, vec![turn_ended(1, TurnHow::Completed, &["a"])]);
}

#[test]
fn finding_17_an_end_that_was_asked_for_is_what_a_lost_runner_reports() {
    let asked = then(
        idle(),
        vec![EndAsked {
            why: Ending::Limit,
            until: ts(5000),
        }
        .into()],
    );
    let events = run(asked).run_over(&run_ended_fact(Ending::RunnerLost));
    assert!(
        matches!(&events[..], [RunEvent::RunEnded(e)] if e.how == Ending::Limit && e.until == ts(5000))
    );
}

#[test]
fn finding_18_the_second_end_for_a_new_version_ends_the_wait_for_the_turn() {
    let given = then(idle(), vec![turn_started(1, &[])]);
    let first = run(given.clone())
        .end(&EndRun {
            why: Ending::Upgrade,
            until: ts(0),
        })
        .unwrap();
    assert_eq!(first.len(), 1, "the turn is waited for");
    let waiting = then(given, first);
    let second = run(waiting.clone())
        .end(&EndRun {
            why: Ending::Upgrade,
            until: ts(0),
        })
        .unwrap();
    assert_eq!(
        second,
        vec![EndBegun {
            why: Ending::Upgrade
        }
        .into()]
    );
    assert_eq!(
        run(then(waiting, second.clone()))
            .end(&EndRun {
                why: Ending::Upgrade,
                until: ts(0)
            })
            .unwrap(),
        vec![],
        "and once only"
    );
}

#[test]
fn a_completed_turn_takes_off_the_cut_one_and_the_end_names_its_run() {
    let given = then(
        idle(),
        vec![
            turn_started(1, &[]),
            turn_ended(1, TurnHow::Limit, &[]),
            turn_started(2, &[]),
            turn_ended(2, TurnHow::Completed, &[]),
        ],
    );
    let events = run(given).run_over(&run_ended_fact(Ending::Killed));
    assert!(
        matches!(&events[..], [RunEvent::RunEnded(e)] if !e.turn_cut && e.turn_completed && e.run == RUN)
    );
}

// ---- the one mailbox: the look into the conversation is at the hand-over

#[test]
fn a_message_given_that_the_conversation_held_and_had_answered_is_off_and_the_policy_has_its_id() {
    let given = on_its_way(&["a"]);
    let events = run(given.clone()).message_given(&RecordMessageGiven {
        id: "a".into(),
        held: true,
        answered: true,
    });
    assert_eq!(
        events,
        vec![MessageGiven {
            held: true,
            answered: true,
            id: "a".into(),
            run: RUN.into()
        }
        .into()]
    );
    assert!(run(then(given, events)).unanswered().is_empty());
}

#[test]
fn a_message_given_that_the_conversation_held_and_had_not_answered_counts_as_given() {
    let given = on_its_way(&["a"]);
    let events = run(given.clone()).message_given(&RecordMessageGiven {
        id: "a".into(),
        held: true,
        answered: false,
    });
    assert_eq!(
        events,
        vec![MessageGiven {
            held: true,
            answered: false,
            id: String::new(),
            run: String::new()
        }
        .into()]
    );
    assert_eq!(run(then(given, events)).unanswered(), ["a"]);
}

#[test]
fn the_first_words_of_a_message_that_the_first_turn_took_are_its_beginning() {
    let r = run(then(
        idle(),
        vec![
            handed(item("a", Urgency::Wake), Urgency::Wake),
            given_ev().into(),
        ],
    ));
    let events = r.turn_started(&RecordTurnStarted {
        took: vec!["a".into()],
        typed: String::new(),
        prompt: String::new(),
        joins: false,
    });
    assert!(
        matches!(&events[..], [RunEvent::TurnStarted(e)] if e.beginning == "words of a"),
        "{events:?}"
    );
    // Once: the next turn has none.
    let after = run(then(
        idle(),
        vec![
            handed(item("a", Urgency::Wake), Urgency::Wake),
            given_ev().into(),
            events.into_iter().next().unwrap(),
        ],
    ));
    let again = after.turn_started(&RecordTurnStarted {
        took: vec![],
        typed: "more".into(),
        prompt: String::new(),
        joins: false,
    });
    assert!(matches!(&again[..], [RunEvent::TurnStarted(e)] if e.beginning.is_empty()));
}

#[test]
fn a_one_off_request_is_taken_by_the_first_turn_and_its_words_are_the_first_words() {
    let begun_with_request = RunBegun {
        launch: Launch {
            request: "check the tests".into(),
            ..launch()
        },
        took_over: TookOver::default(),
    };
    let r = run(vec![
        begun_with_request.into(),
        prepared(),
        started(),
        handed(
            Item {
                id: "request".into(),
                text: "check the tests".into(),
                urgency: Urgency::Wake,
                guidance: false,
                place: 0,
                from: String::new(),
                accepted: ts(0),
                passed_before: false,
            },
            Urgency::Wake,
        ),
        given_ev().into(),
    ]);
    let events = r.turn_started(&RecordTurnStarted {
        took: vec!["request".into()],
        typed: String::new(),
        prompt: String::new(),
        joins: false,
    });
    assert!(
        matches!(&events[..], [RunEvent::TurnStarted(e)] if e.beginning == "check the tests"),
        "{events:?}"
    );
}

// ---- the page's "What happens at the same moment": every order, each as a play of facts on pure decisions

fn terminal_launch() -> Launch {
    Launch {
        opening: Opening {
            kind: Kind::Own,
            ..bare_launch().opening
        },
        ..launch()
    }
}

fn terminal() -> Vec<RunEvent> {
    vec![begun(terminal_launch()), prepared(), started()]
}

/// One word of the program, or of the reactor that acts on it, as the fact that is told.
#[derive(Clone, Copy, Debug)]
enum F {
    /// The program has the message: given.
    Given(&'static str),
    /// The conversation held it already, and had (not) answered it.
    Held(&'static str, bool),
    Refused(&'static str),
    Untold(&'static str),
    Started(&'static [&'static str], &'static str),
    Ended(TurnHow, &'static [&'static str], &'static str),
    Post(&'static str, Urgency),
    Exit,
    Stop,
    /// A child's `init` that names its messages by their uuids (the run compares); the prompt is none.
    StartedNamed(&'static [&'static str], &'static str),
    /// A child's `result` that names one message by its uuid.
    EndedNamed(&'static str),
    /// A child's echo of a message.
    Echo(&'static str),
    /// A child's `error_during_execution`.
    ExecutionError,
}

/// Plays facts one after the other, each decided on what the ones before recorded: what the run says to each is in the events.
fn play(mut events: Vec<RunEvent>, facts: &[F]) -> Vec<RunEvent> {
    for f in facts {
        let r = run(events.clone());
        let strs = |ids: &[&str]| ids.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let new = match *f {
            F::Given(id) => r.message_given(&RecordMessageGiven {
                id: id.into(),
                held: false,
                answered: false,
            }),
            F::Held(id, answered) => r.message_given(&RecordMessageGiven {
                id: id.into(),
                held: true,
                answered,
            }),
            F::Refused(id) => r.message_not_taken(&RecordMessageNotTaken {
                id: id.into(),
                why: NotTaken::Refused,
            }),
            F::Untold(id) => r.message_not_taken(&RecordMessageNotTaken {
                id: id.into(),
                why: NotTaken::CannotBeTold,
            }),
            F::Started(took, prompt) => r.turn_started(&RecordTurnStarted {
                took: strs(took),
                typed: String::new(),
                prompt: prompt.into(),
                joins: false,
            }),
            F::Ended(how, names, prompt) => r.turn_ended(&RecordTurnEnded {
                how,
                text: "said".into(),
                names: strs(names),
                prompt: prompt.into(),
                during_execution: false,
            }),
            F::Post(id, urgency) => r.post(&post(vec![item(id, urgency)])).unwrap_or_default(),
            F::StartedNamed(took, id) => r.turn_started(&RecordTurnStarted {
                took: took
                    .iter()
                    .chain([&id])
                    .map(|n| worker_rules::program_id("w_1", n))
                    .collect(),
                typed: String::new(),
                prompt: String::new(),
                joins: false,
            }),
            F::EndedNamed(id) => r.turn_ended(&RecordTurnEnded {
                names: vec![worker_rules::program_id("w_1", id)],
                ..fact_turn_ended(TurnHow::Completed)
            }),
            F::Echo(id) => r.turn_started(&RecordTurnStarted {
                took: strs(&[id]),
                typed: String::new(),
                prompt: String::new(),
                joins: true,
            }),
            F::ExecutionError => r.turn_ended(&RecordTurnEnded {
                during_execution: true,
                ..fact_turn_ended(TurnHow::Failed)
            }),
            F::Exit => r.run_over(&run_ended_fact(Ending::Killed)),
            F::Stop => r.stop(&StopRun {}).unwrap_or_default(),
        };
        events.extend(new);
    }
    events
}

/// The events that the last of `facts` recorded.
fn last_of(given: Vec<RunEvent>, facts: &[F]) -> Vec<RunEvent> {
    let (all, before) = (facts, &facts[..facts.len() - 1]);
    let played = play(given.clone(), before);
    let n = played.len();
    play(given, all)[n..].to_vec()
}

#[test]
fn her_prompt_at_the_moment_of_a_hand_over_leaves_the_message_owed_until_a_turn_names_it() {
    // m1 is on its way when she presses Enter: her turn names none, the report comes late, and her turn's end answers nothing.
    let mut e = terminal();
    e.push(handed(item("m1", Urgency::Wake), Urgency::Wake));
    let e = play(
        e,
        &[
            F::Started(&[], "A"),
            F::Given("m1"),
            F::Ended(TurnHow::Completed, &[], "A"),
        ],
    );
    let r = run(e.clone());
    assert_eq!(
        r.where_is("m1"),
        Some(Where::Given),
        "her turn did not answer it"
    );
    assert!(!r.turn_is_running());
    // Then the program takes it up in a turn of its own, and that turn's end answers it.
    let e = play(e, &[F::Started(&["m1"], "B")]);
    assert_eq!(run(e.clone()).where_is("m1"), Some(Where::Taken));
    let end = last_of(e.clone(), &[F::Ended(TurnHow::Completed, &[], "B")]);
    assert!(
        matches!(&end[..], [RunEvent::TurnEnded(t)] if t.settles == ["m1"]),
        "{end:?}"
    );
    let e = play(e, &[F::Ended(TurnHow::Completed, &[], "B")]);
    assert_eq!(run(e).where_is("m1"), None);
}

#[test]
fn her_prompt_and_the_hand_over_in_the_other_order_waits_for_her_turn_to_end() {
    // She is in a turn already: m1 waits in the run, and is handed over after the end.
    let e = play(
        terminal(),
        &[F::Started(&[], "A"), F::Post("m1", Urgency::Wake)],
    );
    assert_eq!(run(e.clone()).where_is("m1"), Some(Where::Waiting));
    assert!(!names_of(&e).contains(&"MessageHandedOver"));
    let end = last_of(e, &[F::Ended(TurnHow::Completed, &[], "A")]);
    assert_eq!(names_of(&end), ["TurnEnded", "MessageHandedOver"]);
}

#[test]
fn the_end_of_a_turn_before_the_report_of_the_hand_over_takes_it_from_its_way_and_the_late_report_records_nothing(
) {
    let mut e = idle();
    e.push(handed(item("m1", Urgency::Wake), Urgency::Wake));
    let e = play(
        e,
        &[
            F::Started(&["m1"], ""),
            F::Ended(TurnHow::Completed, &["m1"], ""),
        ],
    );
    assert_eq!(run(e.clone()).where_is("m1"), None, "answered, off");
    assert!(run(e.clone()).unanswered().is_empty());
    assert_eq!(
        last_of(e, &[F::Given("m1")]),
        vec![],
        "nothing is on its way"
    );
}

#[test]
fn the_report_before_the_turn_and_the_turn_before_the_report_end_in_the_same_place() {
    let mut e = idle();
    e.push(handed(item("m1", Urgency::Wake), Urgency::Wake));
    let report_first = play(e.clone(), &[F::Given("m1"), F::Started(&["m1"], "")]);
    let turn_first = play(e, &[F::Started(&["m1"], ""), F::Given("m1")]);
    assert_eq!(run(report_first).where_is("m1"), Some(Where::Taken));
    assert_eq!(run(turn_first).where_is("m1"), Some(Where::Taken));
}

#[test]
fn a_steer_that_the_turn_reads_is_answered_by_the_same_end() {
    let e = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&["m1"], ""),
            F::Post("m2", Urgency::Steer),
            F::Given("m2"),
            // The echo of the steer: it joined the turn.
            F::Started(&["m2"], ""),
        ],
    );
    assert_eq!(run(e.clone()).where_is("m2"), Some(Where::Taken));
    let end = last_of(e, &[F::Ended(TurnHow::Completed, &["m1", "m2"], "")]);
    assert!(matches!(&end[0], RunEvent::TurnEnded(t) if t.settles == ["m1", "m2"] && !t.goes_on));
}

#[test]
fn a_steer_or_an_urgent_message_that_waited_behind_the_message_on_its_way_goes_when_the_turn_that_took_it_begins(
) {
    // m1 is on its way; the steer and the urgent message wait behind it, and the turn names m1 before the report of the hand-over
    // comes: what may join a running turn goes now, in the same step, and does not wait for the turn's end.
    for urgency in [Urgency::Steer, Urgency::Urgent] {
        let e = play(
            idle(),
            &[F::Post("m1", Urgency::Wake), F::Post("m2", urgency)],
        );
        assert_eq!(run(e.clone()).where_is("m2"), Some(Where::Waiting));
        let started = last_of(e, &[F::Started(&["m1"], "")]);
        assert_eq!(
            names_of(&started),
            ["TurnStarted", "MessageHandedOver"],
            "{urgency:?}"
        );
        assert!(
            matches!(&started[1], RunEvent::MessageHandedOver(h) if h.item.id == "m2"),
            "{started:?}"
        );
    }
}

#[test]
fn a_steer_that_comes_too_late_has_a_turn_of_its_own_and_m1_is_settled_at_once() {
    let e = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&["m1"], ""),
            F::Post("m2", Urgency::Steer),
            F::Given("m2"),
            // The end names m1 only.
            F::Ended(TurnHow::Completed, &["m1"], ""),
        ],
    );
    let r = run(e.clone());
    assert_eq!(r.where_is("m1"), None, "settled, not when m2's turn ends");
    assert_eq!(r.where_is("m2"), Some(Where::Given));
    assert!(matches!(
        e.iter().rev().find(|x| matches!(x, RunEvent::TurnEnded(_))),
        Some(RunEvent::TurnEnded(t)) if t.goes_on
    ));
    let e = play(
        e,
        &[
            F::Started(&["m2"], ""),
            F::Ended(TurnHow::Completed, &["m2"], ""),
        ],
    );
    assert!(run(e).unanswered().is_empty());
}

#[test]
fn the_steer_and_the_end_in_the_other_order_are_the_same_as_the_steer_read_late() {
    // The end comes before the steer's report: the steer is on its way when the end is told, and its report finds its place.
    let mut e = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&["m1"], ""),
        ],
    );
    e.push(handed(item("m2", Urgency::Steer), Urgency::Steer));
    let a = play(
        e.clone(),
        &[F::Ended(TurnHow::Completed, &["m1"], ""), F::Given("m2")],
    );
    let b = play(
        e,
        &[F::Given("m2"), F::Ended(TurnHow::Completed, &["m1"], "")],
    );
    for played in [a, b] {
        let r = run(played);
        assert_eq!(r.where_is("m1"), None);
        assert_eq!(r.where_is("m2"), Some(Where::Given));
    }
}

#[test]
fn an_interrupt_into_a_running_turn_asks_for_the_cut_once_and_the_cut_hands_it_over() {
    let e = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&["m1"], ""),
        ],
    );
    let asked = last_of(
        then(e.clone(), vec![]),
        &[F::Post("m2", Urgency::Interrupt)],
    );
    assert_eq!(names_of(&asked), ["MessagePosted", "CutAsked"]);
    let e = play(e, &[F::Post("m2", Urgency::Interrupt)]);
    // A second interrupt in the same turn asks for no second cut.
    let second = last_of(e.clone(), &[F::Post("m3", Urgency::Interrupt)]);
    assert_eq!(names_of(&second), ["MessagePosted"]);
    let cut = last_of(e.clone(), &[F::Ended(TurnHow::Cut, &[], "")]);
    assert_eq!(names_of(&cut), ["TurnEnded", "MessageHandedOver"]);
    assert!(matches!(&cut[0], RunEvent::TurnEnded(t) if t.on_purpose && t.took == ["m1"]));
    assert!(
        matches!(&cut[1], RunEvent::MessageHandedOver(h) if h.item.id == "m2" && h.way == Urgency::Interrupt)
    );
    let after = run(play(e, &[F::Ended(TurnHow::Cut, &[], "")]));
    assert_eq!(after.where_is("m1"), None, "cut on purpose: off");
}

#[test]
fn the_turn_that_ends_by_itself_before_the_cut_hands_the_interrupt_over_and_the_cut_flag_is_gone() {
    let e = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&["m1"], ""),
            F::Post("m2", Urgency::Interrupt),
            F::Ended(TurnHow::Completed, &["m1"], ""),
        ],
    );
    assert!(names_of(&e).ends_with(&["TurnEnded", "MessageHandedOver"]));
    // The interrupt meets an idle program and does nothing; the next turn is no cut that was asked for.
    let e = play(
        e,
        &[
            F::Given("m2"),
            F::Started(&["m2"], ""),
            F::Ended(TurnHow::Cut, &[], ""),
        ],
    );
    let cut = e.iter().rev().find_map(|x| match x {
        RunEvent::TurnEnded(t) => Some(t.on_purpose),
        _ => None,
    });
    assert_eq!(cut, Some(false));
}

#[test]
fn an_interrupt_that_the_program_cannot_do_is_lowered_and_asks_for_no_cut() {
    let l = Launch {
        ways: vec![Urgency::Steer],
        ..launch()
    };
    let e = play(
        vec![begun(l), prepared(), started()],
        &[F::Started(&[], "")],
    );
    let events = last_of(e, &[F::Post("i", Urgency::Interrupt)]);
    assert_eq!(
        names_of(&events),
        ["MessageHandedOver"],
        "it joins the turn as a steer"
    );
}

#[test]
fn an_urgent_message_is_one_write_into_the_turn_and_needs_no_cut() {
    let e = play(idle(), &[F::Started(&[], "")]);
    let events = last_of(e, &[F::Post("u", Urgency::Urgent)]);
    assert_eq!(names_of(&events), ["MessageHandedOver"]);
}

#[test]
fn a_write_that_cannot_be_told_waits_and_is_looked_for_first_but_a_refused_one_is_not() {
    let e = play(
        idle(),
        &[F::Post("m1", Urgency::Wake), F::Post("m2", Urgency::Wake)],
    );
    // m1 is on its way, m2 waits.
    let untold = last_of(e.clone(), &[F::Untold("m1")]);
    // m2 goes next; m1 waits again, with "look first" the next time it is handed over.
    assert_eq!(names_of(&untold), ["MessageNotTaken", "MessageHandedOver"]);
    let e1 = play(e.clone(), &[F::Untold("m1"), F::Given("m2")]);
    let all = play(
        e1,
        &[
            F::Started(&[], ""),
            F::Ended(TurnHow::Completed, &["m2"], ""),
        ],
    );
    let look = all.iter().rev().find_map(|x| match x {
        RunEvent::MessageHandedOver(h) if h.item.id == "m1" => Some(h.look.clone()),
        _ => None,
    });
    assert_eq!(look, Some(vec!["c1".to_owned()]));
    let refused = play(
        e,
        &[
            F::Refused("m1"),
            F::Given("m2"),
            F::Started(&[], ""),
            F::Ended(TurnHow::Completed, &["m2"], ""),
        ],
    );
    let look = refused.iter().rev().find_map(|x| match x {
        RunEvent::MessageHandedOver(h) if h.item.id == "m1" => Some(h.look.clone()),
        _ => None,
    });
    assert_eq!(
        look,
        Some(vec![]),
        "refused for certain: nothing to look for"
    );
}

#[test]
fn a_message_that_could_not_be_told_and_that_a_prompt_names_is_taken_and_not_written() {
    let e = play(
        terminal(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Untold("m1"),
            F::Started(&["m1"], "A"),
        ],
    );
    let r = run(e.clone());
    assert_eq!(r.where_is("m1"), Some(Where::Taken));
    assert!(r.waiting().is_empty());
    let end = last_of(e, &[F::Ended(TurnHow::Completed, &[], "A")]);
    assert!(matches!(&end[0], RunEvent::TurnEnded(t) if t.settles == ["m1"]));
}

#[test]
fn after_a_kill_the_conversation_that_held_and_answered_it_takes_it_off_and_the_next_goes() {
    let e = play(
        idle(),
        &[F::Post("m1", Urgency::Wake), F::Post("m2", Urgency::Wake)],
    );
    let events = last_of(e, &[F::Held("m1", true)]);
    assert!(
        matches!(&events[0], RunEvent::MessageGiven(g) if g.held && g.answered && g.id == "m1")
    );
    assert_eq!(names_of(&events), ["MessageGiven", "MessageHandedOver"]);
}

#[test]
fn what_the_conversation_holds_unanswered_is_known_holds_nothing_up_and_goes_off_with_the_next_completed_turn(
) {
    let e = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Post("m2", Urgency::Wake),
            F::Held("m1", false),
        ],
    );
    let r = run(e.clone());
    assert_eq!(r.where_is("m1"), Some(Where::Known));
    assert_eq!(
        r.where_is("m2"),
        Some(Where::OnItsWay),
        "the next message works at once"
    );
    let e = play(
        e,
        &[
            F::Given("m2"),
            F::Started(&["m2"], ""),
            F::Ended(TurnHow::Completed, &["m2"], ""),
        ],
    );
    let r = run(e);
    assert_eq!(
        r.where_is("m1"),
        None,
        "taken off by the next completed turn"
    );
    assert!(r.unanswered().is_empty());
}

#[test]
fn a_turn_that_named_the_message_before_it_came_to_the_run_means_it_is_taken_and_not_written() {
    // After a typed clear: the word of the turn comes first.
    let e = play(vec![typed_clear_begun()], &[F::Started(&["m1"], "")]);
    assert_eq!(run(e.clone()).where_is("m1"), Some(Where::Taken));
    let post_after = last_of(e, &[F::Post("m1", Urgency::Wake)]);
    assert_eq!(
        post_after,
        vec![],
        "known, so nothing is recorded and nothing is written"
    );
}

#[test]
fn a_message_that_comes_first_after_a_typed_clear_is_looked_for_in_the_old_and_the_new_conversation(
) {
    let mut passed = item("m1", Urgency::Wake);
    passed.passed_before = true;
    let r = run(vec![typed_clear_begun()]);
    let events = r.post(&post(vec![passed])).unwrap();
    assert!(
        matches!(&events[..], [RunEvent::MessageHandedOver(h)] if h.look == ["c0", "c2"]),
        "{events:?}"
    );
}

#[test]
fn esc_ends_the_prompt_and_what_began_before_it_and_a_prompt_that_began_after_runs_on() {
    // B began 4 ms before the Interrupt of A arrived.
    let a_then_b = [F::Started(&[], "A"), F::Started(&[], "B")];
    let e = play(terminal(), &a_then_b);
    let end = last_of(
        then(e.clone(), vec![]),
        &[F::Ended(TurnHow::Interrupted, &[], "A")],
    );
    assert_eq!(names_of(&end), ["TurnEnded"], "B runs on: no wake goes");
    let r = run(play(e.clone(), &[F::Ended(TurnHow::Interrupted, &[], "A")]));
    assert!(r.turn_is_running());
    // B's own end then ends the turn.
    let r = run(play(
        e,
        &[
            F::Ended(TurnHow::Interrupted, &[], "A"),
            F::Ended(TurnHow::Completed, &[], "B"),
        ],
    ));
    assert!(!r.turn_is_running());
}

#[test]
fn an_interrupt_for_a_prompt_that_does_not_run_changes_nothing_in_either_order() {
    let e = play(
        terminal(),
        &[F::Started(&[], "A"), F::Ended(TurnHow::Completed, &[], "A")],
    );
    assert_eq!(
        last_of(e.clone(), &[F::Ended(TurnHow::Interrupted, &[], "A")]),
        vec![]
    );
    // A word of the end that came before the start of its prompt changes nothing either.
    let before = last_of(terminal(), &[F::Ended(TurnHow::Interrupted, &[], "Z")]);
    assert_eq!(before, vec![]);
    let e2 = play(terminal(), &[F::Started(&[], "B")]);
    assert_eq!(
        last_of(e2, &[F::Ended(TurnHow::Interrupted, &[], "A")]),
        vec![]
    );
}

#[test]
fn idle_prompt_and_the_stop_for_the_same_prompt_end_it_once_in_either_order() {
    let running = play(
        terminal(),
        &[F::Started(&[], "A"), F::Post("m1", Urgency::Wake)],
    );
    let idle_first = play(
        running.clone(),
        &[
            F::Ended(TurnHow::Completed, &[], "A"),
            F::Ended(TurnHow::Completed, &[], "A"),
        ],
    );
    assert_eq!(
        names_of(&idle_first)
            .iter()
            .filter(|n| **n == "TurnEnded")
            .count(),
        1
    );
    assert!(names_of(&idle_first).contains(&"MessageHandedOver"));
    // Without a word the wake is held; with idle_prompt after about 60 seconds it goes.
    assert_eq!(run(running).where_is("m1"), Some(Where::Waiting));
}

#[test]
fn a_failed_turn_is_followed_by_the_next_message_and_what_it_took_is_known() {
    let e = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&["m1"], ""),
            F::Post("m2", Urgency::Wake),
        ],
    );
    let end = last_of(e.clone(), &[F::Ended(TurnHow::Failed, &[], "")]);
    assert_eq!(names_of(&end), ["TurnEnded", "MessageHandedOver"]);
    let r = run(play(e, &[F::Ended(TurnHow::Failed, &[], "")]));
    assert_eq!(r.where_is("m1"), Some(Where::Known));
}

#[test]
fn a_usage_limit_holds_what_waits_until_the_next_turn_has_ended() {
    let e = play(
        terminal(),
        &[F::Started(&[], "A"), F::Post("m1", Urgency::Wake)],
    );
    let end = last_of(e.clone(), &[F::Ended(TurnHow::Limit, &[], "A")]);
    assert_eq!(names_of(&end), ["TurnEnded"], "held");
    let e = play(e, &[F::Ended(TurnHow::Limit, &[], "A")]);
    assert_eq!(run(e.clone()).where_is("m1"), Some(Where::Waiting));
    // She goes on by herself: her next turn's end frees it.
    let e = play(e, &[F::Started(&[], "B")]);
    let end = last_of(e, &[F::Ended(TurnHow::Completed, &[], "B")]);
    assert_eq!(names_of(&end), ["TurnEnded", "MessageHandedOver"]);
}

#[test]
fn a_steer_that_no_prompt_ever_named_goes_off_with_the_next_completed_turn_that_did_not_take_it() {
    let e = play(
        terminal(),
        &[
            F::Started(&[], "A"),
            F::Post("s", Urgency::Steer),
            F::Given("s"),
        ],
    );
    assert_eq!(run(e.clone()).where_is("s"), Some(Where::Given));
    // A's end answers what A took: nothing. The steer stays.
    let e = play(e, &[F::Ended(TurnHow::Completed, &[], "A")]);
    assert_eq!(run(e.clone()).where_is("s"), Some(Where::Given));
    // The next turn begins without naming it, and its end takes it off.
    let e = play(e, &[F::Started(&[], "B")]);
    let end = last_of(e, &[F::Ended(TurnHow::Completed, &[], "B")]);
    assert!(matches!(&end[0], RunEvent::TurnEnded(t) if t.settles == ["s"]));
}

#[test]
fn a_wake_given_before_a_turn_began_is_never_taken_off_by_it() {
    let e = play(
        terminal(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&[], "A"),
        ],
    );
    let end = last_of(e, &[F::Ended(TurnHow::Completed, &[], "A")]);
    assert!(matches!(&end[0], RunEvent::TurnEnded(t) if t.settles.is_empty()));
}

#[test]
fn the_exit_of_the_program_in_a_turn_records_the_cut_turn_first_in_the_same_step() {
    let e = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&["m1"], ""),
        ],
    );
    let end = last_of(e.clone(), &[F::Exit]);
    assert_eq!(names_of(&end), ["TurnEnded", "RunEnded"]);
    assert!(matches!(&end[0], RunEvent::TurnEnded(t) if t.how == TurnHow::Cut && !t.on_purpose));
    assert!(matches!(&end[1], RunEvent::RunEnded(r) if r.turn_cut && r.left));
    // And no turn: the end alone.
    let alone = last_of(idle(), &[F::Exit]);
    assert_eq!(names_of(&alone), ["RunEnded"]);
}

#[test]
fn a_stop_and_the_end_of_the_turn_in_either_order_cut_it_on_purpose_and_leave_nothing() {
    let e = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&["m1"], ""),
        ],
    );
    let stop_first = play(e.clone(), &[F::Stop, F::Exit]);
    let r = last_of(then(e.clone(), vec![]), &[F::Stop, F::Exit]);
    assert!(
        matches!(&r[..], [RunEvent::TurnEnded(t), RunEvent::RunEnded(end)] if t.on_purpose && !end.turn_cut && !end.left),
        "{r:?}"
    );
    assert!(run(stop_first).is_over());
    // The turn ended by itself before the stop's exit: the exit is the end alone, and m1 is answered.
    let done_first = play(
        e,
        &[F::Ended(TurnHow::Completed, &["m1"], ""), F::Stop, F::Exit],
    );
    let end = done_first.last().cloned();
    assert!(matches!(end, Some(RunEvent::RunEnded(r)) if !r.left && r.turn_completed));
}

#[test]
fn a_one_off_requests_turn_ends_the_request_in_the_same_step_but_a_limit_does_not() {
    let l = Launch {
        request: "check".into(),
        opening: Opening {
            kind: Kind::OneOff,
            ..bare_launch().opening
        },
        ..launch()
    };
    let start = vec![begun(l), prepared(), started()];
    let e = play(start, &[F::Given("request")]);
    // The request goes at the start; its turn names it.
    let e = play(e, &[F::Started(&["request"], "")]);
    let end = last_of(e.clone(), &[F::Ended(TurnHow::Completed, &["request"], "")]);
    assert_eq!(names_of(&end), ["TurnEnded", "EndAsked", "EndBegun"]);
    assert!(matches!(&end[1], RunEvent::EndAsked(a) if a.why == Ending::Closed));
    // A limit ends the request with it, with the time that was named.
    let limit = last_of(e.clone(), &[F::Ended(TurnHow::Limit, &[], "")]);
    assert_eq!(names_of(&limit), ["TurnEnded", "EndAsked", "EndBegun"]);
    assert!(
        matches!(&limit[1], RunEvent::EndAsked(a) if a.why == Ending::Limit && a.until == ts(0))
    );
    let mut named = e;
    named.push(LimitReached { until: ts(50) }.into());
    let limit = last_of(named, &[F::Ended(TurnHow::Limit, &[], "")]);
    assert!(
        matches!(&limit[1], RunEvent::EndAsked(a) if a.why == Ending::Limit && a.until == ts(50))
    );
}

#[test]
fn the_launch_is_kept_by_the_run_from_its_start_until_it_is_prepared_and_then_let_go() {
    // The fact does not bring the launch back: what a later event carries, an earlier fold has kept.
    let started_with = Launch {
        model: "from-the-start".to_owned(),
        ..launch()
    };
    let r = run(vec![begun(started_with.clone())]);
    assert_eq!(r.launch.as_ref(), Some(&started_with));
    let events = r.prepared(&prepared_fact(vec![]));
    assert!(matches!(&events[..], [RunEvent::RunPrepared(p)] if p.launch == started_with));
    let after = run(then(vec![begun(started_with)], events));
    assert_eq!(after.launch, None, "RunPrepared lets the launch go");
    // A run that took over is prepared already: there is no RunPrepared to come, and nothing is kept for it.
    assert_eq!(run(vec![typed_clear_begun()]).launch, None);
}

#[test]
fn an_interrupt_posted_before_the_turn_began_asks_for_the_cut_with_that_turns_start() {
    // m1 is on its way and no turn runs: the interrupt waits behind it and asks for no cut yet (section 4 of the design).
    let e = play(idle(), &[F::Post("m1", Urgency::Wake)]);
    let e = play(e, &[F::Post("m2", Urgency::Interrupt)]);
    assert_eq!(
        names_of(&e[e.len() - 1..]),
        ["MessagePosted"],
        "no turn runs: no cut yet"
    );
    // The turn of m1 begins: in the same step the cut is asked for.
    let begin = last_of(e.clone(), &[F::Started(&["m1"], "")]);
    assert_eq!(names_of(&begin), ["TurnStarted", "CutAsked"]);
    let e = play(e, &[F::Started(&["m1"], "")]);
    // Once for the turn: what joins it asks for no second cut, and the turn's end hands the interrupt over as before.
    let joins = last_of(e.clone(), &[F::Started(&[], "")]);
    assert_eq!(names_of(&joins), ["TurnStarted"]);
    let end = last_of(e, &[F::Ended(TurnHow::Cut, &[], "")]);
    assert_eq!(names_of(&end), ["TurnEnded", "MessageHandedOver"]);
    // A turn that begins with no interrupt waiting asks for none.
    let plain = last_of(
        play(idle(), &[F::Post("m1", Urgency::Wake)]),
        &[F::Started(&["m1"], "")],
    );
    assert_eq!(names_of(&plain), ["TurnStarted"]);
}

#[test]
fn a_hand_over_after_the_end_of_the_run_or_a_stop_goes_nowhere() {
    let e = play(idle(), &[F::Stop]);
    assert_eq!(last_of(e, &[F::Post("m", Urgency::Wake)]), vec![]);
}

// ---- what the run compares, so that the reactor keeps no names

/// A launch whose session is `w.1`: its worker is `w_1`, by which a child's uuid for a message is made.
fn session_launch() -> Launch {
    Launch {
        opening: Opening {
            name: "w.1".into(),
            ..launch().opening
        },
        ..launch()
    }
}

#[test]
fn a_child_names_a_message_by_the_uuid_it_was_given_and_the_run_compares() {
    let start = vec![begun(session_launch()), prepared(), started()];
    let e = play(start, &[F::Post("m1", Urgency::Wake)]);
    assert_eq!(run(e.clone()).where_is("m1"), Some(Where::OnItsWay));
    let begin = last_of(e.clone(), &[F::StartedNamed(&[], "m1")]);
    assert!(matches!(&begin[0], RunEvent::TurnStarted(t) if t.took == ["m1"]));
    let e = play(e, &[F::StartedNamed(&[], "m1")]);
    assert_eq!(run(e.clone()).where_is("m1"), Some(Where::Taken));
    let end = last_of(e, &[F::EndedNamed("m1")]);
    assert!(matches!(&end[0], RunEvent::TurnEnded(t) if t.settles == ["m1"]));
}

#[test]
fn a_turn_that_names_a_message_before_it_came_makes_the_message_known_when_it_comes() {
    // After a clear, a turn of the new conversation names the message by its uuid before the run has it (measured 3/3).
    let start = vec![begun(session_launch()), prepared(), started()];
    let e = play(start, &[F::StartedNamed(&[], "m9")]);
    let after = last_of(e.clone(), &[F::Post("m9", Urgency::Wake)]);
    assert!(
        matches!(&after[..], [RunEvent::MessagePosted(p)] if p.item.id == "m9"),
        "noted, so that the turn's end settles it under its own id: {after:?}"
    );
    // Taken already: it is not written, and not waiting; the turn's end, which names the uuid, settles m9.
    let e = play(e, &[F::Post("m9", Urgency::Wake)]);
    assert_eq!(run(e.clone()).where_is("m9"), Some(Where::Taken));
    assert_eq!(
        last_of(e.clone(), &[F::Post("m9", Urgency::Wake)]),
        vec![],
        "a repeat changes nothing"
    );
    let end = last_of(e.clone(), &[F::EndedNamed("m9")]);
    assert!(
        matches!(&end[0], RunEvent::TurnEnded(t) if t.settles == ["m9"]),
        "{end:?}"
    );
    let e = play(e, &[F::EndedNamed("m9")]);
    assert!(run(e).unanswered().is_empty());
}

#[test]
fn the_echo_of_a_message_joins_the_turn_that_runs_and_outside_a_turn_it_is_nothing() {
    let e = play(idle(), &[F::Post("m1", Urgency::Wake), F::Given("m1")]);
    // Outside a turn: the bare echo of a repeat.
    assert_eq!(last_of(e.clone(), &[F::Echo("m1")]), vec![]);
    let e = play(e, &[F::Started(&["m1"], "")]);
    let e = play(e, &[F::Post("m2", Urgency::Steer), F::Given("m2")]);
    // In a turn, of a message it has not taken: it joined.
    let joined = last_of(e.clone(), &[F::Echo("m2")]);
    assert!(matches!(&joined[..], [RunEvent::TurnStarted(t)] if t.took == ["m2"]));
    let e = play(e, &[F::Echo("m2")]);
    assert_eq!(run(e.clone()).where_is("m2"), Some(Where::Taken));
    // Of one it has taken: a repeat, nothing.
    assert_eq!(last_of(e, &[F::Echo("m2")]), vec![]);
}

#[test]
fn an_execution_error_ends_as_cut_only_where_a_cut_or_a_stop_was_asked() {
    let running = play(
        idle(),
        &[
            F::Post("m1", Urgency::Wake),
            F::Given("m1"),
            F::Started(&["m1"], ""),
        ],
    );
    let plain = last_of(running.clone(), &[F::ExecutionError]);
    assert!(
        matches!(&plain[0], RunEvent::TurnEnded(t) if t.how == TurnHow::Failed && !t.on_purpose)
    );
    let cut = play(running.clone(), &[F::Post("m2", Urgency::Interrupt)]);
    let asked = last_of(cut, &[F::ExecutionError]);
    assert!(matches!(&asked[0], RunEvent::TurnEnded(t) if t.how == TurnHow::Cut && t.on_purpose));
    let stopped = play(running, &[F::Stop]);
    let after_stop = last_of(stopped, &[F::ExecutionError]);
    assert!(
        matches!(&after_stop[0], RunEvent::TurnEnded(t) if t.how == TurnHow::Cut && t.on_purpose)
    );
}

#[test]
fn an_exit_after_a_stop_or_an_end_is_that_end_and_not_the_exit() {
    let stopped = play(idle(), &[F::Stop]);
    for how in [Ending::Exited, Ending::Killed, Ending::CouldNotStart] {
        let ended = run(stopped.clone()).run_over(&run_ended_fact(how));
        assert!(
            matches!(&ended[..], [.., RunEvent::RunEnded(e)] if e.how == Ending::Stopped),
            "{how:?}: {ended:?}"
        );
    }
    let mut upgrading = idle();
    upgrading.push(
        EndAsked {
            why: Ending::Upgrade,
            until: ts(0),
        }
        .into(),
    );
    let ended = run(upgrading).run_over(&run_ended_fact(Ending::Exited));
    assert!(matches!(&ended[..], [.., RunEvent::RunEnded(e)] if e.how == Ending::Upgrade));
    // Nothing asked: an exit is an exit, and a clear is a clear.
    let plain = run(idle()).run_over(&run_ended_fact(Ending::Exited));
    assert!(matches!(&plain[..], [.., RunEvent::RunEnded(e)] if e.how == Ending::Exited));
    let cleared = run(stopped).run_over(&run_ended_fact(Ending::Cleared));
    assert!(matches!(&cleared[..], [.., RunEvent::RunEnded(e)] if e.how == Ending::Cleared));
}

#[test]
fn an_agent_that_started_empty_says_so_for_the_policy() {
    let mut fact = agent_fact();
    fact.empty = true;
    let events = run(vec![begun(launch()), prepared()]).agent_started(&fact);
    assert!(matches!(&events[0], RunEvent::AgentStarted(a) if a.empty));
    let events = run(vec![begun(launch()), prepared()]).agent_started(&agent_fact());
    assert!(matches!(&events[0], RunEvent::AgentStarted(a) if !a.empty));
}

#[test]
fn what_the_program_said_of_why_it_went_is_in_the_end_of_the_run() {
    let fact = RecordRunEnded {
        reason: "no such program".into(),
        ..run_ended_fact(Ending::CouldNotStart)
    };
    let ended = run(idle()).run_over(&fact);
    assert!(matches!(&ended[..], [.., RunEvent::RunEnded(e)] if e.reason == "no such program"));
}

// ---- guidance that changes during a run (RUN-FEED-016 to -019, RUN-LIFE-001): each case as it goes in time

mod guidance {
    use super::*;
    use loadout::guidance as words;

    fn piece(name: &str, id: &str, text: &str) -> Piece {
        Piece {
            name: name.into(),
            id: id.into(),
            text: text.into(),
            files: vec![],
        }
    }

    /// A run whose agent is up and idle, started with these blocks (name, content id).
    fn started_with(blocks: &[(&str, &str)]) -> Vec<RunEvent> {
        let l = Launch {
            guidance: blocks
                .iter()
                .map(|(n, i)| piece(n, i, "in the start"))
                .collect(),
            ..launch()
        };
        vec![begun(l), prepared(), started()]
    }

    /// What a hook asks at a prompt, with the role as it is now: blocks (name, id, text) and what the reading says is out.
    fn ask(call: &str, now: &[(&str, &str, &str)], out: &[&str]) -> RecordGuidanceAsked {
        RecordGuidanceAsked {
            call: call.into(),
            mid_turn: false,
            blocks: now.iter().map(|(n, i, t)| piece(n, i, t)).collect(),
            out: out.iter().map(|s| (*s).to_owned()).collect(),
            room: 10_000,
        }
    }

    fn mid_turn(mut a: RecordGuidanceAsked) -> RecordGuidanceAsked {
        a.mid_turn = true;
        a
    }

    /// The guidance that a hook's ask was answered with: its text, or none.
    fn answer(events: &[RunEvent]) -> Option<String> {
        match events {
            [] => None,
            [RunEvent::MessageHandedOver(h)] if h.item.guidance => Some(h.item.text.clone()),
            other => panic!("not one guidance: {other:?}"),
        }
    }

    fn changed(name: &str, text: &str) -> String {
        format!(
            "{}\n{}",
            words::changed_words(name),
            loadout::block(name, text)
        )
    }

    /// The events of the ask, recorded on the run: the run that follows.
    fn after(
        mut events: Vec<RunEvent>,
        a: &RecordGuidanceAsked,
    ) -> (Vec<RunEvent>, Option<String>) {
        let got = run(events.clone()).guidance_asked(a);
        let said = answer(&got);
        events.extend(got);
        (events, said)
    }

    #[test]
    fn what_has_not_changed_is_told_nothing() {
        let given = started_with(&[("naming", "n1"), ("errors", "e1")]);
        let now = [("naming", "n1", "N"), ("errors", "e1", "E")];
        assert_eq!(run(given).guidance_asked(&ask("c1", &now, &[])), vec![]);
    }

    #[test]
    fn a_changed_block_is_told_once_with_the_words_that_the_earlier_text_no_longer_holds() {
        let given = started_with(&[("naming", "n1"), ("errors", "e1")]);
        let now = [("naming", "n2", "N two"), ("errors", "e1", "E")];
        let (events, said) = after(given, &ask("c1", &now, &[]));
        assert_eq!(said, Some(changed("naming", "N two")));
        // The next prompt: nothing more, it was told once.
        assert_eq!(run(events).guidance_asked(&ask("c2", &now, &[])), vec![]);
    }

    #[test]
    fn a_change_that_is_taken_back_before_the_agent_was_told_is_no_change() {
        let given = started_with(&[("naming", "n1")]);
        // Two edits between two prompts, the second back to the first text: the reading at the prompt shows the first.
        let now = [("naming", "n1", "N")];
        assert_eq!(run(given).guidance_asked(&ask("c1", &now, &[])), vec![]);
    }

    #[test]
    fn a_change_that_is_taken_back_after_the_agent_was_told_of_it_is_due_again() {
        let given = started_with(&[("naming", "n1")]);
        let (events, _) = after(given, &ask("c1", &[("naming", "n2", "two")], &[]));
        let (_, said) = after(events, &ask("c2", &[("naming", "n1", "one")], &[]));
        assert_eq!(said, Some(changed("naming", "one")));
    }

    #[test]
    fn a_block_that_is_new_to_the_role_is_told_as_new_and_one_that_is_out_as_no_longer_holding() {
        let given = started_with(&[("errors", "e1")]);
        let now = [("tests", "t1", "T")];
        let (events, said) = after(given, &ask("c1", &now, &["errors"]));
        assert_eq!(
            said,
            Some(format!(
                "{}\n\n{}\n{}",
                words::removed_words("errors"),
                words::new_words(),
                loadout::block("tests", "T")
            ))
        );
        // Told, so neither is told again; and a block that returns is new again.
        assert_eq!(
            run(events.clone()).guidance_asked(&ask("c2", &now, &["errors"])),
            vec![]
        );
        let (_, back) = after(
            events,
            &ask("c3", &[("errors", "e1", "E"), ("tests", "t1", "T")], &[]),
        );
        assert_eq!(
            back,
            Some(format!(
                "{}\n{}",
                words::new_words(),
                loadout::block("errors", "E")
            ))
        );
    }

    #[test]
    fn what_cannot_be_read_now_is_not_removed() {
        // The reading names nothing as out, and shows no block of "errors": a bundle that cannot be read, or a companion.
        let given = started_with(&[("errors", "e1"), ("acme#tasks", "a1")]);
        let now = [("naming", "n1", "N")];
        let (_, said) = after(given, &ask("c1", &now, &[]));
        assert_eq!(
            said,
            Some(format!(
                "{}\n{}",
                words::new_words(),
                loadout::block("naming", "N")
            )),
            "only the new block is told"
        );
    }

    #[test]
    fn a_hook_that_comes_again_with_the_same_call_records_nothing() {
        let given = started_with(&[("naming", "n1")]);
        let a = ask("c1", &[("naming", "n2", "two")], &[]);
        let (events, said) = after(given, &a);
        assert!(said.is_some());
        assert_eq!(
            run(events).guidance_asked(&a),
            vec![],
            "a repeat counts once"
        );
    }

    #[test]
    fn two_hooks_at_once_are_decided_one_after_the_other_and_the_second_finds_nothing_due() {
        let given = started_with(&[("naming", "n1")]);
        let now = [("naming", "n2", "two")];
        let (events, first) = after(given, &ask("c1", &now, &[]));
        let (_, second) = after(events, &ask("c2", &now, &[]));
        assert!(first.is_some());
        assert_eq!(second, None);
    }

    #[test]
    fn the_run_that_was_killed_between_the_record_and_the_answer_has_the_text_on_record_under_the_call(
    ) {
        let given = started_with(&[("naming", "n1")]);
        let a = ask("c1", &[("naming", "n2", "two")], &[]);
        let (events, said) = after(given, &a);
        // The next runner reads the run's own record: the event of the call holds the words that the hook is to answer with.
        let recorded = events.iter().find_map(|e| match e {
            RunEvent::MessageHandedOver(h) if h.call == "c1" => Some(h.item.text.clone()),
            _ => None,
        });
        assert_eq!(recorded, said);
    }

    #[test]
    fn guidance_is_no_message_it_is_not_on_its_way_holds_nothing_up_and_answers_nothing() {
        let given = then(
            started_with(&[("naming", "n1")]),
            vec![turn_started(1, &[])],
        );
        let (events, said) = after(given, &ask("c1", &[("naming", "n2", "two")], &[]));
        assert!(said.is_some(), "a turn that runs does not hold it");
        let r = run(events.clone());
        assert!(r.unanswered().is_empty() && r.waiting().is_empty());
        // A message that is posted right after it goes at once: nothing is on its way.
        let at_end = then(events, vec![turn_ended(1, TurnHow::Completed, &[])]);
        let posted = run(at_end)
            .post(&post(vec![item("m1", Urgency::Wake)]))
            .unwrap();
        assert!(matches!(&posted[..], [RunEvent::MessageHandedOver(h)] if h.item.id == "m1"));
    }

    // ---- a compaction (RUN-FEED-017)

    fn compacted() -> RunEvent {
        ConversationShortened {}.into()
    }

    #[test]
    fn a_compaction_that_took_nothing_records_nothing_and_one_that_took_what_hooks_gave_is_recorded(
    ) {
        let given = started_with(&[("naming", "n1")]);
        let fact = RecordConversationShortened {};
        assert_eq!(run(given.clone()).conversation_shortened(&fact), vec![]);
        let (events, _) = after(given, &ask("c1", &[("naming", "n2", "two")], &[]));
        assert_eq!(
            run(events).conversation_shortened(&fact),
            vec![ConversationShortened {}.into()]
        );
    }

    #[test]
    fn what_a_compaction_took_is_given_again_after_the_next_tool_call_and_only_that() {
        let given = started_with(&[("naming", "n1"), ("errors", "e1")]);
        let (events, _) = after(
            given,
            &ask("c1", &[("naming", "n2", "two"), ("errors", "e1", "E")], &[]),
        );
        let mut in_a_turn = then(events, vec![turn_started(1, &[]), compacted()]);
        // "errors" changed since the turn began; the compaction took "naming".
        let now = [("naming", "n2", "two"), ("errors", "e2", "E two")];
        // At the first tool call after it: the new text of "naming" once, and nothing of "errors".
        let (events, said) = after(in_a_turn.clone(), &mid_turn(ask("c2", &now, &[])));
        assert_eq!(said, Some(changed("naming", "two")));
        // The second tool call: nothing.
        let (events, again) = after(events, &mid_turn(ask("c3", &now, &[])));
        assert_eq!(again, None);
        // The turn has ended, and the next prompt gives "errors" and not "naming".
        in_a_turn = then(events, vec![turn_ended(1, TurnHow::Completed, &[])]);
        let (_, at_prompt) = after(in_a_turn, &ask("c4", &now, &[]));
        assert_eq!(at_prompt, Some(changed("errors", "E two")));
    }

    #[test]
    fn nothing_is_given_in_the_middle_of_a_turn_that_no_compaction_took() {
        let given = then(
            started_with(&[("naming", "n1")]),
            vec![turn_started(1, &[])],
        );
        let a = mid_turn(ask("c1", &[("naming", "n2", "two")], &[]));
        assert_eq!(run(given).guidance_asked(&a), vec![]);
    }

    #[test]
    fn a_removal_that_was_told_and_then_taken_by_a_compaction_is_due_again() {
        let given = started_with(&[("errors", "e1")]);
        let (events, _) = after(given, &ask("c1", &[], &["errors"]));
        let events = then(events, vec![compacted()]);
        let (_, said) = after(events, &mid_turn(ask("c2", &[], &["errors"])));
        assert_eq!(said, Some(words::removed_words("errors")));
    }

    #[test]
    fn a_compaction_gives_a_block_that_came_by_a_hook_again_as_new() {
        let given = started_with(&[]);
        let now = [("tests", "t1", "T")];
        let (events, _) = after(given, &ask("c1", &now, &[]));
        let events = then(events, vec![compacted()]);
        let (_, said) = after(events, &ask("c2", &now, &[]));
        assert_eq!(
            said,
            Some(format!(
                "{}\n{}",
                words::new_words(),
                loadout::block("tests", "T")
            ))
        );
    }

    // ---- a text too long for one answer (RUN-FEED-018)

    #[test]
    fn a_text_in_three_parts_is_given_a_part_with_each_prompt_and_complete_with_the_last() {
        let long = "w".repeat(25_000);
        let given = started_with(&[("naming", "n1")]);
        let now = [("naming", "n2", long.as_str())];
        let (events, one) = after(given, &ask("c1", &now, &[]));
        let (events, two) = after(events, &ask("c2", &now, &[]));
        let (events, three) = after(events, &ask("c3", &now, &[]));
        assert!(one.unwrap().starts_with(&words::part_words("naming", 1, 3)));
        assert!(two.unwrap().starts_with(&words::part_words("naming", 2, 3)));
        assert!(three
            .unwrap()
            .starts_with(&words::last_part_words("naming", 3)));
        // Only now does the agent hold the new text: the earlier one held until the last part.
        assert_eq!(run(events).guidance_asked(&ask("c4", &now, &[])), vec![]);
    }

    #[test]
    fn the_earlier_text_holds_until_the_last_part_so_a_run_killed_between_parts_gives_them_anew() {
        let long = "w".repeat(25_000);
        let given = started_with(&[("naming", "n1")]);
        let now = [("naming", "n2", long.as_str())];
        let (_, one) = after(given.clone(), &ask("c1", &now, &[]));
        assert!(one.is_some());
        // The next run's fold has no part of it (its record is the run's own, but a compaction or a run before the last part forgets them).
        let (_, again) = after(given, &ask("c9", &now, &[]));
        assert!(again
            .unwrap()
            .starts_with(&words::part_words("naming", 1, 3)));
    }

    #[test]
    fn a_text_that_changes_between_two_parts_is_told_as_a_change_and_the_parts_begin_anew() {
        let long = "w".repeat(25_000);
        let given = started_with(&[("naming", "n1")]);
        let (events, _) = after(given, &ask("c1", &[("naming", "n2", long.as_str())], &[]));
        // It has another text that fits one answer: every earlier text no longer holds, and the last text is given.
        let (events, said) = after(events, &ask("c2", &[("naming", "n3", "short")], &[]));
        assert_eq!(said, Some(changed("naming", "short")));
        assert_eq!(
            run(events).guidance_asked(&ask("c3", &[("naming", "n3", "short")], &[])),
            vec![]
        );
    }

    #[test]
    fn a_compaction_in_the_middle_of_the_parts_begins_them_anew() {
        let long = "w".repeat(25_000);
        let given = started_with(&[("naming", "n1")]);
        let now = [("naming", "n2", long.as_str())];
        let (events, _) = after(given, &ask("c1", &now, &[]));
        let (events, _) = after(events, &ask("c2", &now, &[]));
        // Two of three parts are in the conversation; a compaction takes them.
        let events = then(events, vec![compacted()]);
        let (_, said) = after(events, &ask("c3", &now, &[]));
        assert!(said
            .unwrap()
            .starts_with(&words::part_words("naming", 1, 3)));
    }

    // ---- a typed clear and a resume (RUN-FEED-019, WORKER-GOON-001)

    #[test]
    fn after_a_typed_clear_the_first_prompt_brings_what_changed_since_the_agent_was_started() {
        // The process was started with "naming" n1; the library has n2 now. Nothing was given by hooks in the new conversation.
        let l = Launch {
            guidance: vec![piece("naming", "n1", "N")],
            ..launch()
        };
        let cleared = RunEvent::from(RunBegun {
            launch: l,
            took_over: TookOver {
                from_run: "x.1.1".into(),
                pid: 7,
                process_started: "t".into(),
                conversation: "c2".into(),
                old_conversation: "c0".into(),
            },
        });
        let (events, said) = after(vec![cleared], &ask("c1", &[("naming", "n2", "two")], &[]));
        assert_eq!(said, Some(changed("naming", "two")));
        assert_eq!(
            run(events).guidance_asked(&ask("c2", &[("naming", "n2", "two")], &[])),
            vec![],
            "once"
        );
    }

    fn prepared_from_a_conversation(
        from_start: &[(&str, &str)],
        by_hooks: &[(&str, &str)],
        gone: &[&str],
    ) -> RunEvent {
        let held = |l: &[(&str, &str)]| {
            l.iter()
                .map(|(n, i)| Held {
                    name: (*n).into(),
                    id: (*i).into(),
                })
                .collect()
        };
        RunPrepared {
            servers: vec![],
            run: RUN.to_owned(),
            launch: launch(),
            from_conversation: true,
            from_start: held(from_start),
            by_hooks: held(by_hooks),
            gone: gone.iter().map(|s| (*s).to_owned()).collect(),
        }
        .into()
    }

    #[test]
    fn a_resumed_conversation_has_the_system_prompt_it_began_with_and_what_hooks_gave_and_is_told_the_difference(
    ) {
        // The new launch carries n2; the conversation began with n1 and was told e2 by a hook.
        let l = Launch {
            guidance: vec![piece("naming", "n2", "N"), piece("errors", "e2", "E")],
            ..launch()
        };
        let given = vec![
            begun(l),
            prepared_from_a_conversation(
                &[("naming", "n1"), ("errors", "e1")],
                &[("errors", "e2")],
                &[],
            ),
            started(),
        ];
        let now = [("naming", "n2", "N two"), ("errors", "e2", "E")];
        let (events, said) = after(given, &ask("c1", &now, &[]));
        assert_eq!(
            said,
            Some(changed("naming", "N two")),
            "errors is held already"
        );
        assert_eq!(run(events).guidance_asked(&ask("c2", &now, &[])), vec![]);
    }

    #[test]
    fn a_resumed_conversation_that_could_not_be_read_has_the_guidance_of_the_launch() {
        let l = Launch {
            guidance: vec![piece("naming", "n2", "N")],
            ..launch()
        };
        let given = vec![begun(l), prepared(), started()];
        assert_eq!(
            run(given).guidance_asked(&ask("c1", &[("naming", "n2", "N")], &[])),
            vec![]
        );
    }

    #[test]
    fn a_resumed_agent_is_told_that_a_server_is_gone_in_a_sentence_of_its_own_and_once() {
        let given = vec![
            begun(launch()),
            prepared_from_a_conversation(&[], &[], &["search"]),
            started(),
        ];
        let (events, said) = after(given, &ask("c1", &[], &[]));
        assert_eq!(
            said,
            Some("[ctxloom] The MCP server \"search\" is no longer available.".to_owned())
        );
        assert_eq!(run(events).guidance_asked(&ask("c2", &[], &[])), vec![]);
    }

    #[test]
    fn a_server_that_is_gone_waits_for_a_prompt_and_is_not_told_in_the_middle_of_a_turn() {
        let given = vec![
            begun(launch()),
            prepared_from_a_conversation(&[], &[], &["search"]),
            started(),
            turn_started(1, &[]),
        ];
        assert_eq!(
            run(given).guidance_asked(&mid_turn(ask("c1", &[], &[]))),
            vec![]
        );
    }

    #[test]
    fn a_run_that_is_over_is_told_nothing_and_records_nothing() {
        let given = then(started_with(&[("naming", "n1")]), vec![over_ev()]);
        assert_eq!(
            run(given).guidance_asked(&ask("c1", &[("naming", "n2", "two")], &[])),
            vec![]
        );
    }

    #[test]
    fn the_names_that_the_run_holds_are_those_of_both_lists_also_of_a_block_told_gone() {
        let given = started_with(&[("a", "1"), ("b", "2")]);
        let (events, _) = after(given, &ask("c1", &[("c", "3", "C")], &["b"]));
        let r = run(events);
        assert_eq!(
            r.guidance_names().into_iter().collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        assert_eq!(r.guidance_held_names(), ["a", "c"]);
    }
}
