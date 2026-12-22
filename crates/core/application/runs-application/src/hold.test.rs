//! The hook's hold policy (s4-Q14, H2): each row of the design's table
//! (hook-hold.design.md §1, H-Q1, H-Q2 and H-Q5 revised), over a fake sink,
//! a fake clock and an in-memory hold. A race is forced, never waited for:
//! the second hook runs INSIDE the first one's delivery.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{ReferenceBook, Uuid};
use daemon_proto::google::protobuf::Timestamp;
use run_ports::{
    Batch, Bound, CommandSink, Delivery, FactSink, Fate, Held, HeldEntry, HeldFact, HeldFacts,
    HeldGap, HoldError, HoldSummary, Settle, Settled,
};
use surface_ports::{HookEvent, MessageDisplay};

use super::*;
use crate::fakes::{uuid, SESSION_ME, SESSION_OTHER};
use crate::{observe, Observation};

const OWN: &str = "v0.2.0-aaaaaaa";
const OLDER: &str = "v0.1.0-bbbbbbb";
const NEWER: &str = "v0.3.0-ccccccc";
const NAME: &str = "projects/amber-quiet-heron/sessions/brisk-copper-moth";

/// The run of the session's first incarnation.
fn run() -> Uuid {
    run_of(SESSION_ME)
}

/// The run stream of the first incarnation of the session `text`.
fn run_of(text: &str) -> Uuid {
    runs::run_root(text, 1)
}

fn session() -> Uuid {
    uuid(SESSION_ME)
}

fn root() -> uuid::Uuid {
    uuid::Uuid::parse_str(SESSION_ME).unwrap()
}

fn prompt(id: &str) -> HookEvent {
    HookEvent {
        event: "turn_start".to_string(),
        prompt_id: id.to_string(),
        prompt: format!("prompt {id}"),
        ..HookEvent::default()
    }
}

/// A MessageDisplay piece: one observation (`n` is 1, its only piece).
fn pieces(n: u32) -> HookEvent {
    HookEvent {
        event: "message_display".to_string(),
        prompt_id: "p1".to_string(),
        message: Some(MessageDisplay {
            turn_id: "t1".to_string(),
            message_id: "m1".to_string(),
            index: 0,
            is_final: n == 1,
            delta: "words".to_string(),
            ..Default::default()
        }),
        ..HookEvent::default()
    }
}

fn turn_end(id: &str) -> HookEvent {
    HookEvent {
        event: "turn_end".to_string(),
        prompt_id: id.to_string(),
        ..HookEvent::default()
    }
}

/// The external ids `event`'s observations have, in order.
fn ids_of(event: &HookEvent) -> Vec<String> {
    observe(event)
        .iter()
        .map(|o| o.external_id(&session()))
        .collect()
}

/// A held record of `event`'s first observation, held by a hook of `stamp`.
fn held_of(event: &HookEvent, stamp: &str) -> HeldEntry {
    let observation = &observe(event)[0];
    HeldEntry::Fact(
        HeldFact::of_book(
            stamp,
            NAME,
            observation.external_id(&session()),
            &observation.book(&session(), &run()),
            None,
        )
        .of_run(1),
    )
}

/// A gap record: the fact `dropped` could not be kept by a hook of `stamp`.
fn gap_of(dropped: &str, stamp: &str) -> HeldEntry {
    HeldEntry::Gap(HeldGap {
        stamp: stamp.to_string(),
        external_id: dropped.to_string(),
        held_at: Some(Timestamp {
            seconds: 1_700_000_050,
            nanos: 7,
        }),
        why: "bound".to_string(),
        incarnation: 1,
    })
}

fn ids_held(memory: &Memory) -> Vec<String> {
    memory
        .entries()
        .iter()
        .map(|e| match e {
            HeldEntry::Fact(f) => f.external_id.clone(),
            HeldEntry::Gap(g) => format!("gap:{}", g.external_id),
            HeldEntry::Command(c) => format!("cmd:{}", c.key),
        })
        .collect()
}

// ------------------------------------------------------------------ fakes

#[derive(Default)]
struct Inner {
    entries: Vec<HeldEntry>,
    /// A take's flush lock is held.
    taking: bool,
    /// What `hold` answers instead of keeping.
    refuse: Option<Result<Held, HoldError>>,
    /// Calls of the port, by name.
    calls: Vec<&'static str>,
    /// What a settle set aside, in order.
    aside: Vec<HeldEntry>,
}

/// One session's hold in memory, with the adapter's take and settle
/// semantics: a take holds the flush lock until settled or dropped, and a
/// settle keeps what was appended since the snapshot.
#[derive(Default, Clone)]
struct Memory(Arc<Mutex<Inner>>);

impl Memory {
    fn holding(entries: Vec<HeldEntry>) -> Memory {
        let memory = Memory::default();
        memory.0.lock().unwrap().entries = entries;
        memory
    }

    fn entries(&self) -> Vec<HeldEntry> {
        self.0.lock().unwrap().entries.clone()
    }

    fn calls(&self) -> Vec<&'static str> {
        self.0.lock().unwrap().calls.clone()
    }

    /// What was set aside, by external id.
    fn aside(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .aside
            .iter()
            .map(|e| match e {
                HeldEntry::Fact(f) => f.external_id.clone(),
                HeldEntry::Gap(g) => format!("gap:{}", g.external_id),
                HeldEntry::Command(c) => format!("cmd:{}", c.key),
            })
            .collect()
    }

    fn refusing(&self, answer: Result<Held, HoldError>) {
        self.0.lock().unwrap().refuse = Some(answer);
    }
}

impl HeldFacts for Memory {
    fn hold(&self, session: &uuid::Uuid, fact: HeldFact) -> Result<Held, HoldError> {
        assert_eq!(*session, root(), "the hold is the session's");
        let mut inner = self.0.lock().unwrap();
        inner.calls.push("hold");
        if let Some(answer) = inner.refuse.clone() {
            return answer;
        }
        inner.entries.push(HeldEntry::Fact(fact));
        Ok(Held::Kept)
    }

    fn hold_command(
        &self,
        session: &uuid::Uuid,
        command: run_ports::HeldCommand,
    ) -> Result<Held, HoldError> {
        assert_eq!(*session, root(), "the hold is the session's");
        let mut inner = self.0.lock().unwrap();
        inner.calls.push("hold_command");
        inner.entries.push(HeldEntry::Command(command));
        Ok(Held::Kept)
    }

    fn count(&self, _: &uuid::Uuid) -> Result<u64, HoldError> {
        let inner = self.0.lock().unwrap();
        Ok(inner
            .entries
            .iter()
            .filter(|e| !matches!(e, HeldEntry::Gap(_)))
            .count() as u64)
    }

    fn holds_command(&self, _: &uuid::Uuid, _: &str) -> Result<bool, HoldError> {
        Ok(false)
    }

    fn is_empty(&self, _: &uuid::Uuid) -> Result<bool, HoldError> {
        let mut inner = self.0.lock().unwrap();
        inner.calls.push("is_empty");
        Ok(inner.entries.is_empty())
    }

    fn sessions(&self) -> Result<Vec<uuid::Uuid>, HoldError> {
        Ok(vec![root()])
    }

    fn take(&self, _: &uuid::Uuid) -> Result<Option<Batch>, HoldError> {
        let mut inner = self.0.lock().unwrap();
        inner.calls.push("take");
        if inner.taking {
            return Ok(None);
        }
        inner.taking = true;
        let snapshot = inner.entries.clone();
        let len = snapshot.len();
        Ok(Some(Batch::new(
            snapshot,
            Box::new(Settling {
                memory: self.clone(),
                len,
            }),
        )))
    }

    fn discard(&self, _: &uuid::Uuid) -> Result<u64, HoldError> {
        Ok(0)
    }

    fn survey(&self) -> Result<Vec<HoldSummary>, HoldError> {
        Ok(Vec::new())
    }
}

struct Settling {
    memory: Memory,
    len: usize,
}

impl Settle for Settling {
    fn settle(self: Box<Self>, fates: &[Fate]) -> Result<Settled, HoldError> {
        let mut inner = self.memory.0.lock().unwrap();
        let since = inner.entries.split_off(self.len);
        let mut kept = Vec::new();
        for (entry, fate) in std::mem::take(&mut inner.entries).into_iter().zip(fates) {
            match fate {
                Fate::Keep => kept.push(entry),
                Fate::SetAside => inner.aside.push(entry),
                Fate::Cut => {}
            }
        }
        let count = kept.len();
        inner.entries = kept;
        inner.entries.extend(since);
        Ok(if inner.entries.is_empty() {
            Settled::Emptied
        } else {
            Settled::Cut { kept: count }
        })
    }
}

