//! The flows of `sessions-design.md`, "How it flows", played through the three aggregates `worker`, `session` and `run` by a test that
//! hands the messages on itself: each policy and reactor of a flow is a function here that turns one recorded event into the next
//! messages, and nothing else (no store, no process, no clock). Each flow is played in the order of the page, with the messages of one
//! decision handed on in the other order (what lies between two streams has no order), and with every message sent twice.

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use angzarr_embedded::Timestamp;
use run_v2::default_run::DefaultRun;
use session::default_session::DefaultSession;
use worker_v2::default_worker::DefaultWorker;

use run_v2::domain as r;
use session::domain as s;
use words_v2::domain as x;
use worker_v2::domain as w;

const NAME: &str = "brisk-copper-moth";
const BOSS: &str = "amber-quiet-heron";

fn at(s: i64) -> Timestamp {
    Timestamp::constant(s, 0)
}

/// One message on its way: a command or a fact for one stream. It returns what the policies and reactors make of what it recorded.
#[derive(Clone)]
struct Msg(Rc<Step>);

type Step = dyn Fn(&mut World) -> Vec<Msg>;
type RunStep = dyn Fn(&DefaultRun) -> Vec<r::RunEvent>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    /// The order of the page.
    Page,
    /// What one recorded event sends on is handed on in the reverse order.
    Swapped,
    /// Every message is sent twice.
    Twice,
}

/// The three streams of one worker, its present session and its runs.
struct World {
    w: Vec<w::WorkerEvent>,
    /// One stream for each session, by its number.
    s: BTreeMap<u32, Vec<s::SessionEvent>>,
    /// One stream for each run, by its name; `current` is the one that the agent's program speaks in.
    r: BTreeMap<String, Vec<r::RunEvent>>,
    current: String,
    now: i64,
    /// While it is set, the end that `agent-driver` reports waits here: the agent has not been ended yet.
    hold: bool,
    held: Vec<Msg>,
}

impl World {
    fn new() -> Self {
        Self {
            w: Vec::new(),
            s: BTreeMap::new(),
            r: BTreeMap::new(),
            current: String::new(),
            now: 1000,
            hold: false,
            held: Vec::new(),
        }
    }

    fn worker(&self) -> DefaultWorker {
        DefaultWorker::folded(self.w.clone())
    }

    /// The present session of the worker.
    fn session(&self) -> DefaultSession {
        self.session_of(self.worker().session())
    }

    fn session_of(&self, n: u32) -> DefaultSession {
        DefaultSession::folded(self.s.get(&n).cloned().unwrap_or_default())
    }

    fn session_events(&self) -> usize {
        self.s.values().map(Vec::len).sum()
    }

    fn run(&self) -> DefaultRun {
        self.run_of(&self.current)
    }

    fn run_of(&self, name: &str) -> DefaultRun {
        DefaultRun::folded(self.r.get(name).cloned().unwrap_or_default())
    }

    fn run_events(&self) -> usize {
        self.r.values().map(Vec::len).sum()
    }

    fn now(&self) -> Timestamp {
        at(self.now)
    }

    fn do_worker(&mut self, events: Vec<w::WorkerEvent>) -> Vec<Msg> {
        self.w.extend(events.clone());
        events.iter().flat_map(route_worker).collect()
    }

    fn do_session(&mut self, n: u32, events: Vec<s::SessionEvent>) -> Vec<Msg> {
        self.s.entry(n).or_default().extend(events.clone());
        events.iter().flat_map(|e| route_session(n, e)).collect()
    }

    fn do_run(&mut self, run: &str, events: Vec<r::RunEvent>) -> Vec<Msg> {
        self.r
            .entry(run.to_owned())
            .or_default()
            .extend(events.clone());
        events.iter().flat_map(|e| route_run(run, e)).collect()
    }
}

// ---- the messages

fn msg(f: impl Fn(&mut World) -> Vec<Msg> + 'static) -> Msg {
    Msg(Rc::new(f))
}

/// What a reactor does outside: it can be held back, as a program that is slow to end.
fn slow(m: Msg) -> Msg {
    msg(move |world| {
        if world.hold {
            world.held.push(m.clone());
            return Vec::new();
        }
        (m.0)(world)
    })
}

fn wk(f: impl Fn(&DefaultWorker, Timestamp) -> Vec<w::WorkerEvent> + 'static) -> Msg {
    msg(move |world| {
        let events = f(&world.worker(), world.now());
        world.do_worker(events)
    })
}

/// A message for the stream of session `n`.
fn se(n: u32, f: impl Fn(&DefaultSession, Timestamp) -> Vec<s::SessionEvent> + 'static) -> Msg {
    msg(move |world| {
        let events = f(&world.session_of(n), world.now());
        world.do_session(n, events)
    })
}

