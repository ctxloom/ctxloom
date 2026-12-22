//! A session quiet past its period is closed by the daemon: the period by what
//! the session is (owned, orphaned, primary), never while a turn is in flight,
//! a frontend is attached, a message or ask is owed, or its pin is set. Time is
//! the test's: the daemon's clock and the store's move together by
//! [`Rig::pass`], so nothing waits.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use angzarr_embedded::v1::CommandBook;
use angzarr_embedded::CommandBookExt as _;
use run_launcher::fakes::{run_cover, session_cover, TestEdge};
use run_ports::Edge as _;
use sessions::{SessionEvent, CAUSE_IDLE};

use crate::tests::{mint, ports, session_events, take_lease, Passing, Plans, StoreClock};
use crate::{Daemon, IdleConfig, IdlePeriods};

const BOSS: &str = "5f0c7a52-4444-5444-8444-000000000011";
const WORKER: &str = "5f0c7a52-4444-5444-8444-000000000012";
const LONE: &str = "5f0c7a52-4444-5444-8444-000000000013";
const FRONTEND: &str = "frontend:4242";

/// Past the watch's own pace between looks.
const LOOK: u64 = 61;
const OWNED: u64 = 3600;
const ORPHAN: u64 = 600;
const PRIMARY: u64 = 7200;

struct Fixed(Arc<Mutex<Result<IdlePeriods, String>>>);

impl IdleConfig for Fixed {
    fn periods(&mut self) -> Result<IdlePeriods, String> {
        self.0.lock().unwrap().clone()
    }
}

fn periods() -> IdlePeriods {
    IdlePeriods {
        owned: Some(Duration::from_secs(OWNED)),
        orphan: Some(Duration::from_secs(ORPHAN)),
        primary: Some(Duration::from_secs(PRIMARY)),
    }
}

struct Rig {
    edge: Arc<TestEdge>,
    clock: Passing,
    config: Arc<Mutex<Result<IdlePeriods, String>>>,
    said: Arc<Mutex<Vec<String>>>,
    daemon: Daemon<TestEdge>,
}

impl Rig {
    fn new() -> Rig {
        let edge = Arc::new(TestEdge::new());
        let clock = Passing::default();
        let config = Arc::new(Mutex::new(Ok(periods())));
        let said = Arc::new(Mutex::new(Vec::new()));
        let daemon = Rig::daemon(&edge, &clock, &config, &said);
        Rig {
            edge,
            clock,
            config,
            said,
            daemon,
        }
    }

    fn daemon(
        edge: &Arc<TestEdge>,
        clock: &Passing,
        config: &Arc<Mutex<Result<IdlePeriods, String>>>,
        said: &Arc<Mutex<Vec<String>>>,
    ) -> Daemon<TestEdge> {
        let said = Arc::clone(said);
        Daemon::new(crate::Ports {
            folds: crate::Folds::default(),
            ..ports(
                edge,
                Vec::new(),
                Plans::default(),
                Box::new(move |line| said.lock().unwrap().push(line.to_string())),
            )
        })
        .clocked(Arc::new(clock.clone()))
        .dated(Arc::new(StoreClock(Arc::clone(edge))))
        .closing_idle(Box::new(Fixed(Arc::clone(config))))
    }

    /// The daemon of another process over the same store: its start is now.
    fn restart(&mut self) {
        self.daemon = Rig::daemon(&self.edge, &self.clock, &self.config, &self.said);
    }

    async fn round(&mut self) {
        self.daemon
            .tick(&self.edge.store, self.edge.catalog(), false)
            .await;
    }

    /// Time passes on the daemon's clock and the store's.
    fn pass(&self, seconds: u64) {
        *self.clock.0.lock().unwrap() += Duration::from_secs(seconds);
        self.edge.advance(u32::try_from(seconds).unwrap());
    }

    /// `seconds` pass, then a round.
    async fn after(&mut self, seconds: u64) {
        self.pass(seconds);
        self.round().await;
    }