impl Drop for Settling {
    fn drop(&mut self) {
        self.memory.0.lock().unwrap().taking = false;
    }
}

/// The hook's time: what is left, spent by each delivery the sink takes.
struct Clock(RefCell<Duration>);

impl Clock {
    fn with(left: Duration) -> Clock {
        Clock(RefCell::new(left))
    }

    fn spend(&self, spent: Duration) {
        let left = *self.0.borrow();
        *self.0.borrow_mut() = left.saturating_sub(spent);
    }
}

impl HookClock for Clock {
    fn remaining(&self) -> Duration {
        *self.0.borrow()
    }

    fn now(&self) -> Option<Timestamp> {
        Some(Timestamp {
            seconds: 1_700_000_000,
            nanos: 0,
        })
    }
}

/// A sink that records each book's external id and answers from a script
/// (`Applied` once it runs out), spending `cost` of the clock each time,
/// and runs `during` (once) inside its first delivery.
struct Sink<'c> {
    books: RefCell<Vec<ReferenceBook>>,
    clock: Option<&'c Clock>,
    cost: Duration,
    answers: RefCell<VecDeque<Delivery>>,
    delivered: RefCell<Vec<String>>,
    within: RefCell<Vec<Duration>>,
    /// The offer each fact delivered presented, in order.
    offers: RefCell<Vec<Option<daemon_proto::Packages>>>,
    during: RefCell<Option<Box<dyn FnOnce() + 'c>>>,
    /// Every external id delivered, the outbox signal's included, in order.
    order: RefCell<Vec<String>>,
    /// The outbox signal facts (`RecordOutboxMoved`)
    /// delivered, apart from `books`: they are no capture fact, so they take
    /// no scripted answer, no time and no place in `delivered`.
    signals: RefCell<Vec<ReferenceBook>>,
    /// What the signal facts are answered, `Applied` once it runs out.
    signal_answers: RefCell<VecDeque<Delivery>>,
    /// The keys of the held commands delivered, in order (each also in
    /// `order`, as `cmd:<key>`).
    commands: RefCell<Vec<String>>,
    /// What the commands are answered, `Applied` once it runs out.
    command_answers: RefCell<VecDeque<Delivery>>,
}

impl<'c> Sink<'c> {
    fn new() -> Sink<'c> {
        Sink {
            books: RefCell::new(Vec::new()),
            clock: None,
            cost: Duration::ZERO,
            answers: RefCell::new(VecDeque::new()),
            delivered: RefCell::new(Vec::new()),
            within: RefCell::new(Vec::new()),
            offers: RefCell::new(Vec::new()),
            during: RefCell::new(None),
            order: RefCell::new(Vec::new()),
            signals: RefCell::new(Vec::new()),
            signal_answers: RefCell::new(VecDeque::new()),
            commands: RefCell::new(Vec::new()),
            command_answers: RefCell::new(VecDeque::new()),
        }
    }

    fn spending(clock: &'c Clock, cost: Duration) -> Sink<'c> {
        Sink {
            clock: Some(clock),
            cost,
            ..Sink::new()
        }
    }

    fn answering(self, answers: impl IntoIterator<Item = Delivery>) -> Sink<'c> {
        *self.answers.borrow_mut() = answers.into_iter().collect();
        self
    }

    fn signal_answering(self, answers: impl IntoIterator<Item = Delivery>) -> Sink<'c> {
        *self.signal_answers.borrow_mut() = answers.into_iter().collect();
        self
    }

    fn command_answering(self, answers: impl IntoIterator<Item = Delivery>) -> Sink<'c> {
        *self.command_answers.borrow_mut() = answers.into_iter().collect();
        self
    }

    fn delivered(&self) -> Vec<String> {
        self.delivered.borrow().clone()
    }
}

/// Whether `book` is one of the outbox signal's two facts.
fn is_signal(book: &ReferenceBook) -> bool {
    fn url<M: DomainMessage>() -> String {
        <M::Wire as prost::Name>::type_url()
    }
    let Some(fact) = book.page.as_ref() else {
        return false;
    };
    let Some(payload) = fact.payload.as_ref() else {
        return false;
    };
    [url::<sessions::RecordOutboxMoved>()].contains(&payload.type_url)
}

fn external_id(book: &ReferenceBook) -> String {
    crate::fakes::origin_of(book.page.as_ref().expect("a fact book"))
        .external_id
        .clone()
}

impl FactSink for Sink<'_> {
    fn deliver(
        &self,
        book: ReferenceBook,
        offer: Option<&daemon_proto::Packages>,
        within: Duration,
    ) -> Delivery {
        self.order.borrow_mut().push(external_id(&book));
        if is_signal(&book) {
            self.signals.borrow_mut().push(book);
            return self
                .signal_answers
                .borrow_mut()
                .pop_front()
                .unwrap_or(Delivery::Applied);
        }
        self.delivered.borrow_mut().push(external_id(&book));
        self.offers.borrow_mut().push(offer.cloned());
        self.books.borrow_mut().push(book.clone());
        self.within.borrow_mut().push(within);
        if let Some(during) = self.during.borrow_mut().take() {
            during();
        }
        if let Some(clock) = self.clock {
            clock.spend(self.cost);
        }
        self.answers
            .borrow_mut()
            .pop_front()
            .unwrap_or(Delivery::Applied)
    }
}

impl CommandSink for Sink<'_> {
    fn deliver_command(&self, command: &run_ports::HeldCommand, _: Duration) -> Delivery {
        self.order.borrow_mut().push(format!("cmd:{}", command.key));
        self.commands.borrow_mut().push(command.key.clone());
        self.command_answers
            .borrow_mut()
            .pop_front()
            .unwrap_or(Delivery::Applied)
    }
}

fn daemon<'a, 'c>(stamp: &'a str, sink: &'a Sink<'c>) -> Serving<'a, Sink<'c>> {
    Serving::Daemon { stamp, sink }
}

/// A PostToolBatch of `n` calls: one observation each, in call order.
fn batch_of(n: usize) -> HookEvent {
    HookEvent {
        event: "post_tool_batch".to_string(),
        prompt_id: "p1".to_string(),
        tool_calls: (0..n)
            .map(|i| surface_ports::ToolCall {
                tool: "Bash".to_string(),
                tool_use_id: format!("t{i}"),
                input: "{}".to_string(),
                response: "ok".to_string(),
                ..surface_ports::ToolCall::default()
            })
            .collect(),
        ..HookEvent::default()
    }
}

fn outcomes(kept: &[Kept]) -> Vec<Outcome> {
    kept.iter().map(|k| k.outcome.clone()).collect()
}

fn long() -> Clock {
    Clock::with(Duration::from_secs(10))
}

// ------------------------------------------------------------- the table

/// When no daemon can be reached or started, every observation is held in order under the hook's
/// stamp and the session's name, exactly as observed, and nothing is delivered.
#[test]
fn a_hook_that_reaches_no_daemon_holds_every_fact_in_order() {
    let memory = Memory::default();
    let clock = long();
    let holding = Holding::new(&memory, &clock, OWN, NAME);
    let report = holding.record::<Sink>(
        (&session(), 1),
        &pieces(1),
        Serving::Unreached {
            why: "no daemon".to_string(),
        },
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Held(Why::Unreached {
            why: "no daemon".to_string()
        })]
    );
    assert_eq!(ids_held(&memory), ids_of(&pieces(1)));
    let HeldEntry::Fact(fact) = &memory.entries()[0] else {
        panic!("a fact")
    };
    assert_eq!(fact.stamp, OWN);
    assert_eq!(fact.session, NAME);
    assert_eq!(fact.held_at, clock.now());
    assert_eq!(
        fact.decode_book().unwrap(),
        observe(&pieces(1))[0].book(&session(), &run()),
        "the book exactly as the observation made it"
    );
    assert!(report.flushed.is_empty());
}