/// The number of the session that a run belongs to: its name is `<worker>.<session>.<run>`.
fn session_of_run(run: &str) -> u32 {
    run.rsplit('.')
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// A message for the run that the agent's program speaks in now.
fn ru(f: impl Fn(&DefaultRun) -> Vec<r::RunEvent> + 'static) -> Msg {
    msg(move |world| {
        let name = world.current.clone();
        let events = f(&world.run_of(&name));
        world.do_run(&name, events)
    })
}

/// A message for the stream of one run; the first for a run makes it the present one.
fn ru_in(name: String, f: impl Fn(&DefaultRun) -> Vec<r::RunEvent> + 'static) -> Msg {
    msg(move |world| {
        if !world.r.contains_key(&name) {
            world.current = name.clone();
        }
        let events = f(&world.run_of(&name));
        world.do_run(&name, events)
    })
}

fn message(id: &str, from: &str) -> x::Message {
    x::Message {
        id: id.to_owned(),
        text: format!("words of {id}"),
        urgency: x::Urgency::Wake,
        from: from.to_owned(),
        accepted: at(1),
        may_wake: false,
    }
}

// ---- policies and reactors of the worker's events

fn route_worker(e: &w::WorkerEvent) -> Vec<Msg> {
    use w::WorkerEvent as E;
    match e.clone() {
        E::SessionWanted(e) => vec![se(e.number, move |d, now| {
            let opens_as = match e.starts {
                w::Starts::WithMessage => s::OpensAs::WithMessage,
                w::Starts::AtOnce => s::OpensAs::AtOnce,
                w::Starts::Sleeps => s::OpensAs::Sleeping,
                _ => s::OpensAs::Resting,
            };
            let cmd = s::OpenSession {
                opening: e.opening.clone(),
                setup: e.setup.clone(),
                title: e.title.clone(),
                messages: e.messages.clone(),
                yes: e.yes,
                may_miss: e.may_miss,
                opens_as,
                until: e.until,
                run_goes_on: e.run_goes_on.clone(),
            };
            d.open(&cmd, now).unwrap_or_default()
        })],
        E::MessageAccepted(a) if a.session > 0 => vec![take(a.session, a.message)],
        E::MessagesPassedOn(p) if p.session > 0 => {
            p.messages.into_iter().map(|m| take(p.session, m)).collect()
        }
        E::WorkerStopped(st) if st.session > 0 => vec![se(st.session, move |d, _| {
            d.stop(&s::StopSession { until: st.until })
                .unwrap_or_default()
        })],
        E::WorkerResumed(rs) if rs.session > 0 && !rs.held => {
            vec![se(rs.session, move |d, now| {
                d.start(
                    &s::StartSession {
                        why: s::StartWhy::Resume,
                        yes: rs.yes,
                        may_miss: rs.may_miss,
                    },
                    now,
                )
                .unwrap_or_default()
            })]
        }
        E::PersonAnswered(a)
            if a.what == w::Asks::Host && a.answer == "yes" && a.session > 0 && !a.held =>
        {
            vec![se(a.session, |d, now| {
                d.start(
                    &s::StartSession {
                        why: s::StartWhy::Yes,
                        yes: true,
                        may_miss: false,
                    },
                    now,
                )
                .unwrap_or_default()
            })]
        }
        E::ClearAsked(c) => vec![se(c.session, |d, now| d.clear(now).unwrap_or_default())],
        E::SessionEndWanted(c) => vec![se(c.session, move |d, now| {
            d.end(&s::EndSession { until: c.until }, now)
                .unwrap_or_default()
        })],
        E::CloseDelayed(c) => vec![se(c.session, move |d, now| {
            d.end(&s::EndSession { until: c.until }, now)
                .unwrap_or_default()
        })],
        // The reactor `worker-files`: it makes the worktree and ends it.
        E::WorktreeWanted(_) => vec![wk(|d, _| {
            d.worktree_made(&w::RecordWorktreeMade {
                directory: "/work/wt".into(),
                branch: "b".into(),
                left_out: vec![],
            })
        })],
        E::WorkerClosed(_) => vec![wk(|d, _| {
            d.worktree_ended(&w::RecordWorktreeEnded {
                how: w::WorktreeHow::Removed,
                keeps: String::new(),
                why: String::new(),
            })
        })],
        _ => Vec::new(),
    }
}

fn take(n: u32, m: x::Message) -> Msg {
    se(n, move |d, now| {
        d.take(&s::TakeMessage { message: m.clone() }, now)
            .unwrap_or_default()
    })
}

// ---- policies and reactors of the session's events

#[allow(clippy::too_many_lines)]
fn route_session(n: u32, e: &s::SessionEvent) -> Vec<Msg> {
    use s::SessionEvent as E;
    match e.clone() {
        // The reactor `start-maker`: it reads the files and judges; here it always makes the start.
        E::StartWanted(sw) => vec![se(n, move |d, now| {
            let launch = x::Launch {
                waits: waits(),
                ways: vec![
                    x::Urgency::Wake,
                    x::Urgency::Steer,
                    x::Urgency::Urgent,
                    x::Urgency::Interrupt,
                ],
                program: "claude".into(),
                model: "m".into(),
                ..bare_launch(&sw.opening)
            };
            d.start_made(
                &s::RecordStartMade {
                    run: sw.run.clone(),
                    launch,
                },
                now,
            )
        })],
        E::StartMade(m) => {
            let setup = m.launch.clone();
            vec![
                wk(move |d, _| {
                    d.worker_set_up(&w::RecordWorkerSetUp {
                        run: setup.run.clone(),
                        setup: x::Setup {
                            program: setup.program.clone(),
                            model: setup.model.clone(),
                            effort: setup.effort.clone(),
                            permissions: setup.permissions.clone(),
                            project_gave: vec![],
                        },
                        image: String::new(),
                    })
                }),
                ru_in(m.launch.run.clone(), move |d| {
                    d.begin(&r::BeginRun {
                        launch: m.launch.clone(),
                        took_over: r::TookOver::default(),
                    })
                    .unwrap_or_default()
                }),
            ]
        }
        E::MessageTaken(t) if !t.run.is_empty() => vec![post(&t.run, item_of(&t.message))],
        E::RunTakenOver(t) => t.owed.iter().map(|m| post(&t.run, item_of(m))).collect(),
        E::ClearAsked(c) if !c.run.is_empty() => vec![ru_in(c.run.clone(), |d| {
            d.end(&r::EndRun {
                why: x::Ending::Cleared,
                until: at(0),
            })
            .unwrap_or_default()
        })],
        E::StopAsked(c) if !c.run.is_empty() => vec![ru_in(c.run.clone(), |d| {
            d.stop(&r::StopRun {}).unwrap_or_default()
        })],
        E::EndAsked(c) if !c.run.is_empty() => vec![ru_in(c.run.clone(), |d| {
            d.stop(&r::StopRun {}).unwrap_or_default()
        })],
        E::ModelChosen(m) => vec![wk(move |d, _| {
            d.worker_set_up(&w::RecordWorkerSetUp {
                run: m.run.clone(),
                setup: x::Setup {
                    model: m.model.clone(),
                    ..x::Setup::default()
                },
                image: String::new(),
            })
        })],
        E::StartRefused(sr) => vec![wk(move |d, now| {
            d.start_refused(
                &w::RecordStartRefused {
                    run: sr.run.clone(),
                    why: sr.why.clone(),
                    todo: sr.todo.clone(),
                    yes_would_allow: sr.yes_would_allow,
                },
                now,
            )
        })],
        E::SessionGivenUp(g) => vec![wk(move |d, _| {
            d.session_given_up(&w::RecordSessionGivenUp {
                run: g.run.clone(),
                since: g.since,
                tries: g.tries,
                cause: format!("{:?}", g.cause),
                unsettled: g.unsettled,
                r#where: g.r#where.clone(),
            })
        })],
        E::SessionEnded(en) => {
            vec![wk(move |d, now| {
                d.session_ended(
                    &w::RecordSessionEnded {
                        session: n,
                        how: if en.how == s::EndHow::Cleared {
                            w::Ended::Cleared
                        } else {
                            w::Ended::Closed
                        },
                        never_handed: en.never_handed.clone(),
                        run_goes_on: en.run_goes_on.clone(),
                        until: at(2000),
                    },
                    now,
                )
            })]
        }
        E::RunEnded(re) if re.store_damaged => vec![wk(move |d, _| {
            d.store_damaged(&w::RecordStoreDamaged {
                run: re.run.clone(),
                unreadable: re.unreadable.clone(),
            })
        })],
        _ => Vec::new(),
    }
}

fn waits() -> x::Waits {
    x::Waits {
        start: 120,
        stop: 10,
        settle: 60,
        first_retry: 5,
        longest_retry: 300,
        give_up_after: 3600,
    }
}

fn bare_launch(opening: &x::Opening) -> x::Launch {
    x::Launch {
        run: String::new(),
        why: String::new(),
        conversation: String::new(),
        owed: vec![],
        given_before: vec![],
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
        place: x::Place::default(),
        waits: x::Waits::default(),
        missing: vec![],
        ways: vec![],
        titled: false,
        opening: opening.clone(),
    }
}

fn item_of(m: &x::Message) -> x::Item {
    x::Item {
        id: m.id.clone(),
        text: m.text.clone(),
        urgency: m.urgency,
        guidance: false,
    }
}

fn post(run: &str, i: x::Item) -> Msg {
    ru_in(run.to_owned(), move |d| {
        d.post(&r::PostMessage {
            items: vec![i.clone()],
        })
        .unwrap_or_default()
    })
}

// ---- policies and reactors of the run's events

fn route_run(run: &str, e: &r::RunEvent) -> Vec<Msg> {
    use r::RunEvent as E;
    let name = run.to_owned();
    let own = |f: Box<RunStep>| ru_in(name.clone(), f);
    match e.clone() {
        // The reactor `agent-driver`.
        E::RunBegun(b) if b.took_over == r::TookOver::default() => {
            vec![own(Box::new(|d| d.prepared(&r::RecordPrepared::default())))]
        }
        E::RunBegun(b) => {
            let name = name.clone();
            vec![se(session_of_run(&name), move |d, _| {
                d.run_taken_over(&s::RecordRunTakenOver {
                    run: name.clone(),
                    conversation: b.took_over.conversation.clone(),
                    guidance: vec![],
                    opening: b.launch.opening.clone(),
                    setup: x::Setup::default(),
                })
            })]
        }
        E::RunPrepared(_) => vec![own(Box::new(|d| {
            d.agent_started(&r::RecordAgentStarted {
                conversation: "c1".into(),
                pid: 7,
                process_started: "t".into(),
            })
        }))],
        E::MessageHandedOver(h) => vec![own(Box::new(move |d| {
            d.message_given(&r::RecordMessageGiven {
                id: h.item.id.clone(),
            })
        }))],
        E::StopAsked(_) => vec![slow(own(Box::new(|d| {
            d.run_over(&r::RecordRunEnded {
                how: x::Ending::Stopped,
                code: 0,
                signal: 0,
                goes_on_as: String::new(),
            })
        })))],
        E::EndBegun(b) => vec![own(Box::new(move |d| {
            d.run_over(&r::RecordRunEnded {
                how: b.why,
                code: 0,
                signal: 0,
                goes_on_as: String::new(),
            })
        }))],
        // The policy `ToDaemon`.
        E::AgentStarted(a) => {
            let name = name.clone();
            vec![se(session_of_run(&name), move |d, _| {
                d.run_started(&s::RecordRunStarted {
                    run: name.clone(),
                    conversation: a.conversation.clone(),
                })
            })]
        }
        E::TurnEnded(t) if !t.settles.is_empty() => {
            let name = name.clone();
            vec![se(session_of_run(&name), move |d, _| {
                d.messages_settled(&s::RecordMessagesSettled {
                    run: name.clone(),
                    ids: t.settles.clone(),
                })
            })]
        }
        E::RunEnded(re) => {
            let name = name.clone();
            vec![se(session_of_run(&name), move |d, now| {
                d.run_ended(&s::RecordRunEnded {
                    run: name.clone(),
                    how: re.how,
                    code: re.code,
                    signal: re.signal,
                    goes_on_as: re.goes_on_as.clone(),
                    store_damaged: false,
                    unreadable: String::new(),
                    limit_until: re.until,
                    differs: re.differs.clone(),
                    unanswered: re.unanswered.clone(),
                    cut_on_purpose: re.cut_on_purpose,
                    on_its_way: re.on_its_way.clone(),
                    turn_completed: re.turn_completed,
                    turn_cut: re.turn_cut,
                    when: now,
                })
            })]
        }
        _ => Vec::new(),
    }
}

// ---- the agent's program, scripted

fn turn(took: &'static [&'static str], how: x::TurnHow) -> Vec<Msg> {
    vec![
        ru(move |d| {
            d.turn_started(&r::RecordTurnStarted {
                took: took.iter().map(|t| (*t).to_owned()).collect(),
                typed: String::new(),
            })
        }),
        ru(move |d| {
            d.turn_ended(&r::RecordTurnEnded {
                how,
                text: "said".into(),
                goes_on: false,
            })
        }),
    ]
}

