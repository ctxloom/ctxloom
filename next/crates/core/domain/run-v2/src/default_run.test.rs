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
        passed_before: false,
    }
}

fn guide(id: &str) -> Item {
    Item {
        from: String::new(),
        accepted: ts(0),
        id: id.to_owned(),
        text: format!("rule {id}"),
        urgency: Urgency::Wake,
        guidance: true,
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
    }
    .into()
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
        },
    }
    .into()
}

fn prepared() -> RunEvent {
    RunPrepared::default().into()
}

fn started() -> RunEvent {
    AgentStarted {
        run: RUN.to_owned(),
        conversation: "c1".into(),
        pid: 7,
        process_started: "t".into(),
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
    MessagePosted {
        item: i,
        complete: false,
    }
    .into()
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
    }
    .into()
}

fn fact_turn_ended(how: TurnHow) -> RecordTurnEnded {
    RecordTurnEnded {
        how,
        text: "said".into(),
        goes_on: false,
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
    let events = r.prepared(&RecordPrepared {
        servers: vec![],
        differs: vec![],
    });
    assert_eq!(events.len(), 1);
    assert!(matches!(&events[0], RunEvent::RunEnded(e) if e.how == Ending::Cleared));
}

#[test]
fn what_is_found_prepared_after_a_stop_ends_the_run_as_stopped_and_starts_no_program() {
    let r = run(vec![begun(launch()), StopAsked {}.into()]);
    let events = r.prepared(&RecordPrepared {
        servers: vec![],
        differs: vec![],
    });
    assert_eq!(events.len(), 1);
    assert!(matches!(&events[0], RunEvent::RunEnded(e) if e.how == Ending::Stopped));
}

#[test]
fn begin_after_a_typed_clear_has_the_agent_there_and_messages_wait_for_the_guidance() {
    let r = run(vec![typed_clear_begun()]);
    // The agent is there: a message would go, but it waits until the conversation's guidance has been looked at.
    let events = r.post(&post(vec![item("m1", Urgency::Wake)])).unwrap();
    assert_eq!(events, vec![posted(item("m1", Urgency::Wake))]);
}

#[test]
fn after_a_typed_clear_lost_guidance_goes_first_and_then_the_messages() {
    let r = run(vec![typed_clear_begun(), posted(item("m1", Urgency::Wake))]);
    let events = r.conversation_shortened(&RecordConversationShortened {
        lost: vec!["g1".into()],
    });
    assert_eq!(
        events,
        vec![
            ConversationShortened {
                lost: vec!["g1".into()]
            }
            .into(),
            handed(guide("g1"), Urgency::Wake)
        ]
    );
    let after = run(then(
        vec![typed_clear_begun(), posted(item("m1", Urgency::Wake))],
        events,
    ));
    assert_eq!(after.waiting(), vec!["m1"]);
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
            process_started: "t".into()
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
fn an_interrupt_does_not_wait_for_the_one_on_its_way() {
    let r = run(then(
        idle(),
        vec![handed(item("a", Urgency::Wake), Urgency::Wake)],
    ));
    let events = r.post(&post(vec![item("i", Urgency::Interrupt)])).unwrap();
    assert_eq!(
        events,
        vec![
            MessageNotTaken {
                id: "a".into(),
                why: NotTaken::CannotBeTold
            }
            .into(),
            handed(item("i", Urgency::Interrupt), Urgency::Interrupt)
        ]
    );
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
fn what_is_more_urgent_goes_first_then_the_oldest_and_guidance_before_all() {
    let r = run(vec![begun(launch()), prepared()]);
    let events = r
        .post(&post(vec![
            item("old", Urgency::Wake),
            item("new", Urgency::Wake),
            item("hot", Urgency::Urgent),
            guide("g"),
        ]))
        .unwrap();
    let after = run(then(vec![begun(launch()), prepared()], events));
    assert_eq!(after.waiting(), vec!["g", "hot", "old", "new"]);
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
    assert_eq!(events, vec![handed(passed, Urgency::Wake)]);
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
    let events = r.prepared(&RecordPrepared {
        servers: vec![Server {
            name: "s".into(),
            id: "x".into(),
        }],
        differs: vec![],
    });
    assert_eq!(
        events,
        vec![RunPrepared {
            run: RUN.to_owned(),
            servers: vec![Server {
                name: "s".into(),
                id: "x".into()
            }],
        }
        .into()]
    );
    let after = run(then(begun_with, events));
    assert_eq!(after.waiting(), vec!["a", "b", "c"]);
    assert!(after.unanswered().is_empty());
}

#[test]
fn prepared_with_a_server_that_differs_ends_the_run() {
    let r = run(vec![begun(launch())]);
    let events = r.prepared(&RecordPrepared {
        differs: vec!["db".into()],
        ..RecordPrepared::default()
    });
    assert!(
        matches!(&events[..], [RunEvent::RunEnded(e)] if e.how == Ending::ServerDiffers && e.differs == ["db"])
    );
}

#[test]
fn prepared_twice_before_the_start_or_after_the_end_records_nothing() {
    let none = RecordPrepared::default();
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
    assert_eq!(run(then(given, events)).unanswered(), ["a"]);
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
    // It is offered again at the next prompt, not before.
    let after = then(given, events);
    let r = run(after.clone());
    assert!(r.waiting().contains(&"a".to_owned()));
    let mut at_prompt = after;
    at_prompt.push(given_ev().into());
    at_prompt.push(turn_started(1, &["b"]));
    at_prompt.push(turn_ended(1, TurnHow::Completed, &["b"]));
    let r = run(at_prompt);
    assert_eq!(
        r.ready_for_hand_over(&RecordReadyForHandOver::default()),
        vec![handed(item("a", Urgency::Wake), Urgency::Wake)]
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

// ---- RecordReadyForHandOver

#[test]
fn a_hook_that_is_ready_is_given_what_waits_and_a_repeat_of_its_call_records_nothing() {
    let given = then(
        idle(),
        vec![
            turn_started(1, &[]),
            posted(item("m", Urgency::Wake)),
            turn_ended(1, TurnHow::Interrupted, &[]),
        ],
    );
    // The turn ended and its hand-over was not taken yet: the hook asks.
    let r = run(given.clone());
    let fact = RecordReadyForHandOver { call: "h1".into() };
    let events = r.ready_for_hand_over(&fact);
    assert_eq!(
        events,
        vec![MessageHandedOver {
            item: item("m", Urgency::Wake),
            way: Urgency::Wake,
            call: "h1".into()
        }
        .into()]
    );
    let after = run(then(given, events));
    assert_eq!(after.ready_for_hand_over(&fact), vec![]);
}

#[test]
fn a_hook_with_nothing_waiting_records_nothing() {
    assert_eq!(
        run(idle()).ready_for_hand_over(&RecordReadyForHandOver { call: "h".into() }),
        vec![]
    );
}

#[test]
fn a_hook_that_is_ready_with_an_end_waited_for_and_no_turn_begins_the_end() {
    let given = then(
        idle(),
        vec![
            turn_started(1, &[]),
            EndAsked {
                why: Ending::Upgrade,
                until: ts(0),
            }
            .into(),
            TurnEnded {
                run: RUN.to_owned(),
                turn: 1,
                how: TurnHow::Cut,
                settles: vec![],
                text: String::new(),
                goes_on: true,
                took: vec![],
                on_purpose: false,
            }
            .into(),
        ],
    );
    let r = run(given);
    // A turn that goes on is still a turn: nothing begins.
    assert_eq!(
        r.ready_for_hand_over(&RecordReadyForHandOver::default()),
        vec![]
    );
    let r = run(then(
        idle(),
        vec![EndAsked {
            why: Ending::Upgrade,
            until: ts(0),
        }
        .into()],
    ));
    assert_eq!(
        r.ready_for_hand_over(&RecordReadyForHandOver::default()),
        vec![EndBegun {
            why: Ending::Upgrade
        }
        .into()]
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
    });
    assert_eq!(
        events,
        vec![TurnStarted {
            run: RUN.to_owned(),
            turn: 1,
            took: vec![],
            typed: "fix the build".into(),
            beginning: "fix the build".into(),
        }
        .into()]
    );
}

#[test]
fn first_words_are_not_first_for_a_title_a_resumed_conversation_or_a_second_typing() {
    let typed = RecordTurnStarted {
        took: vec![],
        typed: "words".into(),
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
fn a_completed_turn_settles_every_id_handed_over_and_hands_over_the_next() {
    let mut given = working(&["a", "b"]);
    given.push(posted(item("c", Urgency::Wake)));
    let events = run(given).turn_ended(&fact_turn_ended(TurnHow::Completed));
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
    let events = run(working(&["a"])).turn_ended(&fact_turn_ended(TurnHow::Interrupted));
    assert_eq!(events, vec![turn_ended(1, TurnHow::Interrupted, &["a"])]);
    for how in [TurnHow::Cut, TurnHow::Limit, TurnHow::Failed] {
        let mut given = working(&["a"]);
        given.push(posted(item("c", Urgency::Wake)));
        let r = run(given.clone());
        let events = r.turn_ended(&fact_turn_ended(how));
        assert_eq!(events, vec![cut_ev(1, how, &["a"], false)], "{how:?}");
        assert_eq!(run(then(given, events)).unanswered(), ["a"]);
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
    assert_eq!(events, vec![cut_ev(1, TurnHow::Cut, &["a"], false)]);
}

#[test]
fn a_turn_that_goes_on_settles_nothing_and_runs_still() {
    let r = run(working(&["a"]));
    let events = r.turn_ended(&RecordTurnEnded {
        how: TurnHow::Completed,
        text: "t".into(),
        goes_on: true,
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
        }
        .into()]
    );
    let after = run(then(working(&["a"]), events));
    assert_eq!(
        after.post(&post(vec![item("w", Urgency::Wake)])).unwrap(),
        vec![posted(item("w", Urgency::Wake))]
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
    let events = run(given).turn_ended(&fact_turn_ended(TurnHow::Completed));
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

// ---- RecordConversationShortened

fn with_guidance() -> Vec<RunEvent> {
    let l = Launch {
        guidance: vec![
            Piece {
                name: "g".into(),
                id: "g1".into(),
                text: "rule g1".into(),
                files: vec![],
            },
            Piece {
                name: "h".into(),
                id: "h1".into(),
                text: "rule h1".into(),
                files: vec![],
            },
        ],
        ..launch()
    };
    vec![begun(l), prepared(), started()]
}

#[test]
fn a_compaction_gives_the_lost_guidance_again_and_only_that() {
    let r = run(with_guidance());
    let events = r.conversation_shortened(&RecordConversationShortened {
        lost: vec!["g1".into(), "unknown".into()],
    });
    assert_eq!(
        events,
        vec![
            ConversationShortened {
                lost: vec!["g1".into()]
            }
            .into(),
            handed(guide("g1"), Urgency::Wake)
        ]
    );
}

#[test]
fn a_compaction_that_lost_nothing_is_recorded_alone() {
    let events =
        run(with_guidance()).conversation_shortened(&RecordConversationShortened { lost: vec![] });
    assert_eq!(events, vec![ConversationShortened { lost: vec![] }.into()]);
    assert_eq!(
        run(idle())
            .conversation_shortened(&RecordConversationShortened { lost: vec![] })
            .len(),
        1
    );
}

#[test]
fn guidance_that_the_conversation_got_again_can_be_lost_again() {
    let mut given = with_guidance();
    given.push(
        ConversationShortened {
            lost: vec!["g1".into()],
        }
        .into(),
    );
    given.push(handed(guide("g1"), Urgency::Wake));
    given.push(given_ev().into());
    let events = run(given).conversation_shortened(&RecordConversationShortened {
        lost: vec!["g1".into()],
    });
    assert_eq!(events.len(), 2);
}

#[test]
fn a_shortening_after_the_end_records_nothing() {
    let r = run(then(idle(), vec![over_ev()]));
    assert_eq!(
        r.conversation_shortened(&RecordConversationShortened { lost: vec![] }),
        vec![]
    );
}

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
    assert_eq!(cut[0], cut_ev(1, TurnHow::Cut, &["a"], false));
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
    // Answered: not left. A run whose guidance is held is not left by that.
    let answered = then(
        working(&["a"]),
        vec![turn_ended(1, TurnHow::Completed, &["a"])],
    );
    assert!(!ended(answered));
    assert!(!ended(then(
        idle(),
        vec![handed(guide("g1"), Urgency::Wake), given_ev().into()]
    )));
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
    };
    assert!(
        matches!(&run(idle()).run_over(&fact)[..], [RunEvent::RunEnded(e)] if e.goes_on_as == "x.2.1")
    );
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
fn finding_11_guidance_that_came_during_the_run_is_given_again_after_a_compaction() {
    let r = run(idle());
    let given = r.post(&post(vec![guide("g2")])).unwrap();
    let after = then(idle(), then(given, vec![given_ev().into()]));
    let events = run(after).conversation_shortened(&RecordConversationShortened {
        lost: vec!["g2".into()],
    });
    assert_eq!(
        events,
        vec![
            ConversationShortened {
                lost: vec!["g2".into()]
            }
            .into(),
            handed(guide("g2"), Urgency::Wake)
        ]
    );
}

#[test]
fn finding_12_after_a_typed_clear_the_messages_wait_for_the_guidance_to_be_complete_and_not_for_a_compaction(
) {
    let r = run(vec![typed_clear_begun()]);
    let posted_ev = r.post(&post(vec![item("m1", Urgency::Wake)])).unwrap();
    let waiting = then(vec![typed_clear_begun()], posted_ev);
    // A shortening does not end the wait.
    let events =
        run(waiting.clone()).conversation_shortened(&RecordConversationShortened { lost: vec![] });
    assert_eq!(events.len(), 1);
    // PostMessage with no item does: MessagePosted without an item, then the message goes.
    let events = run(waiting.clone()).post(&post(vec![])).unwrap();
    assert!(matches!(&events[0], RunEvent::MessagePosted(p) if p.complete));
    assert!(matches!(&events[1], RunEvent::MessageHandedOver(h) if h.item.id == "m1"));
    assert_eq!(
        run(then(waiting.clone(), events.clone()))
            .post(&post(vec![]))
            .unwrap(),
        vec![],
        "told again: nothing"
    );
    // Guidance that comes ends it, too, and goes first.
    let events = run(waiting).post(&post(vec![guide("g9")])).unwrap();
    assert!(matches!(&events[0], RunEvent::MessageHandedOver(h) if h.item.id == "g9"));
}

#[test]
fn finding_15_a_message_that_the_agent_refused_is_offered_when_it_next_takes_a_prompt_by_a_hook_too(
) {
    let given = then(
        on_its_way(&["a"]),
        vec![MessageNotTaken {
            id: "a".into(),
            why: NotTaken::Refused,
        }
        .into()],
    );
    let r = run(given);
    assert_eq!(
        r.ready_for_hand_over(&RecordReadyForHandOver::default()),
        vec![handed(item("a", Urgency::Wake), Urgency::Wake)]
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
    let events = r.turn_ended(&fact_turn_ended(TurnHow::Completed));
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
    });
    assert!(
        matches!(&events[..], [RunEvent::TurnStarted(e)] if e.beginning == "check the tests"),
        "{events:?}"
    );
}