/// A hook newer than its daemon holds its facts behind the existing hold and delivers nothing,
/// without even taking the hold.
#[test]
fn a_hook_newer_than_its_daemon_holds_and_delivers_nothing() {
    let memory = Memory::holding(vec![held_of(&prompt("p0"), OWN)]);
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &prompt("p1"),
        daemon(OLDER, &sink),
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Held(Why::Older {
            daemon: OLDER.to_string(),
            own: OWN.to_string()
        })]
    );
    assert!(sink.delivered().is_empty());
    assert_eq!(
        ids_held(&memory),
        [ids_of(&prompt("p0")), ids_of(&prompt("p1"))].concat()
    );
    assert!(!memory.calls().contains(&"take"));
}

/// A hook of the daemon's own version with an empty hold delivers its facts directly and only looks
/// at the hold.
#[test]
fn a_hook_of_the_daemons_version_with_nothing_held_delivers_directly() {
    let memory = Memory::default();
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &prompt("p1"),
        daemon(OWN, &sink),
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Delivered(Delivery::Applied)]
    );
    assert_eq!(sink.delivered(), ids_of(&prompt("p1")));
    assert!(memory.entries().is_empty());
    assert_eq!(memory.calls(), vec!["is_empty"]);
    assert!(report.said().is_empty());
}

/// A hook older than its daemon delivers normally, since only a hook newer than the daemon is held.
#[test]
fn a_hook_older_than_its_daemon_delivers() {
    let memory = Memory::default();
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &prompt("p1"),
        daemon(NEWER, &sink),
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Delivered(Delivery::Applied)]
    );
    assert_eq!(sink.delivered(), ids_of(&prompt("p1")));
}

/// An up-to-date hook delivers its session's non-empty hold in held order (a gap record as the gap
/// fact), cuts it, then delivers its own facts.
#[test]
fn an_up_to_date_hook_flushes_its_sessions_hold_in_order_then_delivers_its_own() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OLDER),
        held_of(&pieces(1), OWN),
        gap_of("dropped", OWN),
    ]);
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p1"),
        daemon(OWN, &sink),
    );
    assert_eq!(
        sink.delivered(),
        [
            ids_of(&prompt("p1")),
            ids_of(&pieces(1)),
            vec!["hook:gap:dropped".to_string()],
            ids_of(&turn_end("p1"))
        ]
        .concat(),
        "held first, in order, the gap in its place"
    );
    assert!(memory.entries().is_empty(), "the hold is cut");
    assert_eq!(
        outcomes(&report.flushed),
        vec![Outcome::Delivered(Delivery::Applied); 3]
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Delivered(Delivery::Applied)]
    );
    assert!(report.said().is_empty());
}

/// When the hook's time runs out mid-flush, what was delivered is cut, the rest stays held in
/// order, and the hook's own fact goes behind it; each delivery waits only what time is left.
#[test]
fn a_budget_spent_mid_flush_cuts_what_was_delivered_and_holds_the_rest() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        held_of(&prompt("p2"), OWN),
        held_of(&prompt("p3"), OWN),
    ]);
    let clock = Clock::with(Duration::from_secs(2));
    let sink = Sink::spending(&clock, Duration::from_secs(1));
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p3"),
        daemon(OWN, &sink),
    );
    assert_eq!(
        sink.delivered(),
        [ids_of(&prompt("p1")), ids_of(&prompt("p2"))].concat()
    );
    assert_eq!(
        *sink.within.borrow(),
        vec![Duration::from_secs(2), Duration::from_secs(1)],
        "each delivery waits only what is left"
    );
    assert_eq!(
        ids_held(&memory),
        [ids_of(&prompt("p3")), ids_of(&turn_end("p3"))].concat(),
        "the undelivered one first, then the hook's own"
    );
    assert_eq!(outcomes(&report.own), vec![Outcome::HeldBehind]);
}

/// A held fact whose delivery is left unsettled stops the flush: it and everything after it stay
/// held and the hook's own fact is held behind, and said.
#[test]
fn an_unsettled_held_delivery_keeps_it_and_holds_the_hook_behind() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        held_of(&prompt("p2"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new().answering([Delivery::Applied, Delivery::TimedOut]);
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p2"),
        daemon(OWN, &sink),
    );
    assert_eq!(
        ids_held(&memory),
        [ids_of(&prompt("p2")), ids_of(&turn_end("p2"))].concat()
    );
    assert_eq!(outcomes(&report.own), vec![Outcome::HeldBehind]);
    assert_eq!(report.said().len(), 1, "the own fact held behind is said");
}

/// A final answer to a held fact (refused, no such session) settles it into the set-aside
/// part, said and never retried, while what follows is still delivered.
#[test]
fn a_refused_held_fact_is_set_aside_and_said() {
    for answer in [
        Delivery::Refused {
            detail: "no".to_string(),
        },
        // A session the daemon has no record of (H3 follow-up).
        Delivery::NoSuchSession,
    ] {
        let memory = Memory::holding(vec![
            held_of(&prompt("p1"), OWN),
            held_of(&prompt("p2"), OWN),
        ]);
        let clock = long();
        let sink = Sink::new().answering([answer.clone()]);
        let report = Holding::new(&memory, &clock, OWN, NAME).record(
            (&session(), 1),
            &turn_end("p2"),
            daemon(OWN, &sink),
        );
        assert!(memory.entries().is_empty());
        assert_eq!(
            memory.aside(),
            ids_of(&prompt("p1")),
            "set aside, not dropped"
        );
        assert_eq!(
            outcomes(&report.flushed),
            vec![
                Outcome::Delivered(answer.clone()),
                Outcome::Delivered(Delivery::Applied)
            ]
        );
        assert_eq!(
            outcomes(&report.own),
            vec![Outcome::Delivered(Delivery::Applied)]
        );
        assert_eq!(report.said().len(), 1);
    }
}

/// An own delivery left unsettled because the daemon died is held, and every later fact of the hook
/// is held behind it without being tried.
#[test]
fn an_unsettled_own_delivery_is_held_and_the_rest_behind_it() {
    let event = batch_of(3);
    let memory = Memory::default();
    let clock = long();
    let unavailable = Delivery::Unavailable {
        detail: "gone".to_string(),
    };
    let sink = Sink::new().answering([Delivery::Applied, unavailable.clone()]);
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &event,
        daemon(OWN, &sink),
    );
    assert_eq!(
        outcomes(&report.own),
        vec![
            Outcome::Delivered(Delivery::Applied),
            Outcome::Held(Why::Unsettled(unavailable)),
            Outcome::HeldBehind
        ]
    );
    assert_eq!(sink.delivered().len(), 2, "nothing tried after it");
    assert_eq!(ids_held(&memory), ids_of(&event)[1..].to_vec());
}

/// A hook with no time left holds its own fact and never sends it.
#[test]
fn an_own_fact_with_no_time_left_is_held() {
    let memory = Memory::default();
    let clock = Clock::with(Duration::ZERO);
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &prompt("p1"),
        daemon(OWN, &sink),
    );
    assert!(sink.delivered().is_empty());
    assert_eq!(outcomes(&report.own), vec![Outcome::Held(Why::OutOfTime)]);
}

/// When another process holds the hold's flush lock, the hook never waits: it delivers nothing and
/// holds its own fact behind.
#[test]
fn a_hold_another_process_is_taking_holds_the_hook_behind() {
    let memory = Memory::holding(vec![held_of(&prompt("p1"), OWN)]);
    let other = memory.take(&root()).unwrap().expect("the first take");
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p1"),
        daemon(OWN, &sink),
    );
    assert!(sink.delivered().is_empty());
    assert_eq!(outcomes(&report.own), vec![Outcome::HeldBehind]);
    drop(other);
    assert_eq!(
        ids_held(&memory),
        [ids_of(&prompt("p1")), ids_of(&turn_end("p1"))].concat()
    );
}