// ---- the driver

fn play(world: &mut World, start: Vec<Msg>, order: Order) {
    let mut queue: VecDeque<Msg> = start.into();
    let mut steps = 0;
    while let Some(m) = queue.pop_front() {
        steps += 1;
        assert!(steps < 2000, "the flow does not end");
        let mut next = (m.0)(world);
        if order == Order::Twice {
            // The same message again: it records nothing, and what it sends on is sent on again.
            next.extend((m.0)(world));
        }
        if order == Order::Swapped {
            next.reverse();
        }
        queue.extend(next);
    }
}

fn each_order(check: impl Fn(Order)) {
    for order in [Order::Page, Order::Swapped, Order::Twice] {
        check(order);
    }
}

fn open_child(message: bool) -> Msg {
    wk(move |d, now| {
        d.open(
            &w::OpenWorker {
                name: NAME.into(),
                kind: x::Kind::Child,
                role: "worker".into(),
                orchestrator: BOSS.into(),
                orchestrator_in_container: false,
                project: "/work".into(),
                title: String::new(),
                message: message_with_wake("task"),
                has_message: message,
                directory: "/work/wt".into(),
                commit: String::new(),
                may_miss: false,
                role_exists: true,
            },
            now,
        )
        .unwrap_or_default()
    })
}

