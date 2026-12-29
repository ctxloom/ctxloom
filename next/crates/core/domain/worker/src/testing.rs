//! What the worker's tests share: a stream on the kernel in memory, commands and facts told to it as the
//! daemon tells them, and the builders of what they say. Test code only.

use std::sync::Arc;

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{Attended, Harness, Ready as _};
use angzarr_embedded::v1::{Cover, FactOrigin, ReferenceBook, Uuid};
use angzarr_embedded::ReferenceBookExt as _;
use angzarr_embedded::{
    Answer, Kernel, Payload as _, Registry, Rejected, Settings, SignedDuration, Timestamp,
};

use crate::adapters::Worker as Adapter;
use crate::default_worker::DefaultWorker;
use crate::domain::*;
use words::domain::{Ending, Loadout, Text, TurnEnd, Way};

pub const WORKER: &str = "brisk-copper-moth";
pub const RUN1: &str = "brisk-copper-moth.1";
pub const RUN2: &str = "brisk-copper-moth.2";
pub const RUN3: &str = "brisk-copper-moth.3";

/// The id of the `n`th run of the worker.
pub fn run(n: u32) -> String {
    format!("{WORKER}.{n}")
}

pub const BOSS: &str = "amber-quiet-heron";

pub fn at(seconds: i64) -> Timestamp {
    Timestamp::constant(seconds, 0)
}

pub fn secs(s: i64) -> SignedDuration {
    SignedDuration::from_secs(s)
}

/// The times of the settings as a test sets them: first wait 5 s, longest 60 s, given up after 1 h.
pub fn times() -> Times {
    Times {
        first_wait: secs(5),
        longest_wait: secs(60),
        give_up_after: secs(3600),
    }
}

pub fn text(id: &str, way: Way) -> Text {
    Text {
        id: id.to_string(),
        text: format!("text of {id}"),
        way,
        from: BOSS.to_string(),
        retry: false,
    }
}

pub fn loadout(role: &str) -> Loadout {
    Loadout {
        role: role.to_string(),
        program: "claude".to_string(),
        place: "host".to_string(),
        prompts_on: true,
        ways: vec![Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt],
        fragments: Vec::new(),
        library_folder: String::new(),
        library_home: String::new(),
        items: Vec::new(),
        ..Loadout::default()
    }
}

pub fn made() -> Worktree {
    Worktree {
        record: WorktreeRecord::Made(Made {
            folder: "/work/brisk-copper-moth".to_string(),
            branch: "worker/brisk-copper-moth".to_string(),
            first_commit: "abc123".to_string(),
            left_out: vec![],
        }),
    }
}

pub fn without(why: Why) -> Worktree {
    Worktree {
        record: WorktreeRecord::Without(Without {
            why,
            folder: "/work".to_string(),
        }),
    }
}

/// A child of `BOSS` in the role "developer", given the task "t1", its first run `RUN1`.
pub fn open_child() -> OpenWorker {
    OpenWorker {
        name: WORKER.to_string(),
        kind: Kind::Child,
        orchestrator: BOSS.to_string(),
        loadout: loadout("developer"),
        task: text("t1", Way::Wake),
        title: "check the tests".to_string(),
        worktree: made(),
        role_found: true,
        prompts_off_allowed: false,
        times: times(),
    }
}

/// A worker that a person types into, with no task.
pub fn open_terminal() -> OpenWorker {
    OpenWorker {
        name: WORKER.to_string(),
        kind: Kind::Terminal,
        orchestrator: String::new(),
        task: text("", Way::Wake),
        worktree: without(Why::Terminal),
        ..open_child()
    }
}

/// A one-off request in the role "developer", given the task "t1": its first run `RUN1`, in no list, and no worktree.
pub fn open_one_off() -> OpenWorker {
    OpenWorker {
        kind: Kind::OneOff,
        orchestrator: String::new(),
        worktree: without(Why::Terminal),
        ..open_child()
    }
}

pub fn person() -> Caller {
    Caller {
        origin: Origin::Person,
        worker: String::new(),
    }
}

pub fn agent(worker: &str) -> Caller {
    Caller {
        origin: Origin::Agent,
        worker: worker.to_string(),
    }
}

pub fn send(id: &str, way: Way, caller: Caller) -> SendToWorker {
    SendToWorker {
        text: text(id, way),
        caller,
        times: times(),
    }
}

pub fn stop(caller: Caller) -> StopWorker {
    StopWorker {
        caller,
        stop_by: at(1_000),
    }
}

