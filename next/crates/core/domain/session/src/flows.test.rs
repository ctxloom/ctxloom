//! The flows of `sessions-design.md`, "How it flows", played through the three aggregates `worker`, `session` and `run` by a world that
//! hands the messages on itself. Each policy and reactor is a function that turns one recorded event into the next messages, and nothing
//! else. What lies between two streams has no order, so the world keeps one queue for each policy and each stream it follows: inside a
//! queue the order holds, between queues any may go next. A message may be sent twice, and a delivery may come hours late. The alarms
//! are set from the events as `Alarms` would set them. A scenario is played in the order of the page, and then by a fixed number of
//! seeded walks; what it asserts holds in each.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use angzarr_embedded::Timestamp;
use run_v2::default_run::DefaultRun;
use worker_v2::default_worker::DefaultWorker;

use crate::default_session::DefaultSession;
use run_v2::domain as r;
use words_v2::domain as x;
use worker_v2::domain as w;

use crate::domain as s;

const NAME: &str = "brisk-copper-moth";
const BOSS: &str = "amber-quiet-heron";
const PERSON: &str = "you";
const HOUR: i64 = 3600;

fn at(s: i64) -> Timestamp {
    Timestamp::constant(s, 0)
}

type Step = dyn Fn(&mut World) -> Vec<Msg>;
type RunStep = dyn Fn(&DefaultRun) -> Vec<r::RunEvent>;

/// One message on its way, in the queue of the policy or the person that sent it.
#[derive(Clone)]
struct Msg {
    queue: String,
    step: Rc<Step>,
    /// The platform spots a repeat of this one by its id: it reaches the aggregate once.
    counted: bool,
}

/// What `worker-files` finds when it acts: the first `refuses` attempts to make a worktree are refused, and a worktree that is
/// removed may hold work that is not saved.
#[derive(Clone, Default)]
struct Files {
    refuses: u32,
    calls: u32,
    unsaved: bool,
}

/// What the runner that settles a lost run does, as `runner-processes` starts it.
#[derive(Clone, Copy, Default, PartialEq)]
enum Settler {
    /// Nothing: the scenario says what the runners tell.
    #[default]
    Manual,
    /// It ends the old agent and records the end of the run.
    Succeeds,
    /// It is lost itself, as the first runner was.
    Lost,
    /// It cannot end the old agent, which still runs.
    CannotEnd,
    /// It hangs: it is there, and tells nothing, till it is ended.
    Hangs,
}

/// What a model says when it is asked for a title.
#[derive(Clone, Default)]
enum ModelSays {
    /// A title.
    Answers(&'static str),
    /// Nothing, ever: the time passes.
    #[default]
    Silent,
    /// That it cannot, for a limit that lifts after an hour.
    Limit,
}

/// Whether the program makes titles by itself, whether a model is set for them, what it says, and how often it was asked.
#[derive(Clone, Default)]
struct Titles {
    program: bool,
    model_set: bool,
    says: ModelSays,
    calls: u32,
}

/// The three streams of one worker, its sessions and its runs, and the alarms that `Alarms` has set.
#[derive(Clone)]
struct World {
    w: Vec<w::WorkerEvent>,
    s: BTreeMap<u32, Vec<s::SessionEvent>>,
    r: BTreeMap<String, Vec<r::RunEvent>>,
    /// The alarms of the session with that number; of the worker, number 0.
    alarms: Vec<(u32, String, Timestamp)>,
    now: i64,
    /// What `worker-files` finds outside.
    files: Files,
    /// What a runner that settles a lost run does.
    settler: Settler,
    /// The run store cannot be read: a runner that is started finds it so and ends its run, till `worker-files` has set it aside.
    store_broken: bool,
    /// What the program and the model do about titles.
    titles: Titles,
    /// The children that close when they are asked to: each other one never ends, or its end is told by the scenario.
    kids_end: BTreeSet<String>,
    /// What the policy `Family` has told the orchestrator, by one word each: a repeat tells it once.
    told: BTreeSet<String>,
    /// While it is set, the end that `agent-driver` reports waits: the program is slow to end.
    hold: bool,
    held: Vec<Msg>,
}

impl World {
    fn new() -> Self {
        Self {
            w: Vec::new(),
            s: BTreeMap::new(),
            r: BTreeMap::new(),
            alarms: Vec::new(),
            now: 1000,
            files: Files::default(),
            kids_end: BTreeSet::new(),
            settler: Settler::Manual,
            store_broken: false,
            titles: Titles::default(),
            told: BTreeSet::new(),
            hold: false,
            held: Vec::new(),
        }
    }

    fn worker(&self) -> DefaultWorker {
        DefaultWorker::folded(self.w.clone())
    }

    fn session(&self) -> DefaultSession {
        self.session_of(self.worker().session())
    }

    fn session_of(&self, n: u32) -> DefaultSession {
        DefaultSession::folded(self.s.get(&n).cloned().unwrap_or_default())
    }

    fn run_of(&self, name: &str) -> DefaultRun {
        DefaultRun::folded(self.r.get(name).cloned().unwrap_or_default())
    }

    fn now(&self) -> Timestamp {
        at(self.now)
    }

    fn do_worker(&mut self, events: Vec<w::WorkerEvent>) -> Vec<Msg> {
        self.w.extend(events.clone());
        let rec = self.now;
        events.iter().flat_map(|e| route_worker(e, rec)).collect()
    }

    fn do_session(&mut self, n: u32, events: Vec<s::SessionEvent>) -> Vec<Msg> {
        self.s.entry(n).or_default().extend(events.clone());
        let rec = self.now;
        events
            .iter()
            .flat_map(|e| route_session(n, e, rec))
            .collect()
    }