fn message_with_wake(id: &str) -> x::Message {
    message(id, BOSS)
}

fn send(id: &'static str, from: &'static str) -> Msg {
    wk(move |d, now| {
        d.send_to(
            &w::SendToWorker {
                message: message(id, from),
            },
            now,
        )
        .unwrap_or_default()
    })
}

fn up() -> Vec<Msg> {
    vec![open_child(true)]
}

/// What the three streams hold, as the lists would show it.
fn summary(
    world: &World,
) -> (
    u32,
    bool,
    Vec<String>,
    &'static str,
    Vec<String>,
    bool,
    Vec<String>,
) {
    let (wk, se, ru) = (world.worker(), world.session(), world.run());
    (
        wk.session(),
        wk.rests(),
        wk.held(),
        se.phase_name(),
        se.owed(),
        ru.is_over(),
        ru.waiting(),
    )
}

// ---- A child's first start

#[test]
fn a_childs_first_start_runs_through_all_three_and_the_message_is_settled_by_the_turn() {
    each_order(|order| {
        let mut world = World::new();
        play(&mut world, up(), order);
        let ph = world.session().phase_name();
        assert_eq!(ph, "running", "{order:?}");
        assert_eq!(
            world.session().owed(),
            ["task"],
            "{order:?}: given, not yet answered"
        );
        play(&mut world, turn(&["task"], x::TurnHow::Completed), order);
        assert_eq!(world.session().owed(), Vec::<String>::new(), "{order:?}");
        assert_eq!(world.session().ends_in_a_row(), 0);
        let wk = world.worker();
        assert_eq!(
            (wk.session(), wk.rests(), wk.held()),
            (1, false, vec![]),
            "{order:?}"
        );
        assert!(!world.run().is_over());
    });
}