pub fn ended(run: &str, ending: Ending, when: i64) -> RecordRunEnded {
    RecordRunEnded {
        run: run.to_string(),
        ending,
        code: 1,
        signal: 0,
        at: at(when),
        limit_until: Timestamp::UNIX_EPOCH,
        detail: String::new(),
    }
}

pub fn started(run: &str, conversation: &str) -> RecordAgentStarted {
    RecordAgentStarted {
        run: run.to_string(),
        conversation: conversation.to_string(),
    }
}

pub fn handed(run: &str, message: &str) -> RecordHandedOver {
    RecordHandedOver {
        run: run.to_string(),
        message: message.to_string(),
    }
}

pub fn turn_done(run: &str, messages: &[&str], how: TurnEnd) -> RecordTurnDone {
    RecordTurnDone {
        run: run.to_string(),
        messages: messages.iter().map(|m| (*m).to_string()).collect(),
        how,
        text: "done".to_string(),
        turn: 1,
        pieces: 0,
    }
}

pub fn connected(run: &str) -> RecordRunnerConnected {
    RecordRunnerConnected {
        run: run.to_string(),
        protocol: 1,
        pid: 42,
        at: Timestamp::UNIX_EPOCH,
    }
}

pub fn gone(run: &str, when: i64) -> RecordRunnerGone {
    RecordRunnerGone {
        run: run.to_string(),
        at: at(when),
    }
}

pub fn alarm(name: &str, when: i64) -> RecordAlarm {
    RecordAlarm {
        alarm_id: name.to_string(),
        at: at(when),
    }
}

/// The name of an event, as Debug says it.
pub fn name(event: &WorkerEvent) -> String {
    let said = format!("{event:?}");
    said.split(['(', ' ', '{'])
        .next()
        .unwrap_or_default()
        .to_string()
}

pub fn names(events: &[WorkerEvent]) -> Vec<String> {
    events.iter().map(name).collect()
}

/// What a decision answered: the events it recorded, or its refusal.
pub type Told = Result<Vec<WorkerEvent>, Rejected>;

/// One worker's stream, on the kernel over an in-memory store.
pub struct World {
    h: Harness<Adapter<DefaultWorker>>,
    facts: u32,
}

impl World {
    pub fn new() -> World {
        let mut registry = Registry::new();
        crate::register(&mut registry).expect("registered");
        let cover = Cover {
            aggregate: "worker".to_string(),
            root: Some(Uuid::from_bytes([0x5e; 16])),
            edition: None,
        };
        World {
            h: Harness::new(registry, cover),
            facts: 0,
        }
    }

    /// A worker opened as a child, its first run `run-1` connected and handed the task "t1".
    pub fn working() -> World {
        let mut w = World::new();
        w.cmd(open_child()).expect("opened");
        w.fact(connected(RUN1));
        w.fact(started(RUN1, "conv-1"));
        w.fact(handed(RUN1, "t1"));
        w
    }

    fn since(&self, before: usize) -> Vec<WorkerEvent> {
        self.h
            .pages()
            .split_off(before)
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .map(|any| WorkerEvent::from_any(any).expect("a recorded event decodes"))
            .collect()
    }

    /// A command, as a client sends it.
    pub fn cmd(&mut self, command: impl Into<WorkerCommand>) -> Told {
        let before = self.h.pages().len();
        match self.h.when(command).handled().expect("the kernel answers") {
            Answer::Refused(rejected) => Err(rejected),
            Answer::Accepted(_) => Ok(self.since(before)),
        }
    }

    /// A fact, as a policy sends it; each is another fact (another origin).
    pub fn fact(&mut self, fact: impl DomainMessage) -> Vec<WorkerEvent> {
        self.facts += 1;
        let before = self.h.pages().len();
        let origin = FactOrigin {
            external_id: format!("fact-{}", self.facts),
            ..FactOrigin::default()
        };
        let book = ReferenceBook::fact(
            self.h.cover().clone(),
            angzarr_embedded::markup::pack_message(fact),
            origin,
        );
        let mut registry = Registry::new();
        crate::register(&mut registry).expect("registered");
        #[expect(
            clippy::disallowed_methods,
            reason = "a fact is told to the kernel as the daemon's policy tells it, as the scheduler's own tests do"
        )]
        let kernel = Attended::new(Kernel::new(Settings::new(Arc::new(registry))));
        kernel
            .record::<Adapter<DefaultWorker>, _>(self.h.store(), book, at(1_000_000))
            .ready()
            .expect("a fact is recorded");
        self.since(before)
    }

    pub fn state(&self) -> DefaultWorker {
        self.h.state().0
    }

    /// Every event of the stream, oldest first.
    pub fn events(&self) -> Vec<WorkerEvent> {
        self.since(0)
    }
}