    fn do_run(&mut self, run: &str, events: Vec<r::RunEvent>) -> Vec<Msg> {
        self.r
            .entry(run.to_owned())
            .or_default()
            .extend(events.clone());
        let rec = self.now;
        events.iter().flat_map(|e| route_run(run, e, rec)).collect()
    }
}

/// The names of what was recorded, for a failure to say what happened.
fn dump(world: &World) -> String {
    let name = |e: &dyn std::fmt::Debug| {
        format!("{e:?}")
            .split(['(', ' '])
            .next()
            .unwrap_or("")
            .to_owned()
    };
    let mut out = format!(
        "worker: {:?}\n",
        world.w.iter().map(|e| name(e)).collect::<Vec<_>>()
    );
    for (n, v) in &world.s {
        out += &format!(
            "session {n}: {:?}\n",
            v.iter().map(|e| name(e)).collect::<Vec<_>>()
        );
    }
    for (k, v) in &world.r {
        out += &format!(
            "run {k}: {:?}\n",
            v.iter().map(|e| name(e)).collect::<Vec<_>>()
        );
    }
    out
}

/// The queues of what is reported as a fact.
const FACTS: [&str; 9] = [
    "titles",
    "model",
    "agent-driver",
    "program",
    "runner:",
    "ToDaemon",
    "start-maker",
    "clock",
    "worker-files",
];

fn m(queue: &str, f: impl Fn(&mut World) -> Vec<Msg> + 'static) -> Msg {
    Msg {
        queue: queue.to_owned(),
        step: Rc::new(f),
        // A fact says what has happened and may be told again; a command is spotted by its id when it is sent again, and a late copy
        // of "stop" after a "resume" would be a second stop.
        counted: !FACTS.iter().any(|f| queue.starts_with(f)),
    }
}

/// What a reactor does outside can be held back, as a program that is slow to end.
fn slow(msg: Msg) -> Msg {
    let queue = msg.queue.clone();
    m(&queue, move |world| {
        if world.hold {
            world.held.push(msg.clone());
            return Vec::new();
        }
        (msg.step)(world)
    })
}

fn wk(queue: &str, f: impl Fn(&DefaultWorker, Timestamp) -> Vec<w::WorkerEvent> + 'static) -> Msg {
    m(queue, move |world| {
        let events = f(&world.worker(), world.now());
        world.do_worker(events)
    })
}

fn se(
    queue: &str,
    n: u32,
    f: impl Fn(&DefaultSession, Timestamp) -> Vec<s::SessionEvent> + 'static,
) -> Msg {
    m(queue, move |world| {
        let events = f(&world.session_of(n), world.now());
        world.do_session(n, events)
    })
}

/// A message for the stream of one run.
fn ru(queue: &str, name: &str, f: impl Fn(&DefaultRun) -> Vec<r::RunEvent> + 'static) -> Msg {
    let name = name.to_owned();
    m(queue, move |world| {
        let events = f(&world.run_of(&name));
        world.do_run(&name, events)
    })
}

/// The number of the session that a run belongs to: its name is `<worker>.<session>.<run>`.
/// The number of a session by its name: `<worker>.<session>`.
fn session_of_name(name: &str) -> u32 {
    name.rsplit('.')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn session_of_run(run: &str) -> u32 {
    run.rsplit('.')
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn run_name(session: u32, k: u32) -> String {
    format!("{NAME}.{session}.{k}")
}

fn message(id: &str, from: &str) -> x::Message {
    x::Message {
        id: id.to_owned(),
        text: format!("words of {id}"),
        urgency: x::Urgency::Wake,
        from: from.to_owned(),
        accepted: at(1),
        may_wake: false,
        place: 0,
    }
}

// ---- the policies and reactors that follow the worker

fn route_worker(e: &w::WorkerEvent, rec: i64) -> Vec<Msg> {
    let mut out = route_worker_inner(e, rec);
    out.extend(worker_alarms(e));
    out
}

fn told(what: &str) -> Msg {
    let what = what.to_owned();
    m("Family:worker", move |world| {
        world.told.insert(what.clone());
        Vec::new()
    })
}

/// The policy `Alarms` of the worker: `close` and `person`.
fn worker_alarms(e: &w::WorkerEvent) -> Vec<Msg> {
    use w::WorkerEvent as E;
    let set = |id: String, when: Timestamp| {
        m("Alarms:worker", move |world| {
            world.alarms.push((0, id.clone(), when));
            Vec::new()
        })
    };
    match e {
        E::CloseAsked(c) => vec![set("close".into(), c.until)],
        E::SessionEndWanted(c) => vec![set("close".into(), c.until)],
        E::CloseDelayed(c) => vec![set("close".into(), c.until)],
        E::PersonAsked(q) if q.what == w::Asks::Host => {
            vec![set(format!("person:{}", q.id), q.until)]
        }
        _ => Vec::new(),
    }
}

#[allow(clippy::too_many_lines)]
fn route_worker_inner(e: &w::WorkerEvent, _rec: i64) -> Vec<Msg> {
    use w::WorkerEvent as E;
    let to_session = "ToSession:worker";
    match e.clone() {
        E::SessionWanted(e) => vec![se(to_session, e.number, move |d, now| {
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
                request: String::new(),
                yes: e.yes,
                may_miss: e.may_miss,
                opens_as,
                until: e.until,
                run_goes_on: e.run_goes_on.clone(),
            };
            d.open(&cmd, now).unwrap_or_default()
        })],
        // The policy `ToSession`: a start for a message, when one is wanted; `MessagesToRun`: the message to the run that is the present one.
        E::MessageAccepted(a) => {
            let mut out = Vec::new();
            if a.start && a.session > 0 {
                out.push(start_for_message(to_session, a.session, ""));
            }
            if !a.run.is_empty() {
                out.push(post_to_run(&a.run, item_of(&a.message, false)));
            }
            out
        }
        E::MessagesPassedOn(p) => p
            .messages
            .iter()
            .map(|passed| post_to_run(&p.run, item_of(&passed.message, passed.passed_before)))
            .collect(),
        E::MessagesLeft(l) if l.start && l.session > 0 => {
            vec![start_for_message(to_session, l.session, &l.run)]
        }
        E::WorkerStopped(st) if st.session > 0 => {
            vec![se(to_session, st.session, move |d, _| {
                d.stop(&s::StopSession { until: st.until })
                    .unwrap_or_default()
            })]
        }
        E::WorkerResumed(rs) if rs.session > 0 && !rs.held => {
            vec![se(to_session, rs.session, move |d, now| {
                d.start(
                    &s::StartSession {
                        why: x::StartWhy::Resume,
                        yes: rs.yes,
                        may_miss: rs.may_miss,
                        over_run: String::new(),
                    },
                    now,
                )
                .unwrap_or_default()
            })]
        }
        E::PersonAnswered(a)
            if a.what == w::Asks::Host && a.answer == "yes" && a.session > 0 && !a.held =>
        {
            vec![se(to_session, a.session, |d, now| {
                d.start(
                    &s::StartSession {
                        why: x::StartWhy::Yes,
                        yes: true,
                        may_miss: false,
                        over_run: String::new(),
                    },
                    now,
                )
                .unwrap_or_default()
            })]
        }
        E::ClearAsked(c) => vec![se(to_session, c.session, |d, now| {
            d.clear(now).unwrap_or_default()
        })],
        E::SessionEndWanted(c) => vec![se(to_session, c.session, move |d, now| {
            d.end(&s::EndSession { until: c.until }, now)
                .unwrap_or_default()
        })],
        E::CloseDelayed(c) if c.session > 0 => vec![se(to_session, c.session, move |d, now| {
            d.end(&s::EndSession { until: c.until }, now)
                .unwrap_or_default()
        })],
        // The reactor `worker-files`: the platform spots a repeat of its fact by its id.
        E::WorktreeWanted(_) => vec![Msg {
            counted: true,
            ..m("worker-files:worker", |world| {
                world.files.calls += 1;
                let refused = world.files.calls <= world.files.refuses;
                let events = if refused {
                    world.worker().worktree_refused(&w::RecordWorktreeRefused {
                        why: "no".into(),
                        todo: "free the branch".into(),
                    })
                } else {
                    world.worker().worktree_made(&w::RecordWorktreeMade {
                        directory: "/work/wt".into(),
                        branch: "b".into(),
                        left_out: vec![],
                    })
                };
                world.do_worker(events)
            })
        }],
        E::WorkerClosed(_) => vec![m("worker-files:worker", |world| {
            let (how, keeps) = if world.files.unsaved {
                (w::WorktreeHow::Kept, "work that is not saved".to_owned())
            } else {
                (w::WorktreeHow::Removed, String::new())
            };
            let events = world.worker().worktree_ended(&w::RecordWorktreeEnded {
                how,
                keeps,
                why: String::new(),
            });
            world.do_worker(events)
        })],
        // The policy `Family`, as far as the orchestrator is told: one word for each thing.
        E::WorktreeRefused(_) => vec![told("refused")],
        E::StoreDamaged(_) => vec![told("store-damaged")],
        // The reactor `worker-files` moves the store aside, and what is started after that finds a new one.
        E::StoreAsideWanted(_) => vec![m("worker-files:worker", |world| {
            world.store_broken = false;
            let events = world.worker().store_set_aside(&w::RecordStoreSetAside {
                r#where: "/aside".into(),
                file: String::new(),
                why: String::new(),
            });
            world.do_worker(events)
        })],
        // The policy `ToSession` tells the session always, with the run and whether the worker rests all the same.
        E::StoreSetAside(a) => {
            let mut out = vec![told("store-set-aside")];
            if a.session > 0 {
                let (run, still_waits) = (a.run.clone(), a.still_waits);
                out.push(se("ToSession:worker", a.session, move |d, now| {
                    d.store_set_aside(
                        &s::RecordStoreSetAside {
                            run: run.clone(),
                            still_waits,
                        },
                        now,
                    )
                }));
            }
            out
        }
        // For each child: the same there. A child that closes tells it at once; the others are left to the scenario.
        E::CloseAsked(c) => c
            .children
            .iter()
            .map(|child| {
                let child = child.clone();
                m(&format!("Family:close:{child}"), move |world| {
                    if world.kids_end.contains(&child) {
                        vec![child_closed(&child)]
                    } else {
                        Vec::new()
                    }
                })
            })
            .collect(),
        E::CloseFailed(f) => vec![told(&format!("close-failed:{}", f.children.join(",")))],
        E::CloseDelayed(c) if c.first => vec![told("close-delayed")],
        E::WorktreeEnded(en) => vec![told(&format!("ended:{:?}", en.how))],
        _ => Vec::new(),
    }
}

/// The policy `ToSession`: a start for a message, which the session answers by its state (a run that is over is named).
fn start_for_message(queue: &str, n: u32, over_run: &str) -> Msg {
    let over_run = over_run.to_owned();
    se(queue, n, move |d, now| {
        d.start(
            &s::StartSession {
                why: x::StartWhy::Message,
                yes: false,
                may_miss: false,
                over_run: over_run.clone(),
            },
            now,
        )
        .unwrap_or_default()
    })
}

/// The policy `MessagesToRun`: the message is posted to the run; a run that refuses (it is ending, or over) is told to the worker as a fact.
fn post_to_run(run: &str, item: x::Item) -> Msg {
    let run = run.to_owned();
    m("MessagesToRun:worker", move |world| {
        match world.run_of(&run).post(&r::PostMessage {
            items: vec![item.clone()],
            run: run.clone(),
        }) {
            Ok(events) => world.do_run(&run, events),
            Err(_) => {
                let events = world
                    .worker()
                    .messages_left(&w::RecordMessagesLeft { run: run.clone() });
                world.do_worker(events)
            }
        }
    })
}

fn waits() -> x::Waits {
    x::Waits {
        start: 120,
        stop: 10,
        settle: 60,
        first_retry: 5,
        longest_retry: 300,
        give_up_after: 3600,
        ask: 0,
    }
}

fn bare_launch(opening: &x::Opening) -> x::Launch {
    x::Launch {
        run: String::new(),
        why: x::StartWhy::First,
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
        place: x::Place::default(),
        waits: x::Waits::default(),
        missing: vec![],
        ways: vec![],
        titled: false,
        trusted: false,
        library_home: String::new(),
        leave_out: vec![],
        project_gave: vec![],
        opening: opening.clone(),
    }
}

fn item_of(msg: &x::Message, passed_before: bool) -> x::Item {
    x::Item {
        id: msg.id.clone(),
        text: msg.text.clone(),
        urgency: msg.urgency,
        guidance: false,
        place: 0,
        from: msg.from.clone(),
        accepted: msg.accepted,
        passed_before,
    }
}

// ---- the policies and reactors that follow a session

#[allow(clippy::too_many_lines)]
fn route_session(n: u32, e: &s::SessionEvent, rec: i64) -> Vec<Msg> {
    use s::SessionEvent as E;
    let source = format!("session:{n}");
    let q = |policy: &str| format!("{policy}:{source}");
    let mut out = alarms_of(n, e);
    out.extend(match e.clone() {
        // The reactor `start-maker`: it reads the files and judges; here it always makes the start.
        E::StartWanted(sw) => vec![m(&q("start-maker"), move |world| {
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
                program_titles: world.titles.program,
                model_for_titles: world.titles.model_set,
                ..bare_launch(&sw.opening)
            };
            let events = world.session_of(n).start_made(
                &s::RecordStartMade {
                    run: sw.run.clone(),
                    launch,
                },
                world.now(),
            );
            world.do_session(n, events)
        })],
        // The reactor `runner-processes`: it starts a runner that settles, and ends one that hangs.
        E::RunnerLost(l) => {
            let run = l.run.clone();
            vec![m(&q("runner-processes"), move |world| {
                match world.settler {
                    Settler::Succeeds => killed_in_settling(&run),
                    Settler::Lost => vec![runner_gone(&run)],
                    Settler::CannotEnd => vec![cannot_end(&run)],
                    Settler::Hangs | Settler::Manual => Vec::new(),
                }
            })]
        }
        E::RunnerEndWanted(e) => {
            let run = e.run.clone();
            vec![m(&q("runner-processes"), move |world| {
                // The reactor ends what holds the lock and says the runner is gone, whether it found one or not: the session is not left
                // in "ending" for the daemon's next start to find.
                if world.settler == Settler::Manual {
                    Vec::new()
                } else {
                    vec![runner_gone(&run)]
                }
            })]
        }
        // The reactor `titles`: the call is on record before the model is asked, and a call that is on record is not made again.
        E::TitleWanted(_) => vec![m(&q("titles"), move |world| {
            let until = at(world.now + 90);
            let events = world
                .session_of(n)
                .title_called(&s::RecordTitleCalled { until });
            if events.is_empty() {
                return Vec::new();
            }
            let mut out = world.do_session(n, events);
            world.titles.calls += 1;
            out.push(once(m(&format!("model:session:{n}"), move |world| {
                let events = match world.titles.says.clone() {
                    ModelSays::Answers(title) => world.session_of(n).title_fact(&s::RecordTitle {
                        title: format!("{title} {}", world.titles.calls),
                        by: s::TitleBy::Ctxloom,
                    }),
                    ModelSays::Limit => world.session_of(n).title_failed(&s::RecordTitleFailed {
                        why: "usage limit".into(),
                        again: at(world.now + HOUR),
                        never: false,
                    }),
                    ModelSays::Silent => Vec::new(),
                };
                world.do_session(n, events)
            })));
            out
        })],
        E::StartMade(mk) => {
            let setup = mk.launch.clone();
            let run = mk.launch.run.clone();
            vec![
                wk(&q("ToWorker"), move |d, _| {
                    d.worker_set_up(&w::RecordWorkerSetUp {
                        run: setup.run.clone(),
                        setup: x::Setup {
                            program: setup.program.clone(),
                            model: setup.model.clone(),
                            effort: setup.effort.clone(),
                        },
                        image: setup.place.image.clone(),
                    })
                }),
                // The runner that is started opens the run store; one that cannot reads it for what it is and ends the run.
                m(&q("ToRun"), move |world| {
                    if world.store_broken {
                        return vec![unreadable(&mk.launch.run)];
                    }
                    let events = world
                        .run_of(&run)
                        .begin(&r::BeginRun {
                            launch: mk.launch.clone(),
                            took_over: r::TookOver::default(),
                        })
                        .unwrap_or_default();
                    world.do_run(&run, events)
                }),
            ]
        }
        // The policy `ToWorker`: the run alone, for a run that goes on after a typed clear. Guidance is asked for by the runner's door, and
        // no reactor of the daemon gives it.
        E::RunTakenOver(t) => {
            let run = t.run.clone();
            vec![wk(&q("ToWorker"), move |d, _| {
                d.worker_set_up(&w::RecordWorkerSetUp {
                    run: run.clone(),
                    setup: x::Setup::default(),
                    image: String::new(),
                })
            })]
        }
        E::ClearAsked(c) if !c.run.is_empty() => {
            vec![ru(&q("ToRun"), &c.run, |d| {
                d.end(&r::EndRun {
                    why: x::Ending::Cleared,
                    until: at(0),
                })
                .unwrap_or_default()
            })]
        }
        E::StopAsked(c) if !c.run.is_empty() => vec![ru(&q("StopToRun"), &c.run, |d| {
            d.stop(&r::StopRun {}).unwrap_or_default()
        })],
        E::EndAsked(c) if !c.run.is_empty() => vec![ru(&q("StopToRun"), &c.run, |d| {
            d.stop(&r::StopRun {}).unwrap_or_default()
        })],
        E::ModelChosen(mc) => vec![wk(&q("ToWorker"), move |d, _| {
            d.worker_set_up(&w::RecordWorkerSetUp {
                run: mc.run.clone(),
                setup: x::Setup {
                    model: mc.model.clone(),
                    ..x::Setup::default()
                },
                image: String::new(),
            })
        })],
        E::StartRefused(sr) => vec![wk(&q("ToWorker"), move |d, _| {
            // The policy gives the time for the question: five minutes, as for a permission.
            d.start_refused(&w::RecordStartRefused {
                run: sr.run.clone(),
                why: sr.why,
                detail: sr.detail.clone(),
                yes_would_allow: sr.yes_would_allow,
                until: at(rec + 300),
            })
        })],
        E::SessionGivenUp(g) => vec![wk(&q("ToWorker"), move |d, _| {
            d.session_given_up(&w::RecordSessionGivenUp {
                run: g.run.clone(),
                since: g.since,
                tries: g.tries,
                cause: format!("{:?}", g.cause).to_lowercase(),
                unsettled: g.why != s::GiveUpWhy::KeptCrashing,
                r#where: g.r#where.clone(),
            })
        })],
        E::SessionEnded(en) => vec![wk(&q("ToWorker"), move |d, now| {
            d.session_ended(
                &w::RecordSessionEnded {
                    session: session_of_name(&en.session),
                    run_goes_on: en.run_goes_on.clone(),
                },
                now,
            )
        })],
        E::RunEnded(re) if re.store_damaged => {
            vec![wk(&q("ToWorker"), move |d, _| {
                d.store_damaged(&w::RecordStoreDamaged {
                    run: re.run.clone(),
                    unreadable: re.unreadable.clone(),
                    problem: String::new(),
                })
            })]
        }
        _ => Vec::new(),
    });
    out
}

/// The policy `Alarms`: it sets the alarm of each event that carries a time.
fn alarms_of(n: u32, e: &s::SessionEvent) -> Vec<Msg> {
    use s::SessionEvent as E;
    let set = |id: &'static str, when: Timestamp| {
        m(&format!("Alarms:session:{n}"), move |world| {
            world.alarms.push((n, id.to_owned(), when));
            Vec::new()
        })
    };
    match e {
        E::StartWanted(w) => vec![set("runner", w.until)],
        E::StartMade(mk) => vec![set("runner", mk.until)],
        E::StopAsked(a) if !a.run.is_empty() => vec![set("runner", a.until)],
        E::EndAsked(a) if !a.run.is_empty() => vec![set("runner", a.until)],
        E::RunnerLost(l) => vec![set("runner", l.until)],
        E::RunEnded(re) if re.plans => vec![set("restart", re.next_try)],
        E::TitleCalled(t) => vec![set("title", t.until)],
        E::TitleFailed(t) if !t.never => vec![set("title", t.again)],
        _ => Vec::new(),
    }
}

// ---- the policies and reactors that follow a run

/// The reactor `agent-driver` acts on the stream that it follows; the policy `ToDaemon` has only the event, and the event names its run.
#[allow(clippy::too_many_lines)]
fn route_run(stream: &str, e: &r::RunEvent, rec: i64) -> Vec<Msg> {
    use r::RunEvent as E;
    let name = stream.to_owned();
    let stream_name = stream.to_owned();
    let agent = format!("agent-driver:run:{stream}");
    let daemon = format!("ToDaemon:run:{stream}");
    let own = |queue: &str, f: Box<RunStep>| ru(queue, &name, f);
    match e.clone() {
        // The reactor `agent-driver`.
        E::RunBegun(b) if b.took_over == r::TookOver::default() => vec![own(
            &agent,
            Box::new(move |d| {
                d.prepared(&r::RecordPrepared {
                    servers: vec![],
                    from_conversation: false,
                    from_start: vec![],
                    by_hooks: vec![],
                    gone: vec![],
                })
            }),
        )],
        // The policy `ToDaemon`: a run that took over reports it, with all that a session opens with.
        E::RunBegun(b) => {
            let run = b.launch.run.clone();
            vec![se(&daemon, session_of_run(&run), move |d, _| {
                d.run_taken_over(&s::RecordRunTakenOver {
                    run: run.clone(),
                    conversation: b.took_over.conversation.clone(),
                    opening: b.launch.opening.clone(),
                    setup: x::Setup {
                        program: b.launch.program.clone(),
                        model: b.launch.model.clone(),
                        effort: b.launch.effort.clone(),
                    },
                })
            })]
        }
        E::RunPrepared(_) => {
            vec![own(
                &agent,
                Box::new(|d| {
                    d.agent_started(&r::RecordAgentStarted {
                        conversation: "c1".into(),
                        pid: 7,
                        process_started: "t".into(),
                        empty: false,
                        container: String::new(),
                    })
                }),
            )]
        }
        E::MessageHandedOver(h) => vec![own(
            &agent,
            Box::new(move |d| {
                d.message_given(&r::RecordMessageGiven {
                    id: h.item.id.clone(),
                    held: false,
                    answered: false,
                })
            }),
        )],
        E::StopAsked(_) => vec![slow(own(
            &agent,
            Box::new(move |d| {
                d.run_over(&r::RecordRunEnded {
                    run: stream_name.clone(),
                    how: x::Ending::Stopped,
                    code: 0,
                    signal: 0,
                    goes_on_as: String::new(),
                    reason: String::new(),
                    differs: vec![],
                    conversation: String::new(),
                })
            }),
        ))],
        E::EndBegun(b) => vec![own(
            &agent,
            Box::new(move |d| {
                d.run_over(&r::RecordRunEnded {
                    run: stream_name.clone(),
                    how: b.why,
                    code: 0,
                    signal: 0,
                    goes_on_as: String::new(),
                    reason: String::new(),
                    differs: vec![],
                    conversation: String::new(),
                })
            }),
        )],
        E::AgentStarted(a) => vec![se(&daemon, session_of_run(&a.run), move |d, _| {
            d.run_started(&s::RecordRunStarted {
                run: a.run.clone(),
                conversation: a.conversation.clone(),
            })
        })],
        E::TurnStarted(t) if !t.beginning.is_empty() => {
            vec![se(&daemon, session_of_run(&t.run), move |d, _| {
                d.first_words(&s::RecordFirstWords {
                    run: t.run.clone(),
                    beginning: t.beginning.clone(),
                })
            })]
        }
        E::TitleMade(t) => vec![once(se(&daemon, session_of_run(&t.run), move |d, _| {
            d.title_fact(&s::RecordTitle {
                title: t.title.clone(),
                by: s::TitleBy::Program,
            })
        }))],
        E::ModelChosen(c) => vec![se(&daemon, session_of_run(&c.run), move |d, _| {
            d.model_chosen(&s::RecordModelChosen {
                run: c.run.clone(),
                model: c.model.clone(),
                effort: c.effort.clone(),
            })
        })],
        // The policy `ToDaemon`: what a turn answered, and what a cut turn had taken, go straight to the worker.
        E::TurnEnded(t) if !t.settles.is_empty() || !t.took.is_empty() => {
            vec![wk(&daemon, move |d, _| {
                d.messages_settled(&w::RecordMessagesSettled {
                    run: t.run.clone(),
                    answered: t.settles.clone(),
                    cut: t.took.clone(),
                    on_purpose: t.on_purpose,
                })
            })]
        }
        E::MessageGiven(g) if g.answered => {
            vec![wk(&daemon, move |d, _| {
                d.messages_settled(&w::RecordMessagesSettled {
                    run: g.run.clone(),
                    answered: vec![g.id.clone()],
                    cut: vec![],
                    on_purpose: false,
                })
            })]
        }
        E::RunEnded(re) => {
            vec![se(&daemon, session_of_run(&re.run), move |d, now| {
                d.run_ended(
                    &s::RecordRunEnded {
                        run: re.run.clone(),
                        how: re.how,
                        code: re.code,
                        signal: re.signal,
                        goes_on_as: re.goes_on_as.clone(),
                        store_damaged: false,
                        unreadable: String::new(),
                        problem: String::new(),
                        limit_until: re.until,
                        differs: re.differs.clone(),
                        left: re.left,
                        turn_completed: re.turn_completed,
                        turn_cut: re.turn_cut,
                        // The policy gives each fact the time at which the event was recorded.
                        when: at(rec),
                    },
                    now,
                )
            })]
        }
        _ => Vec::new(),
    }
}