// ---- A message to an agent that works

#[test]
fn a_message_to_an_agent_that_works_waits_for_the_turn_and_is_answered_by_the_next() {
    each_order(|order| {
        let mut world = World::new();
        play(&mut world, up(), order);
        play(
            &mut world,
            vec![ru(|d| {
                d.turn_started(&r::RecordTurnStarted {
                    took: vec!["task".into()],
                    typed: String::new(),
                })
            })],
            order,
        );
        play(&mut world, vec![send("m2", BOSS)], order);
        assert_eq!(
            world.run().waiting(),
            ["m2"],
            "{order:?}: it waits for the turn's end"
        );
        play(
            &mut world,
            vec![ru(|d| {
                d.turn_ended(&r::RecordTurnEnded {
                    how: x::TurnHow::Completed,
                    text: "t".into(),
                    goes_on: false,
                })
            })],
            order,
        );
        assert!(
            world.run().waiting().is_empty(),
            "{order:?}: handed over at the turn's end"
        );
        assert_eq!(
            world.session().owed(),
            ["m2"],
            "{order:?}: the first is settled, the second is owed"
        );
        play(&mut world, turn(&["m2"], x::TurnHow::Completed), order);
        assert!(world.session().owed().is_empty(), "{order:?}");
    });
}

// ---- The runner is killed in a turn

fn crashed(order: Order) -> World {
    let mut world = World::new();
    play(&mut world, up(), order);
    play(
        &mut world,
        vec![ru(|d| {
            d.turn_started(&r::RecordTurnStarted {
                took: vec!["task".into()],
                typed: String::new(),
            })
        })],
        order,
    );
    // The daemon finds the lock free: RunnerLost; the runner that settles records the cut turn and the end.
    let name = format!("{NAME}.1.1");
    let lost = se(1, {
        let name = name.clone();
        move |d, now| d.runner_gone(&s::RecordRunnerGone { run: name.clone() }, now)
    });
    play(&mut world, vec![lost], order);
    assert_eq!(world.session().phase_name(), "settling", "{order:?}");
    play(
        &mut world,
        vec![
            ru(|d| {
                d.turn_ended(&r::RecordTurnEnded {
                    how: x::TurnHow::Cut,
                    text: "half".into(),
                    goes_on: false,
                })
            }),
            ru(|d| {
                d.run_over(&r::RecordRunEnded {
                    how: x::Ending::RunnerLost,
                    code: 0,
                    signal: 0,
                    goes_on_as: String::new(),
                })
            }),
        ],
        order,
    );
    world
}

