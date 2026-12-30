//! What a worker decides and how its events fold, through the public decisions alone: each test names the row of the page it holds
//! (`workers-design.md`, "The domain `worker`"). Given: events. When: a command or a fact. Then: events, or a refusal.

use super::*;
use words_v2::domain::RefusedWhy;

const NAME: &str = "brisk-copper-moth";
const BOSS: &str = "amber-quiet-heron";

fn at(s: i64) -> Timestamp {
    Timestamp::constant(s, 0)
}

fn person() -> Caller {
    Caller {
        person: true,
        worker: String::new(),
    }
}

fn worker(name: &str) -> Caller {
    Caller {
        person: false,
        worker: name.to_owned(),
    }
}

fn msg(id: &str, from: &str) -> Message {
    Message {
        id: id.to_owned(),
        text: format!("words of {id}"),
        urgency: Urgency::Wake,
        from: from.to_owned(),
        accepted: at(1),
        may_wake: false,
    }
}

fn no_change() -> Change {
    Change {
        file: String::new(),
        old_id: String::new(),
        new_text: String::new(),
        reason: String::new(),
    }
}

fn opened_ev(kind: Kind, directory: &str) -> WorkerEvent {
    WorkerOpened {
        name: NAME.to_owned(),
        kind,
        role: "worker".to_owned(),
        orchestrator: if kind == Kind::Own {
            String::new()
        } else {
            BOSS.to_owned()
        },
        orchestrator_in_container: false,
        project: "/work".to_owned(),
        title: "Fix".to_owned(),
        directory: directory.to_owned(),
        may_miss: false,
    }
    .into()
}

fn made_ev() -> WorkerEvent {
    WorktreeMade {
        directory: "/work/wt".into(),
        branch: "b".into(),
        left_out: vec![],
    }
    .into()
}

fn session_ev(n: u32) -> WorkerEvent {
    SessionWanted {
        number: n,
        starts: Starts::Rests,
        until: at(0),
        opening: Opening {
            name: format!("{NAME}.{n}"),
            worker: NAME.into(),
            kind: Kind::Child,
            role: "worker".into(),
            orchestrator: BOSS.into(),
            orchestrator_in_container: false,
            project: "/work".into(),
            directory: "/work/wt".into(),
            own_directory: true,
            branch: "b".into(),
        },
        setup: Setup::default(),
        yes: false,
        may_miss: false,
        run_goes_on: String::new(),
        title: String::new(),
        messages: vec![],
    }
    .into()
}

/// A child with its worktree and its first session.
fn ready() -> Vec<WorkerEvent> {
    vec![
        opened_ev(Kind::Child, ""),
        WorktreeWanted {
            name: NAME.into(),
            project: "/work".into(),
            commit: "abc".into(),
        }
        .into(),
        made_ev(),
        session_ev(1),
    ]
}

/// A child that has a child of its own: it may ask the person.
fn parent() -> Vec<WorkerEvent> {
    then(
        ready(),
        vec![ChildWanted {
            name: "k1".into(),
            role: "r".into(),
            message: msg("o", NAME),
            title: String::new(),
            commit: String::new(),
            same_directory: false,
            may_miss: false,
            kind: Kind::Child,
            orchestrator: NAME.into(),
            orchestrator_in_container: false,
            project: String::new(),
            directory: String::new(),
        }
        .into()],
    )
}

fn then(mut given: Vec<WorkerEvent>, more: Vec<WorkerEvent>) -> Vec<WorkerEvent> {
    given.extend(more);
    given
}

fn w(events: Vec<WorkerEvent>) -> DefaultWorker {
    DefaultWorker::folded(events)
}

/// An alarm that is told when it is due.
trait Prompt {
    fn alarm_at(&self, id: &str, at: Timestamp) -> Vec<WorkerEvent>;
}

impl Prompt for DefaultWorker {
    fn alarm_at(&self, id: &str, at: Timestamp) -> Vec<WorkerEvent> {
        self.alarm(id, at, at)
    }
}