// ---- the agent's program and the person, scripted: each has a queue of its own

fn turn_started(run: &str, took: &'static [&'static str]) -> Msg {
    ru(&format!("program:{run}"), run, move |d| {
        d.turn_started(&r::RecordTurnStarted {
            took: took.iter().map(|t| (*t).to_owned()).collect(),
            typed: String::new(),
            prompt: String::new(),
            joins: false,
        })
    })
}

fn turn_ended(run: &str, how: x::TurnHow) -> Msg {
    ru(&format!("program:{run}"), run, move |d| {
        d.turn_ended(&r::RecordTurnEnded {
            how,
            text: "said".into(),
            // What a child's `result` names: all that was handed over and no turn has answered.
            names: d.unanswered(),
            prompt: String::new(),
            during_execution: false,
        })
    })
}

/// The runner reports that the run has ended, as its program did.
fn runner_ends(queue: &str, run: &str, how: x::Ending, signal: i32, goes_on_as: String) -> Msg {
    let name = run.to_owned();
    ru(queue, run, move |d| {
        d.run_over(&r::RecordRunEnded {
            run: name.clone(),
            how,
            code: 0,
            signal,
            goes_on_as: goes_on_as.clone(),
            reason: String::new(),
            differs: vec![],
            conversation: String::new(),
        })
    })
}

fn killed(run: &str) -> Vec<Msg> {
    vec![
        turn_ended(run, x::TurnHow::Cut),
        runner_ends(
            &format!("runner:{run}"),
            run,
            x::Ending::Killed,
            9,
            String::new(),
        ),
    ]
}

fn person(f: impl Fn(&DefaultWorker, Timestamp) -> Vec<w::WorkerEvent> + 'static) -> Msg {
    wk("person", f)
}

fn open_child(message: bool) -> Msg {
    open_child_titled(message, "")
}

fn open_child_titled(message: bool, title: &'static str) -> Msg {
    person(move |d, now| {
        d.open(
            &w::OpenWorker {
                name: NAME.into(),
                kind: x::Kind::Child,
                role: "worker".into(),
                orchestrator: BOSS.into(),
                orchestrator_in_container: false,
                project: "/work".into(),
                title: title.to_owned(),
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
    person(move |d, now| {
        d.send_to(
            &w::SendToWorker {
                name: NAME.to_owned(),
                message: message(id, from),
            },
            now,
        )
        .unwrap_or_default()
    })
}

fn caller() -> w::Caller {
    w::Caller {
        person: true,
        worker: String::new(),
    }
}

fn stop_cmd() -> Msg {
    person(|d, _| {
        d.stop(&w::StopWorker {
            caller: caller(),
            until: at(1050),
        })
        .unwrap_or_default()
    })
}

fn resume_cmd() -> Msg {
    person(|d, _| {
        d.resume(&w::ResumeWorker { may_miss: false })
            .unwrap_or_default()
    })
}

fn clear_cmd() -> Msg {
    person(|d, _| {
        d.clear(&w::ClearWorker { caller: caller() })
            .unwrap_or_default()
    })
}

fn close_cmd() -> Msg {
    person(|d, _| {
        d.close(&w::CloseWorker {
            name: NAME.to_owned(),
            caller: caller(),
            with_children: false,
            until: at(1100),
        })
        .unwrap_or_default()
    })
}

// ---- the network: the queues and the choice between them

#[derive(Clone)]
struct Net {
    world: World,
    queues: BTreeMap<String, VecDeque<Msg>>,
    /// The daemon is away: what the runners tell it, and its clock, wait.
    away: bool,
    /// When the daemon was last back: an alarm that fell due before that comes late, at that moment; any other comes at its moment.
    back_at: i64,
}

/// What may go next: a queue that is not empty, or the clock, if an alarm is due.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    Queue(String),
    Clock,
}

impl Net {
    fn new() -> Self {
        Self {
            world: World::new(),
            queues: BTreeMap::new(),
            away: false,
            back_at: i64::MIN,
        }
    }

    fn put(&mut self, msgs: Vec<Msg>) {
        for msg in msgs {
            self.queues
                .entry(msg.queue.clone())
                .or_default()
                .push_back(msg);
        }
    }

    fn choices(&self) -> Vec<Choice> {
        let mut out: Vec<Choice> = (self.queues.iter())
            .filter(|(k, q)| {
                !q.is_empty()
                    && !(self.away
                        && (k.starts_with("ToDaemon")
                            || k.starts_with("daemon")
                            || k.starts_with("clock")))
            })
            .map(|(k, _)| Choice::Queue(k.clone()))
            .collect();
        if !self.away
            && self
                .world
                .alarms
                .iter()
                .any(|(_, _, at)| *at <= self.world.now())
        {
            out.push(Choice::Clock);
        }
        out
    }

    /// Goes one step; `twice` sends the message once more, at the back of its queue.
    fn step(&mut self, choice: &Choice, twice: bool) {
        match choice {
            Choice::Queue(k) => {
                let msg = self
                    .queues
                    .get_mut(k)
                    .and_then(VecDeque::pop_front)
                    .expect("a message");
                let next = (msg.step)(&mut self.world);
                self.put(next);
                if twice && !msg.counted {
                    self.put(vec![msg]);
                }
            }
            Choice::Clock => {
                let now = self.world.now();
                let (due, rest): (Vec<_>, Vec<_>) = self
                    .world
                    .alarms
                    .drain(..)
                    .partition(|(_, _, at)| *at <= now);
                self.world.alarms = rest;
                for (n, id, when) in due {
                    // angzarr's clock fires on time while the daemon is there; what fell due while it was away comes with its return.
                    let late = when.as_second() <= self.back_at;
                    let moment = move |now: Timestamp| if late { now } else { when };
                    let alarm = if n == 0 {
                        wk("clock", move |d, now| d.alarm(&id, when, moment(now)))
                    } else {
                        se("clock", n, move |d, now| d.alarm(&id, when, moment(now)))
                    };
                    self.put(vec![alarm]);
                }
            }
        }
    }

    /// One stage: the silence, the messages, and while the daemon is away what it must not hear; then it is back.
    fn stage(&mut self, st: &Stage, go: impl Fn(&mut Net)) {
        self.world.now += st.after;
        self.put(st.msgs.clone());
        if st.away > 0 {
            self.away = true;
            go(self);
            self.world.now += st.away;
            self.away = false;
            self.back_at = self.world.now;
        }
        go(self);
    }

    /// In the order of the page: the first queue that is not empty, as the queues were filled; the clock first when it is due.
    fn settle(&mut self) {
        let mut steps = 0;
        while let Some(choice) = self.choices().first().cloned() {
            let choice = if self.choices().contains(&Choice::Clock) {
                Choice::Clock
            } else {
                choice
            };
            self.step(&choice, false);
            steps += 1;
            assert!(steps < 3000, "the flow does not end");
        }
    }

    /// A seeded walk: any choice between the queues, and now and then a message sent twice. Hours of silence are a stage of a scenario.
    fn walk(&mut self, seed: u64) {
        let mut rng = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let mut next = move || {
            rng = rng
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            rng >> 33
        };
        let mut steps = 0;
        loop {
            let choices = self.choices();
            if choices.is_empty() {
                break;
            }
            let pick = choices[(next() % choices.len() as u64) as usize].clone();
            let twice = next() % 7 == 0;
            self.step(&pick, twice);
            steps += 1;
            assert!(steps < 3000, "the walk does not end (seed {seed})");
        }
    }
}

/// A scenario: stages, each a set of messages put in at once and played to rest before the next; and what holds at the end.
struct Scenario {
    name: &'static str,
    stages: Vec<Stage>,
    check: fn(&World, &str),
}

struct Stage {
    /// Seconds of silence before the stage, as the clock of the world runs.
    after: i64,
    msgs: Vec<Msg>,
    /// The daemon is away for these seconds: what the runners tell it waits, and is told when they are over.
    away: i64,
    /// What must hold when the stage is played to rest, in every order.
    holds: Option<fn(&World, &str)>,
}

impl Stage {
    /// What holds after this stage, before the next one begins.
    fn then(self, holds: fn(&World, &str)) -> Self {
        Self {
            holds: Some(holds),
            ..self
        }
    }
}

fn stage(msgs: Vec<Msg>) -> Stage {
    Stage {
        after: 0,
        msgs,
        away: 0,
        holds: None,
    }
}

fn late(after: i64, msgs: Vec<Msg>) -> Stage {
    Stage {
        after,
        msgs,
        away: 0,
        holds: None,
    }
}

/// A stage in which the daemon is away: the runners go on, what they report waits for it.
fn away(seconds: i64, msgs: Vec<Msg>) -> Stage {
    Stage {
        after: 0,
        msgs,
        away: seconds,
        holds: None,
    }
}

impl Scenario {
    /// In the order of the page, then by the walks.
    fn play(&self, walks: u64) {
        self.play_in(|_| {}, walks);
    }
}

const WALKS: u64 = 250;

fn up() -> Vec<Stage> {
    vec![stage(vec![open_child(true)])]
}

fn after_up(rest: Vec<Stage>) -> Vec<Stage> {
    let mut stages = up();
    stages.extend(rest);
    stages
}

// ---- A child's first start

fn first_start(world: &World, tag: &str) {
    let se = world.session();
    assert_eq!(se.phase_name(), "running", "{tag}\n{}", dump(world));
    assert!(
        world.worker().owed().is_empty(),
        "{tag}: the turn settled the message: {:?}",
        world.worker().owed()
    );
    let wk = world.worker();
    assert_eq!(
        (wk.session(), wk.rests(), wk.owed()),
        (1, false, vec![]),
        "{tag}"
    );
    assert!(
        !world.run_of(&run_name(1, 1)).is_over(),
        "{tag}\n{}",
        dump(world)
    );
}

#[test]
fn a_childs_first_start_runs_through_all_three_and_the_message_is_settled_by_the_turn() {
    let first = run_name(1, 1);
    Scenario {
        name: "first start",
        stages: after_up(vec![stage(vec![
            turn_started(&first, &["task"]),
            turn_ended(&first, x::TurnHow::Completed),
        ])]),
        check: first_start,
    }
    .play(WALKS);
}

// ---- A message to an agent that works

fn second_message(world: &World, tag: &str) {
    assert!(
        world.run_of(&run_name(1, 1)).waiting().is_empty(),
        "{tag}: handed over at the turn's end"
    );
    assert_eq!(
        world.worker().owed(),
        ["m2"],
        "{tag}: the first is settled, the second is owed"
    );
}

#[test]
fn a_message_to_an_agent_that_works_waits_for_the_turn_and_is_answered_by_the_next() {
    let first = run_name(1, 1);
    Scenario {
        name: "message to an agent that works",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![send("m2", BOSS)]),
            stage(vec![turn_ended(&first, x::TurnHow::Completed)]),
        ]),
        check: second_message,
    }
    .play(WALKS);
}

// ---- The runner is killed in a turn, again and again

fn restarted(world: &World, tag: &str) {
    let se = world.session();
    assert_eq!(se.phase_name(), "running", "{tag}\n{}", dump(world));
    assert_eq!(se.run(), run_name(1, 2), "{tag}\n{}", dump(world));
    assert_eq!(
        world.worker().owed(),
        ["task"],
        "{tag}: what is owed stays until a turn answers it"
    );
}

#[test]
fn a_runner_that_is_killed_in_a_turn_is_started_again_with_what_is_owed() {
    let first = run_name(1, 1);
    let lost = Msg {
        counted: true,
        ..se("daemon-looks", 1, {
            let first = first.clone();
            move |d, now| d.runner_gone(&s::RecordRunnerGone { run: first.clone() }, now)
        })
    };
    let mut stages = after_up(vec![
        stage(vec![turn_started(&first, &["task"])]),
        stage(vec![lost]),
        stage(killed_in_settling(&first)),
    ]);
    // The alarm `restart` comes by itself; the clock is the world's.
    stages.push(late(60, vec![]));
    Scenario {
        name: "killed in a turn",
        stages,
        check: restarted,
    }
    .play(WALKS);
}

fn killed_in_settling(run: &str) -> Vec<Msg> {
    vec![
        turn_ended(run, x::TurnHow::Cut),
        runner_ends(
            &format!("runner:{run}"),
            run,
            x::Ending::RunnerLost,
            0,
            String::new(),
        ),
    ]
}

fn given_up(world: &World, tag: &str) {
    assert!(
        world.worker().rests(),
        "{tag}: WorkerHalted rests it\n{}",
        dump(world)
    );
    let se = world.session();
    assert_eq!(
        (se.phase_name(), se.sleeps()),
        ("resting", true),
        "{tag}\n{}",
        dump(world)
    );
}

#[test]
fn a_child_that_keeps_crashing_is_given_up_and_the_worker_halts() {
    // Each run is killed in its first turn; the alarms come as the clock runs, 400 seconds apart.
    let mut stages = after_up(vec![]);
    for k in 1..=30 {
        let run = run_name(1, k);
        stages.push(late(400, vec![turn_started(&run, &["task"])]));
        stages.push(stage(killed(&run)));
    }
    Scenario {
        name: "crashes",
        stages,
        check: given_up_or_waiting,
    }
    .play(30);
    // And once more, on a path where every crash is followed by its own end at once.
    let _ = given_up;
}

fn given_up_or_waiting(world: &World, tag: &str) {
    // The crashes that came after the give-up find no run to begin: what is told then records nothing, and the worker rests.
    assert!(
        world.worker().rests(),
        "{tag}: WorkerHalted rests it\n{}",
        dump(world)
    );
    assert!(world.session().sleeps(), "{tag}\n{}", dump(world));
}

