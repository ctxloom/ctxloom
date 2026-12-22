//! The hook's HOLD policy (s4-Q14, unit H2): whether a hook delivers what
//! it observed to the user's daemon or keeps it in its session's hold, and,
//! when the daemon is up to date for it, delivering what the session
//! already holds FIRST (owner, H-Q5 revised: the client side flushes, never
//! the daemon).
//!
//! [`Holding::record`] judges one hook invocation's observations together,
//! in [`observe`] order:
//!
//! - no daemon reached or started ([`Serving::Unreached`], H-Q2): every
//!   observation is HELD;
//! - a daemon of an older version than the hook's ([`up_to_date`] false,
//!   H-Q1): every observation is HELD;
//! - a daemon up to date for the hook: the session's hold, if it holds
//!   anything, is taken ([`HeldFacts::take`]) and delivered in held order,
//!   each record the daemon is up to date for, then its delivered records
//!   cut, again until nothing it can deliver is left; then the hook's own
//!   observations are delivered. A hold another process is taking, a
//!   delivery left unsettled or the hook's time spent leaves the rest of the
//!   hold where it is and holds the hook's own facts BEHIND it, so a
//!   session's facts reach its stream first-in, first-out. An own delivery
//!   left unsettled (the daemon died under it) is held, and every later one
//!   behind it.
//!
//! A hold's KEYED COMMANDS (`HeldCommand`, the outbox's second kind of record)
//! are delivered by the same flush through a [`CommandSink`], each in the
//! place it was held: a command never overtakes a fact held before it, and
//! one left unsettled keeps itself and everything behind it. A command the
//! daemon has (DUPLICATE) is settled; one it refused is set aside with its
//! refusal said, as a refused fact is.
//!
//! A final answer (`Refused`) is never held: a retry would be
//! answered the same. A held record the daemon is not up to date for (a
//! downgrade) is kept and passed over, so it blocks nothing after it; a gap
//! record is delivered as the gap fact in its place (`RecordCaptureGap`,
//! H3), so the session's record says what is missing; a record that is not
//! a fact of this session (its external id is not its book's, or its book is
//! another stream's), and one the daemon finally refused, goes to
//! the hold's set-aside part (never a silent drop, H3) and is said. The hook's time is the
//! [`HookClock`]'s: the core reads no clock. Nothing here fails: whatever
//! went wrong is a [`Kept`] in the [`HoldReport`], for the hook to say.
//!
//! [`Flush`] is the delivery itself, the hook's of its own session and a
//! ctxloom command's of every session of its home on its way in (H3,
//! [`Flush::every`], when [`command_flushes`]).

use std::time::Duration;

use angzarr_embedded::v1::{ReferenceBook, Uuid};
use daemon_proto::google::protobuf::Timestamp;
use daemon_proto::Packages;
use run_ports::{
    up_to_date, Batch, Bound, CommandSink, Delivery, FactSink, Fate, Held, HeldCommand, HeldEntry,
    HeldFact, HeldFacts, HoldError, Settled,
};
use surface_ports::HookEvent;

use crate::capture::{embedded_instant, observe, Observation};

/// How many times one hook takes its session's hold before it gives up and
/// holds its own facts behind what is left: facts held by other hooks while
/// it delivers are taken again, a bounded number of times.
pub const TAKE_ROUNDS: usize = 8;

/// How many held records one hook delivers before it appends its own facts
/// behind what is left. A delivery is one RPC (about 25 ms on an idle
/// machine, seconds under load), so a fixed count bounds what a hook spends
/// on its session's backlog independently of the hold's size and of the
/// clock; at 8 an idle hook spends about 200 ms. A count, not a time, so the
/// bound holds under a clock that does not move.
pub const HOOK_SLICE: usize = 8;

/// The hook's time, as its driving adapter reads the clock.
pub trait HookClock {
    /// What is left of the hook's bound for delivering.
    fn remaining(&self) -> Duration;
    /// The time now, a held fact's `held_at` (an age; it orders nothing).
    fn now(&self) -> Option<Timestamp>;
}

/// Whom the hook would deliver to.
pub enum Serving<'a, S: FactSink + CommandSink + ?Sized> {
    /// The user's daemon, of the versionator stamp `stamp`, through `sink`.
    Daemon { stamp: &'a str, sink: &'a S },
    /// No daemon could be reached or started within the hook's bound:
    /// `why`, as the hook says it.
    Unreached { why: String },
}