    async fn primary(&self) {
        mint(&self.edge, LONE, "lone", "claude-code", None).await;
    }

    async fn child(&self) {
        mint(&self.edge, BOSS, "boss", "claude-code", None).await;
        mint(&self.edge, WORKER, "worker", "claude-code", Some(BOSS)).await;
        // Its run ended unproven, as an orphan's is: the daemon starts no
        // run for it and its owner is told nothing.
        runs_application::Facts::new(Arc::clone(&self.edge))
            .incarnation_ended(WORKER, 1, sessions::CAUSE_ORPHANED)
            .await
            .unwrap();
    }

    /// `session`'s first run enqueued, so it is hosted (and so can hold a
    /// turn or a lease).
    async fn hosted(&self, session: &str) {
        runs_application::Enqueuer::new(Arc::clone(&self.edge))
            .enqueue(runs_application::EnqueueRequest {
                session: session.to_string(),
                owner: None,
                harp: String::new(),
                footprint: Default::default(),
                open_incarnation: None,
                incarnation: 1,
                mode: runs::RunMode::Interactive,
                evidence: runs_application::Evidence::passing("claude-code"),
                grant: None,
                spec: None,
                location: None,
            })
            .await
            .unwrap();
    }

    /// A turn of `session`'s run begun and not ended.
    async fn mid_turn(&self, session: &str) {
        self.hosted(session).await;
        let queue = runs::QueueTurn {
            session: session.to_string(),
            prompt_ref: String::new(),
            resume: false,
            message_ids: vec!["m1".to_string()],
            delivery: runs::TurnDelivery::Wake,
            requester: None,
            retry: false,
        };
        self.edge
            .handle(CommandBook::command_of(
                run_cover(session),
                &runs::RunCommand::from(queue),
            ))
            .await
            .unwrap();
        let queued = crate::tests::events(&self.edge, &run_cover(session))
            .await
            .len() as u64;
        let started = runs::RecordTurnStarted {
            turn: queued.saturating_sub(1),
            message_ids: vec!["m1".to_string()],
        };
        self.edge
            .record(sessions::fact_book(
                run_cover(session),
                &started,
                "turn:t:1:started",
            ))
            .await
            .unwrap();
    }

    async fn closes(&self, session: &str) -> Vec<sessions::SessionClosed> {
        session_events(&self.edge, session)
            .await
            .into_iter()
            .filter_map(|event| match event {
                SessionEvent::SessionClosed(closed) => Some(closed),
                _ => None,
            })
            .collect()
    }

    async fn is_closed(&self, session: &str) -> bool {
        !self.closes(session).await.is_empty()
    }
}

/// The watch's first look: nothing is idle at the start.
async fn started(rig: &mut Rig) {
    rig.round().await;
}

/// A session quiet for its period is closed with the cause idle, and a later look closes nothing more.
#[tokio::test]
async fn test_a_session_idle_past_the_period_is_closed_once() {
    let mut rig = Rig::new();
    rig.primary().await;
    started(&mut rig).await;
    rig.after(PRIMARY).await;
    let closes = rig.closes(LONE).await;
    assert_eq!(closes.len(), 1);
    assert_eq!(closes[0].cause, CAUSE_IDLE);
    assert_eq!(closes[0].idle_period_seconds, Some(PRIMARY as u32));
    rig.after(PRIMARY).await;
    assert_eq!(
        rig.closes(LONE).await.len(),
        1,
        "a second look closes nothing"
    );
    assert!(
        rig.said
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("lone: closed")),
        "the close is said once"
    );
}

/// A session one second short of its period stays open; the next look past it closes it.
#[tokio::test]
async fn test_a_session_a_look_short_of_its_period_is_not_closed() {
    let mut rig = Rig::new();
    rig.primary().await;
    started(&mut rig).await;
    rig.after(PRIMARY - 1).await;
    assert!(!rig.is_closed(LONE).await, "one second short");
    rig.after(LOOK).await;
    assert!(rig.is_closed(LONE).await, "the next look finds it past");
}