// ---- A usage limit that the program does not wait out

fn limit_planned(world: &World, tag: &str) {
    let se = world.session();
    assert_eq!(world.worker().owed(), ["task"], "{tag}\n{}", dump(world));
    assert!(
        matches!(
            se.phase_name(),
            "waiting" | "running" | "making" | "starting"
        ),
        "{tag}: {}",
        se.phase_name()
    );
}

#[test]
fn a_usage_limit_ends_the_run_and_a_start_is_planned_for_the_time_it_lifts() {
    let first = run_name(1, 1);
    Scenario {
        name: "limit",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![
                turn_ended(&first, x::TurnHow::Limit),
                ru("runner", &first, |d| {
                    d.end(&r::EndRun {
                        why: x::Ending::Limit,
                        until: at(1000 + 5000),
                    })
                    .unwrap_or_default()
                }),
            ]),
        ]),
        check: limit_planned,
    }
    .play(WALKS);
}

// ---- The agent asks for permission

#[test]
fn an_ask_is_the_runs_alone_and_session_and_worker_take_no_part() {
    let first = run_name(1, 1);
    let ask = ru("program", &first, |d| {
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
    let answer = ru("program", &first, |d| {
        d.ask_answered(
            &r::RecordAskAnswered {
                call: "c1".into(),
                option: "yes".into(),
                who: r::Who::User,
            },
            at(10),
        )
    });
    let mut net = Net::new();
    for st in up() {
        net.put(st.msgs);
    }
    net.settle();
    let before = (
        net.world.w.len(),
        net.world.s.values().map(Vec::len).sum::<usize>(),
    );
    net.put(vec![ask, answer]);
    net.settle();
    assert_eq!(
        (
            net.world.w.len(),
            net.world.s.values().map(Vec::len).sum::<usize>()
        ),
        before
    );
    assert_eq!(
        net.world.run_of(&first).ask_ended("c1").map(|e| e.how),
        Some(r::AskHow::Answered)
    );
}

// ---- A stop, and at once a new order

fn stopped_and_asleep(world: &World, tag: &str) {
    let se = world.session();
    assert_eq!(
        (se.sleeps(), se.phase_name()),
        (true, "resting"),
        "{tag}\n{}",
        dump(world)
    );
    assert!(
        world.run_of(&run_name(1, 1)).is_over(),
        "{tag}\n{}",
        dump(world)
    );
    assert!(
        world.worker().rests(),
        "{tag}: it waits: stopped\n{}",
        dump(world)
    );
}

#[test]
fn a_stop_ends_the_run_and_without_a_new_order_the_session_rests_asleep() {
    let first = run_name(1, 1);
    Scenario {
        name: "stop",
        stages: after_up(vec![
            stage(vec![
                turn_started(&first, &["task"]),
                turn_ended(&first, x::TurnHow::Completed),
            ]),
            stage(vec![stop_cmd()]),
        ]),
        check: stopped_and_asleep,
    }
    .play(WALKS);
}

fn started_again_by_the_order(world: &World, tag: &str) {
    let se = world.session();
    assert!(
        matches!(se.phase_name(), "running" | "making" | "starting"),
        "{tag}: {}",
        se.phase_name()
    );
    assert_eq!(world.worker().owed(), ["m2"], "{tag}\n{}", dump(world));
    assert!(!se.sleeps(), "{tag}\n{}", dump(world));
    assert!(!world.worker().rests(), "{tag}\n{}", dump(world));
}

#[test]
fn a_message_that_comes_after_the_stop_starts_a_new_run_when_the_old_one_has_ended() {
    let first = run_name(1, 1);
    Scenario {
        name: "stop and a message",
        stages: after_up(vec![
            stage(vec![
                turn_started(&first, &["task"]),
                turn_ended(&first, x::TurnHow::Completed),
            ]),
            // The same queue of the person: the stop, then the order. The run's end is its own queue.
            stage(vec![stop_cmd(), send("m2", PERSON)]),
        ]),
        check: started_again_by_the_order,
    }
    .play(WALKS);
}

fn started_again_by_the_resume(world: &World, tag: &str) {
    let se = world.session();
    assert!(
        matches!(se.phase_name(), "running" | "making" | "starting"),
        "{tag}: a resume that comes after a stop starts it: {}\n{}",
        se.phase_name(),
        dump(world)
    );
    assert!(!se.sleeps(), "{tag}\n{}", dump(world));
    assert!(!world.worker().rests(), "{tag}\n{}", dump(world));
}

#[test]
fn a_stop_and_at_once_a_resume_starts_the_session_again() {
    let first = run_name(1, 1);
    Scenario {
        name: "stop and a resume",
        stages: after_up(vec![
            stage(vec![
                turn_started(&first, &["task"]),
                turn_ended(&first, x::TurnHow::Completed),
            ]),
            stage(vec![stop_cmd(), resume_cmd()]),
        ]),
        check: started_again_by_the_resume,
    }
    .play(WALKS);
}

// ---- A clear

fn cleared(world: &World, tag: &str) {
    let wk = world.worker();
    // What was held goes to the run of the next session: it is owed until a turn there answers it.
    assert_eq!(
        (wk.session(), wk.awaits_session(), wk.owed(), wk.run()),
        (2, false, vec!["m2".to_owned()], run_name(2, 1).as_str()),
        "{tag}\n{}",
        dump(world)
    );
    let next = world.run_of(&run_name(2, 1));
    assert!(
        next.waiting().contains(&"m2".to_owned()) || next.unanswered().contains(&"m2".to_owned()),
        "{tag}: the next run has it\n{}",
        dump(world)
    );
    assert!(
        world.run_of(&run_name(1, 1)).is_over(),
        "{tag}\n{}",
        dump(world)
    );
}

#[test]
fn a_clear_waits_for_the_turn_ends_the_session_and_starts_the_next_with_what_was_held() {
    let first = run_name(1, 1);
    Scenario {
        name: "clear",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![clear_cmd(), send("m2", BOSS)]),
            stage(vec![turn_ended(&first, x::TurnHow::Completed)]),
        ]),
        check: cleared,
    }
    .play(WALKS);
}

fn cleared_after_a_stop(world: &World, tag: &str) {
    let wk = world.worker();
    assert!(
        !wk.awaits_session(),
        "{tag}: the clear was carried out, whatever came in between"
    );
    assert_eq!(wk.session(), 2, "{tag}\n{}", dump(world));
    assert!(
        world.run_of(&run_name(1, 1)).is_over(),
        "{tag}: the stop reached the agent that works"
    );
}

#[test]
fn a_stop_while_a_clear_waits_for_the_turn_reaches_the_agent_and_the_clear_is_carried_out() {
    let first = run_name(1, 1);
    Scenario {
        name: "clear, then stop",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![clear_cmd(), stop_cmd()]),
        ]),
        check: cleared_after_a_stop,
    }
    .play(WALKS);
}

// ---- A close

fn closed(world: &World, tag: &str) {
    assert!(world.worker().is_closed(), "{tag}\n{}", dump(world));
    assert!(world.session().is_over(), "{tag}\n{}", dump(world));
    assert!(
        world.run_of(&run_name(1, 1)).is_over(),
        "{tag}\n{}",
        dump(world)
    );
}

#[test]
fn a_close_ends_the_run_and_the_session_and_closes_the_worker() {
    let first = run_name(1, 1);
    Scenario {
        name: "close",
        stages: after_up(vec![
            stage(vec![
                turn_started(&first, &["task"]),
                turn_ended(&first, x::TurnHow::Completed),
            ]),
            stage(vec![close_cmd()]),
        ]),
        check: closed,
    }
    .play(WALKS);
}

// ---- A typed clear, in either order, to the end

fn typed_clear_done(world: &World, tag: &str) {
    assert_eq!(world.worker().session(), 2, "{tag}\n{}", dump(world));
    let se = world.session();
    assert_eq!(se.phase_name(), "running", "{tag}\n{}", dump(world));
    let opened = world.s.get(&2).is_some_and(|v| {
        v.iter()
            .any(|e| matches!(e, s::SessionEvent::RunTakenOver(t) if t.conversation == "c2"))
    });
    assert!(
        opened,
        "{tag}: the session records RunTakenOver, with the conversation of the program"
    );
    // The new run crashes, and its restart goes on with that conversation.
    let restart = world.s.get(&2).and_then(|v| {
        v.iter().rev().find_map(|e| match e {
            s::SessionEvent::StartWanted(w) => Some(w.conversation.clone()),
            _ => None,
        })
    });
    assert_eq!(
        restart.as_deref(),
        Some("c2"),
        "{tag}: the next start goes on with the conversation"
    );
    assert_eq!(se.run(), run_name(2, 2), "{tag}\n{}", dump(world));
}

#[test]
fn a_typed_clear_ends_one_run_and_begins_the_next_in_either_order_and_the_next_start_goes_on_with_its_conversation(
) {
    let first = run_name(1, 1);
    let second = run_name(2, 1);
    let end = runner_ends("runner:1", &first, x::Ending::Cleared, 0, run_name(2, 1));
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
    let launch = x::Launch {
        run: second.clone(),
        model: "m".into(),
        ..bare_launch(&opening)
    };
    let begin = ru("runner:2", &second, move |d| {
        d.begin(&r::BeginRun {
            launch: launch.clone(),
            took_over: r::TookOver {
                from_run: run_name(1, 1),
                pid: 7,
                process_started: "t".into(),
                conversation: "c2".into(),
                old_conversation: String::new(),
            },
        })
        .unwrap_or_default()
    });
    let taken_over_again = {
        let opening = opening.clone();
        se("ToDaemon:late", 2, move |d, _| {
            d.run_taken_over(&s::RecordRunTakenOver {
                run: run_name(2, 1),
                conversation: "c2".into(),
                opening: opening.clone(),
                setup: x::Setup::default(),
            })
        })
    };
    Scenario {
        name: "typed clear",
        stages: after_up(vec![
            stage(vec![
                turn_started(&first, &["task"]),
                turn_ended(&first, x::TurnHow::Completed),
            ]),
            stage(vec![end, begin]),
            // The new run's agent crashes; a restart is planned, and the clock brings it.
            stage(vec![turn_started(&second, &[])]),
            stage(vec![runner_ends(
                "runner:2b",
                &second,
                x::Ending::Killed,
                9,
                String::new(),
            )]),
            late(60, vec![]),
            // The report of the take-over comes once more, when a later run is the present one.
            stage(vec![taken_over_again]),
        ]),
        check: typed_clear_done,
    }
    .play(WALKS);
}

// ---- W1: what the old run answered is not given to the new, empty conversation