#[test]
fn a_runner_that_is_killed_in_a_turn_is_started_again_with_what_is_owed() {
    each_order(|order| {
        let world = crashed(order);
        let se = world.session();
        assert_eq!(
            (se.phase_name(), se.ends_in_a_row(), se.owed()),
            ("waiting", 1, vec!["task".to_owned()]),
            "{order:?}"
        );
        let planned = se.planned().expect("planned");
        // The alarm `restart` brings the next run.
        let mut world = world;
        play(&mut world, vec![se_alarm(1, "restart", planned)], order);
        assert_eq!(world.session().phase_name(), "running", "{order:?}");
        assert_eq!(world.session().run(), format!("{NAME}.1.2"));
        // The new run is given what the conversation does not hold; the turn that is on goes on and answers it.
        play(&mut world, turn(&["task"], x::TurnHow::Completed), order);
        assert!(world.session().owed().is_empty(), "{order:?}");
        assert_eq!(world.session().ends_in_a_row(), 0);
    });
}

fn se_alarm(n: u32, id: &'static str, planned: Timestamp) -> Msg {
    se(n, move |d, _| d.alarm(id, planned))
}

#[test]
fn a_child_that_keeps_crashing_is_given_up_and_the_worker_halts() {
    each_order(|order| {
        let mut world = crashed(order);
        let mut crashes = 1;
        while let Some(planned) = world.session().planned() {
            play(&mut world, vec![se_alarm(1, "restart", planned)], order);
            world.now += 1;
            let name = world.session().run().to_owned();
            let name2 = name.clone();
            play(
                &mut world,
                vec![ru(|d| {
                    d.turn_started(&r::RecordTurnStarted {
                        took: vec!["task".into()],
                        typed: String::new(),
                    })
                })],
                order,
            );
            play(
                &mut world,
                vec![
                    ru(|d| {
                        d.turn_ended(&r::RecordTurnEnded {
                            how: x::TurnHow::Cut,
                            text: String::new(),
                            goes_on: false,
                        })
                    }),
                    ru(|d| {
                        d.run_over(&r::RecordRunEnded {
                            how: x::Ending::Killed,
                            code: 0,
                            signal: 9,
                            goes_on_as: String::new(),
                        })
                    }),
                ],
                order,
            );
            crashes += 1;
            assert!(crashes < 40, "{order:?}: never given up ({name2})");
            // Time passes between the tries, as the waits say.
            world.now += 400;
        }
        let wk = world.worker();
        assert!(wk.rests(), "{order:?}: WorkerHalted rests it");
        assert_eq!(world.session().phase_name(), "resting");
        assert!(world.session().sleeps());
    });
}

// ---- A usage limit that the program does not wait out

#[test]
fn a_usage_limit_ends_the_run_and_a_start_is_planned_for_the_time_it_lifts() {
    each_order(|order| {
        let mut world = World::new();
        play(&mut world, up(), order);
        play(
            &mut world,
            vec![ru(|d| {
                d.turn_started(&r::RecordTurnStarted {
                    took: vec!["task".into()],
                    typed: String::new(),
                })
            })],
            order,
        );
        play(
            &mut world,
            vec![
                ru(|d| {
                    d.turn_ended(&r::RecordTurnEnded {
                        how: x::TurnHow::Limit,
                        text: String::new(),
                        goes_on: false,
                    })
                }),
                ru(|d| {
                    d.end(&r::EndRun {
                        why: x::Ending::Limit,
                        until: at(5000),
                    })
                    .unwrap_or_default()
                }),
            ],
            order,
        );
        let se = world.session();
        assert_eq!(
            (se.phase_name(), se.planned(), se.owed()),
            ("waiting", Some(at(5000)), vec!["task".to_owned()]),
            "{order:?}"
        );
    });
}

// ---- The agent asks for permission

#[test]
fn an_ask_is_the_runs_alone_and_session_and_worker_take_no_part() {
    each_order(|order| {
        let mut world = World::new();
        play(&mut world, up(), order);
        let before = (world.w.len(), world.session_events());
        let ask = ru(|d| {
            d.ask(&r::AskPermission {
                call: "c1".into(),
                tool: "bash".into(),
                input: "ls".into(),
                options: vec!["yes".into()],
                when: at(1),
                until: at(300),
            })
            .unwrap_or_default()
        });
        let answer = ru(|d| {
            d.ask_answered(&r::RecordAskAnswered {
                call: "c1".into(),
                option: "yes".into(),
                who: r::Who::User,
            })
        });
        play(&mut world, vec![ask, answer], order);
        assert_eq!((world.w.len(), world.session_events()), before, "{order:?}");
        assert_eq!(
            world.run().ask_ended("c1").map(|e| e.how),
            Some(r::AskHow::Answered)
        );
    });
}