/// Why a fact was held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The serving daemon, of `daemon`, is older than the hook's `own`.
    Older { daemon: String, own: String },
    /// No daemon could be reached or started.
    Unreached { why: String },
    /// Its delivery was not settled (the daemon died under it, or did not
    /// answer in time).
    Unsettled(Delivery),
    /// The hook's time was spent before it could be delivered.
    OutOfTime,
}

/// Why a fact was neither recorded nor held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotHeld {
    /// The hold is at its bound: this fact was dropped (a gap marks it).
    Full(Bound),
    /// The hold could not be used.
    Failed(HoldError),
    /// A held record that is not a fact of this session: set aside (H3).
    Foreign,
}

/// What became of one fact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Delivered, and finally answered.
    Delivered(Delivery),
    /// Held, for `Why`.
    Held(Why),
    /// Held behind what the session's hold still holds.
    HeldBehind,
    /// Neither recorded nor held.
    NotHeld(NotHeld),
}

/// One fact, and what became of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub external_id: String,
    pub outcome: Outcome,
}

impl Kept {
    /// Whether a flush set it aside (H3: no silent drop): the daemon
    /// finally refused it, or it is no fact of its hold's session.
    pub fn set_aside(&self) -> bool {
        matches!(
            self.outcome,
            Outcome::Delivered(
                Delivery::Refused { .. } | Delivery::Unaccepted { .. } | Delivery::NoSuchSession
            ) | Outcome::NotHeld(NotHeld::Foreign)
        )
    }

    /// Whether the hook has something to say of it: anything but a fact
    /// the daemon has (applied, or a duplicate).
    pub fn said(&self) -> bool {
        !matches!(
            self.outcome,
            Outcome::Delivered(Delivery::Applied | Delivery::Duplicate)
        )
    }
}

/// What a hook's holding did: the session's held facts it delivered (or
/// dropped), then its own facts.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct HoldReport {
    pub flushed: Vec<Kept>,
    pub own: Vec<Kept>,
    /// Where the flush of the session's hold left its outbox.
    pub outbox: Option<FlushSignal>,
}

impl HoldReport {
    /// Every fact the hook has something to say of, the held ones first.
    pub fn said(&self) -> Vec<&Kept> {
        self.flushed
            .iter()
            .chain(&self.own)
            .filter(|kept| kept.said())
            .collect()
    }
}

/// A frontend's report of its session's run, as [`Holding::report`] takes
/// it: the fact's external id, its book (on the run stream of
/// `incarnation`), and that incarnation.
#[derive(Clone, Debug, PartialEq)]
pub struct RunReport {
    pub external_id: String,
    pub book: ReferenceBook,
    pub incarnation: u32,
}

/// One fact to deliver or hold: a hook's observation (incarnation 0, the
/// session's own stream) or a frontend's report (its run's).
struct Item {
    external_id: String,
    book: ReferenceBook,
    incarnation: u32,
}

/// The hook-side hold policy over a session's hold.
pub struct Holding<'a, H: HeldFacts + ?Sized, C: HookClock + ?Sized> {
    held: &'a H,
    clock: &'a C,
    own: &'a str,
    session: &'a str,
    /// The `ctxloom-api` offer each fact it holds is written under.
    offer: Option<Packages>,
}