/// Two hooks of one session racing keep its facts first in first out: the second finds the hold
/// being taken and holds behind, and the first then delivers it, so nothing is lost or delivered
/// twice.
#[test]
fn two_hooks_of_one_session_at_once_keep_its_facts_first_in_first_out() {
    let memory = Memory::holding(vec![held_of(&prompt("p1"), OWN)]);
    let clock = long();
    let second_report = RefCell::new(None);
    let sink = Sink::new();
    {
        let memory = memory.clone();
        let second_report = &second_report;
        *sink.during.borrow_mut() = Some(Box::new(move || {
            let clock = long();
            let other = Sink::new();
            let report = Holding::new(&memory, &clock, OWN, NAME).record(
                (&session(), 1),
                &pieces(1),
                daemon(OWN, &other),
            );
            assert!(other.delivered().is_empty(), "the second delivers nothing");
            *second_report.borrow_mut() = Some(report);
        }));
    }
    let first = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p1"),
        daemon(OWN, &sink),
    );
    let second = second_report
        .borrow_mut()
        .take()
        .expect("the second hook ran");
    assert_eq!(outcomes(&second.own), vec![Outcome::HeldBehind]);
    assert_eq!(
        sink.delivered(),
        [
            ids_of(&prompt("p1")),
            ids_of(&pieces(1)),
            ids_of(&turn_end("p1"))
        ]
        .concat()
    );
    assert!(memory.entries().is_empty());
    assert_eq!(first.flushed.len(), 2);
}

/// A held record from a hook newer than the daemon is kept and passed over, while the records after
/// it and the hook's own fact are delivered.
#[test]
fn a_record_held_for_a_newer_daemon_is_kept_and_blocks_nothing() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), NEWER),
        held_of(&prompt("p2"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p2"),
        daemon(OWN, &sink),
    );
    assert_eq!(
        sink.delivered(),
        [ids_of(&prompt("p2")), ids_of(&turn_end("p2"))].concat()
    );
    assert_eq!(ids_held(&memory), ids_of(&prompt("p1")));
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Delivered(Delivery::Applied)]
    );
}

/// A held record that is not a fact of this session (another stream's book, or an id not its
/// book's) is set aside and said, and never sent.
#[test]
fn a_held_record_of_another_stream_is_dropped_and_said() {
    let observation = &observe(&prompt("p1"))[0];
    let elsewhere = HeldEntry::Fact(
        HeldFact::of_book(
            OWN,
            NAME,
            observation.external_id(&uuid(SESSION_OTHER)),
            &observation.book(&uuid(SESSION_OTHER), &run_of(SESSION_OTHER)),
            None,
        )
        .of_run(1),
    );
    let relabelled = HeldEntry::Fact(
        HeldFact::of_book(
            OWN,
            NAME,
            "hook:prompt:not-its-book",
            &observation.book(&session(), &run()),
            None,
        )
        .of_run(1),
    );
    let memory = Memory::holding(vec![elsewhere, relabelled]);
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p1"),
        daemon(OWN, &sink),
    );
    assert_eq!(sink.delivered(), ids_of(&turn_end("p1")));
    assert!(memory.entries().is_empty());
    assert_eq!(
        memory.aside(),
        vec![
            observation.external_id(&uuid(SESSION_OTHER)),
            "hook:prompt:not-its-book".to_string()
        ],
        "set aside, never dropped (H3)"
    );
    assert_eq!(
        outcomes(&report.flushed),
        vec![
            Outcome::NotHeld(NotHeld::Foreign),
            Outcome::NotHeld(NotHeld::Foreign)
        ]
    );
    assert_eq!(report.said().len(), 2);
}

/// A hold at its size bound keeps nothing more, and the fact is reported as not held because the
/// hold is full.
#[test]
fn a_hold_at_its_bound_drops_the_fact_and_says_so() {
    let memory = Memory::default();
    memory.refusing(Ok(Held::Full {
        bound: Bound::Session(32 << 20),
        gap: true,
    }));
    let clock = long();
    let report = Holding::new(&memory, &clock, OWN, NAME).record::<Sink>(
        (&session(), 1),
        &prompt("p1"),
        Serving::Unreached {
            why: "no daemon".to_string(),
        },
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::NotHeld(NotHeld::Full(Bound::Session(32 << 20)))]
    );
}

/// A hold that cannot be used fails open: the fact is reported not held, carrying the hold's error.
#[test]
fn a_hold_that_cannot_be_used_says_why() {
    let memory = Memory::default();
    let error = HoldError::Lock {
        path: "/h/.ctxloom/held/x.lock".to_string(),
        ext_err_txt: "held".to_string(),
    };
    memory.refusing(Err(error.clone()));
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &prompt("p1"),
        daemon(OLDER, &sink),
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::NotHeld(NotHeld::Failed(error))]
    );
}

/// An event that observes nothing leaves the hold untouched, makes no hold call and delivers
/// nothing.
#[test]
fn an_event_of_no_observation_touches_no_hold() {
    let memory = Memory::holding(vec![held_of(&prompt("p1"), OWN)]);
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &HookEvent::default(),
        daemon(OWN, &sink),
    );
    assert_eq!(report, HoldReport::default());
    assert!(memory.calls().is_empty());
    assert!(sink.delivered().is_empty());
}

// ------------------------------------------------- H3: the client's flush