// ---- A child that needs the person's yes to run on the host

#[test]
fn a_child_that_needs_the_yes_waits_for_it_and_a_yes_starts_it() {
    each_order(|order| {
        let mut world = World::new();
        play(&mut world, vec![open_child(false), send("m1", BOSS)], order);
        // The start was wanted; the start-maker refuses it, and a yes would allow it.
        let refuse = se(1, |d, _| {
            let run = format!("{NAME}.1.1");
            d.start_refused(&s::RecordStartRefused {
                run,
                why: "host".into(),
                todo: "say yes".into(),
                yes_would_allow: true,
            })
        });
        // Take the start-maker's answer away and play the refusal in its place.
        let mut asked = World::new();
        asked.w = world.w.clone();
        asked.s = world
            .s
            .iter()
            .map(|(n, v)| {
                (
                    *n,
                    v.iter()
                        .filter(|e| !matches!(e, s::SessionEvent::StartMade(_)))
                        .cloned()
                        .collect(),
                )
            })
            .collect();
        play(&mut asked, vec![refuse], order);
        let wk = asked.worker();
        assert!(wk.rests(), "{order:?}: a question for the host is open");
        // The person says yes.
        play(
            &mut asked,
            vec![wk_msg_answer("host:brisk-copper-moth.1.1", "yes")],
            order,
        );
        assert!(!asked.worker().rests(), "{order:?}");
        assert_eq!(
            asked.session().phase_name(),
            "running",
            "{order:?}: the yes starts it"
        );
    });
}

fn wk_msg_answer(id: &'static str, answer: &'static str) -> Msg {
    wk(move |d, now| {
        d.person_answered(
            &w::RecordPersonAnswered {
                id: id.into(),
                answer: answer.into(),
                who: "alice".into(),
            },
            now,
        )
    })
}

// ---- A stop, and at once a new order

fn stop_cmd() -> Msg {
    wk(|d, _| {
        d.stop(&w::StopWorker {
            caller: w::Caller {
                person: true,
                worker: String::new(),
            },
            until: at(1050),
        })
        .unwrap_or_default()
    })
}

#[test]
fn a_stop_ends_the_run_and_without_a_new_order_the_session_rests_asleep() {
    each_order(|order| {
        let mut world = World::new();
        play(&mut world, up(), order);
        play(&mut world, turn(&["task"], x::TurnHow::Completed), order);
        play(&mut world, vec![stop_cmd()], order);
        let se = world.session();
        assert_eq!(
            (se.sleeps(), se.phase_name()),
            (true, "resting"),
            "{order:?}"
        );
        assert!(world.run_of(&format!("{NAME}.1.1")).is_over(), "{order:?}");
        assert!(world.worker().rests(), "{order:?}: it waits: stopped");
    });
}

#[test]
fn a_message_that_comes_after_the_stop_starts_a_new_run_when_the_old_one_has_ended() {
    each_order(|order| {
        let mut world = World::new();
        play(&mut world, up(), order);
        play(&mut world, turn(&["task"], x::TurnHow::Completed), order);
        // The stop reaches worker, session and run; the program is slow to end, so the new order comes before its end is recorded.
        world.hold = true;
        play(&mut world, vec![stop_cmd()], order);
        world.hold = false;
        assert!(
            !world.run_of(&format!("{NAME}.1.1")).is_over(),
            "{order:?}: the agent is not ended yet"
        );
        play(&mut world, vec![send("m2", PERSON)], order);
        let released: Vec<Msg> = world.held.drain(..).collect();
        play(&mut world, released, order);
        let se = world.session();
        assert!(
            matches!(se.phase_name(), "running" | "making" | "starting"),
            "{order:?}: {}",
            se.phase_name()
        );
        assert_eq!(se.owed(), ["m2"], "{order:?}");
        assert!(!se.sleeps(), "{order:?}");
        assert_eq!(se.run(), format!("{NAME}.1.2"), "{order:?}");
    });
}

const PERSON: &str = "person";

// ---- A clear