impl<'a, H: HeldFacts + ?Sized, C: HookClock + ?Sized> Holding<'a, H, C> {
    /// The policy of a hook of stamp `own` for the session named `session`
    /// (`CTXLOOM_SESSION`'s resource name), over `held` and `clock`.
    pub fn new(held: &'a H, clock: &'a C, own: &'a str, session: &'a str) -> Holding<'a, H, C> {
        Holding {
            held,
            clock,
            own,
            session,
            offer: None,
        }
    }

    /// This policy, each fact it holds recording that it was written under
    /// `offer`: a later flush, by any process, presents it.
    #[must_use]
    pub fn offering(self, offer: Packages) -> Holding<'a, H, C> {
        Holding {
            offer: Some(offer),
            ..self
        }
    }

    /// Deliver or hold `event`'s observations for `session` (the stream
    /// root) and its run of `incarnation`, as `serving` allows: what the
    /// engine did is the run's stream's, the bind and the outbox signals the
    /// session's. Infallible by type.
    pub fn record<S: FactSink + CommandSink + ?Sized>(
        &self,
        (session, incarnation): (&Uuid, u32),
        event: &HookEvent,
        serving: Serving<'_, S>,
    ) -> HoldReport {
        let text = uuid::Uuid::from_slice(&session.value)
            .map(|id| id.to_string())
            .unwrap_or_default();
        // No incarnation told (0): the fact is addressed to the session, which
        // the daemon places on the session's run.
        let run = match incarnation {
            0 => session.clone(),
            incarnation => runs::run_root(&text, incarnation),
        };
        let observed: Vec<Item> = observe(event)
            .iter()
            .map(|observation| Item {
                external_id: observation.external_id(session),
                book: observation.book(session, &run),
                incarnation: if observation.is_the_sessions() {
                    0
                } else {
                    incarnation
                },
            })
            .collect();
        self.items(session, &observed, serving, Some(HOOK_SLICE))
    }

    /// Deliver or hold a FRONTEND's reports of the session's run (slice 4,
    /// a daemon dying under a live TUI: `RecordRunnerStarted`, `RecordRunExited`,
    /// `RecordLaunchFailed`, each on the run stream of its incarnation), as a
    /// hook's observations are: behind what the session's hold holds, held
    /// when no up-to-date daemon takes them, so the next attempt (the
    /// frontend's next report, or any command's flush) delivers them in
    /// order. No hook, so the backlog it delivers is bounded by its clock
    /// alone, not by [`HOOK_SLICE`]. Infallible by type.
    pub fn report<S: FactSink + CommandSink + ?Sized>(
        &self,
        session: &Uuid,
        reports: &[RunReport],
        serving: Serving<'_, S>,
    ) -> HoldReport {
        let items: Vec<Item> = reports
            .iter()
            .map(|report| Item {
                external_id: report.external_id.clone(),
                book: report.book.clone(),
                incarnation: report.incarnation,
            })
            .collect();
        self.items(session, &items, serving, None)
    }

    /// Deliver or hold `observed`, in order, as `serving` allows, behind at
    /// most `slice` held records (none: all the clock allows).
    fn items<S: FactSink + CommandSink + ?Sized>(
        &self,
        session: &Uuid,
        observed: &[Item],
        serving: Serving<'_, S>,
        slice: Option<usize>,
    ) -> HoldReport {
        let mut report = HoldReport::default();
        if observed.is_empty() {
            return report;
        }
        let Some(root) = root_of(session) else {
            return report;
        };
        let (stamp, sink) = match serving {
            Serving::Unreached { why } => {
                report.own = self.hold_all(&root, observed, &Why::Unreached { why });
                return report;
            }
            Serving::Daemon { stamp, sink } => (stamp, sink),
        };
        if !up_to_date(stamp, self.own) {
            let why = Why::Older {
                daemon: stamp.to_string(),
                own: self.own.to_string(),
            };
            report.own = self.hold_all(&root, observed, &why);
            return report;
        }
        let clear = self.flush(&root, (stamp, sink), slice, &mut report);
        report.own = if clear {
            self.deliver_own(&root, observed, sink)
        } else {
            self.hold_behind(&root, observed)
        };
        report
    }

    /// Deliver what `root`'s hold holds that `daemon` is up to date for, in
    /// order: whether nothing it can deliver is left.
    fn flush<S: FactSink + CommandSink + ?Sized>(
        &self,
        root: &uuid::Uuid,
        (daemon, sink): (&str, &S),
        slice: Option<usize>,
        report: &mut HoldReport,
    ) -> bool {
        let flush = Flush::new(self.held, self.clock);
        let flush = match slice {
            Some(records) => flush.sliced(records),
            None => flush,
        };
        let done = flush.session(root, daemon, sink);
        report.flushed.extend(done.flushed);
        report.outbox = done.outbox;
        done.left == Left::Nothing
    }

    /// Deliver the hook's own observations; one left unsettled is held, and
    /// every later one behind it.
    fn deliver_own<S: FactSink + CommandSink + ?Sized>(
        &self,
        root: &uuid::Uuid,
        observed: &[Item],
        sink: &S,
    ) -> Vec<Kept> {
        let mut kept = Vec::new();
        let mut holding = false;
        for observation in observed {
            if holding {
                kept.push(self.hold_one(root, observation, Outcome::HeldBehind));
                continue;
            }
            let within = self.clock.remaining();
            if within.is_zero() {
                holding = true;
                kept.push(self.hold_one(root, observation, Outcome::Held(Why::OutOfTime)));
                continue;
            }
            let delivery = sink.deliver(observation.book.clone(), None, within);
            if delivery.settled() {
                kept.push(Kept {
                    external_id: observation.external_id.clone(),
                    outcome: Outcome::Delivered(delivery),
                });
            } else {
                holding = true;
                kept.push(self.hold_one(
                    root,
                    observation,
                    Outcome::Held(Why::Unsettled(delivery)),
                ));
            }
        }
        kept
    }

    fn hold_all(&self, root: &uuid::Uuid, observed: &[Item], why: &Why) -> Vec<Kept> {
        observed
            .iter()
            .map(|o| self.hold_one(root, o, Outcome::Held(why.clone())))
            .collect()
    }

    fn hold_behind(&self, root: &uuid::Uuid, observed: &[Item]) -> Vec<Kept> {
        observed
            .iter()
            .map(|o| self.hold_one(root, o, Outcome::HeldBehind))
            .collect()
    }

    /// `observation` appended to the hold: `held` when it was kept.
    fn hold_one(&self, root: &uuid::Uuid, observation: &Item, held: Outcome) -> Kept {
        let external_id = observation.external_id.clone();
        let fact = HeldFact::of_book(
            self.own,
            self.session,
            external_id.clone(),
            &observation.book,
            self.clock.now(),
        )
        .of_run(observation.incarnation);
        let fact = match &self.offer {
            Some(offer) => fact.offering(offer.clone()),
            None => fact,
        };
        let outcome = match self.held.hold(root, fact) {
            Ok(Held::Kept) => held,
            Ok(Held::Full { bound, .. }) => Outcome::NotHeld(NotHeld::Full(bound)),
            Err(error) => Outcome::NotHeld(NotHeld::Failed(error)),
        };
        Kept {
            external_id,
            outcome,
        }
    }
}