/// A session with a turn in flight is never closed, however long it has run.
#[tokio::test]
async fn test_a_session_mid_turn_is_never_closed() {
    let mut rig = Rig::new();
    rig.primary().await;
    rig.mid_turn(LONE).await;
    started(&mut rig).await;
    rig.after(PRIMARY * 10).await;
    assert!(!rig.is_closed(LONE).await);
}

/// A session a frontend holds a lease on is never closed.
#[tokio::test]
async fn test_an_attached_frontend_keeps_a_primary_open() {
    let mut rig = Rig::new();
    rig.primary().await;
    rig.hosted(LONE).await;
    take_lease(&rig.edge, LONE, FRONTEND).await;
    started(&mut rig).await;
    rig.after(PRIMARY * 10).await;
    assert!(!rig.is_closed(LONE).await);
}

/// A session pinned with `session keep` is never closed.
#[tokio::test]
async fn test_a_kept_session_is_not_closed() {
    let mut rig = Rig::new();
    rig.primary().await;
    rig.edge
        .handle(CommandBook::command_of(
            session_cover(LONE),
            &sessions::SessionCommand::from(sessions::SetKept { kept: true }),
        ))
        .await
        .unwrap();
    started(&mut rig).await;
    rig.after(PRIMARY * 10).await;
    assert!(!rig.is_closed(LONE).await);
}

/// An owner holding the unread notice of its closed child is not closed with it.
#[tokio::test]
async fn test_an_owner_with_an_undelivered_notice_is_not_idle() {
    let mut rig = Rig::new();
    rig.child().await;
    started(&mut rig).await;
    rig.after(PRIMARY).await;
    assert!(rig.is_closed(WORKER).await);
    assert!(
        !rig.is_closed(BOSS).await,
        "the notice of its child's end waits for its next run"
    );
}

/// A session with a message owed it is not idle.
#[tokio::test]
async fn test_a_pending_message_is_not_idle() {
    let mut rig = Rig::new();
    rig.child().await;
    rig.edge
        .handle(CommandBook::command_of(
            session_cover(WORKER),
            &sessions::SessionCommand::from(sessions::SendMessage {
                message_id: "m9".to_string(),
                delivery: sessions::Delivery::Wake,
                text: "wake up".to_string(),
                requester: None,
                in_reply_to: None,
                record_unwakeable: false,
                sender_turn: None,
                notice_of: None,
            }),
        ))
        .await
        .unwrap();
    started(&mut rig).await;
    rig.after(PRIMARY * 10).await;
    assert!(!rig.is_closed(WORKER).await);
}

/// A daemon started late finds nothing idle until a whole period has passed since its start.
#[tokio::test]
async fn test_a_restart_grants_a_fresh_period() {
    let mut rig = Rig::new();
    rig.primary().await;
    started(&mut rig).await;
    rig.pass(PRIMARY * 5);
    rig.restart();
    rig.round().await;
    assert!(
        !rig.is_closed(LONE).await,
        "the new daemon has not yet waited"
    );
    rig.after(PRIMARY - 1).await;
    assert!(!rig.is_closed(LONE).await);
    rig.after(LOOK).await;
    assert!(rig.is_closed(LONE).await);
}

/// A child whose owner has no run open is closed at the orphan period, before its owner.
#[tokio::test]
async fn test_an_orphan_uses_the_shorter_period() {
    let mut rig = Rig::new();
    rig.child().await;
    // The owner's run ended: no incarnation is open, but its session is not closed.
    runs_application::Facts::new(Arc::clone(&rig.edge))
        .incarnation_ended(BOSS, 1, "runner-exit")
        .await
        .unwrap();
    started(&mut rig).await;
    rig.after(ORPHAN).await;
    let closes = rig.closes(WORKER).await;
    assert_eq!(closes.len(), 1, "the orphan closes at its own period");
    assert!(
        !rig.is_closed(BOSS).await,
        "its owner is only past the orphan period"
    );
}