/// A flush presents each held fact under the offer it was written under, not the flusher's, and a
/// fact held with none is presented with none.
#[test]
fn a_flush_presents_each_fact_under_the_offer_it_was_held_under() {
    let written = daemon_proto::Packages::of(["ctxloom.v1", "ctxloom.sessions.v1"]);
    let HeldEntry::Fact(with) = held_of(&prompt("p1"), OWN) else {
        unreachable!()
    };
    let memory = Memory::holding(vec![
        HeldEntry::Fact(with.offering(written.clone())),
        held_of(&prompt("p2"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new();
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(done.left, Left::Nothing);
    let offers = sink.offers.borrow().clone();
    let first = ids_of(&prompt("p1")).len();
    let second = ids_of(&prompt("p2")).len();
    let mut expected = vec![Some(written); first];
    expected.extend(vec![None; second]);
    assert_eq!(offers, expected);
}

/// A hold records on each fact the offer it was written under.
#[test]
fn a_fact_is_held_recording_the_offer_it_was_written_under() {
    let memory = Memory::default();
    let clock = long();
    let written = daemon_proto::Packages::of(["ctxloom.v1"]);
    Holding::new(&memory, &clock, OWN, NAME)
        .offering(written.clone())
        .record::<Sink>(
            (&session(), 1),
            &pieces(1),
            Serving::Unreached {
                why: "no daemon".to_string(),
            },
        );
    let kept = memory.entries();
    assert!(!kept.is_empty(), "the fact was held");
    for entry in kept {
        let HeldEntry::Fact(fact) = entry else {
            panic!("a fact")
        };
        assert_eq!(fact.offer.as_ref(), Some(&written));
    }
}

/// A gap record is delivered as the gap fact in its place in the order, on the run's
/// stream, naming what was dropped, why, when and by which hook.
#[test]
fn a_gap_is_delivered_as_the_gap_fact_in_its_place() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        gap_of("hook:turn-end:s:p1", OWN),
        held_of(&prompt("p2"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new();
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(done.left, Left::Nothing);
    assert_eq!(
        sink.delivered(),
        [
            ids_of(&prompt("p1")),
            vec!["hook:gap:hook:turn-end:s:p1".to_string()],
            ids_of(&prompt("p2"))
        ]
        .concat()
    );
    let book = sink.books.borrow()[1].clone();
    let cover = book.cover.clone().unwrap();
    assert_eq!(cover.aggregate, runs::RUN_DOMAIN);
    assert_eq!(cover.root, Some(run()), "the run the dropped fact was for");
    let HeldEntry::Gap(held) = gap_of("hook:turn-end:s:p1", OWN) else {
        unreachable!()
    };
    let expected = Observation::gap(&held);
    assert_eq!(book, expected.book(&session(), &run()));
    let Observation::CaptureGap(gap) = expected else {
        panic!("a gap");
    };
    assert_eq!(gap.dropped, "hook:turn-end:s:p1");
    assert_eq!(gap.why, "bound");
    assert_eq!(gap.stamp, OWN);
    assert_eq!(
        (gap.dropped_at.seconds, gap.dropped_at.nanos),
        (1_700_000_050, 7)
    );
    assert!(memory.entries().is_empty());
    assert_eq!(done.flushed.len(), 3);
}

/// A gap held by a hook newer than the daemon waits, as a fact of that hook would.
#[test]
fn a_gap_held_by_a_newer_hook_is_kept() {
    let memory = Memory::holding(vec![gap_of("x", NEWER), held_of(&prompt("p1"), OWN)]);
    let clock = long();
    let sink = Sink::new();
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(sink.delivered(), ids_of(&prompt("p1")));
    assert_eq!(ids_held(&memory), vec!["gap:x".to_string()]);
    assert_eq!(done.left, Left::Nothing);
}

/// A held command flushes only when its version is not older than the daemon's; two builds of one
/// version flush to each other.
#[test]
fn a_command_flushes_only_when_it_is_not_older_than_the_daemon() {
    assert!(command_flushes(OWN, OWN));
    assert!(command_flushes(NEWER, OWN));
    assert!(command_flushes("v0.2.0-ddddddd", OWN));
    assert!(!command_flushes(OLDER, OWN));
}

/// Holds of several sessions, each a [`Memory`], listed in root order.
struct Many(Vec<(uuid::Uuid, Memory)>);

impl Many {
    fn of(&self, session: &uuid::Uuid) -> &Memory {
        &self.0.iter().find(|(r, _)| r == session).expect("a hold").1
    }
}

impl HeldFacts for Many {
    fn hold(&self, _: &uuid::Uuid, _: HeldFact) -> Result<Held, HoldError> {
        panic!("a flush holds nothing")
    }

    fn hold_command(&self, _: &uuid::Uuid, _: run_ports::HeldCommand) -> Result<Held, HoldError> {
        panic!("a flush holds nothing")
    }

    fn count(&self, session: &uuid::Uuid) -> Result<u64, HoldError> {
        self.of(session).count(session)
    }

    fn holds_command(&self, _: &uuid::Uuid, _: &str) -> Result<bool, HoldError> {
        Ok(false)
    }

    fn is_empty(&self, session: &uuid::Uuid) -> Result<bool, HoldError> {
        self.of(session).is_empty(session)
    }

    fn sessions(&self) -> Result<Vec<uuid::Uuid>, HoldError> {
        Ok(self.0.iter().map(|(r, _)| *r).collect())
    }

    fn take(&self, session: &uuid::Uuid) -> Result<Option<Batch>, HoldError> {
        self.of(session).take(session)
    }

    fn discard(&self, _: &uuid::Uuid) -> Result<u64, HoldError> {
        Ok(0)
    }

    fn survey(&self) -> Result<Vec<HoldSummary>, HoldError> {
        Ok(Vec::new())
    }
}

fn other_root() -> uuid::Uuid {
    uuid::Uuid::parse_str(SESSION_OTHER).unwrap()
}

/// A held record of `event`'s first observation on the stream `on`.
fn held_on(on: &str, event: &HookEvent) -> HeldEntry {
    let observation = &observe(event)[0];
    HeldEntry::Fact(
        HeldFact::of_book(
            OWN,
            NAME,
            observation.external_id(&uuid(on)),
            &observation.book(&uuid(on), &run_of(on)),
            None,
        )
        .of_run(1),
    )
}

fn ids_on(on: &str, event: &HookEvent) -> Vec<String> {
    observe(event)
        .iter()
        .map(|o| o.external_id(&uuid(on)))
        .collect()
}

/// A command on its way in delivers every session's hold in each hold's own order and leaves each
/// emptied hold empty.
#[test]
fn a_command_flushes_every_sessions_hold_in_order() {
    let many = Many(vec![
        (
            root(),
            Memory::holding(vec![
                held_on(SESSION_ME, &prompt("p1")),
                held_on(SESSION_ME, &turn_end("p1")),
            ]),
        ),
        (
            other_root(),
            Memory::holding(vec![held_on(SESSION_OTHER, &prompt("q1"))]),
        ),
    ]);
    let clock = long();
    let sink = Sink::new();
    let done = Flush::new(&many, &clock).every(OWN, &sink).unwrap();
    assert_eq!(
        sink.delivered(),
        [
            ids_on(SESSION_ME, &prompt("p1")),
            ids_on(SESSION_ME, &turn_end("p1")),
            ids_on(SESSION_OTHER, &prompt("q1"))
        ]
        .concat()
    );
    assert_eq!(
        done.iter()
            .map(|d| (d.root, d.left.clone()))
            .collect::<Vec<_>>(),
        vec![(root(), Left::Nothing), (other_root(), Left::Nothing)]
    );
    assert!(many.of(&root()).entries().is_empty());
    assert!(many.of(&other_root()).entries().is_empty());
}

/// When the flush's time runs out mid-way, what was delivered is cut, the rest stays in order, and
/// a hold the time never reached is untouched and reported out of time.
#[test]
fn a_bound_spent_mid_flush_cuts_what_went_and_leaves_the_rest() {
    let many = Many(vec![
        (
            root(),
            Memory::holding(vec![
                held_on(SESSION_ME, &prompt("p1")),
                held_on(SESSION_ME, &prompt("p2")),
                held_on(SESSION_ME, &prompt("p3")),
            ]),
        ),
        (
            other_root(),
            Memory::holding(vec![held_on(SESSION_OTHER, &prompt("q1"))]),
        ),
    ]);
    let clock = Clock::with(Duration::from_secs(2));
    let sink = Sink::spending(&clock, Duration::from_secs(1));
    let done = Flush::new(&many, &clock).every(OWN, &sink).unwrap();
    assert_eq!(
        sink.delivered(),
        [
            ids_on(SESSION_ME, &prompt("p1")),
            ids_on(SESSION_ME, &prompt("p2"))
        ]
        .concat()
    );
    assert_eq!(
        ids_held(many.of(&root())),
        ids_on(SESSION_ME, &prompt("p3"))
    );
    assert_eq!(ids_held(many.of(&other_root())).len(), 1, "untouched");
    assert_eq!(
        done.iter()
            .map(|d| (d.root, d.left.clone()))
            .collect::<Vec<_>>(),
        vec![(root(), Left::OutOfTime), (other_root(), Left::OutOfTime)]
    );
    assert!(many.of(&other_root()).calls().is_empty(), "never taken");
}

/// Two commands flushing at once never wait on each other: the second skips the hold the first is
/// taking and delivers the other, so every fact is delivered once.
#[test]
fn two_commands_at_once_one_flushes_a_hold_the_other_skips_it() {
    let many = Many(vec![
        (
            root(),
            Memory::holding(vec![held_on(SESSION_ME, &prompt("p1"))]),
        ),
        (
            other_root(),
            Memory::holding(vec![held_on(SESSION_OTHER, &prompt("q1"))]),
        ),
    ]);
    let second: RefCell<Option<(Vec<SessionFlush>, Vec<String>)>> = RefCell::new(None);
    let clock = long();
    let sink = Sink::new();
    {
        let many = &many;
        let second = &second;
        *sink.during.borrow_mut() = Some(Box::new(move || {
            let clock = long();
            let other = Sink::new();
            let done = Flush::new(many, &clock).every(OWN, &other).unwrap();
            *second.borrow_mut() = Some((done, other.delivered()));
        }));
    }
    let first = Flush::new(&many, &clock).every(OWN, &sink).unwrap();
    let (second, second_delivered) = second.borrow_mut().take().expect("the second ran");
    assert_eq!(
        second
            .iter()
            .map(|d| (d.root, d.left.clone()))
            .collect::<Vec<_>>(),
        vec![(root(), Left::Taken), (other_root(), Left::Nothing)]
    );
    assert_eq!(second_delivered, ids_on(SESSION_OTHER, &prompt("q1")));
    assert_eq!(sink.delivered(), ids_on(SESSION_ME, &prompt("p1")));
    assert_eq!(
        first
            .iter()
            .map(|d| (d.root, d.left.clone()))
            .collect::<Vec<_>>(),
        vec![(root(), Left::Nothing), (other_root(), Left::Nothing)]
    );
    assert!(many.of(&root()).entries().is_empty());
    assert!(many.of(&other_root()).entries().is_empty());
}

/// A hold that cannot be read is reported failed for itself while the other sessions' holds still
/// flush.
#[test]
fn a_hold_that_cannot_be_read_leaves_the_others_flushing() {
    struct Broken(Many);
    impl HeldFacts for Broken {
        fn hold(&self, s: &uuid::Uuid, f: HeldFact) -> Result<Held, HoldError> {
            self.0.hold(s, f)
        }
        fn hold_command(
            &self,
            s: &uuid::Uuid,
            c: run_ports::HeldCommand,
        ) -> Result<Held, HoldError> {
            self.0.hold_command(s, c)
        }
        fn count(&self, s: &uuid::Uuid) -> Result<u64, HoldError> {
            self.0.count(s)
        }
        fn holds_command(&self, _: &uuid::Uuid, _: &str) -> Result<bool, HoldError> {
            Ok(false)
        }

        fn is_empty(&self, s: &uuid::Uuid) -> Result<bool, HoldError> {
            if *s == root() {
                return Err(HoldError::Format {
                    path: "x".to_string(),
                });
            }
            self.0.is_empty(s)
        }
        fn sessions(&self) -> Result<Vec<uuid::Uuid>, HoldError> {
            self.0.sessions()
        }
        fn take(&self, s: &uuid::Uuid) -> Result<Option<Batch>, HoldError> {
            self.0.take(s)
        }
        fn discard(&self, s: &uuid::Uuid) -> Result<u64, HoldError> {
            self.0.discard(s)
        }
        fn survey(&self) -> Result<Vec<HoldSummary>, HoldError> {
            self.0.survey()
        }
    }
    let broken = Broken(Many(vec![
        (root(), Memory::default()),
        (
            other_root(),
            Memory::holding(vec![held_on(SESSION_OTHER, &prompt("q1"))]),
        ),
    ]));
    let clock = long();
    let sink = Sink::new();
    let done = Flush::new(&broken, &clock).every(OWN, &sink).unwrap();
    assert_eq!(
        done[0].left,
        Left::Failed(HoldError::Format {
            path: "x".to_string()
        })
    );
    assert_eq!(done[1].left, Left::Nothing);
    assert_eq!(sink.delivered(), ids_on(SESSION_OTHER, &prompt("q1")));
}

/// A session's flush names the session by its first fact's name and lists what it set aside, so a
/// refusal is said once per session with no silent drop.
#[test]
fn a_session_flush_names_its_session_and_what_it_set_aside() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        held_of(&prompt("p2"), OWN),
        held_of(&prompt("p3"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new().answering([
        Delivery::NoSuchSession,
        Delivery::Applied,
        Delivery::Refused {
            detail: "no".to_string(),
        },
    ]);
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(done.session.as_deref(), Some(NAME));
    assert_eq!(
        done.set_aside()
            .iter()
            .map(|k| k.external_id.clone())
            .collect::<Vec<_>>(),
        [ids_of(&prompt("p1")), ids_of(&prompt("p3"))].concat()
    );
    assert_eq!(
        memory.aside(),
        [ids_of(&prompt("p1")), ids_of(&prompt("p3"))].concat()
    );
    assert_eq!(done.left, Left::Nothing);
}

// ------------------------------------------- a frontend's reports (slice 4)

/// A frontend's report of the session's run of `incarnation`: a
/// `RecordRunnerStarted` (`started`) or a `RecordRunExited`, keyed as the frontend
/// keys it.
fn run_report(incarnation: u32, started: bool) -> RunReport {
    let who = crate::Identity {
        run: runs::run_root(SESSION_ME, incarnation),
        session: session(),
        incarnation,
        harp: "brisk-copper-moth".to_string(),
        depth: 0,
    };
    let fact = match started {
        true => crate::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
            runtime: "claude-code".to_string(),
            workspace: "/work".to_string(),
            pid: 4242,
        }),
        false => crate::RunnerFact::RunExited(runs::RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        }),
    };
    RunReport {
        external_id: fact.external_id(&who),
        book: fact.book(&who),
        incarnation,
    }
}

/// A frontend's run report that no daemon takes is held in its session's hold, as a hook's facts
/// are, tagged with the incarnation of its run.
#[test]
fn a_frontends_report_no_daemon_takes_is_held_with_its_incarnation() {
    let memory = Memory::default();
    let clock = long();
    let started = run_report(2, true);
    let report = Holding::new(&memory, &clock, OWN, NAME).report::<Sink>(
        &session(),
        std::slice::from_ref(&started),
        Serving::Unreached {
            why: "no daemon".to_string(),
        },
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Held(Why::Unreached {
            why: "no daemon".to_string()
        })]
    );
    let HeldEntry::Fact(fact) = &memory.entries()[0] else {
        panic!("a fact")
    };
    assert_eq!(fact.incarnation, 2);
    assert_eq!(fact.external_id, started.external_id);
    assert_eq!(fact.decode_book().unwrap(), started.book);
}

/// A frontend's next report to an up-to-date daemon delivers what the session's hold holds first,
/// in order, and then the report itself.
#[test]
fn a_frontends_next_report_delivers_what_is_held_first_in_order() {
    let started = run_report(1, true);
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        HeldEntry::Fact(
            HeldFact::of_book(OWN, NAME, started.external_id.clone(), &started.book, None)
                .of_run(1)
                .of_run(1),
        ),
    ]);
    let clock = long();
    let sink = Sink::new();
    let exited = run_report(1, false);
    let report = Holding::new(&memory, &clock, OWN, NAME).report(
        &session(),
        std::slice::from_ref(&exited),
        daemon(OWN, &sink),
    );
    assert_eq!(
        sink.delivered(),
        [
            ids_of(&prompt("p1")),
            vec![started.external_id.clone(), exited.external_id.clone()]
        ]
        .concat()
    );
    assert!(memory.entries().is_empty(), "the hold is cut");
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Delivered(Delivery::Applied)]
    );
}