/// Whether a ctxloom command of stamp `own` delivers holds to a daemon of
/// stamp `daemon` on its way in (s4-Q14, H3): when its version is not older
/// than the daemon's ([`run_ports::newer`], the order the hook's hold uses too).
pub fn command_flushes(own: &str, daemon: &str) -> bool {
    !run_ports::newer(daemon, own)
}

/// Why a flush of one session's hold left something held, or nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Left {
    /// Nothing the daemon is up to date for is left (what is left, if
    /// anything, waits for a newer daemon).
    Nothing,
    /// Another process is taking the hold: skipped, never waited for.
    Taken,
    /// A delivery was not settled: it and everything after it stay.
    Unsettled(Delivery),
    /// The time was spent before everything could be delivered.
    OutOfTime,
    /// Facts kept arriving while it was delivered: [`TAKE_ROUNDS`] takes
    /// were not enough.
    Rounds,
    /// The flush's slice of deliveries was spent with deliverable records
    /// still held ([`Flush::sliced`]).
    Slice,
    /// The hold could not be used.
    Failed(HoldError),
}

/// Where a flush left one session's outbox, as its signal said it: what a
/// surface says of the session (Q-N4's three states).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlushSignal {
    /// DRAINING: it began delivering and did not settle; QUEUED: it settled
    /// with records still held; CLEAR: it settled with none.
    pub phase: sessions::OutboxPhase,
    pub delivered: u32,
    pub duplicate: u32,
    pub set_aside: u32,
    /// What is still held after the last settle.
    pub remaining: u32,
}

/// What a flush did to one session's hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionFlush {
    /// The session root the hold is named by.
    pub root: uuid::Uuid,
    /// The session's resource name, as the hold's first fact names it.
    pub session: Option<String>,
    /// Each record it delivered (or set aside), in held order.
    pub flushed: Vec<Kept>,
    /// What it left, and why.
    pub left: Left,
    /// Where it left the outbox; none when it took nothing to deliver.
    pub outbox: Option<FlushSignal>,
}