/// `off` on the main key disables every kind of session.
#[tokio::test]
async fn test_off_disables_every_period() {
    let mut rig = Rig::new();
    *rig.config.lock().unwrap() =
        IdlePeriods::parse(Some("off"), None, None).map_err(|e| e.to_string());
    rig.child().await;
    rig.primary().await;
    started(&mut rig).await;
    rig.after(10 * 30 * 24 * 3600).await;
    assert!(!rig.is_closed(WORKER).await);
    assert!(!rig.is_closed(BOSS).await);
    assert!(!rig.is_closed(LONE).await);
}

/// `off` on the main key leaves a key set explicitly in force.
#[test]
fn test_off_on_the_owned_key_leaves_an_explicit_other_key_in_force() {
    let periods = IdlePeriods::parse(Some("off"), Some("2h"), None).unwrap();
    assert_eq!(periods.owned, None);
    assert_eq!(periods.orphan, Some(Duration::from_secs(7200)));
    assert_eq!(periods.primary, None);
}

/// Unset keys read as 48h, 12h and 30d.
#[test]
fn test_unset_keys_take_the_defaults() {
    assert_eq!(
        IdlePeriods::parse(None, None, None).unwrap(),
        IdlePeriods::DEFAULT
    );
}

/// A period that is no span, or is zero, is refused naming its key.
#[test]
fn test_a_malformed_value_is_refused_by_name() {
    let refused = IdlePeriods::parse(None, Some("soon"), None).unwrap_err();
    assert_eq!(refused.key, "session_idle_close_orphan");
    assert_eq!(refused.value, "soon");
    assert_eq!(refused.reason, crate::idle::errmsg::NOT_A_PERIOD);
    let zero = IdlePeriods::parse(Some("0s"), None, None).unwrap_err();
    assert_eq!(zero.key, "session_idle_close");
    assert_eq!(zero.reason, crate::idle::errmsg::ZERO);
}

/// A configuration that cannot be read closes nothing and is said once, not each look.
#[tokio::test]
async fn test_a_configuration_that_cannot_be_read_closes_nothing_and_is_said_once() {
    let mut rig = Rig::new();
    *rig.config.lock().unwrap() =
        Err("session_idle_close_primary: \"x\" is not a period".to_string());
    rig.primary().await;
    started(&mut rig).await;
    rig.after(PRIMARY).await;
    rig.after(PRIMARY).await;
    assert!(!rig.is_closed(LONE).await);
    let said = rig.said.lock().unwrap().clone();
    assert_eq!(
        said.iter()
            .filter(|l| l.contains("session_idle_close_primary"))
            .count(),
        1,
        "{said:?}"
    );
}

/// An idle close records a close and no removal.
#[tokio::test]
async fn test_closing_an_idle_session_removes_nothing() {
    let mut rig = Rig::new();
    rig.primary().await;
    started(&mut rig).await;
    rig.after(PRIMARY).await;
    let events = session_events(&rig.edge, LONE).await;
    assert!(
        events
            .iter()
            .all(|event| !matches!(event, SessionEvent::SessionRemovalIntended(_))),
        "a close is not a removal"
    );
    assert!(rig.is_closed(LONE).await);
}

/// A period is met at its whole second, not one before.
#[test]
fn test_the_boundary_of_a_period_is_the_whole_second() {
    let at = |seconds| angzarr_embedded::Timestamp { seconds, nanos: 0 };
    let period = Duration::from_secs(100);
    assert!(!crate::idle::is_due(&at(199), &at(100), period));
    assert!(crate::idle::is_due(&at(200), &at(100), period));
}

// The quiet of a subtree, on hand-made folds: no kernel, no clock.

fn at(seconds: i64) -> angzarr_embedded::Timestamp {
    angzarr_embedded::Timestamp { seconds, nanos: 0 }
}