/// A held run fact belongs to this session only on the run of the incarnation it was held with;
/// another incarnation's, or one held unmarked, is set aside.
#[test]
fn a_held_run_fact_of_another_run_is_set_aside() {
    let started = run_report(1, true);
    let other_run = HeldEntry::Fact(
        HeldFact::of_book(OWN, NAME, started.external_id.clone(), &started.book, None).of_run(2),
    );
    let not_marked = HeldEntry::Fact(HeldFact::of_book(
        OWN,
        NAME,
        started.external_id.clone(),
        &started.book,
        None,
    ));
    let memory = Memory::holding(vec![other_run, not_marked]);
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).report(
        &session(),
        &[run_report(1, false)],
        daemon(OWN, &sink),
    );
    assert_eq!(sink.delivered(), [run_report(1, false).external_id]);
    assert_eq!(
        outcomes(&report.flushed),
        vec![
            Outcome::NotHeld(NotHeld::Foreign),
            Outcome::NotHeld(NotHeld::Foreign)
        ]
    );
}

/// A frontend's report that an up-to-date daemon leaves unsettled is held for the next attempt.
#[test]
fn a_frontends_report_left_unsettled_is_held() {
    let memory = Memory::default();
    let clock = long();
    let sink = Sink::new().answering([Delivery::TimedOut]);
    let report = Holding::new(&memory, &clock, OWN, NAME).report(
        &session(),
        &[run_report(1, false)],
        daemon(OWN, &sink),
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Held(Why::Unsettled(Delivery::TimedOut))]
    );
    assert_eq!(ids_held(&memory), [run_report(1, false).external_id]);
}

// ------------------------------------------------------- the outbox signal

fn held_at_of(event: &HookEvent, stamp: &str, seconds: i64) -> HeldEntry {
    let HeldEntry::Fact(mut fact) = held_of(event, stamp) else {
        unreachable!("held_of holds a fact")
    };
    fact.held_at = Some(Timestamp { seconds, nanos: 0 });
    HeldEntry::Fact(fact)
}

fn moment(seconds: i64) -> angzarr_embedded::Timestamp {
    angzarr_embedded::Timestamp { seconds, nanos: 0 }
}

fn draining_book(entries: u32, oldest: Option<i64>, first: &HookEvent) -> ReferenceBook {
    Observation::OutboxMoved(sessions::RecordOutboxMoved {
        phase: sessions::OutboxPhase::Draining,
        entries,
        oldest: oldest.map(moment),
        delivered: 0,
        duplicate: 0,
        set_aside: 0,
        key: ids_of(first).remove(0),
    })
    .book(&session(), &run())
}

struct Flushed {
    delivered: u32,
    duplicate: u32,
    set_aside: u32,
    remaining: u32,
    oldest_remaining: Option<i64>,
}

fn flushed_book(counts: Flushed, last: &HookEvent) -> ReferenceBook {
    Observation::OutboxMoved(sessions::RecordOutboxMoved {
        phase: if counts.remaining == 0 {
            sessions::OutboxPhase::Clear
        } else {
            sessions::OutboxPhase::Queued
        },
        entries: counts.remaining,
        oldest: counts.oldest_remaining.map(moment),
        delivered: counts.delivered,
        duplicate: counts.duplicate,
        set_aside: counts.set_aside,
        key: ids_of(last).remove(0),
    })
    .book(&session(), &run())
}