impl SessionFlush {
    /// The records it set aside, in held order: those the daemon finally
    /// refused, and those that are no fact of the hold's session.
    pub fn set_aside(&self) -> Vec<&Kept> {
        self.flushed
            .iter()
            .filter(|kept| kept.set_aside())
            .collect()
    }
}

/// The client side's flush of holds (owner, H-Q5 revised): a hook's of its
/// own session, a command's of every session of its home on its way in
/// (H3). Each hold is taken at once or skipped, delivered in held order
/// within the clock's time, and its delivered records cut.
pub struct Flush<'a, H: HeldFacts + ?Sized, C: HookClock + ?Sized> {
    held: &'a H,
    clock: &'a C,
    /// The most held records one session's flush delivers; none: all it
    /// can within the clock.
    slice: Option<usize>,
}

impl<'a, H: HeldFacts + ?Sized, C: HookClock + ?Sized> Flush<'a, H, C> {
    /// A flush of the holds `held` keeps, within `clock`'s time.
    pub fn new(held: &'a H, clock: &'a C) -> Flush<'a, H, C> {
        Flush {
            held,
            clock,
            slice: None,
        }
    }

    /// This flush delivering at most `records` held records of a session,
    /// then stopping with [`Left::Slice`] if more wait: a hook's bound on
    /// what it spends on its session's backlog.
    #[must_use]
    pub fn sliced(self, records: usize) -> Flush<'a, H, C> {
        Flush {
            slice: Some(records),
            ..self
        }
    }

    /// Deliver, through `sink` to a daemon of stamp `daemon`, what every
    /// session's hold holds, in the order [`HeldFacts::sessions`] lists
    /// them, until the time is spent: one [`SessionFlush`] per hold (one
    /// the time did not reach is [`Left::OutOfTime`], untouched).
    pub fn every<S: FactSink + CommandSink + ?Sized>(
        &self,
        daemon: &str,
        sink: &S,
    ) -> Result<Vec<SessionFlush>, HoldError> {
        let mut flushes = Vec::new();
        for root in self.held.sessions()? {
            if self.clock.remaining().is_zero() {
                flushes.push(SessionFlush {
                    root,
                    session: None,
                    flushed: Vec::new(),
                    left: Left::OutOfTime,
                    outbox: None,
                });
                continue;
            }
            flushes.push(self.session(&root, daemon, sink));
        }
        Ok(flushes)
    }

    /// Deliver, through `sink` to a daemon of stamp `daemon`, what `root`'s
    /// hold holds that the daemon is up to date for, in order, then cut
    /// what went; again, while records arrive meanwhile, at most
    /// [`TAKE_ROUNDS`] times. A gap record is delivered as the gap fact in
    /// its place; a record that is not a fact of `root`'s stream is dropped
    /// ([`NotHeld::Foreign`]).
    pub fn session<S: FactSink + CommandSink + ?Sized>(
        &self,
        root: &uuid::Uuid,
        daemon: &str,
        sink: &S,
    ) -> SessionFlush {
        let session = Uuid::from_bytes(*root.as_bytes());
        let mut flushed = Vec::new();
        let mut name = None;
        let mut tally = Tally::default();
        let left = self.rounds(
            root,
            &session,
            daemon,
            sink,
            (&mut flushed, &mut name, &mut tally),
        );
        let settled = self.say_flushed(&session, sink, &tally, &left);
        SessionFlush {
            root: *root,
            session: name,
            flushed,
            left,
            outbox: tally.signal(settled),
        }
    }

    /// The outbox signal's "flushed", after the flush settled: what became of
    /// the batches it took and what is still held. Sent live and never held,
    /// last. Not sent when no draining was said, when what is held is
    /// unknown, or when the daemon stopped answering or the time is spent
    /// (the next flush says its own). Whether the daemon settled it.
    fn say_flushed<S: FactSink + CommandSink + ?Sized>(
        &self,
        session: &Uuid,
        sink: &S,
        tally: &Tally,
        left: &Left,
    ) -> bool {
        let (true, Some(remaining)) = (tally.drained, tally.remaining) else {
            return false;
        };
        if matches!(left, Left::Unsettled(_) | Left::OutOfTime) {
            return false;
        }
        let within = self.clock.remaining();
        if within.is_zero() {
            return false;
        }
        let fact = Observation::OutboxMoved(sessions::RecordOutboxMoved {
            phase: if remaining == 0 {
                sessions::OutboxPhase::Clear
            } else {
                sessions::OutboxPhase::Queued
            },
            entries: remaining,
            oldest: tally.oldest_remaining.as_ref().map(embedded_instant),
            delivered: tally.delivered,
            duplicate: tally.duplicate,
            set_aside: tally.set_aside,
            key: tally.last_key.clone(),
        });
        sink.deliver(fact.session_book(session), None, within)
            .settled()
    }

    /// The outbox signal's "draining", before `batch`'s `deliverable`
    /// records are delivered: how many, how old the oldest, the first key.
    /// Sent live and never held. `Some(left)` when the flush must stop here
    /// (the time is spent, or the daemon did not settle it): the batch is
    /// left as it was, so the queue stays queued.
    fn say_draining<S: FactSink + CommandSink + ?Sized>(
        &self,
        session: &Uuid,
        sink: &S,
        deliverable: &[&Pending],
    ) -> Option<Left> {
        let within = self.clock.remaining();
        if within.is_zero() {
            return Some(Left::OutOfTime);
        }
        let fact = Observation::OutboxMoved(sessions::RecordOutboxMoved {
            phase: sessions::OutboxPhase::Draining,
            entries: deliverable.len() as u32,
            oldest: oldest_of(deliverable.iter().filter_map(|p| p.held_at.as_ref()))
                .as_ref()
                .map(embedded_instant),
            delivered: 0,
            duplicate: 0,
            set_aside: 0,
            key: deliverable[0].external_id.clone(),
        });
        let delivery = sink.deliver(fact.session_book(session), None, within);
        (!delivery.settled()).then_some(Left::Unsettled(delivery))
    }

    /// The batch's "draining", said once, after its first record settled:
    /// `Some(left)` when the flush must stop here.
    fn drain_once<S: FactSink + CommandSink + ?Sized>(
        &self,
        said: &mut bool,
        session: &Uuid,
        sink: &S,
        deliverable: &[&Pending],
        tally: &mut Tally,
    ) -> Option<Left> {
        if std::mem::replace(said, true) {
            return None;
        }
        let stopped = self.say_draining(session, sink, deliverable);
        if stopped.is_none() {
            tally.drained = true;
        }
        stopped
    }

    /// Deliver one held record: a command through the command sink, in the
    /// place it was held (it never overtakes a fact held before it, and a
    /// fact held after it waits for it), a fact through the fact sink. `None`
    /// for a record that is no fact of this session's stream: never
    /// delivered, never dropped either (H3), but set aside. `Err` when the
    /// time is spent.
    fn send<S: FactSink + CommandSink + ?Sized>(
        &self,
        entry: &Pending,
        sink: &S,
    ) -> Result<Option<Delivery>, Left> {
        if entry.command.is_none() && entry.book.is_none() {
            return Ok(None);
        }
        let within = self.clock.remaining();
        if within.is_zero() {
            return Err(Left::OutOfTime);
        }
        Ok(Some(match (&entry.command, &entry.book) {
            (Some(command), _) => sink.deliver_command(command, within),
            (None, Some(book)) => sink.deliver(book.clone(), entry.offer.as_ref(), within),
            (None, None) => unreachable!("a record with neither is returned above"),
        }))
    }

    fn rounds<S: FactSink + CommandSink + ?Sized>(
        &self,
        root: &uuid::Uuid,
        session: &Uuid,
        daemon: &str,
        sink: &S,
        (flushed, name, tally): (&mut Vec<Kept>, &mut Option<String>, &mut Tally),
    ) -> Left {
        for _ in 0..TAKE_ROUNDS {
            match self.held.is_empty(root) {
                Ok(true) => return Left::Nothing,
                Ok(false) => {}
                Err(error) => return Left::Failed(error),
            }
            let batch = match self.held.take(root) {
                Ok(Some(batch)) => batch,
                Ok(None) => return Left::Taken,
                Err(error) => return Left::Failed(error),
            };
            if name.is_none() {
                *name = batch.entries().iter().find_map(|entry| match entry {
                    HeldEntry::Fact(fact) => Some(fact.session.clone()),
                    HeldEntry::Command(command) => Some(command.session.clone()),
                    HeldEntry::Gap(_) => None,
                });
            }
            let pending: Vec<Pending> = batch
                .entries()
                .iter()
                .map(|entry| Pending::of(entry, session))
                .collect();
            let deliverable: Vec<&Pending> = pending
                .iter()
                .filter(|p| up_to_date(daemon, &p.stamp))
                .collect();
            // "Draining" is said once a record of this batch has settled, so
            // a flush that settles nothing adds no event to the stream.
            let mut said = deliverable.is_empty();
            let mut fates = vec![Fate::Keep; pending.len()];
            let mut removed = false;
            let mut stopped = None;
            for (i, entry) in pending.iter().enumerate() {
                if !up_to_date(daemon, &entry.stamp) {
                    continue;
                }
                if self.slice.is_some_and(|slice| tally.attempted >= slice) {
                    stopped = Some(Left::Slice);
                    break;
                }
                let external_id = entry.external_id.clone();
                tally.last_key.clone_from(&external_id);
                let sent = match self.send(entry, sink) {
                    Ok(sent) => sent,
                    Err(left) => {
                        stopped = Some(left);
                        break;
                    }
                };
                let Some(delivery) = sent else {
                    fates[i] = Fate::SetAside;
                    removed = true;
                    tally.set_aside += 1;
                    flushed.push(Kept {
                        external_id,
                        outcome: Outcome::NotHeld(NotHeld::Foreign),
                    });
                    stopped = self.drain_once(&mut said, session, sink, &deliverable, tally);
                    if stopped.is_some() {
                        break;
                    }
                    continue;
                };
                tally.attempted += 1;
                if !delivery.settled() {
                    stopped = Some(Left::Unsettled(delivery));
                    break;
                }
                // A final answer that is no record (refused) is set
                // aside, never retried and never dropped (H3).
                fates[i] = match delivery {
                    Delivery::Refused { .. }
                    | Delivery::Unaccepted { .. }
                    | Delivery::NoSuchSession => Fate::SetAside,
                    _ => Fate::Cut,
                };
                tally.count(&delivery);
                removed = true;
                flushed.push(Kept {
                    external_id,
                    outcome: Outcome::Delivered(delivery),
                });
                stopped = self.drain_once(&mut said, session, sink, &deliverable, tally);
                if stopped.is_some() {
                    break;
                }
            }
            if let Err(error) = tally.settle(batch, &pending, &fates) {
                return Left::Failed(error);
            }
            if let Some(left) = stopped {
                return left;
            }
            if !removed {
                // What is left is held for a daemon newer than this one.
                return Left::Nothing;
            }
        }
        Left::Rounds
    }
}

