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
        place: 0,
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
        name: NAME.into(),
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
        run: String::new(),
        start: false,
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
        project: "/work".into(),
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
        (state.session(), state.owed()),
        (0, vec!["first".to_owned()])
    );
}

#[test]
fn a_worker_that_needs_no_worktree_gets_its_first_session_at_once_which_starts_for_the_message_it_owes(
) {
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
        (s.number, s.starts, s.title.as_str()),
        (1, Starts::WithMessage, "Fix")
    );
    assert_eq!(s.opening.name, "brisk-copper-moth.1");
    let state = w(events);
    assert_eq!(
        (state.session(), state.owed()),
        (1, vec!["first".to_owned()])
    );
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
fn what_holds_the_worker_asks_for_no_start_and_a_waking_message_makes_a_missing_directory_first() {
    // The worktree is missing: messages are held, and a waking message makes the directory first.
    let missing = then(ready(), vec![refused_ev()]);
    let events = w(missing.clone())
        .send_to(&send_cmd("m1", PERSON), at(0))
        .unwrap();
    assert_eq!(names(&events), ["MessageAccepted", "WorktreeWanted"]);
    assert!(matches!(&events[0], WorkerEvent::MessageAccepted(m) if !m.start));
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
    assert!(matches!(&events[0], WorkerEvent::MessageAccepted(m) if !m.start));
}