fn names(events: &[WorkerEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| {
            format!("{e:?}")
                .split(['(', ' '])
                .next()
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

fn accepted_ev(m: Message, session: u32) -> WorkerEvent {
    MessageAccepted {
        message: m,
        session,
        name: NAME.to_owned(),
    }
    .into()
}

fn stopped_ev() -> WorkerEvent {
    WorkerStopped {
        session: 1,
        until: at(50),
        name: NAME.to_owned(),
    }
    .into()
}

fn closed_ev() -> WorkerEvent {
    WorkerClosed {
        name: NAME.into(),
        orchestrator: BOSS.into(),
        directory: "/work/wt".into(),
        branch: "b".into(),
        own_directory: true,
        senders: vec![],
    }
    .into()
}

fn halted_ev(why: HaltWhy) -> WorkerEvent {
    WorkerHalted {
        why,
        refused: RefusedWhy::Other,
        detail: String::new(),
        since: at(0),
        tries: 0,
        cause: String::new(),
        r#where: String::new(),
        name: NAME.into(),
        orchestrator: BOSS.into(),
    }
    .into()
}

fn host_asked_ev() -> WorkerEvent {
    PersonAsked {
        id: "host:1".into(),
        what: Asks::Host,
        text: "why".into(),
        choices: vec![],
        until: at(900),
        change: no_change(),
        name: NAME.into(),
        orchestrator: BOSS.into(),
    }
    .into()
}

fn refused_ev() -> WorkerEvent {
    WorktreeRefused {
        why: "w".into(),
        todo: "t".into(),
        name: NAME.into(),
        orchestrator: BOSS.into(),
    }
    .into()
}

fn open_cmd(kind: Kind, directory: &str, with_message: bool) -> OpenWorker {
    OpenWorker {
        name: NAME.into(),
        kind,
        role: "worker".into(),
        orchestrator: if kind == Kind::Own {
            String::new()
        } else {
            BOSS.into()
        },
        orchestrator_in_container: false,
        project: "/work".into(),
        title: "Fix".into(),
        message: msg("first", BOSS),
        has_message: with_message,
        directory: directory.into(),
        commit: "abc".into(),
        may_miss: false,
        role_exists: true,
    }
}

fn send_cmd(id: &str, from: &str) -> SendToWorker {
    SendToWorker {
        name: NAME.to_owned(),
        message: msg(id, from),
    }
}

fn close_cmd(caller: Caller, with_children: bool) -> CloseWorker {
    CloseWorker {
        name: NAME.to_owned(),
        caller,
        with_children,
        until: at(100),
    }
}

// ---- OpenWorker

#[test]
fn a_child_that_needs_a_worktree_is_opened_with_its_message_and_waits_for_the_directory() {
    let events = w(vec![])
        .open(&open_cmd(Kind::Child, "", true), at(5))
        .unwrap();
    assert_eq!(
        names(&events),
        ["WorkerOpened", "MessageAccepted", "WorktreeWanted"]
    );
    let WorkerEvent::MessageAccepted(m) = &events[1] else {
        panic!()
    };
    assert_eq!(
        (m.session, m.message.may_wake, m.message.accepted),
        (0, true, at(5))
    );
    let state = w(events);
    assert_eq!(
        (state.session(), state.held()),
        (0, vec!["first".to_owned()])
    );
}

#[test]
fn a_worker_that_needs_no_worktree_gets_its_first_session_at_once_with_what_was_held() {
    let events = w(vec![])
        .open(&open_cmd(Kind::Child, "/work", true), at(5))
        .unwrap();
    assert_eq!(
        names(&events),
        ["WorkerOpened", "MessageAccepted", "SessionWanted"]
    );
    let WorkerEvent::SessionWanted(s) = &events[2] else {
        panic!()
    };
    assert_eq!(
        (s.number, s.starts, s.title.as_str(), s.messages.len()),
        (1, Starts::WithMessage, "Fix", 1)
    );
    assert_eq!(s.opening.name, "brisk-copper-moth.1");
    let state = w(events);
    assert_eq!((state.session(), state.held()), (1, vec![]));
}

#[test]
fn a_worker_that_a_person_types_into_rests_until_a_resume_and_a_child_without_a_message_too() {
    let events = w(vec![])
        .open(&open_cmd(Kind::Own, "/work", false), at(0))
        .unwrap();
    let WorkerEvent::SessionWanted(s) = &events[1] else {
        panic!()
    };
    assert_eq!(s.starts, Starts::Rests);
    let events = w(vec![])
        .open(&open_cmd(Kind::Child, "/work", false), at(0))
        .unwrap();
    assert!(matches!(&events[1], WorkerEvent::SessionWanted(s) if s.starts == Starts::Rests));
}

#[test]
fn a_name_that_is_taken_bad_or_a_role_that_is_missing_is_refused() {
    let r = w(then(ready(), vec![]));
    assert_eq!(
        r.open(&open_cmd(Kind::Child, "/work", false), at(0)),
        Err(NameTaken {}.into())
    );
    let mut bad = open_cmd(Kind::Child, "/work", false);
    bad.name = "Bad.Name".into();
    assert_eq!(w(vec![]).open(&bad, at(0)), Err(BadName {}.into()));
    let mut norole = open_cmd(Kind::Child, "/work", false);
    norole.role_exists = false;
    assert_eq!(w(vec![]).open(&norole, at(0)), Err(NoSuchRole {}.into()));
}

// ---- SendToWorker

#[test]
fn a_message_from_the_person_or_the_orchestrator_goes_to_the_session_and_may_wake() {
    for from in [PERSON, BOSS] {
        let events = w(ready()).send_to(&send_cmd("m1", from), at(9)).unwrap();
        let WorkerEvent::MessageAccepted(m) = &events[0] else {
            panic!()
        };
        assert_eq!(
            (
                events.len(),
                m.session,
                m.message.may_wake,
                m.message.accepted
            ),
            (1, 1, true, at(9)),
            "{from}"
        );
    }
}

#[test]
fn a_message_from_a_child_or_to_a_person_s_own_worker_never_wakes() {
    let events = w(ready())
        .send_to(&send_cmd("m1", "some-child"), at(0))
        .unwrap();
    assert!(matches!(&events[0], WorkerEvent::MessageAccepted(m) if !m.message.may_wake));
    let own = w(vec![opened_ev(Kind::Own, "/work"), session_ev(1)]);
    let events = own.send_to(&send_cmd("m1", PERSON), at(0)).unwrap();
    assert!(matches!(&events[0], WorkerEvent::MessageAccepted(m) if !m.message.may_wake));
}

#[test]
fn a_message_that_wakes_takes_off_stopped_and_given_up_and_a_message_that_does_not_leaves_them() {
    let stopped = then(ready(), vec![stopped_ev()]);
    assert!(w(stopped.clone()).rests());
    let events = w(stopped.clone())
        .send_to(&send_cmd("m1", PERSON), at(0))
        .unwrap();
    assert!(!w(then(stopped.clone(), events)).rests());
    let events = w(stopped.clone())
        .send_to(&send_cmd("m1", "child"), at(0))
        .unwrap();
    assert!(w(then(stopped, events)).rests());
    let halted = then(ready(), vec![halted_ev(HaltWhy::GivenUp)]);
    let events = w(halted.clone())
        .send_to(&send_cmd("m1", BOSS), at(0))
        .unwrap();
    assert!(!w(then(halted, events)).rests());
}

#[test]
fn what_is_held_goes_to_the_session_when_nothing_holds_it_any_more() {
    // The worktree is missing: messages are held, and a waking message makes the directory first.
    let missing = then(ready(), vec![refused_ev()]);
    let events = w(missing.clone())
        .send_to(&send_cmd("m1", PERSON), at(0))
        .unwrap();
    assert_eq!(names(&events), ["MessageAccepted", "WorktreeWanted"]);
    assert!(matches!(&events[0], WorkerEvent::MessageAccepted(m) if m.session == 0));
    // While it is being made another waking message makes no second one.
    let making = then(missing, events);
    assert_eq!(
        names(&w(making).send_to(&send_cmd("m2", PERSON), at(0)).unwrap()),
        ["MessageAccepted"]
    );
    // A host question that is open holds, and no message answers it.
    let asked = then(ready(), vec![host_asked_ev()]);
    let events = w(asked).send_to(&send_cmd("m1", PERSON), at(0)).unwrap();
    assert_eq!(names(&events), ["MessageAccepted"]);
    assert!(matches!(&events[0], WorkerEvent::MessageAccepted(m) if m.session == 0));
}

#[test]
fn a_waking_message_after_the_waits_passes_on_what_was_held() {
    let given = then(
        ready(),
        vec![
            ClearAsked {
                session: 1,
                name: NAME.to_owned(),
            }
            .into(),
            accepted_ev(msg("held", BOSS), 0),
        ],
    );
    assert_eq!(w(given.clone()).held(), ["held"]);
    // While the next session is awaited the worker holds.
    let events = w(given).send_to(&send_cmd("m1", PERSON), at(0)).unwrap();
    assert_eq!(names(&events), ["MessageAccepted"]);
    // After the store was set aside, a message that wakes passes on all it held.
    let damaged = then(
        ready(),
        vec![
            StoreDamaged {
                run: "r".into(),
                unreadable: "x".into(),
                name: NAME.into(),
                orchestrator: BOSS.into(),
                why: String::new(),
            }
            .into(),
            accepted_ev(msg("held", BOSS), 0),
        ],
    );
    assert_eq!(w(damaged).held(), ["held"]);
}

#[test]
fn a_message_that_comes_twice_is_accepted_once() {
    let given = then(ready(), vec![accepted_ev(msg("m1", PERSON), 1)]);
    assert_eq!(
        w(given).send_to(&send_cmd("m1", PERSON), at(0)).unwrap(),
        vec![]
    );
}

#[test]
fn a_message_to_a_worker_that_is_closed_or_closing_is_refused() {
    assert_eq!(
        w(then(ready(), vec![closed_ev()])).send_to(&send_cmd("m", PERSON), at(0)),
        Err(IsClosed {}.into())
    );
    let closing = then(
        ready(),
        vec![CloseAsked {
            caller: person(),
            children: vec!["c".into()],
            until: at(1),
            name: NAME.to_owned(),
        }
        .into()],
    );
    assert_eq!(
        w(closing).send_to(&send_cmd("m", PERSON), at(0)),
        Err(IsClosing {}.into())
    );
}

// ---- StopWorker, ResumeWorker

#[test]
fn a_stop_by_the_person_or_the_orchestrator_names_the_session_and_ends_the_yes_and_the_host_question(
) {
    let cmd = |caller| StopWorker {
        caller,
        until: at(50),
    };
    assert_eq!(w(ready()).stop(&cmd(person())).unwrap(), vec![stopped_ev()]);
    assert_eq!(
        w(ready()).stop(&cmd(worker(BOSS))).unwrap(),
        vec![stopped_ev()]
    );
    assert_eq!(
        w(ready()).stop(&cmd(worker("stranger"))),
        Err(NotYourChild {}.into())
    );
    assert_eq!(
        w(then(ready(), vec![closed_ev()])).stop(&cmd(person())),
        Err(IsClosed {}.into())
    );
    let asked = then(ready(), vec![host_asked_ev()]);
    assert!(w(asked.clone()).rests());
    let after = w(then(asked, vec![stopped_ev()]));
    assert!(after.rests(), "it waits: stopped");
    assert!(after
        .send_to(&send_cmd("m", PERSON), at(0))
        .unwrap()
        .iter()
        .all(
            |e| matches!(e, WorkerEvent::MessageAccepted(m) if m.session == 1)
                || !matches!(e, WorkerEvent::MessageAccepted(_))
        ));
}

#[test]
fn a_stop_before_a_session_names_none() {
    let events = w(vec![
        opened_ev(Kind::Child, ""),
        WorktreeWanted {
            name: NAME.into(),
            project: "p".into(),
            commit: "c".into(),
        }
        .into(),
    ])
    .stop(&StopWorker {
        caller: person(),
        until: at(5),
    })
    .unwrap();
    assert_eq!(
        events,
        vec![WorkerEvent::from(WorkerStopped {
            session: 0,
            until: at(5),
            name: NAME.to_owned(),
        })]
    );
}

#[test]
fn a_resume_takes_off_the_waits_and_passes_on_what_it_held() {
    let given = then(ready(), vec![stopped_ev(), halted_ev(HaltWhy::GivenUp)]);
    let events = w(given.clone())
        .resume(&ResumeWorker { may_miss: true })
        .unwrap();
    assert_eq!(
        events,
        vec![WorkerResumed {
            session: 1,
            may_miss: true,
            yes: false,
            held: false,
            name: NAME.to_owned(),
        }
        .into()]
    );
    assert!(!w(then(given, events)).rests());
}

#[test]
fn a_resume_with_the_worktree_missing_makes_it_first_and_says_that_something_holds() {
    let given = then(ready(), vec![refused_ev()]);
    let events = w(given).resume(&ResumeWorker { may_miss: false }).unwrap();
    assert_eq!(names(&events), ["WorkerResumed", "WorktreeWanted"]);
    assert!(matches!(&events[0], WorkerEvent::WorkerResumed(r) if r.held));
}

#[test]
fn a_resume_is_refused_for_a_damaged_store_a_close_and_a_closed_worker() {
    let r = ResumeWorker { may_miss: false };
    let damaged = then(
        ready(),
        vec![StoreDamaged {
            run: "r".into(),
            unreadable: "x".into(),
            name: NAME.into(),
            orchestrator: BOSS.into(),
            why: String::new(),
        }
        .into()],
    );
    assert_eq!(w(damaged).resume(&r), Err(StoreIsDamaged {}.into()));
    assert_eq!(
        w(then(ready(), vec![closed_ev()])).resume(&r),
        Err(IsClosed {}.into())
    );
    let closing = then(
        ready(),
        vec![CloseAsked {
            caller: person(),
            children: vec!["c".into()],
            until: at(1),
            name: NAME.to_owned(),
        }
        .into()],
    );
    assert_eq!(w(closing).resume(&r), Err(IsClosing {}.into()));
}

// ---- ClearWorker

#[test]
fn a_clear_holds_the_messages_from_here_on_and_is_refused_where_it_cannot_be_done() {
    let events = w(ready()).clear(&ClearWorker { caller: person() }).unwrap();
    assert_eq!(
        events,
        vec![ClearAsked {
            session: 1,
            name: NAME.to_owned(),
        }
        .into()]
    );
    let after = w(then(ready(), events));
    assert!(after.awaits_session());
    assert_eq!(
        after.clear(&ClearWorker { caller: person() }),
        Err(NotClearable {}.into()),
        "one is under way"
    );
    assert_eq!(
        w(ready()).clear(&ClearWorker {
            caller: worker("stranger")
        }),
        Err(NotYourChild {}.into())
    );
    assert_eq!(
        w(then(ready(), vec![closed_ev()])).clear(&ClearWorker { caller: person() }),
        Err(IsClosed {}.into())
    );
    let no_session = w(vec![opened_ev(Kind::Child, "")]);
    assert_eq!(
        no_session.clear(&ClearWorker {
            caller: worker(BOSS)
        }),
        Err(NotClearable {}.into())
    );
    let msg_after = after.send_to(&send_cmd("m", PERSON), at(0)).unwrap();
    assert!(matches!(&msg_after[0], WorkerEvent::MessageAccepted(m) if m.session == 0));
}

// ---- CloseWorker

#[test]
fn a_close_with_no_children_asks_its_session_to_end() {
    let events = w(ready()).close(&close_cmd(person(), false)).unwrap();
    assert_eq!(names(&events), ["CloseAsked", "SessionEndWanted"]);
    assert_eq!(
        events[1],
        SessionEndWanted {
            session: 1,
            until: at(100),
            name: NAME.to_owned(),
        }
        .into()
    );
}

#[test]
fn a_close_with_no_session_closes_at_once_and_one_with_a_worktree_being_made_waits() {
    let no_session = w(vec![
        opened_ev(Kind::Child, ""),
        WorktreeWanted {
            name: NAME.into(),
            project: "p".into(),
            commit: "c".into(),
        }
        .into(),
    ]);
    let events = no_session.close(&close_cmd(person(), false)).unwrap();
    assert_eq!(
        names(&events),
        ["CloseAsked"],
        "the directory that is being made is waited for"
    );
    let refused = w(vec![opened_ev(Kind::Child, ""), refused_ev()]);
    assert_eq!(
        names(&refused.close(&close_cmd(person(), false)).unwrap()),
        ["CloseAsked", "WorkerClosed"]
    );
}

#[test]
fn a_close_with_children_names_them_and_goes_on_when_the_last_has_reported() {
    let given = then(
        ready(),
        vec![
            ChildWanted {
                name: "k1".into(),
                role: "r".into(),
                message: msg("o", NAME),
                title: String::new(),
                commit: String::new(),
                same_directory: false,
                may_miss: false,
                kind: Kind::Child,
                orchestrator: NAME.into(),
                orchestrator_in_container: false,
                project: String::new(),
                directory: String::new(),
            }
            .into(),
            ChildWanted {
                name: "k2".into(),
                role: "r".into(),
                message: msg("o2", NAME),
                title: String::new(),
                commit: String::new(),
                same_directory: false,
                may_miss: false,
                kind: Kind::Child,
                orchestrator: NAME.into(),
                orchestrator_in_container: false,
                project: String::new(),
                directory: String::new(),
            }
            .into(),
        ],
    );
    assert_eq!(
        w(given.clone()).close(&close_cmd(person(), false)),
        Err(OpenChildren {
            names: "k1, k2".into()
        }
        .into())
    );
    let events = w(given.clone()).close(&close_cmd(person(), true)).unwrap();
    assert_eq!(
        events,
        vec![CloseAsked {
            caller: person(),
            children: vec!["k1".into(), "k2".into()],
            until: at(100),
            name: NAME.to_owned(),
        }
        .into()]
    );
    let asked = then(given, events);
    let first = w(asked.clone()).child_closed(&RecordChildClosed { child: "k1".into() });
    assert_eq!(names(&first), ["ChildClosed"]);
    let after_first = then(asked, first);
    let last = w(after_first).child_closed(&RecordChildClosed { child: "k2".into() });
    assert_eq!(names(&last), ["ChildClosed", "SessionEndWanted"]);
}

#[test]
fn a_close_is_refused_to_a_stranger_and_when_closed_and_asked_again_while_it_closes_it_records_nothing(
) {
    assert_eq!(
        w(ready()).close(&close_cmd(worker("stranger"), false)),
        Err(NotYourChild {}.into())
    );
    assert_eq!(
        w(then(ready(), vec![closed_ev()])).close(&close_cmd(person(), false)),
        Err(IsClosed {}.into())
    );
    let events = w(ready()).close(&close_cmd(person(), false)).unwrap();
    assert_eq!(
        w(then(ready(), events))
            .close(&close_cmd(person(), false))
            .unwrap(),
        vec![]
    );
}

// ---- a change that could not be written

#[test]
fn a_change_that_could_not_be_written_tells_its_agent_why() {
    let events = w(ready()).change_made(
        &RecordChangeMade {
            id: "q1".into(),
            written: false,
            why: "the file is a link".into(),
        },
        at(5),
    );
    let [WorkerEvent::MessageAccepted(m)] = events.as_slice() else {
        panic!("told: {events:?}");
    };
    assert!(
        m.message.text.contains("the file is a link"),
        "{}",
        m.message.text
    );
}

// ---- the first message of a new worker names the worker

#[test]
fn the_first_message_of_a_new_child_names_the_worker_that_took_it() {
    let events = w(vec![])
        .open(&open_cmd(Kind::Child, "/work", true), at(1))
        .unwrap();
    let named: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            WorkerEvent::MessageAccepted(m) => Some(m.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(named, [NAME], "the policy that follows it needs the name");
}

// ---- a name that no worker has

#[test]
fn a_name_that_no_worker_has_is_refused_for_stop_resume_clear_and_set_aside() {
    let nobody = || w(vec![]);
    assert!(nobody()
        .stop(&StopWorker {
            caller: person(),
            until: at(10),
        })
        .is_err());
    assert!(nobody().resume(&ResumeWorker { may_miss: false }).is_err());
    assert!(nobody().clear(&ClearWorker { caller: person() }).is_err());
    assert!(nobody().set_store_aside().is_err());
}

// ---- SetStoreAside, SendMessage, OpenChild, AskPerson

#[test]
fn the_store_is_set_aside_only_when_it_is_damaged() {
    assert_eq!(
        w(ready()).set_store_aside(),
        Err(StoreIsNotDamaged {}.into())
    );
    let damaged = then(
        ready(),
        vec![StoreDamaged {
            run: "r".into(),
            unreadable: "x".into(),
            name: NAME.into(),
            orchestrator: BOSS.into(),
            why: String::new(),
        }
        .into()],
    );
    assert_eq!(
        w(damaged).set_store_aside().unwrap(),
        vec![StoreAsideWanted {
            name: NAME.into(),
            session: "r".into(),
            file: "x".into(),
        }
        .into()]
    );
}

fn damaged_in(run: &str, file: &str) -> Vec<WorkerEvent> {
    then(
        ready(),
        vec![StoreDamaged {
            run: run.into(),
            unreadable: file.into(),
            name: NAME.into(),
            orchestrator: BOSS.into(),
            why: String::new(),
        }
        .into()],
    )
}

#[test]
fn what_is_set_aside_is_the_file_that_was_said_to_be_damaged_and_of_its_session() {
    let wanted = w(damaged_in(
        "brisk-copper-moth.2.1",
        "/data/runs/brisk-copper-moth.2.1.db",
    ))
    .set_store_aside()
    .unwrap();
    assert_eq!(
        wanted,
        vec![StoreAsideWanted {
            name: NAME.into(),
            session: "brisk-copper-moth.2".into(),
            file: "/data/runs/brisk-copper-moth.2.1.db".into(),
        }
        .into()]
    );
}

#[test]
fn a_record_that_could_not_be_moved_is_still_damaged_says_why_and_can_be_asked_for_again() {
    let given = damaged_in("brisk-copper-moth.2.1", "/data/runs/a.db");
    let events = w(given.clone()).store_set_aside(&RecordStoreSetAside {
        r#where: String::new(),
        file: "/data/runs/a.db".into(),
        why: "a runner holds the lock".into(),
    });
    let [WorkerEvent::StoreDamaged(d)] = events.as_slice() else {
        panic!("StoreDamaged with the reason: {events:?}");
    };
    assert_eq!(
        (d.why.as_str(), d.unreadable.as_str()),
        ("a runner holds the lock", "/data/runs/a.db")
    );
    // The person asks again: the file it names is the same.
    let after = then(given, events);
    assert!(w(after).set_store_aside().is_ok());
}

#[test]
fn a_closed_worker_refuses_to_set_its_store_aside_like_every_later_command() {
    let closed_damaged = then(
        ready(),
        vec![
            StoreDamaged {
                run: "r".into(),
                unreadable: "x".into(),
                name: NAME.into(),
                orchestrator: BOSS.into(),
                why: String::new(),
            }
            .into(),
            closed_ev(),
        ],
    );
    assert_eq!(
        w(closed_damaged).set_store_aside(),
        Err(SetStoreAsideRefuses::IsClosed(Box::new(IsClosed {})))
    );
}

fn send_msg(to: &str, id: &str) -> SendMessage {
    SendMessage {
        to: to.into(),
        id: id.into(),
        text: "done".into(),
        urgency: Urgency::Wake,
    }
}

fn in_container() -> Vec<WorkerEvent> {
    then(
        ready(),
        vec![WorkerSetUp {
            run: "r".into(),
            setup: Setup {
                program: "claude".into(),
                ..Setup::default()
            },
            image: "img".into(),
        }
        .into()],
    )
}

#[test]
fn on_the_host_a_message_of_the_agent_reaches_everybody() {
    let events = w(ready())
        .send_message(&send_msg("anybody", "s1"), at(0))
        .unwrap();
    assert_eq!(
        events,
        vec![MessageSent {
            to: "anybody".into(),
            id: "s1".into(),
            text: "done".into(),
            urgency: Urgency::Wake,
            from: NAME.into()
        }
        .into()]
    );
    assert_eq!(
        w(then(ready(), events))
            .send_message(&send_msg("anybody", "s1"), at(0))
            .unwrap(),
        vec![]
    );
}

#[test]
fn the_ids_that_a_worker_remembers_are_bounded_and_the_latest_are_kept() {
    let sent = |i: usize| -> WorkerEvent {
        MessageSent {
            to: "anybody".into(),
            id: format!("s{i}"),
            text: "done".into(),
            urgency: Urgency::Wake,
            from: NAME.into(),
        }
        .into()
    };
    let more = MAX_SEEN + 10;
    let state = w(then(ready(), (0..more).map(sent).collect()));
    assert_eq!(state.seen.len(), MAX_SEEN, "it lets go of the oldest");
    let again = |id: &str| {
        w(then(ready(), (0..more).map(sent).collect()))
            .send_message(&send_msg("anybody", id), at(0))
    };
    assert_eq!(
        again(&format!("s{}", more - 1)).unwrap(),
        vec![],
        "a late repeat of a recent one is known"
    );
    assert_eq!(
        names(&again("s0").unwrap()),
        ["MessageSent"],
        "one from long ago is the platform's to know"
    );
}

#[test]
fn in_a_container_it_reaches_its_orchestrator_its_children_and_who_wrote_first_and_tells_it_whom_otherwise(
) {
    let r = w(in_container());
    assert_eq!(
        names(&r.send_message(&send_msg(BOSS, "s1"), at(0)).unwrap()),
        ["MessageSent"]
    );
    let events = r.send_message(&send_msg("stranger", "s2"), at(0)).unwrap();
    assert_eq!(names(&events), ["MessageAccepted"]);
    assert!(
        matches!(&events[0], WorkerEvent::MessageAccepted(m) if m.message.from == CTXLOOM && m.message.text.contains(BOSS) && !m.message.may_wake)
    );
    let wrote = then(in_container(), vec![accepted_ev(msg("m", "stranger"), 1)]);
    assert_eq!(
        names(
            &w(wrote)
                .send_message(&send_msg("stranger", "s3"), at(0))
                .unwrap()
        ),
        ["MessageSent"]
    );
    assert_eq!(
        w(then(ready(), vec![closed_ev()])).send_message(&send_msg("x", "s"), at(0)),
        Err(IsClosed {})
    );
}

fn child_cmd(name: &str) -> OpenChild {
    OpenChild {
        name: name.into(),
        role: "helper".into(),
        message: msg("task", "x"),
        title: "T".into(),
        commit: "abc".into(),
        same_directory: false,
        may_miss: true,
        role_exists: true,
    }
}

#[test]
fn a_child_is_wanted_with_kind_orchestrator_and_project_of_this_worker_not_of_the_agent() {
    let events = w(ready()).open_child(&child_cmd("k1"), at(7)).unwrap();
    let WorkerEvent::ChildWanted(c) = &events[0] else {
        panic!()
    };
    assert_eq!(
        (
            c.kind,
            c.orchestrator.as_str(),
            c.project.as_str(),
            c.message.from.as_str(),
            c.message.accepted
        ),
        (Kind::Child, NAME, "/work", NAME, at(7))
    );
    // The directory that the orchestrator works in, a worktree of its own here: the child's worktree starts from what is committed there.
    assert_eq!(c.directory, "/work/wt");
    assert_eq!(w(then(ready(), events)).children(), ["k1"]);
    let mut shared = child_cmd("k2");
    shared.same_directory = true;
    let WorkerEvent::ChildWanted(c) = &w(ready()).open_child(&shared, at(0)).unwrap()[0] else {
        panic!()
    };
    assert_eq!(c.directory, "/work/wt");
}

#[test]
fn a_child_is_refused_for_a_missing_role_and_while_closing() {
    let mut norole = child_cmd("k1");
    norole.role_exists = false;
    assert_eq!(
        w(ready()).open_child(&norole, at(0)),
        Err(NoSuchRole {}.into())
    );
    let closing = then(
        ready(),
        vec![CloseAsked {
            caller: person(),
            children: vec!["c".into()],
            until: at(1),
            name: NAME.to_owned(),
        }
        .into()],
    );
    assert_eq!(
        w(closing).open_child(&child_cmd("k1"), at(0)),
        Err(IsClosing {}.into())
    );
}

fn ask_cmd(id: &str, file: &str) -> AskPerson {
    AskPerson {
        id: id.into(),
        text: "which?".into(),
        choices: vec!["a".into(), "b".into()],
        change: Change {
            file: file.into(),
            old_id: "h1".into(),
            new_text: "new".into(),
            reason: "why".into(),
        },
    }
}

#[test]
fn a_question_is_asked_once_and_stays_open_with_no_time() {
    let events = w(parent()).ask(&ask_cmd("q1", "")).unwrap();
    let WorkerEvent::PersonAsked(a) = &events[0] else {
        panic!()
    };
    assert_eq!((a.what, a.until), (Asks::Question, Timestamp::UNIX_EPOCH));
    assert_eq!(
        w(then(parent(), events)).ask(&ask_cmd("q1", "")).unwrap(),
        vec![]
    );
}

#[test]
fn a_change_is_asked_for_only_for_a_file_in_the_worktree_of_the_worker() {
    let events = w(parent())
        .ask(&ask_cmd("c1", "/work/wt/CLAUDE.md"))
        .unwrap();
    assert!(
        matches!(&events[0], WorkerEvent::PersonAsked(a) if a.what == Asks::Change && a.change.file == "/work/wt/CLAUDE.md")
    );
    assert_eq!(
        w(parent()).ask(&ask_cmd("c2", "/etc/passwd")),
        Err(NotInItsWorktree {}.into())
    );
    assert_eq!(
        w(parent()).ask(&ask_cmd("c3", "/work/wt/../x")),
        Err(NotInItsWorktree {}.into())
    );
    let mut shared_events = vec![opened_ev(Kind::Child, "/work"), session_ev(1)];
    shared_events.extend(parent().into_iter().skip(4));
    let shared = w(shared_events);
    assert_eq!(
        shared.ask(&ask_cmd("c4", "/work/f")),
        Err(NotInItsWorktree {}.into()),
        "not its own worktree"
    );
}

#[test]
fn a_child_without_children_cannot_ask_and_a_persons_own_worker_can() {
    assert_eq!(
        w(ready()).ask(&ask_cmd("q1", "")),
        Err(NotFromAChild {}.into())
    );
    let own = w(vec![opened_ev(Kind::Own, "/work"), session_ev(1)]);
    assert_eq!(
        names(&own.ask(&ask_cmd("q1", "")).unwrap()),
        ["PersonAsked"]
    );
    // A change to a file in the directory that she works in, on the host.
    assert_eq!(
        names(&own.ask(&ask_cmd("c1", "/work/CLAUDE.md")).unwrap()),
        ["PersonAsked"]
    );
    assert_eq!(
        own.ask(&ask_cmd("c2", "/etc/passwd")),
        Err(NotInItsWorktree {}.into())
    );
}

#[test]
fn a_worktree_that_is_made_starts_the_first_session_which_sleeps_if_it_was_stopped_meanwhile() {
    let making = vec![
        opened_ev(Kind::Child, ""),
        accepted_ev(msg("first", BOSS), 0),
        WorktreeWanted {
            name: NAME.into(),
            project: "/work".into(),
            commit: "abc".into(),
        }
        .into(),
    ];
    let fact = RecordWorktreeMade {
        directory: "/work/wt".into(),
        branch: "b".into(),
        left_out: vec![".env".into()],
    };
    let events = w(making.clone()).worktree_made(&fact);
    assert_eq!(names(&events), ["WorktreeMade", "SessionWanted"]);
    let WorkerEvent::SessionWanted(s) = &events[1] else {
        panic!()
    };
    assert_eq!(
        (
            s.number,
            s.starts,
            s.opening.directory.as_str(),
            s.opening.own_directory,
            s.messages.len()
        ),
        (1, Starts::WithMessage, "/work/wt", true, 1)
    );
    let stopped = then(
        making.clone(),
        vec![WorkerStopped {
            session: 0,
            until: at(70),
            name: NAME.to_owned(),
        }
        .into()],
    );
    let events = w(stopped).worktree_made(&fact);
    assert!(
        matches!(&events[1], WorkerEvent::SessionWanted(s) if s.starts == Starts::Sleeps && s.until == at(70))
    );
    assert_eq!(
        w(then(making, events)).worktree_made(&fact),
        vec![],
        "told twice"
    );
}

#[test]
fn a_worktree_that_is_made_while_it_is_closing_closes_the_worker() {
    let making = vec![
        opened_ev(Kind::Child, ""),
        WorktreeWanted {
            name: NAME.into(),
            project: "/work".into(),
            commit: "abc".into(),
        }
        .into(),
        CloseAsked {
            caller: person(),
            children: vec![],
            until: at(9),
            name: NAME.to_owned(),
        }
        .into(),
    ];
    let events = w(making.clone()).worktree_made(&RecordWorktreeMade {
        directory: "/work/wt".into(),
        branch: "b".into(),
        left_out: vec![],
    });
    assert_eq!(names(&events), ["WorktreeMade", "WorkerClosed"]);
    let events = w(making).worktree_refused(&RecordWorktreeRefused {
        why: "no git".into(),
        todo: "init".into(),
    });
    assert_eq!(names(&events), ["WorktreeRefused", "WorkerClosed"]);
}

#[test]
fn a_worktree_that_is_refused_is_missing_until_it_is_made_and_a_fact_that_is_not_awaited_records_nothing(
) {
    let making = vec![
        opened_ev(Kind::Child, ""),
        WorktreeWanted {
            name: NAME.into(),
            project: "/work".into(),
            commit: "abc".into(),
        }
        .into(),
    ];
    let events = w(making.clone()).worktree_refused(&RecordWorktreeRefused {
        why: "no git".into(),
        todo: "init".into(),
    });
    assert_eq!(names(&events), ["WorktreeRefused"]);
    let state = w(then(making, events));
    assert!(state.rests());
    assert_eq!(
        w(ready()).worktree_refused(&RecordWorktreeRefused {
            why: "x".into(),
            todo: "y".into()
        }),
        vec![]
    );
}

#[test]
fn a_worktree_that_ends_is_told_after_the_close_only() {
    let fact = RecordWorktreeEnded {
        how: WorktreeHow::Removed,
        keeps: String::new(),
        why: String::new(),
    };
    assert_eq!(w(ready()).worktree_ended(&fact), vec![]);
    let events = w(then(ready(), vec![closed_ev()])).worktree_ended(&fact);
    assert!(
        matches!(&events[..], [WorkerEvent::WorktreeEnded(e)] if e.directory == "/work/wt" && e.how == WorktreeHow::Removed)
    );
    let kept = RecordWorktreeEnded {
        how: WorktreeHow::Kept,
        keeps: "unmerged work".into(),
        why: "dirty".into(),
    };
    assert!(
        matches!(&w(then(ready(), vec![closed_ev()])).worktree_ended(&kept)[..], [WorkerEvent::WorktreeEnded(e)] if e.keeps == "unmerged work")
    );
}

// ---- the store

#[test]
fn a_damaged_store_is_told_once_and_set_aside_it_passes_on_what_it_held() {
    let fact = RecordStoreDamaged {
        run: "r".into(),
        unreadable: "run.db".into(),
    };
    let events = w(ready()).store_damaged(&fact);
    assert_eq!(names(&events), ["StoreDamaged"]);
    let damaged = then(ready(), events);
    assert_eq!(w(damaged.clone()).store_damaged(&fact), vec![], "known");
    let held = then(damaged, vec![accepted_ev(msg("m1", BOSS), 0)]);
    let events = w(held.clone()).store_set_aside(&RecordStoreSetAside {
        r#where: "/old".into(),
        file: String::new(),
        why: String::new(),
    });
    assert_eq!(names(&events), ["StoreSetAside", "MessagesPassedOn"]);
    assert_eq!(
        w(ready()).store_set_aside(&RecordStoreSetAside {
            r#where: "/old".into(),
            file: String::new(),
            why: String::new(),
        }),
        vec![]
    );
}

// ---- RecordWorkerSetUp

fn set_up(program: &str, model: &str, image: &str) -> RecordWorkerSetUp {
    RecordWorkerSetUp {
        run: "r".into(),
        setup: Setup {
            program: program.into(),
            model: model.into(),
            effort: String::new(),
            permissions: String::new(),
            project_gave: vec![],
        },
        image: image.into(),
    }
}

#[test]
fn the_set_up_is_recorded_the_first_time_somewhere_else_and_for_a_model_that_was_switched_and_else_not(
) {
    let first = w(ready()).worker_set_up(&set_up("claude", "m", ""));
    assert_eq!(names(&first), ["WorkerSetUp"]);
    let given = then(ready(), first);
    assert_eq!(
        w(given.clone()).worker_set_up(&set_up("claude", "m", "")),
        vec![],
        "the same"
    );
    assert_eq!(
        names(&w(given.clone()).worker_set_up(&set_up("claude", "m", "img"))),
        ["WorkerSetUp"],
        "somewhere else"
    );
    assert_eq!(
        names(&w(given.clone()).worker_set_up(&set_up("", "n", ""))),
        ["WorkerSetUp"],
        "the model alone"
    );
    let after = then(
        given.clone(),
        w(given.clone()).worker_set_up(&set_up("", "n", "")),
    );
    assert_eq!(w(after).worker_set_up(&set_up("", "n", "")), vec![]);
}

#[test]
fn a_set_up_that_takes_a_reason_to_rest_off_is_recorded_and_passes_on_what_was_held() {
    let base = then(
        ready(),
        vec![WorkerSetUp {
            run: "r".into(),
            setup: Setup {
                program: "claude".into(),
                model: "m".into(),
                ..Setup::default()
            },
            image: String::new(),
        }
        .into()],
    );
    let halted = then(
        base.clone(),
        vec![
            halted_ev(HaltWhy::GivenUp),
            accepted_ev(msg("m1", "child"), 1),
        ],
    );
    let events = w(halted.clone()).worker_set_up(&set_up("claude", "m", ""));
    assert_eq!(names(&events), ["WorkerSetUp"]);
    assert!(!w(then(halted, events)).rests());
    let asked = then(base, vec![host_asked_ev()]);
    let events = w(asked.clone()).worker_set_up(&set_up("claude", "m", ""));
    assert_eq!(names(&events), ["WorkerSetUp"]);
    assert!(!w(then(asked, events)).rests());
}

// ---- RecordStartRefused, RecordSessionGivenUp

fn refused_fact(allow: bool) -> RecordStartRefused {
    RecordStartRefused {
        run: "brisk-copper-moth.1.1".into(),
        why: RefusedWhy::NeedsTheHost,
        detail: "say yes".into(),
        yes_would_allow: allow,
        until: at(100 + 300),
    }
}

#[test]
fn a_start_that_a_yes_would_allow_asks_the_person_once_and_else_the_worker_halts() {
    let events = w(ready()).start_refused(&refused_fact(true));
    let WorkerEvent::PersonAsked(a) = &events[0] else {
        panic!()
    };
    assert_eq!(
        (a.what, a.until, a.name.as_str()),
        (Asks::Host, at(400), NAME)
    );
    let asked = then(ready(), events);
    assert_eq!(
        w(asked).start_refused(&refused_fact(true)),
        vec![],
        "that question is open"
    );
    let events = w(ready()).start_refused(&refused_fact(false));
    assert!(
        matches!(&events[..], [WorkerEvent::WorkerHalted(h)] if h.why == HaltWhy::Refused && h.detail == "say yes")
    );
}

#[test]
fn a_session_given_up_halts_the_worker_and_an_old_agent_that_still_runs_counts_the_session_again() {
    let fact = RecordSessionGivenUp {
        run: "r".into(),
        since: at(5),
        tries: 7,
        cause: "crash".into(),
        unsettled: false,
        r#where: String::new(),
    };
    let events = w(ready()).session_given_up(&fact);
    assert!(
        matches!(&events[..], [WorkerEvent::WorkerHalted(h)] if h.why == HaltWhy::GivenUp && h.tries == 7 && h.since == at(5))
    );
    let old = RecordSessionGivenUp {
        unsettled: true,
        r#where: "pid 7".into(),
        ..fact
    };
    let events = w(then(
        ready(),
        vec![ClearAsked {
            session: 1,
            name: NAME.to_owned(),
        }
        .into()],
    ))
    .session_given_up(&old);
    assert!(
        matches!(&events[..], [WorkerEvent::WorkerHalted(h)] if h.why == HaltWhy::OldAgentRuns && h.r#where == "pid 7")
    );
    let after = w(then(
        then(
            ready(),
            vec![ClearAsked {
                session: 1,
                name: NAME.to_owned(),
            }
            .into()],
        ),
        events,
    ));
    assert!(!after.awaits_session(), "no next one is awaited");
}

// ---- RecordSessionEnded

fn ended_fact(session: u32, never: Vec<Message>, goes_on: &str) -> RecordSessionEnded {
    RecordSessionEnded {
        session,
        never_handed: never,
        run_goes_on: goes_on.into(),
    }
}

#[test]
fn the_end_of_the_present_session_wants_the_next_with_what_was_held_and_never_handed() {
    let given = then(
        ready(),
        vec![
            ClearAsked {
                session: 1,
                name: NAME.to_owned(),
            }
            .into(),
            accepted_ev(msg("held", BOSS), 0),
        ],
    );
    let events =
        w(given.clone()).session_ended(&ended_fact(1, vec![msg("never", BOSS)], ""), at(0));
    assert_eq!(names(&events), ["SessionWanted"]);
    let WorkerEvent::SessionWanted(s) = &events[0] else {
        panic!()
    };
    assert_eq!(
        (s.number, s.starts, s.messages.len(), s.title.as_str()),
        (2, Starts::WithMessage, 2, "")
    );
    // The one that was never handed to the session is older than the one that came after it.
    let ids: Vec<_> = s.messages.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["never", "held"]);
    assert_eq!(s.opening.name, "brisk-copper-moth.2");
    let after = w(then(given, events));
    assert_eq!(
        (after.session(), after.awaits_session(), after.held()),
        (2, false, vec![])
    );
}

#[test]
fn a_session_after_a_typed_clear_names_the_run_that_goes_on_and_sleeps_if_stopped() {
    let stopped = then(ready(), vec![stopped_ev()]);
    let events = w(stopped).session_ended(&ended_fact(1, vec![], "brisk-copper-moth.2.1"), at(0));
    assert!(
        matches!(&events[0], WorkerEvent::SessionWanted(s) if s.starts == Starts::Sleeps && s.run_goes_on == "brisk-copper-moth.2.1" && s.until == at(50))
    );
}

#[test]
fn the_end_of_a_session_while_closing_closes_the_worker_or_ends_the_session_that_goes_on() {
    let closing = then(
        ready(),
        vec![
            CloseAsked {
                caller: person(),
                children: vec![],
                until: at(9),
                name: NAME.to_owned(),
            }
            .into(),
            SessionEndWanted {
                session: 1,
                until: at(9),
                name: NAME.to_owned(),
            }
            .into(),
        ],
    );
    let events =
        w(closing.clone()).session_ended(&ended_fact(1, vec![msg("never", "alice")], ""), at(0));
    assert_eq!(names(&events), ["WorkerClosed"]);
    assert!(matches!(&events[0], WorkerEvent::WorkerClosed(c) if c.senders == ["alice"]));
    let events = w(closing).session_ended(&ended_fact(1, vec![], "brisk-copper-moth.2.1"), at(0));
    assert_eq!(names(&events), ["SessionWanted", "SessionEndWanted"]);
    assert!(
        matches!(&events[1], WorkerEvent::SessionEndWanted(e) if e.session == 2 && e.until == at(9))
    );
}

#[test]
fn the_end_of_an_earlier_session_passes_its_messages_on_and_a_closed_worker_records_nothing() {
    let given = then(ready(), vec![session_ev(2)]);
    let events = w(given).session_ended(&ended_fact(1, vec![msg("never", BOSS)], ""), at(0));
    assert!(matches!(&events[..], [WorkerEvent::MessagesPassedOn(p)] if p.session == 2));
    assert_eq!(
        w(ready()).session_ended(&ended_fact(0, vec![], ""), at(0)),
        vec![]
    );
    assert_eq!(
        w(then(ready(), vec![closed_ev()])).session_ended(&ended_fact(1, vec![], ""), at(0)),
        vec![]
    );
}

// ---- returned messages, turned down

#[test]
fn messages_that_a_session_returned_go_to_a_newer_session_or_are_held_or_turned_down_if_closed() {
    let two = then(ready(), vec![session_ev(2)]);
    let fact = RecordMessagesReturned {
        session: 1,
        messages: vec![msg("a", BOSS)],
    };
    assert!(
        matches!(&w(two).messages_returned(&fact)[..], [WorkerEvent::MessagesPassedOn(p)] if p.session == 2)
    );
    let present = w(ready()).messages_returned(&fact);
    assert!(matches!(&present[..], [WorkerEvent::MessagesPassedOn(p)] if p.session == 0));
    let closed = w(then(ready(), vec![closed_ev()])).messages_returned(&fact);
    assert!(
        matches!(&closed[..], [WorkerEvent::MessageTurnedDown(t)] if t.id == "a" && t.sender == BOSS)
    );
    assert_eq!(
        w(ready()).messages_returned(&RecordMessagesReturned {
            session: 1,
            messages: vec![]
        }),
        vec![]
    );
}

#[test]
fn a_message_that_the_session_turned_down_is_told_to_its_sender() {
    let events = w(ready()).message_turned_down(&RecordMessageTurnedDown {
        message: msg("a", "alice"),
        why: TurnDownWhy::TooMuchWaiting,
    });
    assert_eq!(
        events,
        vec![MessageTurnedDown {
            id: "a".into(),
            sender: "alice".into(),
            why: TurnDownWhy::TooMuchWaiting,
            name: NAME.into()
        }
        .into()]
    );
}

// ---- the person's answers

fn answer(id: &str, answer: &str) -> RecordPersonAnswered {
    RecordPersonAnswered {
        id: id.into(),
        answer: answer.into(),
        who: "alice".into(),
    }
}

#[test]
fn a_yes_for_the_host_is_kept_until_a_stop_passes_on_what_was_held_and_a_no_halts() {
    let asked = then(
        ready(),
        vec![host_asked_ev(), accepted_ev(msg("m1", BOSS), 0)],
    );
    let events = w(asked.clone()).person_answered(&answer("host:1", "yes"), at(0));
    assert_eq!(names(&events), ["PersonAnswered", "MessagesPassedOn"]);
    assert!(
        matches!(&events[0], WorkerEvent::PersonAnswered(a) if a.what == Asks::Host && a.session == 1 && !a.held)
    );
    let after = w(then(asked.clone(), events));
    assert!(!after.rests());
    let events = w(asked.clone()).person_answered(&answer("host:1", "no"), at(0));
    assert_eq!(names(&events), ["PersonAnswered", "WorkerHalted"]);
    assert_eq!(
        w(then(
            asked,
            vec![PersonAnswered {
                id: "host:1".into(),
                answer: "yes".into(),
                who: "a".into(),
                what: Asks::Host,
                session: 1,
                held: false,
                directory: String::new(),
                change: no_change(),
                name: NAME.to_owned(),
            }
            .into()]
        ))
        .person_answered(&answer("host:1", "yes"), at(0)),
        vec![],
        "answered already"
    );
}

#[test]
fn a_yes_for_the_host_while_something_else_holds_says_so_and_a_yes_stops_with_a_stop() {
    let asked = then(ready(), vec![refused_ev(), host_asked_ev()]);
    let events = w(asked).person_answered(&answer("host:1", "yes"), at(0));
    assert!(matches!(&events[0], WorkerEvent::PersonAnswered(a) if a.held));
    let kept = then(
        ready(),
        vec![
            host_asked_ev(),
            PersonAnswered {
                id: "host:1".into(),
                answer: "yes".into(),
                who: "a".into(),
                what: Asks::Host,
                session: 1,
                held: false,
                directory: String::new(),
                change: no_change(),
                name: NAME.to_owned(),
            }
            .into(),
        ],
    );
    let stopped = then(kept, vec![stopped_ev()]);
    let events = w(stopped)
        .resume(&ResumeWorker { may_miss: false })
        .unwrap();
    assert!(
        matches!(&events[0], WorkerEvent::WorkerResumed(r) if !r.yes),
        "a stop ends the yes"
    );
}

#[test]
fn an_answer_to_a_question_is_told_to_its_agent_and_a_change_that_was_agreed_goes_to_the_reactor() {
    let asked = then(parent(), w(parent()).ask(&ask_cmd("q1", "")).unwrap());
    let events = w(asked).person_answered(&answer("q1", "b"), at(4));
    assert_eq!(names(&events), ["PersonAnswered", "MessageAccepted"]);
    assert!(
        matches!(&events[1], WorkerEvent::MessageAccepted(m) if m.message.from == CTXLOOM && m.message.text == "b" && m.session == 1)
    );
    let change = then(
        parent(),
        w(parent())
            .ask(&ask_cmd("c1", "/work/wt/CLAUDE.md"))
            .unwrap(),
    );
    let events = w(change.clone()).person_answered(&answer("c1", "yes"), at(4));
    assert_eq!(names(&events), ["PersonAnswered"]);
    assert!(
        matches!(&events[0], WorkerEvent::PersonAnswered(a) if a.what == Asks::Change && a.directory == "/work/wt" && a.change.file == "/work/wt/CLAUDE.md" && a.change.old_id == "h1")
    );
    let events = w(change).person_answered(&answer("c1", "no"), at(4));
    assert_eq!(names(&events), ["PersonAnswered", "MessageAccepted"]);
    assert_eq!(
        w(parent()).person_answered(&answer("nothing", "yes"), at(0)),
        vec![]
    );
}

#[test]
fn a_change_that_was_made_is_told_once() {
    let fact = RecordChangeMade {
        id: "c1".into(),
        written: true,
        why: String::new(),
    };
    let events = w(ready()).change_made(&fact, at(3));
    assert_eq!(names(&events), ["MessageAccepted"]);
    assert_eq!(w(then(ready(), events)).change_made(&fact, at(4)), vec![]);
    let not_written = w(ready()).change_made(
        &RecordChangeMade {
            id: "c2".into(),
            written: false,
            why: String::new(),
        },
        at(3),
    );
    assert!(
        matches!(&not_written[0], WorkerEvent::MessageAccepted(m) if m.message.text.contains("not written"))
    );
}

#[test]
fn an_entry_is_dismissed_also_after_the_close() {
    let fact = RecordEntryDismissed { entry: "e1".into() };
    assert_eq!(
        w(ready()).entry_dismissed(&fact),
        vec![EntryDismissed { entry: "e1".into() }.into()]
    );
    assert_eq!(
        w(then(ready(), vec![closed_ev()]))
            .entry_dismissed(&fact)
            .len(),
        1
    );
}

#[test]
fn a_child_that_was_not_opened_comes_off_the_family_and_its_agent_is_told_a_repeat_is_nothing() {
    let given = then(
        ready(),
        w(ready()).open_child(&child_cmd("k1"), at(0)).unwrap(),
    );
    let fact = RecordChildNotOpened {
        child: "k1".into(),
        why: "no such role".into(),
    };
    let events = w(given.clone()).child_not_opened(&fact, at(3));
    assert_eq!(names(&events), ["ChildNotOpened", "MessageAccepted"]);
    assert!(w(then(given, events.clone())).children().is_empty());
    assert_eq!(w(ready()).child_not_opened(&fact, at(3)), vec![]);
}

#[test]
fn news_from_another_worker_is_told_to_the_agent_and_a_closed_worker_takes_none() {
    let fact = RecordNews {
        about: "k1".into(),
        what: "was given up".into(),
        todo: "resume it".into(),
        id: "n1".into(),
    };
    let events = w(ready()).news_fact(&fact, at(3));
    assert!(
        matches!(&events[..], [WorkerEvent::MessageAccepted(m)] if m.message.text.contains("k1") && m.message.from == CTXLOOM)
    );
    assert_eq!(w(then(ready(), events)).news_fact(&fact, at(4)), vec![]);
    assert_eq!(
        w(then(ready(), vec![closed_ev()])).news_fact(&fact, at(3)),
        vec![]
    );
}

// ---- the alarms

#[test]
fn the_close_alarm_fails_while_children_are_waited_for_and_else_delays_the_close_and_sets_itself_again(
) {
    let child = ChildWanted {
        name: "k1".into(),
        role: "r".into(),
        message: msg("o", NAME),
        title: String::new(),
        commit: String::new(),
        same_directory: false,
        may_miss: false,
        kind: Kind::Child,
        orchestrator: NAME.into(),
        orchestrator_in_container: false,
        project: String::new(),
        directory: String::new(),
    };
    let waiting = then(
        ready(),
        vec![
            child.into(),
            CloseAsked {
                caller: person(),
                children: vec!["k1".into()],
                until: at(100),
                name: NAME.to_owned(),
            }
            .into(),
        ],
    );
    let events = w(waiting.clone()).alarm_at("close", at(100));
    assert!(
        matches!(&events[..], [WorkerEvent::CloseFailed(f)] if f.children == ["k1"] && f.caller == person())
    );
    assert_eq!(
        w(then(waiting, events)).alarm_at("close", at(100)),
        vec![],
        "it is not closing any more"
    );
    let asked = then(
        ready(),
        vec![
            CloseAsked {
                caller: person(),
                children: vec![],
                until: at(100),
                name: NAME.to_owned(),
            }
            .into(),
            SessionEndWanted {
                session: 1,
                until: at(100),
                name: NAME.to_owned(),
            }
            .into(),
        ],
    );
    let events = w(asked.clone()).alarm_at("close", at(100));
    assert!(
        matches!(&events[..], [WorkerEvent::CloseDelayed(d)] if d.session == 1 && d.until == at(100 + CLOSE_RETRY as i64))
    );
    let again = then(asked, events);
    assert_eq!(
        w(again.clone()).alarm_at("close", at(100)),
        vec![],
        "an alarm that was set again"
    );
    assert_eq!(
        names(&w(again).alarm_at("close", at(100 + CLOSE_RETRY as i64))),
        ["CloseDelayed"]
    );
    assert_eq!(
        w(ready()).alarm_at("close", at(100)),
        vec![],
        "it does not close"
    );
}

#[test]
fn the_person_alarm_declines_the_question_for_the_host_and_halts_and_counts_no_more_after_the_answer(
) {
    let asked = then(parent(), vec![host_asked_ev()]);
    let events = w(asked.clone()).alarm_at("person:host:1", at(900));
    assert_eq!(names(&events), ["PersonAnswered", "WorkerHalted"]);
    assert!(matches!(&events[0], WorkerEvent::PersonAnswered(a) if a.answer == "declined"));
    assert_eq!(w(asked.clone()).alarm_at("person:host:1", at(899)), vec![]);
    assert_eq!(
        w(then(asked, events)).alarm_at("person:host:1", at(900)),
        vec![]
    );
    let question = then(parent(), w(parent()).ask(&ask_cmd("q1", "")).unwrap());
    assert_eq!(
        w(question).alarm_at("person:q1", at(0)),
        vec![],
        "a question stays open and has no alarm"
    );
}

// ---- the table of folds and the generated handlers

#[test]
fn the_generated_trait_returns_what_the_decision_records() {
    let ctx = Context::default();
    let emits = w(ready())
        .send_to_worker(&send_cmd("m1", PERSON), &ctx)
        .unwrap();
    assert!(matches!(emits, SendToWorkerEmits::Each(v) if v.len() == 1));
}

#[test]
fn the_catalog_has_a_message_for_every_refusal_and_no_other() {
    assert_eq!(
        angzarr_embedded::coded_diagnostic::catalog::check(EN_US.0, EN_US.1, &diagnostic_samples()),
        vec![]
    );
}

// ---- the review of 29 December: each finding by its number

#[test]
fn finding_4_a_stop_while_the_next_session_is_awaited_names_the_session_that_lives() {
    let given = then(
        ready(),
        vec![ClearAsked {
            session: 1,
            name: NAME.to_owned(),
        }
        .into()],
    );
    let events = w(given)
        .stop(&StopWorker {
            caller: person(),
            until: at(50),
        })
        .unwrap();
    assert_eq!(
        events,
        vec![WorkerStopped {
            session: 1,
            until: at(50),
            name: NAME.to_owned(),
        }
        .into()]
    );
}

#[test]
fn finding_8_a_resume_before_there_is_a_session_makes_the_first_one_start_at_once() {
    let making = vec![
        opened_ev(Kind::Own, ""),
        WorktreeWanted {
            name: NAME.into(),
            project: "/work".into(),
            commit: "abc".into(),
        }
        .into(),
    ];
    let events = w(making.clone())
        .resume(&ResumeWorker { may_miss: false })
        .unwrap();
    assert!(matches!(&events[0], WorkerEvent::WorkerResumed(r) if r.session == 0));
    let after = then(making, events);
    let made = w(after.clone()).worktree_made(&RecordWorktreeMade {
        directory: "/work/wt".into(),
        branch: "b".into(),
        left_out: vec![],
    });
    assert!(matches!(&made[1], WorkerEvent::SessionWanted(s) if s.starts == Starts::AtOnce));
    // A stop in between takes the wish back.
    let stopped = then(
        after,
        vec![WorkerStopped {
            session: 0,
            until: at(9),
            name: NAME.to_owned(),
        }
        .into()],
    );
    let made = w(stopped).worktree_made(&RecordWorktreeMade {
        directory: "/work/wt".into(),
        branch: "b".into(),
        left_out: vec![],
    });
    assert!(matches!(&made[1], WorkerEvent::SessionWanted(s) if s.starts == Starts::Sleeps));
}

#[test]
fn finding_8_a_resume_while_a_clear_waits_starts_the_next_session_at_once() {
    let awaiting = then(
        ready(),
        vec![
            ClearAsked {
                session: 1,
                name: NAME.to_owned(),
            }
            .into(),
            stopped_ev(),
        ],
    );
    let events = w(awaiting.clone())
        .resume(&ResumeWorker { may_miss: false })
        .unwrap();
    let ended = w(then(awaiting, events)).session_ended(&ended_fact(1, vec![], ""), at(0));
    assert!(matches!(&ended[0], WorkerEvent::SessionWanted(s) if s.starts == Starts::AtOnce));
}

#[test]
fn finding_13_while_children_are_waited_for_a_session_that_ends_is_followed_by_the_next_and_the_last_child_ends_it(
) {
    let child = ChildWanted {
        name: "k1".into(),
        role: "r".into(),
        message: msg("o", NAME),
        title: String::new(),
        commit: String::new(),
        same_directory: false,
        may_miss: false,
        kind: Kind::Child,
        orchestrator: NAME.into(),
        orchestrator_in_container: false,
        project: String::new(),
        directory: String::new(),
    };
    let given = then(
        ready(),
        vec![
            child.into(),
            ClearAsked {
                session: 1,
                name: NAME.to_owned(),
            }
            .into(),
            CloseAsked {
                caller: person(),
                children: vec!["k1".into()],
                until: at(100),
                name: NAME.to_owned(),
            }
            .into(),
        ],
    );
    let ended = w(given.clone()).session_ended(&ended_fact(1, vec![], ""), at(0));
    assert_eq!(names(&ended), ["SessionWanted"]);
    assert!(matches!(&ended[0], WorkerEvent::SessionWanted(s) if s.starts == Starts::Sleeps));
    let last = w(then(given, ended)).child_closed(&RecordChildClosed { child: "k1".into() });
    assert_eq!(names(&last), ["ChildClosed", "SessionEndWanted"]);
    assert!(matches!(&last[1], WorkerEvent::SessionEndWanted(e) if e.session == 2));
}

#[test]
fn finding_14_a_close_that_overtakes_a_slow_worktree_names_no_session() {
    let making = vec![
        opened_ev(Kind::Child, ""),
        WorktreeWanted {
            name: NAME.into(),
            project: "/work".into(),
            commit: "abc".into(),
        }
        .into(),
        CloseAsked {
            caller: person(),
            children: vec![],
            until: at(100),
            name: NAME.to_owned(),
        }
        .into(),
    ];
    let events = w(making).alarm("close", at(100), at(100));
    assert!(matches!(&events[..], [WorkerEvent::CloseDelayed(d)] if d.session == 0 && d.first));
}

#[test]
fn nothing_is_recorded_for_a_worker_that_was_never_opened() {
    let r = w(vec![]);
    assert_eq!(
        r.send_to(&send_cmd("m", PERSON), at(0)),
        Err(NoSuchWorker {}.into())
    );
    assert_eq!(
        r.close(&close_cmd(person(), false)),
        Err(NoSuchWorker {}.into())
    );
    assert_eq!(
        r.news_fact(
            &RecordNews {
                about: "x".into(),
                what: "y".into(),
                todo: "z".into(),
                id: "n".into()
            },
            at(0)
        ),
        vec![]
    );
    assert_eq!(r.person_answered(&answer("q", "yes"), at(0)), vec![]);
    assert_eq!(r.worker_set_up(&set_up("claude", "m", "")), vec![]);
}

#[test]
fn a_child_that_was_not_opened_is_no_longer_waited_for_by_a_close() {
    let child = ChildWanted {
        name: "k1".into(),
        role: "r".into(),
        message: msg("o", NAME),
        title: String::new(),
        commit: String::new(),
        same_directory: false,
        may_miss: false,
        kind: Kind::Child,
        orchestrator: NAME.into(),
        orchestrator_in_container: false,
        project: String::new(),
        directory: String::new(),
    };
    let given = then(
        ready(),
        vec![
            child.into(),
            CloseAsked {
                caller: person(),
                children: vec!["k1".into()],
                until: at(100),
                name: NAME.to_owned(),
            }
            .into(),
        ],
    );
    let events = w(given).child_not_opened(
        &RecordChildNotOpened {
            child: "k1".into(),
            why: "no role".into(),
        },
        at(0),
    );
    assert_eq!(
        names(&events),
        ["ChildNotOpened", "SessionEndWanted", "MessageAccepted"]
    );
}

#[test]
fn a_question_for_the_host_is_not_asked_of_a_worker_that_was_stopped_meanwhile_and_the_time_comes_with_the_fact(
) {
    let stopped = then(ready(), vec![stopped_ev()]);
    let events = w(stopped).start_refused(&refused_fact(true));
    assert!(
        matches!(&events[..], [WorkerEvent::WorkerHalted(h)] if h.refused == RefusedWhy::NeedsTheHost)
    );
}

#[test]
fn a_store_that_is_set_aside_says_that_an_open_question_still_holds() {
    let given = then(
        ready(),
        vec![
            StoreDamaged {
                run: "r".into(),
                unreadable: "x".into(),
                name: NAME.into(),
                orchestrator: BOSS.into(),
                why: String::new(),
            }
            .into(),
            host_asked_ev(),
        ],
    );
    let events = w(given).store_set_aside(&RecordStoreSetAside {
        r#where: "/old".into(),
        file: String::new(),
        why: String::new(),
    });
    assert!(matches!(&events[0], WorkerEvent::StoreSetAside(s) if s.still_waits));
}

#[test]
fn a_close_that_is_found_late_is_tried_again_from_the_moment_of_finding_it() {
    let asked = then(
        ready(),
        vec![
            CloseAsked {
                caller: person(),
                children: vec![],
                until: at(100),
                name: NAME.to_owned(),
            }
            .into(),
            SessionEndWanted {
                session: 1,
                until: at(100),
                name: NAME.to_owned(),
            }
            .into(),
        ],
    );
    let events = w(asked.clone()).alarm("close", at(100), at(100 + 8 * 3600));
    assert!(
        matches!(&events[..], [WorkerEvent::CloseDelayed(d)] if d.until == at(100 + 8 * 3600 + CLOSE_RETRY as i64) && d.first)
    );
    let again = then(asked, events);
    let next = w(again).alarm(
        "close",
        at(100 + 8 * 3600 + CLOSE_RETRY as i64),
        at(100 + 8 * 3600 + CLOSE_RETRY as i64),
    );
    assert!(
        matches!(&next[..], [WorkerEvent::CloseDelayed(d)] if !d.first),
        "the person is told the first time only"
    );
}