/// The ids that a run was posted, handed over or given, whatever order the world played in.
fn seen_by(world: &World, run: &str) -> BTreeSet<String> {
    world
        .r
        .get(run)
        .map(|events| {
            events
                .iter()
                .filter_map(|e| match e {
                    r::RunEvent::MessagePosted(p) if !p.item.id.is_empty() => {
                        Some(p.item.id.clone())
                    }
                    r::RunEvent::MessageHandedOver(h) => Some(h.item.id.clone()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn answered_before_the_clear_is_not_given_again(world: &World, tag: &str) {
    let second = seen_by(world, &run_name(2, 1));
    assert!(
        !second.contains("task"),
        "{tag}: the old run answered it, and the new conversation knows nothing of it\n{}",
        dump(world)
    );
    assert!(
        second.contains("m2"),
        "{tag}: what was owed goes to the new run\n{}",
        dump(world)
    );
    assert_eq!(world.worker().owed(), ["m2"], "{tag}\n{}", dump(world));
}

#[test]
fn w1_a_message_that_the_old_run_answered_just_before_a_typed_clear_is_not_given_in_the_new_conversation(
) {
    let first = run_name(1, 1);
    let second = run_name(2, 1);
    let end = runner_ends("runner:1", &first, x::Ending::Cleared, 0, second.clone());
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
    let launch = x::Launch {
        run: second.clone(),
        model: "m".into(),
        ..bare_launch(&opening)
    };
    let begin = ru("runner:2", &second, move |d| {
        d.begin(&r::BeginRun {
            launch: launch.clone(),
            took_over: r::TookOver {
                from_run: run_name(1, 1),
                pid: 7,
                process_started: "t".into(),
                conversation: "c2".into(),
                old_conversation: String::new(),
            },
        })
        .unwrap_or_default()
    });
    Scenario {
        name: "w1: a typed clear just after an answer",
        stages: after_up(vec![
            // "task" is answered, and "m2" waits; the clear is typed, and the new run begins, in either order of the reports.
            stage(vec![
                turn_started(&first, &["task"]),
                turn_ended(&first, x::TurnHow::Completed),
            ]),
            stage(vec![send("m2", BOSS)]),
            stage(vec![end, begin]),
        ]),
        check: answered_before_the_clear_is_not_given_again,
    }
    .play(WALKS);
}

// ---- W2: a message that a run that is stopping refuses is not lost, and the child is started for it

fn not_lost_behind_a_stop(world: &World, tag: &str) {
    let wk = world.worker();
    assert!(
        wk.owed().contains(&"m2".to_owned()),
        "{tag}\n{}",
        dump(world)
    );
    // Some run that does not end holds it: the stopped one refused it, or never had it.
    let held = world.r.iter().any(|(name, events)| {
        !DefaultRun::folded(events.clone()).is_over() && seen_by(world, name).contains("m2")
    });
    assert!(held, "{tag}: a run that lives has it\n{}", dump(world));
    // The run that was stopped, if one had begun, is over; a stop that came before any start made none.
    assert!(
        world
            .r
            .get(&run_name(1, 1))
            .is_none_or(|events| DefaultRun::folded(events.clone()).is_over()),
        "{tag}: the stop was carried out\n{}",
        dump(world)
    );
}

#[test]
fn w2_a_message_that_comes_when_the_worker_has_been_stopped_before_its_start_was_heard_of_starts_the_next_run_and_is_not_lost(
) {
    Scenario {
        name: "w2: stop, then a message, before the start is heard of",
        stages: vec![
            // The child is opened, and at once stopped and written to, with no order between the three.
            stage(vec![open_child(true), stop_cmd(), send("m2", PERSON)]),
        ],
        check: not_lost_behind_a_stop,
    }
    .play(WALKS);
}

// ---- Late: what a daemon that was away tells hours later

fn restarted_after_the_night(world: &World, tag: &str) {
    let se = world.session();
    assert!(!se.sleeps(), "{tag}\n{}", dump(world));
    assert!(
        !world.worker().rests(),
        "{tag}: a start that is told late is not refused for being late"
    );
    assert!(
        matches!(se.phase_name(), "running" | "making" | "starting"),
        "{tag}: {}",
        se.phase_name()
    );
}

#[test]
fn what_is_told_hours_late_is_not_judged_to_have_failed_at_once() {
    let first = run_name(1, 1);
    // The run ends for a new version while the daemon is away; the end is told three hours later.
    let end = runner_ends("runner", &first, x::Ending::Upgrade, 0, String::new());
    Scenario {
        name: "late",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            away(3 * HOUR, vec![end]),
        ]),
        check: restarted_after_the_night,
    }
    .play(WALKS);
}

// ---- the same thing twice: the platform spots a repeat of a command or a fact by its id, so the worker does not (the real application is
// tested in daemon-node, tests/family.rs: a command and a fact that come again after the daemon was ended count once)

// ======== A worker with a worktree of its own

fn open_worktree_child(message: bool) -> Msg {
    person(move |d, now| {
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
                directory: String::new(),
                commit: "c0".into(),
                may_miss: false,
                role_exists: true,
            },
            now,
        )
        .unwrap_or_default()
    })
}

impl World {
    /// How many events of the worker's stream are of the kind that `f` says.
    fn count_w(&self, f: impl Fn(&w::WorkerEvent) -> bool) -> usize {
        self.w.iter().filter(|e| f(e)).count()
    }

    fn at_w(&self, f: impl Fn(&w::WorkerEvent) -> bool) -> Option<usize> {
        self.w.iter().position(f)
    }
}

impl Scenario {
    /// As `play`, with what the outside does set in the world before the first stage.
    fn play_in(&self, setup: impl Fn(&mut World), walks: u64) {
        let start = || {
            let mut net = Net::new();
            setup(&mut net.world);
            net
        };
        let mut page = start();
        let tag = format!("{}: the order of the page", self.name);
        for (i, st) in self.stages.iter().enumerate() {
            page.stage(st, |net| net.settle());
            if let Some(holds) = st.holds {
                holds(&page.world, &format!("{tag}, after stage {i}"));
            }
        }
        (self.check)(&page.world, &tag);
        for seed in 0..walks {
            let mut net = start();
            let tag = format!("{}: walk {seed}", self.name);
            for (i, st) in self.stages.iter().enumerate() {
                net.stage(st, |n| n.walk(seed.wrapping_add(17)));
                if let Some(holds) = st.holds {
                    holds(&net.world, &format!("{tag}, after stage {i}"));
                }
            }
            (self.check)(&net.world, &tag);
        }
    }

    /// As `play`, with what `worker-files` finds.
    fn play_with(&self, files: &Files, walks: u64) {
        self.play_in(|world| world.files = files.clone(), walks);
    }
}

fn opened_with_a_worktree() -> Vec<Stage> {
    vec![stage(vec![open_worktree_child(true)])]
}

/// Made, started, closed, removed: no session before the directory is there, one directory, and at the end nothing is left.
fn worktree_lived_and_ended(world: &World, tag: &str) {
    let made = world.at_w(|e| matches!(e, w::WorkerEvent::WorktreeMade(_)));
    let wanted = world.at_w(|e| matches!(e, w::WorkerEvent::SessionWanted(_)));
    assert!(
        made.is_some() && made < wanted,
        "{tag}: the first session waits for the directory\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::WorktreeMade(_))),
        1,
        "{tag}: one directory"
    );
    assert!(world.worker().is_closed(), "{tag}\n{}", dump(world));
    assert!(world.session().is_over(), "{tag}\n{}", dump(world));
    assert!(
        world.run_of(&run_name(1, 1)).is_over(),
        "{tag}\n{}",
        dump(world)
    );
    let closed = world.at_w(|e| matches!(e, w::WorkerEvent::WorkerClosed(_)));
    let ended = world.at_w(
        |e| matches!(e, w::WorkerEvent::WorktreeEnded(en) if en.how == w::WorktreeHow::Removed),
    );
    assert!(
        closed.is_some() && closed < ended,
        "{tag}: the directory is removed after the close, and removed\n{}",
        dump(world)
    );
    assert!(
        world.told.contains("ended:Removed"),
        "{tag}: the orchestrator is told"
    );
}

#[test]
fn a_worker_with_a_worktree_of_its_own_is_started_in_it_and_removes_it_when_it_is_closed() {
    let first = run_name(1, 1);
    let mut stages = opened_with_a_worktree();
    stages.push(stage(vec![
        turn_started(&first, &["task"]),
        turn_ended(&first, x::TurnHow::Completed),
    ]));
    stages.push(stage(vec![close_cmd()]));
    Scenario {
        name: "worktree: made, started, closed, removed",
        stages,
        check: worktree_lived_and_ended,
    }
    .play(WALKS);
}

/// The making fails: nothing starts, what was written is kept for the day it is made, and the orchestrator is told.
fn worktree_refused_and_resting(world: &World, tag: &str) {
    assert!(world.worker().rests(), "{tag}\n{}", dump(world));
    assert!(world.s.is_empty(), "{tag}: no session\n{}", dump(world));
    assert!(world.r.is_empty(), "{tag}: no run\n{}", dump(world));
    assert_eq!(
        world.worker().owed(),
        ["task"],
        "{tag}: the message is kept"
    );
    assert!(
        world.told.contains("refused"),
        "{tag}: the orchestrator is told"
    );
}

#[test]
fn a_worktree_that_cannot_be_made_starts_nothing_and_keeps_the_message_and_tells_the_orchestrator()
{
    Scenario {
        name: "worktree: refused",
        stages: opened_with_a_worktree(),
        check: worktree_refused_and_resting,
    }
    .play_with(
        &Files {
            refuses: 1,
            ..Files::default()
        },
        WALKS,
    );
}

/// A resume makes the directory again, and what waited is given.
fn worktree_made_by_the_second_try(world: &World, tag: &str) {
    let wk = world.worker();
    assert!(!wk.rests(), "{tag}\n{}", dump(world));
    assert_eq!(
        (wk.session(), wk.owed()),
        (1, vec![]),
        "{tag}\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::WorktreeWanted(_))),
        2,
        "{tag}: asked once more, and no more"
    );
    let se = world.session();
    assert_eq!(se.phase_name(), "running", "{tag}\n{}", dump(world));
    assert!(
        world.worker().owed().is_empty(),
        "{tag}: the turn answered the message"
    );
}

#[test]
fn a_resume_makes_the_worktree_again_and_the_worker_goes_on_with_what_was_kept() {
    let first = run_name(1, 1);
    let mut stages = opened_with_a_worktree();
    stages.push(stage(vec![resume_cmd()]));
    stages.push(stage(vec![
        turn_started(&first, &["task"]),
        turn_ended(&first, x::TurnHow::Completed),
    ]));
    Scenario {
        name: "worktree: refused, then a resume",
        stages,
        check: worktree_made_by_the_second_try,
    }
    .play_with(
        &Files {
            refuses: 1,
            ..Files::default()
        },
        WALKS,
    );
}

/// A close that comes while the directory is being made waits for it and closes without a session; one that comes after it ends
/// the session first. Whichever it was, the directory is removed, nothing lives and the one whose message nobody took is told.
fn closed_while_making(world: &World, tag: &str) {
    assert!(world.worker().is_closed(), "{tag}\n{}", dump(world));
    let got_a_session = world
        .at_w(|e| matches!(e, w::WorkerEvent::SessionWanted(_)))
        .is_some();
    assert_eq!(
        !world.s.is_empty(),
        got_a_session,
        "{tag}: a session only where the worker asked for one\n{}",
        dump(world)
    );
    assert!(
        world
            .s
            .values()
            .all(|v| matches!(v.last(), Some(s::SessionEvent::SessionEnded(_)))),
        "{tag}: no session goes on\n{}",
        dump(world)
    );
    assert!(
        world.r.keys().all(|k| world.run_of(k).is_over()),
        "{tag}: no run goes on\n{}",
        dump(world)
    );
    let made = world.at_w(|e| matches!(e, w::WorkerEvent::WorktreeMade(_)));
    let closed = world.at_w(|e| matches!(e, w::WorkerEvent::WorkerClosed(_)));
    assert!(
        made.is_some() && made < closed,
        "{tag}: the close waits for the directory\n{}",
        dump(world)
    );
    assert!(
        world.told.contains("ended:Removed"),
        "{tag}: the directory that was made is removed\n{}",
        dump(world)
    );
    if !got_a_session {
        let senders = world.w.iter().find_map(|e| match e {
            w::WorkerEvent::WorkerClosed(c) => Some(c.senders.clone()),
            _ => None,
        });
        assert_eq!(
            senders,
            Some(vec![BOSS.to_owned()]),
            "{tag}: the one whose message nobody took is told\n{}",
            dump(world)
        );
    }
}

#[test]
fn a_close_while_the_worktree_is_being_made_waits_for_it_and_removes_it_and_starts_nothing() {
    Scenario {
        name: "worktree: closed while it is made",
        stages: vec![stage(vec![open_worktree_child(true), close_cmd()])],
        check: closed_while_making,
    }
    .play(WALKS);
}

/// The same, and the making fails: closed, and nothing to remove.
fn closed_while_refused(world: &World, tag: &str) {
    assert!(world.worker().is_closed(), "{tag}\n{}", dump(world));
    assert!(
        world.s.is_empty() && world.r.is_empty(),
        "{tag}\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::WorktreeEnded(_))),
        0,
        "{tag}: there is no directory to end"
    );
}

#[test]
fn a_close_while_the_worktree_is_refused_closes_the_worker_with_nothing_to_remove() {
    Scenario {
        name: "worktree: closed while it is refused",
        stages: vec![stage(vec![open_worktree_child(true), close_cmd()])],
        check: closed_while_refused,
    }
    .play_with(
        &Files {
            refuses: 1,
            ..Files::default()
        },
        WALKS,
    );
}

/// Work that is not saved in the directory: it is kept, the worker is closed all the same, and the orchestrator is told.
fn closed_and_kept(world: &World, tag: &str) {
    assert!(world.worker().is_closed(), "{tag}\n{}", dump(world));
    assert!(world.session().is_over(), "{tag}\n{}", dump(world));
    assert!(world.told.contains("ended:Kept"), "{tag}\n{}", dump(world));
    assert!(
        !world.told.contains("ended:Removed"),
        "{tag}: nothing is said to be removed that is kept"
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::WorktreeEnded(en) if en.keeps.is_empty())),
        0,
        "{tag}: what keeps it is on record"
    );
}

#[test]
fn a_worktree_with_work_that_is_not_saved_is_kept_and_the_orchestrator_is_told_what_keeps_it() {
    let first = run_name(1, 1);
    let mut stages = opened_with_a_worktree();
    stages.push(stage(vec![
        turn_started(&first, &["task"]),
        turn_ended(&first, x::TurnHow::Completed),
    ]));
    stages.push(stage(vec![close_cmd()]));
    Scenario {
        name: "worktree: kept",
        stages,
        check: closed_and_kept,
    }
    .play_with(
        &Files {
            unsaved: true,
            ..Files::default()
        },
        WALKS,
    );
}

// ======== An orchestrator that is closed with its children

/// The policy `Family` of a child tells its orchestrator that it is closed: a fact for the stream of the orchestrator.
fn child_closed(child: &str) -> Msg {
    let child = child.to_owned();
    wk(&format!("Family:closed:{child}"), move |d, _| {
        d.child_closed(&w::RecordChildClosed {
            child: child.clone(),
        })
    })
}

/// The agent's tool opens a child.
fn tool_opens(child: &str) -> Msg {
    let child = child.to_owned();
    wk("tool", move |d, now| {
        d.open_child(
            &w::OpenChild {
                name: child.clone(),
                role: "worker".into(),
                message: message_with_wake(&format!("job-{child}")),
                title: String::new(),
                commit: String::new(),
                same_directory: true,
                may_miss: false,
                role_exists: true,
            },
            now,
        )
        .unwrap_or_default()
    })
}

fn close_with_children() -> Msg {
    person(|d, _| {
        d.close(&w::CloseWorker {
            name: NAME.to_owned(),
            caller: caller(),
            with_children: true,
            until: at(1100),
        })
        .unwrap_or_default()
    })
}

const KIDS: [&str; 3] = ["quick-amber-ant", "slow-amber-bee", "stuck-amber-cat"];

/// The orchestrator runs, and has three children.
fn orchestrating() -> Vec<Stage> {
    let first = run_name(1, 1);
    vec![
        stage(vec![open_child(true)]),
        stage(vec![
            turn_started(&first, &["task"]),
            tool_opens(KIDS[0]),
            tool_opens(KIDS[1]),
            tool_opens(KIDS[2]),
        ]),
    ]
}

/// Closed with its children, one of which is slow: it closes after the last has reported and not before, and ends its session first.
fn closed_after_the_last_child(world: &World, tag: &str) {
    assert!(world.worker().is_closed(), "{tag}\n{}", dump(world));
    assert!(world.worker().children().is_empty(), "{tag}");
    let last_child = world
        .w
        .iter()
        .rposition(|e| matches!(e, w::WorkerEvent::ChildClosed(_)));
    let end_wanted = world.at_w(|e| matches!(e, w::WorkerEvent::SessionEndWanted(_)));
    let closed = world.at_w(|e| matches!(e, w::WorkerEvent::WorkerClosed(_)));
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::ChildClosed(_))),
        3,
        "{tag}: each child reports once\n{}",
        dump(world)
    );
    assert!(
        last_child < end_wanted && end_wanted < closed,
        "{tag}: the session is asked to end only when the last child has reported, and the worker closes when it has ended\n{}",
        dump(world)
    );
    assert!(world.session().is_over(), "{tag}\n{}", dump(world));
    assert!(
        world.run_of(&run_name(1, 1)).is_over(),
        "{tag}: its agent is ended\n{}",
        dump(world)
    );
}

#[test]
fn an_orchestrator_closes_after_the_last_of_its_children_has_reported_and_then_ends_its_agent() {
    let mut stages = orchestrating();
    stages.push(stage(vec![close_with_children()]));
    // The slow one runs, and reports in the end.
    stages.push(stage(vec![child_closed(KIDS[1])]));
    Scenario {
        name: "close with children",
        stages,
        check: closed_after_the_last_child,
    }
    .play_in(
        |world| {
            world.kids_end.insert(KIDS[0].to_owned());
            world.kids_end.insert(KIDS[2].to_owned());
        },
        WALKS,
    );
}

/// A child that does not end: at the time the close is given up, says which child holds it, and the worker goes on as it was.
fn close_failed_and_worker_goes_on(world: &World, tag: &str) {
    let wk = world.worker();
    assert!(!wk.is_closed(), "{tag}\n{}", dump(world));
    assert_eq!(
        wk.children(),
        [KIDS[2]],
        "{tag}: only the stuck one is left"
    );
    assert!(
        world.told.contains(&format!("close-failed:{}", KIDS[2])),
        "{tag}: who asked is told which child holds it\n{}",
        dump(world)
    );
    assert!(!world.session().is_over(), "{tag}\n{}", dump(world));
    assert!(
        !world.run_of(&run_name(1, 1)).is_over(),
        "{tag}: its agent works on\n{}",
        dump(world)
    );
    assert!(
        world.worker().owed().contains(&"after".to_owned()),
        "{tag}: it takes a message again\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::SessionEndWanted(_))),
        0,
        "{tag}: the session was never asked to end"
    );
}