/// One record of a taken hold, resolved for delivery: what it is delivered
/// as (a fact's own book when it is a fact of the session, the gap fact in
/// a gap record's place), under which key, held when, by which hook.
struct Pending {
    stamp: String,
    /// The external id it is delivered under.
    external_id: String,
    held_at: Option<Timestamp>,
    /// None: a record that is no fact of the session's stream.
    book: Option<ReferenceBook>,
    /// A keyed command, delivered through the command sink; none for a fact.
    command: Option<HeldCommand>,
    /// The offer a held fact was written under, which its delivery presents.
    offer: Option<Packages>,
}

impl Pending {
    fn of(entry: &HeldEntry, session: &Uuid) -> Pending {
        match entry {
            HeldEntry::Fact(fact) => Pending {
                stamp: fact.stamp.clone(),
                external_id: fact.external_id.clone(),
                held_at: fact.held_at,
                book: own_book(fact, session),
                command: None,
                offer: fact.offer.clone(),
            },
            HeldEntry::Command(command) => Pending {
                stamp: command.stamp.clone(),
                external_id: command.key.clone(),
                held_at: command.held_at,
                book: None,
                command: Some(command.clone()),
                offer: None,
            },
            // A fact the hold dropped: recorded in its place, on the hold's
            // own stream (H3).
            HeldEntry::Gap(gap) => {
                let observation = Observation::gap(gap);
                let text = uuid::Uuid::from_slice(&session.value)
                    .map(|id| id.to_string())
                    .unwrap_or_default();
                let run = match gap.incarnation {
                    0 => session.clone(),
                    incarnation => runs::run_root(&text, incarnation),
                };
                Pending {
                    stamp: gap.stamp.clone(),
                    external_id: observation.external_id(session),
                    held_at: gap.held_at,
                    book: Some(observation.book(session, &run)),
                    command: None,
                    offer: None,
                }
            }
        }
    }
}