fn held(children: &[&str], started: i64) -> super::Held {
    super::Held {
        state: sessions::SessionState {
            started_at: at(started),
            children: children
                .iter()
                .map(|child| sessions::Child {
                    session: Some(sessions::SessionRef {
                        project_id: "calm-otter".to_string(),
                        session: child.to_string(),
                    }),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        },
        still: true,
        owner_ended: false,
    }
}

fn watched() -> super::Watched {
    super::Watched {
        daemon_started: None,
        attached: Default::default(),
        owed: Default::default(),
        asking: Default::default(),
        active: Default::default(),
    }
}

fn tree() -> std::collections::BTreeMap<String, super::Held> {
    [
        ("boss".to_string(), held(&["kid"], 10)),
        ("kid".to_string(), held(&[], 20)),
    ]
    .into()
}

/// An owner is quiet since its most recent child's last sign of life.
#[test]
fn test_an_owner_is_as_recent_as_its_most_recent_child() {
    let mut watched = watched();
    watched.active.insert("kid".to_string(), at(500));
    assert_eq!(
        super::quiet_since(&tree(), &watched, "boss", 0),
        Some(at(500))
    );
    assert_eq!(
        super::quiet_since(&tree(), &watched, "kid", 0),
        Some(at(500))
    );
}

/// An owner with a busy child is not quiet.
#[test]
fn test_an_owner_waits_for_a_busy_child() {
    let mut open = tree();
    open.get_mut("kid").unwrap().still = false;
    assert_eq!(super::quiet_since(&open, &watched(), "boss", 0), None);
}

/// A child owed a message or an ask, or attached, makes its owner not quiet.
#[test]
fn test_a_child_owed_a_message_an_ask_or_an_attach_is_not_quiet() {
    for mark in [
        |w: &mut super::Watched| {
            w.owed.insert("kid".to_string());
        },
        |w: &mut super::Watched| {
            w.asking.insert("kid".to_string());
        },
        |w: &mut super::Watched| {
            w.attached.insert("kid".to_string());
        },
    ] {
        let mut watched = watched();
        mark(&mut watched);
        assert_eq!(super::quiet_since(&tree(), &watched, "boss", 0), None);
    }
}

/// R-retry-backoff: a child whose mail waits for its retry (held unhanded by the session, whatever
/// the delivery projection says) is not quiet, so neither it nor its owner is closed as idle.
#[test]
fn test_a_child_whose_mail_waits_for_its_retry_is_not_quiet() {
    let mut open = tree();
    open.get_mut("kid")
        .unwrap()
        .state
        .unhanded
        .push(sessions::UnhandedMessage {
            message_id: "m1".to_string(),
            delivery: sessions::Delivery::Wake,
            sender: None,
            retry: false,
        });
    assert_eq!(super::quiet_since(&open, &watched(), "kid", 0), None);
    assert_eq!(super::quiet_since(&open, &watched(), "boss", 0), None);
}

/// A closed child counts for nothing in its owner's quiet.
#[test]
fn test_a_closed_child_is_held_no_longer() {
    let mut open = tree();
    open.remove("kid");
    assert_eq!(
        super::quiet_since(&open, &watched(), "boss", 0),
        Some(at(10))
    );
}

/// The daemon's start is a floor on when any session was last alive.
#[test]
fn test_the_daemons_start_is_a_floor_on_every_session() {
    let mut watched = watched();
    watched.daemon_started = Some(at(9000));
    assert_eq!(
        super::quiet_since(&tree(), &watched, "boss", 0),
        Some(at(9000))
    );
}

/// A period shorter than a minute is looked at twice within it.
#[tokio::test]
async fn test_a_short_period_is_looked_at_twice_within_it() {
    let mut rig = Rig::new();
    *rig.config.lock().unwrap() = Ok(IdlePeriods {
        owned: None,
        orphan: None,
        primary: Some(Duration::from_secs(10)),
    });
    rig.primary().await;
    started(&mut rig).await;
    rig.after(5).await;
    assert!(!rig.is_closed(LONE).await, "half a period");
    rig.after(5).await;
    assert!(
        rig.is_closed(LONE).await,
        "found at the period, not a minute later"
    );
}