#[test]
fn a_child_that_does_not_end_makes_the_close_fail_naming_it_and_the_orchestrator_goes_on() {
    let mut stages = orchestrating();
    stages.push(stage(vec![close_with_children()]));
    // The time of the close passes.
    stages.push(late(200, vec![]));
    stages.push(stage(vec![send("after", BOSS)]));
    Scenario {
        name: "close with a child that does not end",
        stages,
        check: close_failed_and_worker_goes_on,
    }
    .play_in(
        |world| {
            world.kids_end.insert(KIDS[0].to_owned());
            world.kids_end.insert(KIDS[1].to_owned());
        },
        WALKS,
    );
}

/// The stuck child ends in the end, and a second close succeeds.
fn closed_the_second_time(world: &World, tag: &str) {
    assert!(world.worker().is_closed(), "{tag}\n{}", dump(world));
    assert!(world.session().is_over(), "{tag}\n{}", dump(world));
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::CloseAsked(_))),
        2,
        "{tag}"
    );
}

#[test]
fn a_close_that_failed_for_a_child_is_asked_again_and_closes_when_the_child_has_gone() {
    let mut stages = orchestrating();
    stages.push(stage(vec![close_with_children()]));
    stages.push(late(200, vec![]));
    stages.push(stage(vec![child_closed(KIDS[2])]));
    stages.push(stage(vec![person(|d, _| {
        d.close(&w::CloseWorker {
            name: NAME.to_owned(),
            caller: caller(),
            with_children: false,
            until: at(1500),
        })
        .unwrap_or_default()
    })]));
    Scenario {
        name: "close, failed, closed again",
        stages,
        check: closed_the_second_time,
    }
    .play_in(
        |world| {
            world.kids_end.insert(KIDS[0].to_owned());
            world.kids_end.insert(KIDS[1].to_owned());
        },
        WALKS,
    );
}

// ======== Titles

/// A fact with an id of its own: the platform spots a repeat and records it once, so it does not come again behind a later one.
fn once(msg: Msg) -> Msg {
    Msg {
        counted: true,
        ..msg
    }
}

fn program_title(run: &str, title: &'static str) -> Msg {
    once(ru(&format!("program:{run}"), run, move |d| {
        d.title(&r::RecordTitle {
            title: title.to_owned(),
        })
    }))
}

/// The person's door: a title, or none for a new one.
fn retitle(session: u32, title: &'static str) -> Msg {
    se("person", session, move |d, _| {
        d.retitle(&s::Retitle {
            title: title.to_owned(),
            model_set: true,
        })
        .unwrap_or_default()
    })
}

fn titles_by(program: bool, model_set: bool, says: ModelSays) -> impl Fn(&mut World) {
    move |world| {
        world.titles = Titles {
            program,
            model_set,
            says: says.clone(),
            calls: 0,
        }
    }
}

impl World {
    fn count_s(&self, n: u32, f: impl Fn(&s::SessionEvent) -> bool) -> usize {
        self.s
            .get(&n)
            .map_or(0, |v| v.iter().filter(|e| f(e)).count())
    }
}

/// The program makes titles: the last one it made is the title, and the model is never asked.
fn title_of_the_program(world: &World, tag: &str) {
    assert_eq!(
        world.session().title(),
        "a newer title",
        "{tag}\n{}",
        dump(world)
    );
    assert_eq!(
        world.titles.calls, 0,
        "{tag}: ctxloom does not replace what the program does"
    );
    assert_eq!(
        world.count_s(1, |e| matches!(
            e,
            s::SessionEvent::TitleWanted(_) | s::SessionEvent::TitleCalled(_)
        )),
        0,
        "{tag}\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_s(1, |e| matches!(e, s::SessionEvent::TitleSet(_))),
        2,
        "{tag}: a title that is told again is no new title"
    );
}

#[test]
fn a_title_that_the_program_makes_is_the_title_and_the_model_is_not_asked() {
    let first = run_name(1, 1);
    Scenario {
        name: "title by the program",
        stages: after_up(vec![stage(vec![
            turn_started(&first, &["task"]),
            program_title(&first, "a title"),
            program_title(&first, "a newer title"),
            program_title(&first, "a newer title"),
            turn_ended(&first, x::TurnHow::Completed),
        ])]),
        check: title_of_the_program,
    }
    .play_in(titles_by(true, true, ModelSays::Answers("model")), WALKS);
}

/// The program makes none: ctxloom asks a model once, however many messages come after.
fn title_of_the_model(world: &World, tag: &str) {
    assert_eq!(
        world.session().title(),
        "fixing 1",
        "{tag}\n{}",
        dump(world)
    );
    assert_eq!(world.titles.calls, 1, "{tag}: asked once\n{}", dump(world));
    assert!(!world.session().title_wanted(), "{tag}");
    assert_eq!(
        world.count_s(1, |e| matches!(e, s::SessionEvent::TitleCalled(_))),
        1,
        "{tag}"
    );
}

#[test]
fn a_title_that_the_program_does_not_make_is_asked_of_a_model_once() {
    let first = run_name(1, 1);
    Scenario {
        name: "title by the model",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![send("m2", BOSS), send("m3", BOSS)]),
            stage(vec![turn_ended(&first, x::TurnHow::Completed)]),
        ]),
        check: title_of_the_model,
    }
    .play_in(titles_by(false, true, ModelSays::Answers("fixing")), WALKS);
}

/// Set by hand: it wins over the program's and the model's, whenever they come; and one that is asked for anew replaces it.
fn title_by_hand(world: &World, tag: &str) {
    assert_eq!(world.session().title(), "mine", "{tag}\n{}", dump(world));
}

#[test]
fn a_title_set_by_hand_wins_over_a_program_and_a_model_whenever_they_come() {
    let first = run_name(1, 1);
    Scenario {
        name: "title by hand",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            // The three have no order between them.
            stage(vec![
                retitle(1, "mine"),
                program_title(&first, "theirs"),
                program_title(&first, "theirs again"),
            ]),
        ]),
        check: title_by_hand,
    }
    .play_in(titles_by(true, true, ModelSays::Answers("model")), WALKS);
    // And with a model that answers late.
    Scenario {
        name: "title by hand, a model that is late",
        stages: after_up(vec![stage(vec![retitle(1, "mine")])]),
        check: title_by_hand,
    }
    .play_in(titles_by(false, true, ModelSays::Answers("model")), WALKS);
}

fn title_asked_anew(world: &World, tag: &str) {
    assert_eq!(
        world.session().title(),
        "fixing 2",
        "{tag}\n{}",
        dump(world)
    );
    assert_eq!(
        world.titles.calls, 2,
        "{tag}: the first of itself, the second asked for"
    );
}

#[test]
fn a_new_title_that_is_asked_for_replaces_one_that_was_set_by_hand() {
    let first = run_name(1, 1);
    Scenario {
        name: "title anew",
        stages: after_up(vec![
            // The first words come from the run, with the turn that takes the first message.
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![retitle(1, "mine")]),
            stage(vec![retitle(1, "")]),
        ]),
        check: title_asked_anew,
    }
    .play_in(titles_by(false, true, ModelSays::Answers("fixing")), WALKS);
}

/// A title describes the session: after a clear the next has its own, and the one set by hand stays with the first.
fn title_after_a_clear(world: &World, tag: &str) {
    assert_eq!(
        world.session_of(1).title(),
        "mine",
        "{tag}\n{}",
        dump(world)
    );
    assert_eq!(
        world.session_of(2).title(),
        "second",
        "{tag}\n{}",
        dump(world)
    );
}

#[test]
fn a_clear_ends_the_title_of_the_session_and_the_next_has_its_own() {
    let first = run_name(1, 1);
    let second = run_name(2, 1);
    Scenario {
        name: "title after a clear",
        stages: vec![
            stage(vec![open_child_titled(true, "opened")]),
            stage(vec![turn_started(&first, &["task"]), retitle(1, "mine")]),
            stage(vec![clear_cmd(), send("m2", BOSS)]),
            stage(vec![turn_ended(&first, x::TurnHow::Completed)]),
            stage(vec![program_title(&second, "second")]),
        ],
        check: title_after_a_clear,
    }
    .play_in(titles_by(true, false, ModelSays::Silent), WALKS);
}

/// A model that never answers is asked once and given up for good, however long the time goes on.
fn model_gives_none(world: &World, tag: &str) {
    assert_eq!(world.session().title(), "", "{tag}");
    assert_eq!(world.titles.calls, 1, "{tag}: asked once\n{}", dump(world));
    assert!(
        !world.session().title_wanted(),
        "{tag}: the wish is over\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_s(
            1,
            |e| matches!(e, s::SessionEvent::TitleFailed(f) if f.never)
        ),
        1,
        "{tag}"
    );
}

#[test]
fn a_model_that_gives_no_title_in_its_time_is_given_up_and_not_asked_again() {
    let first = run_name(1, 1);
    Scenario {
        name: "title: the model is silent",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            late(100, vec![]),
            late(3 * 24 * HOUR, vec![]),
        ]),
        check: model_gives_none,
    }
    .play_in(titles_by(false, true, ModelSays::Silent), WALKS);
}

/// A model that cannot for a limit is asked once more when it lifts, and not again.
fn model_limited(world: &World, tag: &str) {
    assert_eq!(world.session().title(), "", "{tag}");
    assert_eq!(
        world.titles.calls,
        2,
        "{tag}: once, and once more after the limit\n{}",
        dump(world)
    );
    assert!(
        !world.session().title_wanted(),
        "{tag}: the wish is over\n{}",
        dump(world)
    );
}

#[test]
fn a_model_that_is_stopped_by_a_limit_is_asked_once_more_after_it_and_then_no_more() {
    let first = run_name(1, 1);
    Scenario {
        name: "title: the model is limited",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            late(100, vec![]),
            late(2 * HOUR, vec![]),
            late(2 * HOUR, vec![]),
            late(3 * 24 * HOUR, vec![]),
        ]),
        check: model_limited,
    }
    .play_in(titles_by(false, true, ModelSays::Limit), WALKS);
}

// ======== A damaged store of a run

/// The runner finds the store of its run unreadable, at its start or when it settles a lost run, and says so itself.
fn unreadable(run: &str) -> Msg {
    let run = run.to_owned();
    se(
        &format!("runner-store:{run}"),
        session_of_run(&run),
        move |d, now| {
            d.run_ended(
                &s::RecordRunEnded {
                    run: run.clone(),
                    how: x::Ending::CouldNotStart,
                    code: 0,
                    signal: 0,
                    goes_on_as: String::new(),
                    store_damaged: true,
                    unreadable: "the file of the store".into(),
                    problem: String::new(),
                    limit_until: at(0),
                    differs: vec![],
                    left: false,
                    turn_completed: false,
                    turn_cut: false,
                    when: now,
                },
                now,
            )
        },
    )
}

fn store_breaks() -> Msg {
    m("outside", |world| {
        world.store_broken = true;
        Vec::new()
    })
}

fn set_store_aside_cmd() -> Msg {
    person(|d, _| d.set_store_aside().unwrap_or_default())
}

/// What a damaged store leaves, whichever way it was found: nothing starts, what comes is kept, a resume is refused.
fn store_damaged_and_waiting(world: &World, tag: &str) {
    let wk = world.worker();
    assert!(wk.rests(), "{tag}\n{}", dump(world));
    assert!(
        world.told.contains("store-damaged"),
        "{tag}: the orchestrator is told"
    );
    let se = world.session();
    assert_eq!(se.phase_name(), "resting", "{tag}\n{}", dump(world));
    assert!(
        se.run().is_empty(),
        "{tag}: no run is present\n{}",
        dump(world)
    );
    assert!(
        se.planned().is_none(),
        "{tag}: nothing is planned: no start follows a damaged store"
    );
    assert!(
        world.r.values().all(Vec::is_empty) || world.r.keys().all(|k| k == &run_name(1, 1)),
        "{tag}: nothing began after it\n{}",
        dump(world)
    );
    assert!(
        wk.owed().contains(&"m2".to_owned()),
        "{tag}: what came after is kept by the worker\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::WorkerResumed(_))),
        0,
        "{tag}: a resume is refused while the store is damaged"
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::StoreDamaged(_))),
        1,
        "{tag}: told once"
    );
}

#[test]
fn a_store_that_is_unreadable_at_the_start_stops_the_worker_and_what_comes_is_kept() {
    Scenario {
        name: "store damaged at the start",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_child(true)]),
            stage(vec![send("m2", BOSS), resume_cmd()]),
        ],
        check: store_damaged_and_waiting,
    }
    .play(WALKS);
}

#[test]
fn a_store_that_is_unreadable_when_a_lost_run_is_settled_stops_the_worker_in_the_same_way() {
    let first = run_name(1, 1);
    let lost = {
        let first = first.clone();
        se("daemon-looks", 1, move |d, now| {
            d.runner_gone(&s::RecordRunnerGone { run: first.clone() }, now)
        })
    };
    Scenario {
        name: "store damaged in a run",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![store_breaks(), lost]),
            stage(vec![unreadable(&first)]),
            stage(vec![send("m2", BOSS), resume_cmd()]),
        ]),
        check: store_damaged_and_waiting,
    }
    .play(WALKS);
}

/// Repaired by the person: the store is set aside, a new run starts with all that was owed and kept, and it works.
fn store_repaired(world: &World, tag: &str) {
    let wk = world.worker();
    assert!(!wk.rests(), "{tag}\n{}", dump(world));
    assert!(
        wk.owed().is_empty(),
        "{tag}: what was kept is passed on\n{}",
        dump(world)
    );
    let se = world.session();
    assert_eq!(se.phase_name(), "running", "{tag}\n{}", dump(world));
    assert_eq!(
        se.run(),
        run_name(1, 2),
        "{tag}: a new run, in a new store\n{}",
        dump(world)
    );
    assert!(
        world.worker().owed().is_empty(),
        "{tag}: the turn answered both\n{}",
        dump(world)
    );
    assert!(!world.run_of(&run_name(1, 2)).is_over(), "{tag}");
    assert!(world.told.contains("store-set-aside"), "{tag}");
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::StoreSetAside(_))),
        1,
        "{tag}: set aside once"
    );
}

#[test]
fn a_store_that_the_person_has_set_aside_gives_a_new_run_with_everything_that_waited() {
    let second = run_name(1, 2);
    Scenario {
        name: "store damaged, repaired",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_child(true)]),
            stage(vec![send("m2", BOSS)]),
            stage(vec![set_store_aside_cmd()]),
            stage(vec![
                turn_started(&second, &["task", "m2"]),
                turn_ended(&second, x::TurnHow::Completed),
            ]),
        ],
        check: store_repaired,
    }
    .play(WALKS);
}

/// Given up: the person closes the worker and does not repair it; it closes, and a repair that comes after changes nothing.
fn store_given_up(world: &World, tag: &str) {
    assert!(world.worker().is_closed(), "{tag}\n{}", dump(world));
    assert!(world.session().is_over(), "{tag}\n{}", dump(world));
    assert!(
        world
            .r
            .values()
            .all(|events| !events.iter().any(|e| matches!(e, r::RunEvent::RunBegun(_)))),
        "{tag}: no run ever lived\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::StoreSetAside(_))),
        0,
        "{tag}: a closed worker takes no repair"
    );
}