/// The earliest of `instants`.
fn oldest_of<'a>(instants: impl Iterator<Item = &'a Timestamp>) -> Option<Timestamp> {
    instants.min_by_key(|at| (at.seconds, at.nanos)).copied()
}

/// What a session's flush has done so far, across its rounds: what its
/// "flushed" signal says.
#[derive(Default)]
struct Tally {
    /// A "draining" was said and settled: a "flushed" is owed.
    drained: bool,
    /// How many held records the flush has sent to the daemon, settled or
    /// not, across its rounds.
    attempted: usize,
    delivered: u32,
    duplicate: u32,
    set_aside: u32,
    /// The last key the flush went through.
    last_key: String,
    /// What the last settle left held; none when it could not say (the hold
    /// was replaced meanwhile, or never settled).
    remaining: Option<u32>,
    oldest_remaining: Option<Timestamp>,
}

impl Tally {
    /// Settle `batch`, whose records are `pending`, as `fates` says, and
    /// note what that left held.
    fn settle(
        &mut self,
        batch: Batch,
        pending: &[Pending],
        fates: &[Fate],
    ) -> Result<(), HoldError> {
        let kept: Vec<&Pending> = pending
            .iter()
            .zip(fates)
            .filter(|(_, fate)| **fate == Fate::Keep)
            .map(|(entry, _)| entry)
            .collect();
        let remaining = kept.len() as u32;
        let oldest = oldest_of(kept.iter().filter_map(|p| p.held_at.as_ref()));
        match batch.settle_fates(|i| fates[i])? {
            Settled::Replaced => self.remaining = None,
            _ => {
                self.remaining = Some(remaining);
                self.oldest_remaining = oldest;
            }
        }
        Ok(())
    }