#[test]
fn a_message_while_the_next_session_is_awaited_or_the_store_is_damaged_stays_owed() {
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
    assert_eq!(w(given.clone()).owed(), ["held"]);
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
                problem: String::new(),
            }
            .into(),
            accepted_ev(msg("held", BOSS), 0),
        ],
    );
    assert_eq!(w(damaged).owed(), ["held"]);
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
            problem: String::new(),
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
            problem: String::new(),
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
            problem: String::new(),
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
                problem: String::new(),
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
fn a_message_of_the_agent_over_the_limit_is_refused_at_once_whoever_it_is_for() {
    let big = |to: &str, n: usize| SendMessage {
        text: "x".repeat(n),
        ..send_msg(to, "s1")
    };
    let refused = Err(MessageTooLarge {
        size: MESSAGE_LIMIT as u64 + 1,
        limit: MESSAGE_LIMIT as u64,
    }
    .into());
    for r in [w(ready()), w(in_container())] {
        assert_eq!(
            r.send_message(&big(BOSS, MESSAGE_LIMIT + 1), at(0)),
            refused
        );
        // Not within reach is told to the agent as a message; too large is refused before that is asked.
        assert_eq!(
            r.send_message(&big("stranger", MESSAGE_LIMIT + 1), at(0)),
            refused
        );
        assert!(r.send_message(&big(BOSS, MESSAGE_LIMIT), at(0)).is_ok());
    }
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
        Err(IsClosed {}.into())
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
        ),
        (1, Starts::WithMessage, "/work/wt", true)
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
fn a_damaged_store_is_told_once_and_set_aside_the_next_run_is_passed_what_it_held() {
    let fact = RecordStoreDamaged {
        run: "r".into(),
        unreadable: "run.db".into(),
        problem: String::new(),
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
    assert_eq!(names(&events), ["StoreSetAside"]);
    // For the policy: the run whose store it was, which the session compares with its last run.
    assert!(matches!(&events[0], WorkerEvent::StoreSetAside(a) if a.run == "r"));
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

fn ended_fact(session: u32, goes_on: &str) -> RecordSessionEnded {
    RecordSessionEnded {
        session,
        run_goes_on: goes_on.into(),
    }
}

#[test]
fn the_end_of_the_present_session_wants_the_next_which_starts_with_a_message_when_one_is_owed() {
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
    let events = w(given.clone()).session_ended(&ended_fact(1, ""), at(0));
    assert_eq!(names(&events), ["SessionWanted"]);
    let WorkerEvent::SessionWanted(s) = &events[0] else {
        panic!()
    };
    assert_eq!(
        (s.number, s.starts, s.title.as_str()),
        (2, Starts::WithMessage, "")
    );
    assert_eq!(s.opening.name, "brisk-copper-moth.2");
    let after = w(then(given, events));
    assert_eq!(
        (after.session(), after.awaits_session(), after.owed()),
        (2, false, vec!["held".to_owned()]),
        "the messages stay owed: the run gets them"
    );
}

#[test]
fn a_session_after_a_typed_clear_names_the_run_that_goes_on_and_sleeps_if_stopped() {
    let stopped = then(ready(), vec![stopped_ev()]);
    let events = w(stopped).session_ended(&ended_fact(1, "brisk-copper-moth.2.1"), at(0));
    assert!(
        matches!(&events[0], WorkerEvent::SessionWanted(s) if s.starts == Starts::Sleeps && s.run_goes_on == "brisk-copper-moth.2.1" && s.until == at(50))
    );
    assert_eq!(events.len(), 1, "stopped: nothing is passed on");
}

#[test]
fn the_end_of_a_session_while_closing_closes_the_worker_or_ends_the_session_that_goes_on() {
    let closing = then(
        ready(),
        vec![
            accepted_ev(msg("never", "alice"), 0),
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
    let events = w(closing.clone()).session_ended(&ended_fact(1, ""), at(0));
    assert_eq!(names(&events), ["WorkerClosed"]);
    assert!(matches!(&events[0], WorkerEvent::WorkerClosed(c) if c.senders == ["alice"]));
    let events = w(closing).session_ended(&ended_fact(1, "brisk-copper-moth.2.1"), at(0));
    assert_eq!(names(&events), ["SessionWanted", "SessionEndWanted"]);
    assert!(
        matches!(&events[1], WorkerEvent::SessionEndWanted(e) if e.session == 2 && e.until == at(9))
    );
}

#[test]
fn the_end_of_an_earlier_session_records_nothing_and_neither_does_a_closed_worker() {
    let given = then(ready(), vec![session_ev(2)]);
    assert_eq!(w(given).session_ended(&ended_fact(1, ""), at(0)), vec![]);
    assert_eq!(w(ready()).session_ended(&ended_fact(0, ""), at(0)), vec![]);
    assert_eq!(
        w(then(ready(), vec![closed_ev()])).session_ended(&ended_fact(1, ""), at(0)),
        vec![]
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
fn a_yes_for_the_host_is_kept_until_a_stop_and_a_no_halts() {
    let asked = then(
        ready(),
        vec![host_asked_ev(), accepted_ev(msg("m1", BOSS), 0)],
    );
    let events = w(asked.clone()).person_answered(&answer("host:1", "yes"), at(0));
    assert_eq!(names(&events), ["PersonAnswered"]);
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
fn a_change_that_was_made_is_told() {
    let fact = RecordChangeMade {
        id: "c1".into(),
        written: true,
        why: String::new(),
    };
    let events = w(ready()).change_made(&fact, at(3));
    assert_eq!(names(&events), ["MessageAccepted"]);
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
    let ended = w(then(awaiting, events)).session_ended(&ended_fact(1, ""), at(0));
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
    let ended = w(given.clone()).session_ended(&ended_fact(1, ""), at(0));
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
                problem: String::new(),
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

// ---- the one mailbox: what the worker owes, and to which run it goes

fn passed(id: &str, before: bool) -> Passed {
    Passed {
        message: msg(id, BOSS),
        passed_before: before,
    }
}

fn passed_on_ev(run: &str, ids: &[&str]) -> WorkerEvent {
    MessagesPassedOn {
        name: NAME.to_owned(),
        run: run.to_owned(),
        messages: ids.iter().map(|id| passed(id, false)).collect(),
    }
    .into()
}

fn up_fact(run: &str) -> RecordWorkerSetUp {
    RecordWorkerSetUp {
        run: run.into(),
        setup: Setup {
            program: "claude".into(),
            model: "m".into(),
            effort: String::new(),
        },
        image: String::new(),
    }
}

fn up_ev(run: &str) -> WorkerEvent {
    WorkerSetUp {
        run: run.into(),
        setup: up_fact(run).setup,
        image: String::new(),
    }
    .into()
}

fn owing(ids: &[&str]) -> Vec<WorkerEvent> {
    ids.iter().map(|id| accepted_ev(msg(id, BOSS), 0)).collect()
}

fn accepted_of(events: &[WorkerEvent]) -> &MessageAccepted {
    events
        .iter()
        .find_map(|e| match e {
            WorkerEvent::MessageAccepted(m) => Some(m),
            _ => None,
        })
        .expect("a message was accepted")
}

#[test]
fn a_message_with_no_run_asks_for_a_start_and_one_for_a_present_run_goes_to_it() {
    let events = w(ready()).send_to(&send_cmd("m1", PERSON), at(9)).unwrap();
    let m = accepted_of(&events);
    assert_eq!(
        (m.run.as_str(), m.start, m.session),
        ("", true, 1),
        "no run yet: the session is asked to start"
    );
    let running = then(
        ready(),
        vec![
            up_ev("brisk-copper-moth.1.1"),
            passed_on_ev("brisk-copper-moth.1.1", &[]),
        ],
    );
    let events = w(running).send_to(&send_cmd("m2", PERSON), at(9)).unwrap();
    let m = accepted_of(&events);
    assert_eq!((m.run.as_str(), m.start), ("brisk-copper-moth.1.1", false));
}

#[test]
fn what_rests_the_worker_or_is_waited_for_asks_for_no_start() {
    // Stopped, and the message does not wake; the person's own worker; a clear that is waited for; a host question.
    let stopped = then(ready(), vec![stopped_ev()]);
    let events = w(stopped).send_to(&send_cmd("m", "child"), at(0)).unwrap();
    assert!(!accepted_of(&events).start);
    let own = w(vec![opened_ev(Kind::Own, "/work"), session_ev(1)]);
    let events = own.send_to(&send_cmd("m", PERSON), at(0)).unwrap();
    assert!(
        !accepted_of(&events).start,
        "a person's own worker is started by a resume only"
    );
    let clearing = then(
        ready(),
        vec![ClearAsked {
            session: 1,
            name: NAME.to_owned(),
        }
        .into()],
    );
    let events = w(clearing).send_to(&send_cmd("m", PERSON), at(0)).unwrap();
    let m = accepted_of(&events);
    assert_eq!((m.start, m.session), (false, 0));
    let asked = then(ready(), vec![host_asked_ev()]);
    let events = w(asked).send_to(&send_cmd("m", PERSON), at(0)).unwrap();
    assert!(!accepted_of(&events).start);
}

#[test]
fn a_message_that_wakes_a_stopped_worker_asks_for_a_start() {
    let stopped = then(ready(), vec![stopped_ev()]);
    let events = w(stopped).send_to(&send_cmd("m", PERSON), at(0)).unwrap();
    let m = accepted_of(&events);
    assert_eq!((m.start, m.session), (true, 1));
}

#[test]
fn a_message_that_is_too_large_is_refused_before_it_is_recorded_with_its_size_and_the_limit() {
    let mut big = send_cmd("m", PERSON);
    big.message.text = "x".repeat(MESSAGE_LIMIT + 1);
    assert_eq!(
        w(ready()).send_to(&big, at(0)),
        Err(MessageTooLarge {
            size: (MESSAGE_LIMIT + 1) as u64,
            limit: MESSAGE_LIMIT as u64
        }
        .into())
    );
    let mut exact = send_cmd("m", PERSON);
    exact.message.text = "x".repeat(MESSAGE_LIMIT);
    assert!(w(ready()).send_to(&exact, at(0)).is_ok());
    let mut opened = open_cmd(Kind::Child, "/work", true);
    opened.message.text = "x".repeat(MESSAGE_LIMIT + 1);
    assert_eq!(
        w(vec![]).open(&opened, at(0)),
        Err(MessageTooLarge {
            size: (MESSAGE_LIMIT + 1) as u64,
            limit: MESSAGE_LIMIT as u64
        }
        .into())
    );
    let mut child = child_cmd("kid");
    child.message.text = "x".repeat(MESSAGE_LIMIT + 1);
    assert!(matches!(
        w(ready()).open_child(&child, at(0)),
        Err(OpenChildRefuses::MessageTooLarge(_))
    ));
}

#[test]
fn there_is_no_limit_on_what_waits_for_a_worker() {
    let many: Vec<WorkerEvent> = (0..1500)
        .map(|n| accepted_ev(msg(&format!("m{n}"), BOSS), 0))
        .collect();
    let events = w(then(ready(), many))
        .send_to(&send_cmd("one-more", PERSON), at(0))
        .unwrap();
    assert!(matches!(&events[0], WorkerEvent::MessageAccepted(_)));
}

#[test]
fn a_message_whose_id_is_owed_already_changes_nothing() {
    let given = then(ready(), owing(&["m1"]));
    assert_eq!(
        w(given).send_to(&send_cmd("m1", PERSON), at(0)).unwrap(),
        vec![]
    );
}

#[test]
fn the_set_up_of_a_run_passes_on_all_that_is_owed_the_most_urgent_first_and_then_the_oldest() {
    // The oldest is the one accepted first: its place in the worker's stream. The times are the callers' clocks, read before the
    // commands met in the stream, and here they run the other way.
    let mut urgent = msg("late-but-urgent", BOSS);
    urgent.urgency = Urgency::Urgent;
    urgent.accepted = at(5);
    urgent.place = 1;
    let mut old = msg("old", BOSS);
    old.accepted = at(1);
    old.place = 2;
    let mut newer = msg("newer", BOSS);
    newer.accepted = at(9);
    newer.place = 0;
    let given = then(
        ready(),
        vec![
            accepted_ev(newer, 0),
            accepted_ev(urgent, 0),
            accepted_ev(old, 0),
        ],
    );
    let events = w(given).worker_set_up(&up_fact("brisk-copper-moth.1.1"));
    assert_eq!(names(&events), ["WorkerSetUp", "MessagesPassedOn"]);
    let WorkerEvent::MessagesPassedOn(p) = &events[1] else {
        panic!()
    };
    assert_eq!(p.run, "brisk-copper-moth.1.1");
    let ids: Vec<&str> = p.messages.iter().map(|m| m.message.id.as_str()).collect();
    assert_eq!(ids, ["late-but-urgent", "newer", "old"]);
    assert!(p.messages.iter().all(|m| !m.passed_before));
}

#[test]
fn a_message_is_given_its_place_in_the_stream_whatever_the_time_it_is_accepted_at() {
    // The second is accepted at an earlier time than the first (two callers read the clock, then met in the stream), and the first is
    // settled before the third comes: the places are 0, 1, 2 and never a count of what is owed.
    let mut given = ready();
    let mut places = Vec::new();
    for (id, time) in [("m1", 9), ("m2", 1), ("m3", 1)] {
        let events = w(given.clone())
            .send_to(&send_cmd(id, BOSS), at(time))
            .unwrap();
        places.push(accepted_of(&events).message.place);
        given.extend(events);
        if id == "m1" {
            given.push(
                MessagesSettled {
                    ids: vec!["m1".into()],
                }
                .into(),
            );
        }
    }
    assert_eq!(places, [0, 1, 2]);
}

#[test]
fn a_second_run_is_passed_what_is_still_owed_and_each_marked_as_passed_before() {
    let given = then(
        ready(),
        then(
            owing(&["a", "b"]),
            vec![
                up_ev("brisk-copper-moth.1.1"),
                passed_on_ev("brisk-copper-moth.1.1", &["a", "b"]),
                MessagesSettled {
                    ids: vec!["a".into()],
                }
                .into(),
            ],
        ),
    );
    let events = w(given).worker_set_up(&up_fact("brisk-copper-moth.1.2"));
    let WorkerEvent::MessagesPassedOn(p) = &events[0] else {
        panic!("{events:?}")
    };
    assert_eq!(p.run, "brisk-copper-moth.1.2");
    assert_eq!(
        p.messages
            .iter()
            .map(|m| (m.message.id.as_str(), m.passed_before))
            .collect::<Vec<_>>(),
        [("b", true)]
    );
}

#[test]
fn a_run_with_nothing_owed_is_named_all_the_same_and_a_run_that_is_known_is_not_passed_to_twice() {
    let events = w(ready()).worker_set_up(&up_fact("brisk-copper-moth.1.1"));
    assert_eq!(names(&events), ["WorkerSetUp", "MessagesPassedOn"]);
    let given = then(ready(), events);
    assert_eq!(
        w(given.clone()).worker_set_up(&up_fact("brisk-copper-moth.1.1")),
        vec![],
        "each fact twice: that run is known"
    );
    // The model alone, of the present run, passes nothing.
    let model = RecordWorkerSetUp {
        run: "brisk-copper-moth.1.1".into(),
        setup: Setup {
            program: String::new(),
            model: "n".into(),
            effort: String::new(),
        },
        image: String::new(),
    };
    assert_eq!(names(&w(given).worker_set_up(&model)), ["WorkerSetUp"]);
}

#[test]
fn nothing_is_passed_on_while_stopped_closing_or_waiting_for_the_next_session() {
    let base = then(ready(), owing(&["m1"]));
    for rest in [
        vec![stopped_ev()],
        vec![ClearAsked {
            session: 1,
            name: NAME.to_owned(),
        }
        .into()],
        vec![CloseAsked {
            caller: person(),
            children: vec![],
            until: at(1),
            name: NAME.to_owned(),
        }
        .into()],
    ] {
        let events = w(then(base.clone(), rest)).worker_set_up(&up_fact("brisk-copper-moth.1.1"));
        assert!(
            !names(&events).contains(&"MessagesPassedOn".to_owned()),
            "{events:?}"
        );
    }
}

#[test]
fn a_message_that_comes_after_the_hand_over_goes_singly_to_that_run_and_none_is_lost_or_twice() {
    let passed_all = then(
        then(ready(), owing(&["m1"])),
        vec![
            up_ev("brisk-copper-moth.1.1"),
            passed_on_ev("brisk-copper-moth.1.1", &["m1"]),
        ],
    );
    let events = w(passed_all.clone())
        .send_to(&send_cmd("m2", BOSS), at(3))
        .unwrap();
    assert_eq!(accepted_of(&events).run, "brisk-copper-moth.1.1");
    let after = w(then(passed_all, events));
    assert_eq!(after.owed(), ["m1", "m2"]);
}

#[test]
fn what_a_turn_answered_is_owed_no_more_and_an_id_that_is_off_already_records_nothing() {
    let given = then(ready(), owing(&["a", "b"]));
    let fact = RecordMessagesSettled {
        run: "brisk-copper-moth.1.1".into(),
        answered: vec!["a".into(), "zzz".into()],
        cut: vec![],
        on_purpose: false,
    };
    let events = w(given.clone()).messages_settled(&fact);
    assert_eq!(
        events,
        vec![MessagesSettled {
            ids: vec!["a".into()]
        }
        .into()]
    );
    let after = then(given, events);
    assert_eq!(w(after.clone()).owed(), ["b"]);
    assert_eq!(w(after).messages_settled(&fact), vec![], "twice");
}

#[test]
fn what_a_cut_turn_had_taken_is_off_only_if_it_was_cut_on_purpose_or_the_worker_stopped_that_run() {
    let given = then(ready(), owing(&["a"]));
    let cut = |run: &str, on_purpose: bool| RecordMessagesSettled {
        run: run.into(),
        answered: vec![],
        cut: vec!["a".into()],
        on_purpose,
    };
    // A crash, or a usage limit: not on purpose, and the worker stopped nothing: still owed.
    assert_eq!(
        w(given.clone()).messages_settled(&cut("brisk-copper-moth.1.1", false)),
        vec![]
    );
    // On purpose: off.
    assert_eq!(
        names(&w(given.clone()).messages_settled(&cut("brisk-copper-moth.1.1", true))),
        ["MessagesSettled"]
    );
    // A runner that was killed and never heard of the stop reports "not on purpose": the worker stopped that very run.
    let stopped_run = then(
        then(
            given.clone(),
            vec![
                up_ev("brisk-copper-moth.1.1"),
                passed_on_ev("brisk-copper-moth.1.1", &["a"]),
            ],
        ),
        vec![stopped_ev()],
    );
    assert_eq!(
        names(&w(stopped_run.clone()).messages_settled(&cut("brisk-copper-moth.1.1", false))),
        ["MessagesSettled"]
    );
    // Another run than the one that was stopped: not.
    assert_eq!(
        w(stopped_run).messages_settled(&cut("brisk-copper-moth.1.2", false)),
        vec![]
    );
    // A clear counts as the stop of that run, too.
    let cleared = then(
        then(
            given,
            vec![
                up_ev("brisk-copper-moth.1.1"),
                passed_on_ev("brisk-copper-moth.1.1", &["a"]),
            ],
        ),
        vec![ClearAsked {
            session: 1,
            name: NAME.to_owned(),
        }
        .into()],
    );
    assert_eq!(
        names(&w(cleared).messages_settled(&cut("brisk-copper-moth.1.1", false))),
        ["MessagesSettled"]
    );
}

#[test]
fn a_message_that_came_after_a_stop_is_not_taken_off_by_the_cut_of_that_stop() {
    // The worker heard of no run when it stopped (the start came late), then a message came and woke it, and the run's set-up passes
    // that message to the run that the stop is on its way to: its turn is cut on purpose, and it took the new message too.
    let late = then(
        then(then(ready(), owing(&["m1"])), vec![stopped_ev()]),
        vec![accepted_ev(
            Message {
                may_wake: true,
                place: 0,
                ..msg("m2", PERSON)
            },
            1,
        )],
    );
    let fact = |ids: &[&str]| RecordMessagesSettled {
        run: "brisk-copper-moth.1.1".into(),
        answered: vec![],
        cut: ids.iter().map(|s| (*s).to_owned()).collect(),
        on_purpose: true,
    };
    let events = w(late.clone()).messages_settled(&fact(&["m1", "m2"]));
    assert_eq!(
        events,
        vec![MessagesSettled {
            ids: vec!["m1".into()]
        }
        .into()],
        "only what was accepted before the stop"
    );
    // A second stop is a stop of everything that is owed then.
    let again = then(late, vec![stopped_ev()]);
    assert_eq!(
        w(again).messages_settled(&fact(&["m2"])),
        vec![MessagesSettled {
            ids: vec!["m2".into()]
        }
        .into()]
    );
}

#[test]
fn a_second_stop_or_a_clear_after_a_stop_keeps_the_run_that_was_stopped() {
    let stopped = then(
        then(
            then(ready(), owing(&["a"])),
            vec![
                up_ev("brisk-copper-moth.1.1"),
                passed_on_ev("brisk-copper-moth.1.1", &["a"]),
            ],
        ),
        vec![stopped_ev()],
    );
    let cut = RecordMessagesSettled {
        run: "brisk-copper-moth.1.1".into(),
        answered: vec![],
        cut: vec!["a".into()],
        on_purpose: false,
    };
    let clear = || -> WorkerEvent {
        ClearAsked {
            session: 1,
            name: NAME.to_owned(),
        }
        .into()
    };
    for later in [vec![stopped_ev()], vec![clear()]] {
        // The killed runner never heard of the stop: its cut is still the stop's.
        assert_eq!(
            names(&w(then(stopped.clone(), later)).messages_settled(&cut)),
            ["MessagesSettled"]
        );
    }
}

#[test]
fn a_run_that_refused_is_no_longer_the_present_one_and_a_start_is_wanted_unless_something_rests_the_worker(
) {
    let running = then(
        then(ready(), owing(&["m1"])),
        vec![
            up_ev("brisk-copper-moth.1.1"),
            passed_on_ev("brisk-copper-moth.1.1", &["m1"]),
        ],
    );
    let fact = RecordMessagesLeft {
        run: "brisk-copper-moth.1.1".into(),
    };
    let events = w(running.clone()).messages_left(&fact);
    assert_eq!(
        events,
        vec![MessagesLeft {
            run: "brisk-copper-moth.1.1".into(),
            session: 1,
            name: NAME.into(),
            start: true,
        }
        .into()]
    );
    let after = then(running.clone(), events);
    assert_eq!(w(after.clone()).owed(), ["m1"], "owed as before");
    assert_eq!(
        w(after.clone()).messages_left(&fact),
        vec![],
        "twice: no longer the present one"
    );
    // The next message finds no run.
    let next = w(after).send_to(&send_cmd("m2", PERSON), at(0)).unwrap();
    assert_eq!(accepted_of(&next).run, "");
    // A worker that rests starts nothing.
    let stopped = then(running.clone(), vec![stopped_ev()]);
    // (a stop took the run away already: nothing to leave)
    assert_eq!(w(stopped).messages_left(&fact), vec![]);
    let halted = then(running.clone(), vec![halted_ev(HaltWhy::GivenUp)]);
    assert_eq!(
        w(halted).messages_left(&fact),
        vec![],
        "halted: no present run"
    );
    let damaged = then(
        running.clone(),
        vec![StoreDamaged {
            run: "r".into(),
            unreadable: "x".into(),
            name: NAME.into(),
            orchestrator: BOSS.into(),
            why: String::new(),
            problem: String::new(),
        }
        .into()],
    );
    let events = w(damaged).messages_left(&fact);
    assert!(matches!(&events[..], [WorkerEvent::MessagesLeft(l)] if !l.start));
    // Another run than the present one: nothing.
    assert_eq!(
        w(running).messages_left(&RecordMessagesLeft {
            run: "brisk-copper-moth.1.2".into()
        }),
        vec![]
    );
}

#[test]
fn a_stop_or_a_clear_takes_the_present_run_away() {
    let running = then(
        ready(),
        vec![
            up_ev("brisk-copper-moth.1.1"),
            passed_on_ev("brisk-copper-moth.1.1", &[]),
        ],
    );
    let stopped = then(running.clone(), vec![stopped_ev()]);
    let events = w(stopped).send_to(&send_cmd("m", "child"), at(0)).unwrap();
    assert_eq!(accepted_of(&events).run, "");
    let cleared = then(
        running,
        vec![ClearAsked {
            session: 1,
            name: NAME.to_owned(),
        }
        .into()],
    );
    let events = w(cleared).send_to(&send_cmd("m", PERSON), at(0)).unwrap();
    assert_eq!(accepted_of(&events).run, "");
}

// W1: a message that the old run answered must not be given to the new, empty conversation.
#[test]
fn w1_after_a_typed_clear_the_new_run_gets_the_messages_only_when_both_the_end_of_the_old_session_and_the_new_run_are_known(
) {
    let old = then(
        then(ready(), owing(&["m1", "m2"])),
        vec![
            up_ev("brisk-copper-moth.1.1"),
            passed_on_ev("brisk-copper-moth.1.1", &["m1", "m2"]),
        ],
    );
    // The new run reports first: it is kept, nothing is passed on.
    let first = w(old.clone()).worker_set_up(&up_fact("brisk-copper-moth.2.1"));
    assert_eq!(names(&first), ["WorkerSetUp"], "kept, not passed on");
    // The old run's last report, that m1 was answered, and then the end of the old session: both known now.
    let settled = MessagesSettled {
        ids: vec!["m1".into()],
    }
    .into();
    let ended = w(then(then(old.clone(), first), vec![settled]))
        .session_ended(&ended_fact(1, "brisk-copper-moth.2.1"), at(20));
    assert_eq!(names(&ended), ["SessionWanted", "MessagesPassedOn"]);
    let WorkerEvent::MessagesPassedOn(p) = &ended[1] else {
        panic!()
    };
    assert_eq!(
        p.messages
            .iter()
            .map(|m| m.message.id.as_str())
            .collect::<Vec<_>>(),
        ["m2"],
        "m1 was answered by the old run: not given again in the new conversation"
    );
    assert_eq!(p.run, "brisk-copper-moth.2.1");
}

#[test]
fn w1_the_other_way_round_the_end_of_the_session_first_then_the_word_that_the_new_run_has_begun() {
    let old = then(
        then(ready(), owing(&["m1"])),
        vec![
            up_ev("brisk-copper-moth.1.1"),
            passed_on_ev("brisk-copper-moth.1.1", &["m1"]),
        ],
    );
    let ended = w(old.clone()).session_ended(&ended_fact(1, "brisk-copper-moth.2.1"), at(20));
    assert_eq!(
        names(&ended),
        ["SessionWanted"],
        "the run has not been heard of"
    );
    let after = then(old, ended);
    let events = w(after).worker_set_up(&up_fact("brisk-copper-moth.2.1"));
    assert_eq!(names(&events), ["MessagesPassedOn"]);
}

#[test]
fn a_session_that_ends_with_something_owed_starts_the_next_with_a_message_and_with_nothing_it_rests(
) {
    let owed = then(ready(), owing(&["m1"]));
    let events = w(owed).session_ended(&ended_fact(1, ""), at(20));
    assert!(
        matches!(&events[..], [WorkerEvent::SessionWanted(s)] if s.starts == Starts::WithMessage && s.number == 2)
    );
    let none = w(ready()).session_ended(&ended_fact(1, ""), at(20));
    assert!(matches!(&none[..], [WorkerEvent::SessionWanted(s)] if s.starts == Starts::Rests));
}

#[test]
fn a_worker_that_closes_names_the_senders_of_what_is_still_owed() {
    let given = then(
        ready(),
        vec![
            accepted_ev(msg("m1", "amber-quiet-heron"), 0),
            accepted_ev(msg("m2", "you"), 0),
            accepted_ev(msg("m3", "you"), 0),
        ],
    );
    let closed = w(then(
        given,
        vec![CloseAsked {
            caller: person(),
            children: vec![],
            until: at(1),
            name: NAME.to_owned(),
        }
        .into()],
    ))
    .session_ended(&ended_fact(1, ""), at(5));
    let WorkerEvent::WorkerClosed(c) = &closed[0] else {
        panic!("{closed:?}")
    };
    assert_eq!(c.senders, ["amber-quiet-heron", "you"]);
}