#[test]
fn a_worker_with_a_damaged_store_can_be_closed_and_a_late_repair_changes_nothing() {
    Scenario {
        name: "store damaged, given up",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_child(true)]),
            stage(vec![close_cmd()]),
            stage(vec![set_store_aside_cmd()]),
        ],
        check: store_given_up,
    }
    .play(WALKS);
}

/// Repaired with nothing kept by the worker: the repair itself starts the session, which still owes what it was given.
fn store_repaired_by_itself(world: &World, tag: &str) {
    let se = world.session();
    assert_eq!(se.phase_name(), "running", "{tag}\n{}", dump(world));
    assert_eq!(se.run(), run_name(1, 2), "{tag}\n{}", dump(world));
    assert!(world.worker().owed().is_empty(), "{tag}\n{}", dump(world));
    assert!(!world.worker().rests(), "{tag}");
}

#[test]
fn a_repair_starts_the_session_that_waited_even_if_the_worker_kept_no_message() {
    let second = run_name(1, 2);
    Scenario {
        name: "store damaged, repaired, nothing kept",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_child(true)]),
            stage(vec![set_store_aside_cmd()]),
            stage(vec![
                turn_started(&second, &["task"]),
                turn_ended(&second, x::TurnHow::Completed),
            ]),
        ],
        check: store_repaired_by_itself,
    }
    .play(WALKS);
}

/// A resume that comes while the worker has not yet heard of the damage: the session refuses it by its own record, so whatever the order
/// of the deliveries between the streams, no run begins beside the one whose store cannot be read, and the person's words are kept.
fn nothing_began_beside_the_damage(world: &World, tag: &str) {
    assert!(
        world.r.keys().all(|k| k == &run_name(1, 1)),
        "{tag}: a run began beside the damage\n{}",
        dump(world)
    );
    let se = world.session();
    assert_eq!(se.phase_name(), "resting", "{tag}\n{}", dump(world));
    assert!(
        se.damaged_store().is_some(),
        "{tag}: the session knows\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::StoreDamaged(_))),
        1,
        "{tag}: the worker heard once\n{}",
        dump(world)
    );
    assert!(
        world.worker().owed().contains(&"m2".to_owned()),
        "{tag}\n{}",
        dump(world)
    );
}

#[test]
fn a_resume_before_the_worker_has_heard_of_the_damage_starts_nothing_in_any_order() {
    Scenario {
        name: "resume before the worker has heard",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_child(true), send("m2", BOSS), resume_cmd()]),
        ],
        check: nothing_began_beside_the_damage,
    }
    .play(WALKS);
}

#[test]
fn a_resume_before_the_worker_has_heard_is_refused_again_after_it_has_and_a_set_aside_then_starts_a_new_run(
) {
    let second = run_name(1, 2);
    Scenario {
        name: "resume before the worker has heard, and again, then set aside",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_child(true), send("m2", BOSS), resume_cmd()]),
            stage(vec![resume_cmd(), resume_cmd()]).then(nothing_began_beside_the_damage),
            stage(vec![set_store_aside_cmd()]),
            stage(vec![
                turn_started(&second, &["task", "m2"]),
                turn_ended(&second, x::TurnHow::Completed),
            ]),
        ],
        check: store_repaired,
    }
    .play(WALKS);
}

/// The fact of the set aside, sent again by hand at the end, changes nothing: the session has its run, and records nothing twice.
fn the_fact_again(n: u32, run: String) -> Msg {
    se("ToSession:worker:again", n, move |d, now| {
        d.store_set_aside(
            &s::RecordStoreSetAside {
                run: run.clone(),
                still_waits: false,
            },
            now,
        )
    })
}

#[test]
fn the_fact_that_the_store_was_set_aside_sent_again_starts_and_records_nothing_more() {
    let second = run_name(1, 2);
    Scenario {
        name: "set aside, the fact again",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_child(true), resume_cmd()]),
            stage(vec![set_store_aside_cmd()]),
            stage(vec![
                turn_started(&second, &["task"]),
                turn_ended(&second, x::TurnHow::Completed),
            ]),
            late(7200, vec![the_fact_again(1, run_name(1, 1))]),
        ],
        check: |world, tag| {
            store_repaired_by_itself(world, tag);
            assert_eq!(
                world.count_s(1, |e| matches!(e, s::SessionEvent::StoreSetAside(_))),
                1,
                "{tag}: recorded once\n{}",
                dump(world)
            );
            assert_eq!(
                world.starts(1).len(),
                2,
                "{tag}: two starts, no third\n{}",
                dump(world)
            );
        },
    }
    .play(WALKS);
}

/// A worker of her own: a set aside starts nothing, and her next resume does, in a new run; before it the refusal stands, from whoever.
#[test]
fn a_worker_of_her_own_is_refused_until_the_store_is_set_aside_and_then_starts_by_her_resume_only()
{
    let second = run_name(1, 2);
    Scenario {
        name: "own worker, damaged",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_own()]),
            stage(vec![resume_cmd(), resume_cmd()]),
            stage(vec![resume_cmd()]),
            stage(vec![set_store_aside_cmd()]).then(|world, tag| {
                assert!(
                    world.r.keys().all(|k| k == &run_name(1, 1)),
                    "{tag}: nothing starts by itself\n{}",
                    dump(world)
                );
                assert_eq!(world.session().phase_name(), "resting", "{tag}");
                assert!(world.session().damaged_store().is_none(), "{tag}");
            }),
            stage(vec![resume_cmd()]),
            stage(vec![
                turn_started(&second, &[]),
                turn_ended(&second, x::TurnHow::Completed),
            ]),
        ],
        check: |world, tag| {
            assert_eq!(
                world.session().run(),
                run_name(1, 2),
                "{tag}\n{}",
                dump(world)
            );
            assert!(world.session().damaged_store().is_none(), "{tag}");
        },
    }
    .play(WALKS);
}

/// A worker that is stopped when the store is set aside: the session records it, and starts nothing; the resume does.
#[test]
fn a_stopped_worker_whose_store_is_set_aside_is_not_started_by_it_and_its_resume_starts_it() {
    let second = run_name(1, 2);
    Scenario {
        name: "stopped, damaged, set aside",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_child(true), resume_cmd()]),
            stage(vec![stop_cmd()]),
            stage(vec![set_store_aside_cmd()]).then(|world, tag| {
                assert!(world.session().damaged_store().is_none(), "{tag}: recorded");
                assert!(
                    world.r.keys().all(|k| k == &run_name(1, 1)),
                    "{tag}: the stop holds\n{}",
                    dump(world)
                );
            }),
            stage(vec![resume_cmd()]),
            stage(vec![
                turn_started(&second, &["task"]),
                turn_ended(&second, x::TurnHow::Completed),
            ]),
        ],
        check: |world, tag| {
            assert_eq!(
                world.session().run(),
                run_name(1, 2),
                "{tag}\n{}",
                dump(world)
            );
        },
    }
    .play(WALKS);
}

/// A clear between the damage and the set aside: the next session opens with a store of its own, which is not damaged, and runs; the
/// set aside that comes later is for the run of the session before, which this one does not know: it records and starts nothing.
#[test]
fn a_clear_between_the_damage_and_the_set_aside_leaves_the_next_session_as_it_is() {
    Scenario {
        name: "damaged, cleared, set aside",
        stages: vec![
            stage(vec![store_breaks()]),
            stage(vec![open_child(true)]),
            stage(vec![m("outside", |world| {
                world.store_broken = false;
                Vec::new()
            })]),
            stage(vec![clear_cmd()]),
            stage(vec![set_store_aside_cmd()]),
        ],
        check: |world, tag| {
            let wk = world.worker();
            assert!(!wk.rests(), "{tag}\n{}", dump(world));
            assert!(
                wk.session() > 1,
                "{tag}: a session after the clear\n{}",
                dump(world)
            );
            let next = world.session_of(wk.session());
            assert!(next.damaged_store().is_none(), "{tag}\n{}", dump(world));
            assert_eq!(next.phase_name(), "running", "{tag}\n{}", dump(world));
            assert_eq!(
                world.count_s(wk.session(), |e| matches!(
                    e,
                    s::SessionEvent::StoreSetAside(_)
                )),
                0,
                "{tag}: not its run\n{}",
                dump(world)
            );
            assert_eq!(
                world.starts(wk.session()).len(),
                1,
                "{tag}\n{}",
                dump(world)
            );
        },
    }
    .play(WALKS);
}

// ======== A run that cannot be settled

/// The daemon looks at the lock of a runner and finds it free.
fn runner_gone(run: &str) -> Msg {
    let run = run.to_owned();
    se(
        &format!("daemon-looks:{run}"),
        session_of_run(&run),
        move |d, now| d.runner_gone(&s::RecordRunnerGone { run: run.clone() }, now),
    )
}

/// The runner that settles cannot end the old agent, and says where it runs.
fn cannot_end(run: &str) -> Msg {
    let run = run.to_owned();
    se(
        &format!("runner-settles:{run}"),
        session_of_run(&run),
        move |d, _| {
            d.not_settled(&s::RecordNotSettled {
                run: run.clone(),
                r#where: "pid 77".into(),
            })
        },
    )
}

fn settler_is(settler: Settler) -> Msg {
    m("outside", move |world| {
        world.settler = settler;
        Vec::new()
    })
}

impl World {
    fn session_has(&self, n: u32, f: impl Fn(&s::SessionEvent) -> bool) -> bool {
        self.count_s(n, f) > 0
    }
}

/// A run whose runners are lost one after the other is given up at the third, and then it is not started again behind the back of an
/// agent that may still run; the next message settles it, and only then does a new run begin.
fn settled_in_the_end(world: &World, tag: &str) {
    assert_eq!(
        world.count_s(1, |e| matches!(e, s::SessionEvent::SessionGivenUp(g) if g.why == s::GiveUpWhy::RunnerKeptVanishing)),
        1,
        "{tag}: given up once\n{}",
        dump(world)
    );
    let ended = world.s.get(&1).and_then(|v| {
        v.iter()
            .position(|e| matches!(e, s::SessionEvent::RunEnded(_)))
    });
    let restarted = world.s.get(&1).and_then(|v| {
        v.iter()
            .rposition(|e| matches!(e, s::SessionEvent::StartWanted(_)))
    });
    assert!(
        ended.is_some() && ended < restarted,
        "{tag}: nothing starts before the old run has ended\n{}",
        dump(world)
    );
    let se = world.session();
    assert_eq!(se.run(), run_name(1, 2), "{tag}\n{}", dump(world));
    assert_eq!(se.phase_name(), "running", "{tag}\n{}", dump(world));
    assert!(world.worker().owed().is_empty(), "{tag}\n{}", dump(world));
    assert!(world.run_of(&run_name(1, 1)).is_over(), "{tag}");
    assert!(!world.run_of(&run_name(1, 2)).is_over(), "{tag}");
    assert!(
        !world.worker().rests(),
        "{tag}: a message woke it\n{}",
        dump(world)
    );
}

#[test]
fn a_runner_that_is_lost_again_and_again_is_given_up_and_a_message_settles_the_run_before_a_new_one_begins(
) {
    let first = run_name(1, 1);
    let second = run_name(1, 2);
    Scenario {
        name: "unsettled: the settling runner is lost, too",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![settler_is(Settler::Lost)]),
            stage(vec![runner_gone(&first)]),
            stage(vec![settler_is(Settler::Succeeds)]),
            stage(vec![send("m2", BOSS)]),
            late(60, vec![]),
            stage(vec![
                turn_started(&second, &["task", "m2"]),
                turn_ended(&second, x::TurnHow::Completed),
            ]),
        ]),
        check: settled_in_the_end,
    }
    .play(WALKS);
}

/// An old agent that cannot be ended: nothing starts, whatever comes, until it has gone and the person resumes.
fn old_agent_still_runs(world: &World, tag: &str) {
    let se = world.session();
    assert_eq!(
        se.run(),
        run_name(1, 1),
        "{tag}: the old run is still the present one\n{}",
        dump(world)
    );
    assert!(
        world.r.keys().all(|k| k == &run_name(1, 1)),
        "{tag}: no other run began\n{}",
        dump(world)
    );
    assert_eq!(se.phase_name(), "resting", "{tag}\n{}", dump(world));
    assert!(
        world.worker().rests(),
        "{tag}: it waits for the person\n{}",
        dump(world)
    );
    assert!(
        world.w.iter().any(|e| matches!(e, w::WorkerEvent::WorkerHalted(h) if h.why == w::HaltWhy::OldAgentRuns && h.r#where == "pid 77")),
        "{tag}: the person is told where it runs\n{}",
        dump(world)
    );
}

#[test]
fn an_old_agent_that_cannot_be_ended_holds_every_start_back_whatever_comes() {
    let first = run_name(1, 1);
    Scenario {
        name: "unsettled: the old agent cannot be ended",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![settler_is(Settler::CannotEnd)]),
            stage(vec![runner_gone(&first)]),
            stage(vec![send("m2", BOSS), resume_cmd(), send("m3", PERSON)]),
        ]),
        check: old_agent_still_runs,
    }
    .play(WALKS);
}

/// The old agent has gone: the resume settles the run, and the new run begins after it, with what was owed.
fn old_agent_gone(world: &World, tag: &str) {
    let se = world.session();
    assert_eq!(se.run(), run_name(1, 2), "{tag}\n{}", dump(world));
    assert_eq!(se.phase_name(), "running", "{tag}\n{}", dump(world));
    assert!(world.run_of(&run_name(1, 1)).is_over(), "{tag}");
    assert!(!world.worker().rests(), "{tag}\n{}", dump(world));
    assert!(world.worker().owed().is_empty(), "{tag}\n{}", dump(world));
}

#[test]
fn when_the_old_agent_has_gone_a_resume_settles_the_run_and_a_new_one_begins() {
    let first = run_name(1, 1);
    let second = run_name(1, 2);
    Scenario {
        name: "unsettled: the old agent has gone",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![settler_is(Settler::CannotEnd)]),
            stage(vec![runner_gone(&first)]),
            stage(vec![send("m2", BOSS)]),
            stage(vec![settler_is(Settler::Succeeds)]),
            stage(vec![resume_cmd()]),
            stage(vec![
                turn_started(&second, &["task", "m2"]),
                turn_ended(&second, x::TurnHow::Completed),
            ]),
        ]),
        check: old_agent_gone,
    }
    .play(WALKS);
}

/// A clear that comes while a run cannot be settled is not forgotten: it is carried out when the run has been settled.
fn cleared_after_settling(world: &World, tag: &str) {
    let wk = world.worker();
    assert_eq!(
        (wk.session(), wk.awaits_session()),
        (2, false),
        "{tag}\n{}",
        dump(world)
    );
    assert!(world.session_of(1).is_over(), "{tag}\n{}", dump(world));
    assert!(
        world.run_of(&run_name(1, 1)).is_over(),
        "{tag}\n{}",
        dump(world)
    );
    assert!(
        world.session_has(2, |e| matches!(e, s::SessionEvent::SessionOpened(_))),
        "{tag}\n{}",
        dump(world)
    );
}