fn key_of(book: &ReferenceBook) -> String {
    external_id(book)
}

/// Q-N4: a flush of a non-empty hold says "draining" LIVE once the first held
/// record of the batch has settled, then "flushed" after it settled: draining carries how many
/// records it takes, the oldest's age and the first key; flushed carries what
/// became of them and what is still held, keyed by the last key delivered.
#[test]
fn a_flush_of_a_nonempty_hold_records_draining_then_flushed_with_the_counts() {
    let memory = Memory::holding(vec![
        held_at_of(&prompt("p1"), OWN, 1_700_000_300),
        held_at_of(&prompt("p2"), OWN, 1_700_000_100),
    ]);
    let clock = long();
    let sink = Sink::new();
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(done.left, Left::Nothing);
    let draining = draining_book(2, Some(1_700_000_100), &prompt("p1"));
    let flushed = flushed_book(
        Flushed {
            delivered: 2,
            duplicate: 0,
            set_aside: 0,
            remaining: 0,
            oldest_remaining: None,
        },
        &prompt("p2"),
    );
    assert_eq!(
        *sink.order.borrow(),
        [
            ids_of(&prompt("p1")),
            vec![key_of(&draining)],
            ids_of(&prompt("p2")),
            vec![key_of(&flushed)],
        ]
        .concat(),
        "draining after the first record, flushed last"
    );
    assert_eq!(*sink.signals.borrow(), [draining, flushed]);
}

/// The flushed signal counts each answer as applied, duplicate or set aside, and is keyed by the
/// last key the flush went through.
#[test]
fn a_flushed_fact_counts_applied_duplicate_and_set_aside() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        held_of(&prompt("p2"), OWN),
        held_of(&prompt("p3"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new().answering([
        Delivery::Applied,
        Delivery::Duplicate,
        Delivery::Refused {
            detail: "no".to_string(),
        },
    ]);
    Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    let signals = sink.signals.borrow();
    assert_eq!(
        signals[1],
        flushed_book(
            Flushed {
                delivered: 1,
                duplicate: 1,
                set_aside: 1,
                remaining: 0,
                oldest_remaining: None,
            },
            &prompt("p3"),
        )
    );
}

/// A record the daemon is not up to date for stays held and the flush says how many remain and how
/// old the oldest is, while draining counts only what it will deliver.
#[test]
fn a_flush_that_passes_a_record_over_says_how_many_remain() {
    let memory = Memory::holding(vec![
        held_at_of(&prompt("p1"), OWN, 1_700_000_100),
        held_at_of(&prompt("p2"), NEWER, 1_700_000_200),
    ]);
    let clock = long();
    let sink = Sink::new();
    Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(
        *sink.signals.borrow(),
        [
            draining_book(1, Some(1_700_000_100), &prompt("p1")),
            flushed_book(
                Flushed {
                    delivered: 1,
                    duplicate: 0,
                    set_aside: 0,
                    remaining: 1,
                    oldest_remaining: Some(1_700_000_200),
                },
                &prompt("p1"),
            ),
        ]
    );
}

/// A flush with nothing to deliver, an empty hold or one holding only records the daemon is not up
/// to date for, says nothing, so the outbox is never left draining.
#[test]
fn a_flush_with_nothing_to_deliver_records_no_signal() {
    for entries in [vec![], vec![held_of(&prompt("p1"), NEWER)]] {
        let memory = Memory::holding(entries);
        let clock = long();
        let sink = Sink::new();
        Flush::new(&memory, &clock).session(&root(), OWN, &sink);
        assert!(sink.order.borrow().is_empty());
    }
}

/// "Draining" is never itself held, and a failed send of it stops the drain:
/// the record that settled before it is cut, the rest stays (the queue stays
/// queued), and no "flushed" follows.
#[test]
fn a_draining_that_is_not_settled_stops_the_flush_and_leaves_the_hold() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        held_of(&prompt("p2"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new().signal_answering([Delivery::TimedOut]);
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(done.left, Left::Unsettled(Delivery::TimedOut));
    assert_eq!(
        *sink.order.borrow(),
        [
            ids_of(&prompt("p1")),
            vec![key_of(&draining_book(2, None, &prompt("p1")))],
        ]
        .concat()
    );
    assert_eq!(ids_held(&memory), ids_of(&prompt("p2")));
    assert!(!memory.calls().contains(&"hold"), "never itself held");
}

/// A delivery left unsettled mid-batch means the daemon is not answering: no
/// "flushed" is sent into it. The next flush sends the same "draining" key
/// (a DUPLICATE) and its own "flushed".
#[test]
fn an_unsettled_delivery_mid_batch_sends_no_flushed() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        held_of(&prompt("p2"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new().answering([Delivery::Applied, Delivery::TimedOut]);
    Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(
        *sink.order.borrow(),
        [
            ids_of(&prompt("p1")),
            vec![key_of(&draining_book(2, None, &prompt("p1")))],
            ids_of(&prompt("p2")),
        ]
        .concat()
    );
}

/// A flush reports clear when it settled with nothing held, queued when records were passed over,
/// draining when the daemon stopped answering, and nothing when it had nothing to deliver.
#[test]
fn a_flush_reports_where_it_left_the_outbox() {
    use sessions::OutboxPhase;
    let signal = |phase, delivered, remaining| {
        Some(FlushSignal {
            phase,
            delivered,
            duplicate: 0,
            set_aside: 0,
            remaining,
        })
    };
    let flush = |entries: Vec<HeldEntry>, answers: Vec<Delivery>| {
        let memory = Memory::holding(entries);
        let clock = long();
        let sink = Sink::new().answering(answers);
        Flush::new(&memory, &clock)
            .session(&root(), OWN, &sink)
            .outbox
    };
    let both = || vec![held_of(&prompt("p1"), OWN), held_of(&prompt("p2"), OWN)];
    assert_eq!(
        flush(both(), vec![]),
        signal(OutboxPhase::Clear, 2, 0),
        "settled, nothing held"
    );
    assert_eq!(
        flush(
            vec![held_of(&prompt("p1"), OWN), held_of(&prompt("p2"), NEWER)],
            vec![]
        ),
        signal(OutboxPhase::Queued, 1, 1),
        "settled, a record passed over"
    );
    assert_eq!(
        flush(both(), vec![Delivery::Applied, Delivery::TimedOut]),
        signal(OutboxPhase::Draining, 1, 1),
        "began, and the daemon stopped answering"
    );
    assert_eq!(flush(vec![], vec![]), None, "nothing to deliver");
    assert_eq!(
        flush(vec![held_of(&prompt("p1"), NEWER)], vec![]),
        None,
        "nothing the daemon is up to date for"
    );
}

/// A hook's own hold report carries the outbox state its flush left, the same as a command's flush
/// does.
#[test]
fn a_hooks_hold_report_carries_where_its_flush_left_the_outbox() {
    let memory = Memory::holding(vec![held_of(&prompt("p1"), OLDER)]);
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p1"),
        daemon(OWN, &sink),
    );
    assert_eq!(
        report.outbox.map(|o| (o.phase, o.delivered, o.remaining)),
        Some((sessions::OutboxPhase::Clear, 1, 0))
    );
}

fn command_of(key: &str, stamp: &str) -> HeldEntry {
    HeldEntry::Command(run_ports::HeldCommand::of_request(
        stamp,
        SESSION_ME,
        key,
        "type.googleapis.com/ctxloom.v1.SendMessageRequest",
        key.as_bytes().to_vec(),
        None,
    ))
}

/// The `order` entry of a fact's external id or a command's key.
fn cmd(key: &str) -> String {
    format!("cmd:{key}")
}

/// Held facts and commands are delivered in one first-in first-out order, so a command never
/// overtakes an earlier fact and a fact never overtakes an earlier command.
#[test]
fn a_flush_delivers_facts_and_commands_in_the_order_they_were_held() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        command_of("msg:one", OWN),
        held_of(&pieces(1), OWN),
    ]);
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p1"),
        daemon(OWN, &sink),
    );
    let order: Vec<String> = sink
        .order
        .borrow()
        .iter()
        .filter(|id| !id.contains("outbox"))
        .cloned()
        .collect();
    assert_eq!(
        order[..ids_of(&prompt("p1")).len() + 1 + ids_of(&pieces(1)).len()],
        [
            ids_of(&prompt("p1")),
            vec![cmd("msg:one")],
            ids_of(&pieces(1))
        ]
        .concat(),
        "one FIFO order across the two kinds of record"
    );
    assert_eq!(memory.entries(), vec![], "all three are cut");
    assert_eq!(report.flushed.len(), 3, "each is reported, the command too");
    assert_eq!(
        report.flushed[1],
        Kept {
            external_id: "msg:one".to_string(),
            outcome: Outcome::Delivered(Delivery::Applied)
        }
    );
}