#[test]
fn a_clear_waits_for_the_turn_ends_the_session_and_starts_the_next_with_what_was_held() {
    each_order(|order| {
        let mut world = World::new();
        play(&mut world, up(), order);
        play(
            &mut world,
            vec![ru(|d| {
                d.turn_started(&r::RecordTurnStarted {
                    took: vec!["task".into()],
                    typed: String::new(),
                })
            })],
            order,
        );
        let clear = wk(|d, _| {
            d.clear(&w::ClearWorker {
                caller: w::Caller {
                    person: true,
                    worker: String::new(),
                },
            })
            .unwrap_or_default()
        });
        play(&mut world, vec![clear], order);
        // The turn runs: nothing ends yet, and a message in between is held for the next session.
        assert_eq!(world.session().phase_name(), "running", "{order:?}");
        play(&mut world, vec![send("m2", BOSS)], order);
        assert_eq!(
            world.worker().held(),
            ["m2"],
            "{order:?}: held while the next session is awaited"
        );
        play(
            &mut world,
            vec![ru(|d| {
                d.turn_ended(&r::RecordTurnEnded {
                    how: x::TurnHow::Completed,
                    text: "t".into(),
                    goes_on: false,
                })
            })],
            order,
        );
        let wk = world.worker();
        assert_eq!(
            (wk.session(), wk.awaits_session(), wk.held()),
            (2, false, vec![]),
            "{order:?}"
        );
    });
}

// ---- A close

#[test]
fn a_close_ends_the_run_and_the_session_and_closes_the_worker() {
    each_order(|order| {
        let mut world = World::new();
        play(&mut world, up(), order);
        play(&mut world, turn(&["task"], x::TurnHow::Completed), order);
        let close = wk(|d, _| {
            d.close(&w::CloseWorker {
                caller: w::Caller {
                    person: true,
                    worker: String::new(),
                },
                with_children: false,
                until: at(1100),
            })
            .unwrap_or_default()
        });
        play(&mut world, vec![close], order);
        assert!(world.worker().is_closed(), "{order:?}");
        assert!(world.session().is_over(), "{order:?}");
        assert!(world.run().is_over(), "{order:?}");
    });
}

// ---- A typed clear, in either order

#[test]
fn a_typed_clear_ends_one_run_and_begins_the_next_in_either_order() {
    for first_the_end in [true, false] {
        each_order(|order| {
            let mut world = World::new();
            play(&mut world, up(), order);
            play(&mut world, turn(&["task"], x::TurnHow::Completed), order);
            // The runner sees the typed clear: the end of 1.1 names 2.1, and BeginRun of 2.1 takes the process over.
            let end = ru_in(format!("{NAME}.1.1"), |d| {
                d.run_over(&r::RecordRunEnded {
                    how: x::Ending::Cleared,
                    code: 0,
                    signal: 0,
                    goes_on_as: format!("{NAME}.2.1"),
                })
            });
            let begin = ru_in(format!("{NAME}.2.1"), |d| {
                d.begin(&r::BeginRun {
                    launch: typed_clear_launch(),
                    took_over: r::TookOver {
                        from_run: format!("{NAME}.1.1"),
                        pid: 7,
                        process_started: "t".into(),
                        conversation: "c2".into(),
                    },
                })
                .unwrap_or_default()
            });
            let both = if first_the_end {
                vec![end, begin]
            } else {
                vec![begin, end]
            };
            play(&mut world, both, order);
            let wk = world.worker();
            assert_eq!(wk.session(), 2, "end first: {first_the_end}, {order:?}");
            assert_eq!(
                world.session().phase_name(),
                "running",
                "end first: {first_the_end}, {order:?}"
            );
            assert_eq!(
                world.session().run(),
                format!("{NAME}.2.1"),
                "end first: {first_the_end}, {order:?}"
            );
        });
    }
}

fn typed_clear_launch() -> x::Launch {
    let opening = x::Opening {
        name: format!("{NAME}.2"),
        worker: NAME.into(),
        kind: x::Kind::Child,
        role: "worker".into(),
        orchestrator: BOSS.into(),
        orchestrator_in_container: false,
        project: "/work".into(),
        directory: "/work/wt".into(),
        own_directory: false,
        branch: String::new(),
    };
    x::Launch {
        run: format!("{NAME}.2.1"),
        model: "m".into(),
        ..bare_launch(&opening)
    }
}

// ---- the same thing twice

#[test]
fn a_command_and_a_fact_that_are_sent_again_record_nothing_in_any_of_the_three() {
    let mut world = World::new();
    play(&mut world, up(), Order::Page);
    play(
        &mut world,
        turn(&["task"], x::TurnHow::Completed),
        Order::Page,
    );
    let before = summary(&world);
    let lens = (world.w.len(), world.session_events(), world.run_events());
    // The open of the worker, the start, the settle and the turn, once more.
    play(&mut world, vec![open_child(true)], Order::Page);
    assert_eq!(summary(&world), before);
    assert_eq!(
        (world.w.len(), world.session_events(), world.run_events()),
        lens
    );
}