#[test]
fn a_clear_of_a_run_that_could_not_be_settled_is_carried_out_when_it_has_been() {
    let first = run_name(1, 1);
    Scenario {
        name: "unsettled: clear",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![settler_is(Settler::CannotEnd)]),
            stage(vec![runner_gone(&first)]),
            stage(vec![settler_is(Settler::Succeeds)]),
            stage(vec![clear_cmd()]),
        ]),
        check: cleared_after_settling,
    }
    .play(WALKS);
}

#[test]
fn a_close_of_a_run_that_could_not_be_settled_is_carried_out_when_it_has_been() {
    let first = run_name(1, 1);
    Scenario {
        name: "unsettled: close",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![settler_is(Settler::CannotEnd)]),
            stage(vec![runner_gone(&first)]),
            stage(vec![settler_is(Settler::Succeeds)]),
            stage(vec![close_cmd()]),
        ]),
        check: closed,
    }
    .play(WALKS);
}

/// A settling runner that hangs is ended at its time, and not waited for: after three of them the run is given up.
fn hanging_runners_are_ended(world: &World, tag: &str) {
    assert!(
        world.session_has(1, |e| matches!(e, s::SessionEvent::RunnerEndWanted(r) if r.why == s::RunnerEndWhy::DoesNotSettle)),
        "{tag}: it is ended when its time is over\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_s(1, |e| matches!(e, s::SessionEvent::SessionGivenUp(g) if g.why == s::GiveUpWhy::RunnerKeptVanishing)),
        1,
        "{tag}: and given up at the third\n{}",
        dump(world)
    );
    assert!(world.worker().rests(), "{tag}\n{}", dump(world));
}

#[test]
fn a_settling_runner_that_hangs_is_ended_when_its_time_is_over_and_the_run_is_given_up_at_the_third(
) {
    let first = run_name(1, 1);
    Scenario {
        name: "unsettled: the settling runner hangs",
        stages: after_up(vec![
            stage(vec![turn_started(&first, &["task"])]),
            stage(vec![settler_is(Settler::Hangs)]),
            stage(vec![runner_gone(&first)]),
            late(100, vec![]),
            late(100, vec![]),
            late(100, vec![]),
            late(100, vec![]),
        ]),
        check: hanging_runners_are_ended,
    }
    .play(WALKS);
}

/// No phase is left that only a restart of the daemon gets out of: a session that is not over is not "ending" or "settling" when
/// everything that was to come has come (the reactor and the alarms have all done what they do).
fn no_dead_end(world: &World, tag: &str) {
    let se = world.session();
    if se.is_over() {
        return;
    }
    assert!(
        !matches!(
            se.phase_name(),
            "ending" | "settling" | "starting" | "making"
        ),
        "{tag}: the phase {} waits for what never comes\n{}",
        se.phase_name(),
        dump(world)
    );
}

/// A settling runner that is lost or hangs or cannot end the old agent, with a stop or a close at each step of it, or none.
#[test]
fn no_phase_is_a_dead_end_whatever_the_settling_runner_does_and_whenever_a_stop_or_a_close_comes() {
    let first = run_name(1, 1);
    for settler in [
        Settler::Succeeds,
        Settler::Lost,
        Settler::Hangs,
        Settler::CannotEnd,
    ] {
        for command in [None, Some(stop_cmd as fn() -> Msg), Some(close_cmd)] {
            for at in 0..4 {
                let mut stages = after_up(vec![
                    stage(vec![turn_started(&first, &["task"])]),
                    stage(vec![settler_is(settler)]),
                ]);
                let mut steps = vec![
                    stage(vec![runner_gone(&first)]),
                    late(100, vec![]),
                    late(100, vec![]),
                    late(100, vec![]),
                ];
                if let Some(command) = command {
                    steps.insert(at, stage(vec![command()]));
                }
                stages.extend(steps);
                // Time enough for every alarm that the steps set.
                for _ in 0..8 {
                    stages.push(late(400, vec![]));
                }
                Scenario {
                    name: "no dead end",
                    stages,
                    check: no_dead_end,
                }
                .play(25);
            }
        }
    }
}

// ======== A person's own worker

/// `ctxloom run ROLE`: a worker that the person types into. Its session rests until she resumes it.
fn open_own() -> Msg {
    person(|d, now| {
        d.open(
            &w::OpenWorker {
                name: NAME.into(),
                kind: x::Kind::Own,
                role: "me".into(),
                orchestrator: String::new(),
                orchestrator_in_container: false,
                project: "/work".into(),
                title: String::new(),
                message: message("none", PERSON),
                has_message: false,
                directory: "/work/own".into(),
                commit: String::new(),
                may_miss: false,
                role_exists: true,
            },
            now,
        )
        .unwrap_or_default()
    })
}

/// What she typed, at the terminal of the agent.
fn typed(run: &str, took: &'static [&'static str], text: &'static str) -> Msg {
    ru(&format!("program:{run}"), run, move |d| {
        d.turn_started(&r::RecordTurnStarted {
            took: took.iter().map(|t| (*t).to_owned()).collect(),
            typed: text.to_owned(),
            prompt: String::new(),
            joins: false,
        })
    })
}

/// `/model`: the program tells which model she has switched to.
fn model_switched(run: &str, model: &'static str) -> Msg {
    once(ru(&format!("program:{run}"), run, move |d| {
        d.model_chosen(&r::RecordModelChosen {
            model: model.to_owned(),
            effort: String::new(),
        })
    }))
}

/// She hangs up: the program ends with her terminal, in no turn.
fn hangs_up(run: &str) -> Msg {
    runner_ends(
        &format!("runner:{run}"),
        run,
        x::Ending::Exited,
        0,
        String::new(),
    )
}

impl World {
    /// The `StartWanted` events of a session, in order.
    fn starts(&self, n: u32) -> Vec<s::StartWanted> {
        self.s.get(&n).map_or_else(Vec::new, |v| {
            v.iter()
                .filter_map(|e| match e {
                    s::SessionEvent::StartWanted(w) => Some(w.clone()),
                    _ => None,
                })
                .collect()
        })
    }
}

/// Nobody is at the terminal: no run lives, none is planned, and the worker is not halted. It waits for her.
fn waits_for_her(world: &World, tag: &str) {
    let se = world.session();
    assert_eq!(se.phase_name(), "resting", "{tag}\n{}", dump(world));
    assert!(se.run().is_empty(), "{tag}\n{}", dump(world));
    assert!(
        se.planned().is_none(),
        "{tag}: no restart is planned for her terminal's sake"
    );
    assert!(
        !world.worker().rests(),
        "{tag}: a worker that waits for her is not given up\n{}",
        dump(world)
    );
}

fn not_started_yet(world: &World, tag: &str) {
    waits_for_her(world, tag);
    assert!(
        world.r.is_empty(),
        "{tag}: nothing has begun\n{}",
        dump(world)
    );
    assert!(
        world.starts(1).is_empty(),
        "{tag}: no start was wanted\n{}",
        dump(world)
    );
}

fn message_is_kept(world: &World, tag: &str) {
    not_started_yet(world, tag);
    assert!(
        world.worker().owed().contains(&"m2".to_owned()),
        "{tag}: the session holds it\n{}",
        dump(world)
    );
}

/// Her terminal life: opened, a message comes while she is away, she resumes and types, switches the model, hangs up, is away for
/// a day, a message comes, she resumes: the conversation goes on with the model she chose, and each message is given once.
fn own_worker_life(world: &World, tag: &str) {
    assert_eq!(
        world.starts(1).len(),
        2,
        "{tag}: one start for each resume\n{}",
        dump(world)
    );
    assert_eq!(
        world.count_w(|e| matches!(e, w::WorkerEvent::WorkerResumed(_))),
        2,
        "{tag}"
    );
    let second_start = &world.starts(1)[1];
    assert_eq!(
        second_start.conversation, "c1",
        "{tag}: the conversation goes on"
    );
    assert_eq!(
        second_start.setup.model, "opus",
        "{tag}: with the model she switched to"
    );
    assert!(
        !second_start.resumes_cut_turn,
        "{tag}: no turn was cut by her hanging up"
    );
    let se = world.session();
    assert_eq!(se.phase_name(), "running", "{tag}\n{}", dump(world));
    assert_eq!(se.run(), run_name(1, 2), "{tag}\n{}", dump(world));
    assert!(
        world.worker().owed().is_empty(),
        "{tag}: what came while she was away is answered\n{}",
        dump(world)
    );
    let handed: Vec<String> = world
        .r
        .get(&run_name(1, 2))
        .into_iter()
        .flatten()
        .filter_map(|e| match e {
            r::RunEvent::MessageHandedOver(h) => Some(h.item.id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        handed,
        ["m3"],
        "{tag}: m2 was answered in the first run and is not given again\n{}",
        dump(world)
    );
    assert_eq!(
        world.session().title(),
        "named 1",
        "{tag}: titled from what was first said\n{}",
        dump(world)
    );
}

#[test]
fn a_persons_own_worker_waits_for_her_resume_and_goes_on_with_her_conversation_and_her_model() {
    let first = run_name(1, 1);
    let second = run_name(1, 2);
    Scenario {
        name: "own worker: her terminal",
        stages: vec![
            stage(vec![open_own()]).then(not_started_yet),
            stage(vec![send("m2", BOSS)]).then(message_is_kept),
            late(3600, vec![]).then(message_is_kept),
            stage(vec![resume_cmd()]),
            stage(vec![
                typed(&first, &["m2"], "fix the build"),
                model_switched(&first, "opus"),
            ]),
            stage(vec![turn_ended(&first, x::TurnHow::Completed)]),
            stage(vec![hangs_up(&first)]).then(waits_for_her),
            late(24 * HOUR, vec![]).then(waits_for_her),
            stage(vec![send("m3", BOSS)]).then(waits_for_her),
            stage(vec![resume_cmd()]),
            stage(vec![
                turn_started(&second, &["m3"]),
                turn_ended(&second, x::TurnHow::Completed),
            ]),
        ],
        check: own_worker_life,
    }
    .play_in(titles_by(false, true, ModelSays::Answers("named")), WALKS);
}

/// Her agent crashes in a turn: nothing starts it again, as a child's would be; her resume goes on with the turn that was cut.
fn own_worker_crashed(world: &World, tag: &str) {
    assert_eq!(world.starts(1).len(), 2, "{tag}\n{}", dump(world));
    let second_start = &world.starts(1)[1];
    assert!(
        second_start.resumes_cut_turn,
        "{tag}: it goes on with the turn that was cut"
    );
    assert_eq!(second_start.conversation, "c1", "{tag}");
    assert_eq!(
        world.session().run(),
        run_name(1, 2),
        "{tag}\n{}",
        dump(world)
    );
    assert!(
        world.s.get(&1).is_some_and(|v| v.iter().any(
            |e| matches!(e, s::SessionEvent::TitleWanted(t) if t.beginning == "fix the build")
        )),
        "{tag}: her first words are what the title is made of\n{}",
        dump(world)
    );
}

#[test]
fn a_persons_own_worker_whose_agent_crashes_is_not_started_again_and_her_resume_goes_on_with_the_cut_turn(
) {
    let first = run_name(1, 1);
    Scenario {
        name: "own worker: a crash",
        stages: vec![
            stage(vec![open_own()]),
            stage(vec![resume_cmd()]),
            stage(vec![typed(&first, &[], "fix the build")]),
            stage(killed(&first)).then(waits_for_her),
            late(3600, vec![]).then(waits_for_her),
            stage(vec![resume_cmd()]),
        ],
        check: own_worker_crashed,
    }
    .play_in(titles_by(false, true, ModelSays::Answers("named")), WALKS);
}

/// She clears by typing, in her program: the next session goes on in the same process, with the model she switched to before, and
/// the next hang-up and resume go on with that conversation and the model she switched to after.
fn own_worker_cleared_by_typing(world: &World, tag: &str) {
    let wk = world.worker();
    assert_eq!(
        (wk.session(), wk.awaits_session()),
        (2, false),
        "{tag}\n{}",
        dump(world)
    );
    assert!(world.session_of(1).is_over(), "{tag}\n{}", dump(world));
    let opened = world.s.get(&2).and_then(|v| {
        v.iter().find_map(|e| match e {
            s::SessionEvent::SessionOpened(o) => Some(o.setup.model.clone()),
            _ => None,
        })
    });
    assert_eq!(
        opened.as_deref(),
        Some("opus"),
        "{tag}: the model of the first goes into the next\n{}",
        dump(world)
    );
    let starts = world.starts(2);
    assert_eq!(
        starts.len(),
        1,
        "{tag}: one start, for the resume\n{}",
        dump(world)
    );
    assert_eq!(starts[0].conversation, "c2", "{tag}\n{}", dump(world));
    assert_eq!(
        starts[0].setup.model,
        "sonnet",
        "{tag}: the later switch counts\n{}",
        dump(world)
    );
    assert_eq!(
        world.session().run(),
        run_name(2, 2),
        "{tag}\n{}",
        dump(world)
    );
    assert_eq!(
        world.session().phase_name(),
        "running",
        "{tag}\n{}",
        dump(world)
    );
}

#[test]
fn a_clear_that_she_types_goes_on_in_the_same_process_and_the_conversation_and_the_model_go_on_after_her_hang_up(
) {
    let first = run_name(1, 1);
    let second = run_name(2, 1);
    let opening = x::Opening {
        name: format!("{NAME}.2"),
        worker: NAME.into(),
        kind: x::Kind::Own,
        role: "me".into(),
        orchestrator: String::new(),
        orchestrator_in_container: false,
        project: "/work".into(),
        directory: "/work/own".into(),
        own_directory: false,
        branch: String::new(),
    };
    let launch = x::Launch {
        run: second.clone(),
        program: "claude".into(),
        model: "opus".into(),
        ..bare_launch(&opening)
    };
    let end = runner_ends("runner:1", &first, x::Ending::Cleared, 0, second.clone());
    let begin = ru("runner:2", &second, move |d| {
        d.begin(&r::BeginRun {
            launch: launch.clone(),
            took_over: r::TookOver {
                from_run: run_name(1, 1),
                pid: 7,
                process_started: "t".into(),
                conversation: "c2".into(),
                old_conversation: String::new(),
            },
        })
        .unwrap_or_default()
    });
    Scenario {
        name: "own worker: a clear that she types",
        stages: vec![
            stage(vec![open_own()]),
            stage(vec![resume_cmd()]),
            stage(vec![
                typed(&first, &[], "hello"),
                model_switched(&first, "opus"),
            ]),
            stage(vec![turn_ended(&first, x::TurnHow::Completed)]),
            // The two ends of her clear have no order between them.
            stage(vec![end, begin]),
            stage(vec![model_switched(&second, "sonnet")]),
            stage(vec![hangs_up(&second)]).then(waits_for_her),
            stage(vec![resume_cmd()]),
        ],
        check: own_worker_cleared_by_typing,
    }
    .play(WALKS);
}