/// A held command the daemon answers DUPLICATE is cut, counted as a duplicate and not retried.
#[test]
fn a_command_the_daemon_has_is_settled() {
    let memory = Memory::holding(vec![command_of("msg:one", OWN)]);
    let clock = long();
    let sink = Sink::new().command_answering([Delivery::Duplicate]);
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(done.left, Left::Nothing);
    assert_eq!(memory.entries(), vec![], "settled: cut");
    assert!(memory.aside().is_empty(), "a duplicate is not a refusal");
    assert_eq!(
        done.outbox
            .map(|o| (o.phase, o.delivered, o.duplicate, o.remaining)),
        Some((sessions::OutboxPhase::Clear, 0, 1, 0))
    );
}

/// A held command the domain refused is moved to the set-aside part and reported with its refusal,
/// once, while the facts behind it still go on.
#[test]
fn a_command_the_domain_refused_is_set_aside_with_its_refusal_said() {
    let memory = Memory::holding(vec![
        command_of("msg:one", OWN),
        held_of(&prompt("p1"), OWN),
    ]);
    let clock = long();
    let refusal = Delivery::Refused {
        detail: "the target is closed".to_string(),
    };
    let sink = Sink::new().command_answering([refusal.clone()]);
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(done.left, Left::Nothing);
    assert_eq!(memory.aside(), vec![cmd("msg:one")], "kept, set aside");
    assert_eq!(memory.entries(), vec![], "not held again");
    let aside = done.set_aside();
    assert_eq!(aside.len(), 1);
    assert_eq!(aside[0].external_id, "msg:one");
    assert_eq!(aside[0].outcome, Outcome::Delivered(refusal));
    assert_eq!(
        sink.delivered(),
        ids_of(&prompt("p1")),
        "the fact behind it was delivered"
    );
    assert_eq!(*sink.commands.borrow(), vec!["msg:one".to_string()], "once");
}

/// An unreachable daemon leaves a held command and everything behind it held in order, so no fact
/// overtakes it.
#[test]
fn an_unreachable_daemon_leaves_the_command_and_what_follows_held() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        command_of("msg:one", OWN),
        held_of(&pieces(1), OWN),
    ]);
    let clock = long();
    let down = Delivery::Unavailable {
        detail: "no daemon".to_string(),
    };
    let sink = Sink::new().command_answering([down.clone()]);
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(done.left, Left::Unsettled(down));
    assert_eq!(
        sink.delivered(),
        ids_of(&prompt("p1")),
        "only the fact before it went"
    );
    assert_eq!(
        memory.entries(),
        vec![command_of("msg:one", OWN), held_of(&pieces(1), OWN)],
        "the command and the fact behind it stay held, in order"
    );
}

/// A held command from a ctxloom newer than the daemon is passed over and waits for a daemon it is
/// up to date for.
#[test]
fn a_command_of_a_newer_ctxloom_than_the_daemon_is_passed_over() {
    let memory = Memory::holding(vec![command_of("msg:one", NEWER)]);
    let clock = long();
    let sink = Sink::new();
    Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert!(sink.commands.borrow().is_empty());
    assert_eq!(memory.entries(), vec![command_of("msg:one", NEWER)]);
}

/// H1: a hook spends at most one slice of its clock on its session's
/// backlog, however large the hold: it delivers `HOOK_SLICE` held records,
/// holds its own facts behind the rest and returns. The hold keeps its order.
#[test]
fn a_hook_of_a_session_with_a_large_hold_delivers_at_most_one_slice_of_it() {
    let events: Vec<HookEvent> = (0..200).map(|i| prompt(&format!("h{i}"))).collect();
    let mut delivered_by_size = Vec::new();
    for n in [20, 200] {
        let memory = Memory::holding(events[..n].iter().map(|e| held_of(e, OWN)).collect());
        let clock = long();
        let sink = Sink::new();
        let report = Holding::new(&memory, &clock, OWN, NAME).record(
            (&session(), 1),
            &turn_end("p1"),
            daemon(OWN, &sink),
        );
        delivered_by_size.push(sink.delivered().len());
        assert_eq!(
            outcomes(&report.own),
            vec![Outcome::HeldBehind],
            "the hook's own fact waits behind the rest of the hold"
        );
        let held = ids_held(&memory);
        assert_eq!(
            held.len(),
            n - HOOK_SLICE + 1,
            "the slice is cut, the rest stays, the own fact is last"
        );
        assert_eq!(held[0], ids_of(&events[HOOK_SLICE])[0], "held order kept");
        assert_eq!(held.last(), ids_of(&turn_end("p1")).last());
    }
    assert_eq!(
        delivered_by_size,
        vec![HOOK_SLICE; 2],
        "the slice does not grow with the hold"
    );
}

/// A frontend's report is no hook: it delivers the whole of its session's hold within its clock,
/// so a run's start and exit are recorded when they are reported, however much is held.
#[test]
fn a_frontends_report_delivers_a_hold_larger_than_a_hooks_slice() {
    let events: Vec<HookEvent> = (0..HOOK_SLICE * 3)
        .map(|i| prompt(&format!("h{i}")))
        .collect();
    let memory = Memory::holding(events.iter().map(|e| held_of(e, OWN)).collect());
    let clock = long();
    let sink = Sink::new();
    let exited = run_report(1, false);
    let report = Holding::new(&memory, &clock, OWN, NAME).report(
        &session(),
        std::slice::from_ref(&exited),
        daemon(OWN, &sink),
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Delivered(Delivery::Applied)]
    );
    assert_eq!(sink.delivered().last(), Some(&exited.external_id));
    assert!(memory.entries().is_empty(), "the hold is cut");
}

/// H1: a hold of exactly one slice is cleared by the hook, so its own facts
/// are delivered, not held.
#[test]
fn a_hold_no_larger_than_a_slice_is_cleared_and_the_hooks_own_facts_delivered() {
    let events: Vec<HookEvent> = (0..HOOK_SLICE).map(|i| prompt(&format!("h{i}"))).collect();
    let memory = Memory::holding(events.iter().map(|e| held_of(e, OWN)).collect());
    let clock = long();
    let sink = Sink::new();
    let report = Holding::new(&memory, &clock, OWN, NAME).record(
        (&session(), 1),
        &turn_end("p1"),
        daemon(OWN, &sink),
    );
    assert_eq!(
        outcomes(&report.own),
        vec![Outcome::Delivered(Delivery::Applied)]
    );
    assert!(memory.entries().is_empty());
}

/// H4: a flush whose first held delivery is not settled says no "draining":
/// it adds no event to the session stream.
#[test]
fn a_flush_that_settles_no_record_says_no_draining() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        held_of(&prompt("p2"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new().answering([Delivery::TimedOut]);
    let done = Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    assert_eq!(done.left, Left::Unsettled(Delivery::TimedOut));
    assert!(
        sink.signals.borrow().is_empty(),
        "no draining and no flushed for a flush that settled nothing"
    );
    assert_eq!(done.outbox, None);
}

/// H4: "draining" is said once per batch that settles at least one record,
/// after the first record settled and before the next is delivered.
#[test]
fn draining_is_said_once_after_the_first_record_settles() {
    let memory = Memory::holding(vec![
        held_of(&prompt("p1"), OWN),
        held_of(&prompt("p2"), OWN),
    ]);
    let clock = long();
    let sink = Sink::new();
    Flush::new(&memory, &clock).session(&root(), OWN, &sink);
    let signals = sink.signals.borrow();
    assert_eq!(signals.len(), 2, "one draining and one flushed");
    assert_eq!(signals[0], draining_book(2, None, &prompt("p1")));
    let order = sink.order.borrow();
    assert_eq!(order[0], ids_of(&prompt("p1"))[0], "first record first");
    assert_eq!(order[1], key_of(&signals[0]), "draining right behind it");
}