    /// Where the flush left the outbox: none when no draining was said;
    /// DRAINING while its "flushed" was not settled.
    fn signal(&self, flushed_settled: bool) -> Option<FlushSignal> {
        if !self.drained {
            return None;
        }
        let remaining = self.remaining.unwrap_or(0);
        let phase = match (flushed_settled, remaining) {
            (false, _) => sessions::OutboxPhase::Draining,
            (true, 0) => sessions::OutboxPhase::Clear,
            (true, _) => sessions::OutboxPhase::Queued,
        };
        Some(FlushSignal {
            phase,
            delivered: self.delivered,
            duplicate: self.duplicate,
            set_aside: self.set_aside,
            remaining,
        })
    }

    /// Count one settled answer to a delivery.
    fn count(&mut self, delivery: &Delivery) {
        match delivery {
            Delivery::Applied => self.delivered += 1,
            Delivery::Duplicate => self.duplicate += 1,
            _ => self.set_aside += 1,
        }
    }
}

/// The hold's name for the stream root `session`.
fn root_of(session: &Uuid) -> Option<uuid::Uuid> {
    uuid::Uuid::from_slice(&session.value).ok()
}

/// `fact`'s book, when it is a fact of `session`'s stream (or, held with
/// an incarnation, of the run stream of that incarnation of the session: a
/// frontend's report) whose origin is the external id it was held by; none
/// otherwise.
fn own_book(fact: &HeldFact, session: &Uuid) -> Option<ReferenceBook> {
    let book = fact.decode_book().ok()?;
    let cover = book.cover.as_ref()?;
    let (domain, root) = match fact.incarnation {
        0 => (sessions::SESSION_DOMAIN, session.clone()),
        incarnation => {
            let text = uuid::Uuid::from_slice(&session.value).ok()?.to_string();
            (runs::RUN_DOMAIN, runs::run_root(&text, incarnation))
        }
    };
    if cover.aggregate != domain || cover.root.as_ref() != Some(&root) {
        return None;
    }
    let Some(angzarr_embedded::v1::fact_page::Provenance::External(origin)) =
        book.page.as_ref()?.provenance.as_ref()
    else {
        return None;
    };
    (origin.external_id == fact.external_id).then_some(book)
}

#[cfg(test)]
#[path = "hold.test.rs"]
mod tests;
