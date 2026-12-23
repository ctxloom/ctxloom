//! The bound on a quiet session: one that has taken no turn, message, tool
//! call or attach for a period is closed by the daemon, orphan or not.
//!
//! A sibling of the unvisited watch, not an extension of it: that one ends an
//! incarnation on a lease-time bound; this one ends the SESSION on a
//! retention bound. It reads the projections (a runner may; only the
//! aggregate may not) and sends `CloseSession` through the coordinator with
//! the evidence it decided on, keyed `close:idle:<session>:<incarnation>`, so
//! a restart, a resend or a second round is a DUPLICATE. The aggregate
//! refuses a kept session and records nothing for stale evidence.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use angzarr_embedded::v1::Cover;
use angzarr_embedded::Timestamp;
use run_ports::Edge;
use sessions::{CloseSession, IdleEvidence, SessionState, CAUSE_IDLE};

use crate::daemon::Daemon;
use crate::lease::root_of;

/// How often the watch looks: a period is hours, so a look each minute loses
/// nothing and keeps the configuration from being read each round.
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// The deepest tree of owners the quiet-subtree check follows.
const DEEPEST: usize = 32;

const OWNED_KEY: &str = "session_idle_close";
const ORPHAN_KEY: &str = "session_idle_close_orphan";
const PRIMARY_KEY: &str = "session_idle_close_primary";
const OFF: &str = "off";

/// Why an idle period's text was not taken.
pub mod errmsg {
    pub const NOT_A_PERIOD: &str = "is not a period (a span such as 48h or 30d, or off)";
    pub const ZERO: &str =
        "is zero: a zero period would call every session idle; use off to disable";
}

/// A period's text that is none, named by its configuration key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdleConfigError {
    pub key: &'static str,
    pub value: String,
    pub reason: &'static str,
}

impl fmt::Display for IdleConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {:?} {}", self.key, self.value, self.reason)
    }
}

impl std::error::Error for IdleConfigError {}

/// How long a session is quiet before it is closed, by what it is; none
/// disables that kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdlePeriods {
    /// A session with an owner whose owner still has a run open.
    pub owned: Option<Duration>,
    /// A session whose owner has no run open or is closed: no one is left to
    /// close it.
    pub orphan: Option<Duration>,
    /// A session with no owner: a person's own.
    pub primary: Option<Duration>,
}

impl IdlePeriods {
    pub const DEFAULT: IdlePeriods = IdlePeriods {
        owned: Some(Duration::from_secs(48 * 3600)),
        orphan: Some(Duration::from_secs(12 * 3600)),
        primary: Some(Duration::from_secs(30 * 24 * 3600)),
    };

    /// The periods the three keys' texts say, each unset one at its default.
    /// `off` disables a kind; `off` on `session_idle_close` also disables the
    /// other two unless they are set. A text that is no span, or is zero, is
    /// refused by its key's name: the watch never runs on a guess.
    pub fn parse(
        owned: Option<&str>,
        orphan: Option<&str>,
        primary: Option<&str>,
    ) -> Result<IdlePeriods, IdleConfigError> {
        let all_off = owned == Some(OFF);
        let one = |key: &'static str, text: Option<&str>, default: Option<Duration>| match text {
            None if all_off => Ok(None),
            None => Ok(default),
            Some(OFF) => Ok(None),
            Some(text) => period(key, text).map(Some),
        };
        Ok(IdlePeriods {
            owned: one(OWNED_KEY, owned, Self::DEFAULT.owned)?,
            orphan: one(ORPHAN_KEY, orphan, Self::DEFAULT.orphan)?,
            primary: one(PRIMARY_KEY, primary, Self::DEFAULT.primary)?,
        })
    }
}

fn period(key: &'static str, text: &str) -> Result<Duration, IdleConfigError> {
    non_zero_span(key, text, errmsg::ZERO)
}

/// The span `text` is, refused by `key`'s name when it is none, or zero (for `zero`'s reason).
pub(crate) fn non_zero_span(
    key: &'static str,
    text: &str,
    zero: &'static str,
) -> Result<Duration, IdleConfigError> {
    let refused = |reason| IdleConfigError {
        key,
        value: text.to_string(),
        reason,
    };
    let span = duration_text::parse(text).map_err(|_| refused(errmsg::NOT_A_PERIOD))?;
    if span.is_zero() {
        return Err(refused(zero));
    }
    Ok(span)
}

/// Where the periods are read from, each look: the layered configuration.
pub trait IdleConfig: Send {
    /// The periods now in force; the reason they cannot be read, said as is.
    fn periods(&mut self) -> Result<IdlePeriods, String>;
}

/// The watch's own state: where its periods come from and when it last
/// looked. Private to the watch; no other handler reads or writes it.
#[derive(Default)]
pub(crate) struct IdleWatch {
    pub(crate) config: Option<Box<dyn IdleConfig>>,
    looked: Option<Duration>,
    /// How long between looks: [`LOOK_EVERY`], or half the shortest period
    /// in force when that is less, so a short period is not overshot by a
    /// minute.
    pace: Option<Duration>,
    complained: Option<String>,
}

/// Whether `since` is `period` or more before `now`, to the second.
pub(crate) fn is_due(now: &Timestamp, since: &Timestamp, period: Duration) -> bool {
    let waited = now.seconds.saturating_sub(since.seconds);
    waited >= i64::try_from(period.as_secs()).unwrap_or(i64::MAX)
}

/// A session found idle, with what the close carries.
struct Idle {
    session: String,
    harp: String,
    depth: u32,
    evidence: IdleEvidence,
}

impl<E: Edge + 'static> Daemon<E> {
    /// Close each session quiet past its period. Whether it closed any. The
    /// round's common case, nothing due, costs no await.
    pub(crate) async fn watch_idle(&mut self) -> bool {
        let Some(due) = self.idle_due() else {
            return false;
        };
        let mut closed = false;
        for idle in due {
            closed |= self.close_idle(idle).await;
        }
        closed
    }

    /// The sessions due now, children before their owners; none when it is
    /// not time to look, nothing is configured or nothing is due.
    fn idle_due(&mut self) -> Option<Vec<Idle>> {
        if self.handing_over {
            return None;
        }
        let clock = self.clock.clone()?;
        let wall = self.dated.clone()?;
        let at = clock.now();
        if self
            .idle
            .looked
            .is_some_and(|looked| at < looked + self.idle.pace.unwrap_or(LOOK_EVERY))
        {
            return None;
        }
        self.idle.looked = Some(at);
        let periods = match self.idle.config.as_mut()?.periods() {
            Ok(periods) => periods,
            Err(why) => {
                if self.idle.complained.as_deref() != Some(why.as_str()) {
                    (self.say)(&format!("idle sessions are not closed: {why}"));
                    self.idle.complained = Some(why);
                }
                return None;
            }
        };
        self.idle.complained = None;
        self.idle.pace = [periods.owned, periods.orphan, periods.primary]
            .into_iter()
            .flatten()
            .min()
            .map(|shortest| (shortest / 2).clamp(Duration::from_secs(1), LOOK_EVERY));
        let mut due = self.found_idle(&periods, &wall.now());
        if due.is_empty() {
            return None;
        }
        due.sort_by(|a, b| {
            b.depth
                .cmp(&a.depth)
                .then_with(|| a.session.cmp(&b.session))
        });
        Some(due)
    }

    /// Every open session whose quiet has lasted its period at `now`. Each
    /// projection is read on its own and copied out before the next is taken:
    /// held projections nest only at the risk of a deadlock.
    fn found_idle(&self, periods: &IdlePeriods, now: &Timestamp) -> Vec<Idle> {
        let open = self.open_sessions();
        let attached: BTreeSet<String> = self
            .board
            .projector()
            .board()
            .leases()
            .into_iter()
            .filter(|lease| lease.holder.starts_with(crate::lease::FRONTEND_HOLDERS))
            .map(|lease| lease.session)
            .collect();
        let mut watched = Watched {
            daemon_started: self.started,
            attached,
            owed: BTreeSet::new(),
            asking: BTreeSet::new(),
            active: BTreeMap::new(),
        };
        {
            let pending = self.delivery.projector().delivery();
            watched.owed = open
                .keys()
                .filter(|id| !pending.pending(id).is_empty())
                .cloned()
                .collect();
        }
        {
            let approvals = self.approvals.projector().index();
            watched.asking = open
                .keys()
                .filter(|id| approvals.waiting_for(id))
                .cloned()
                .collect();
        }
        {
            let timelines = self.timelines.projector().index();
            watched.active = open
                .keys()
                .filter_map(|id| Some((id.clone(), timelines.last_activity_at(id)?)))
                .collect();
        }
        open.iter()
            .filter(|(_, held)| !held.state.kept)
            .filter_map(|(session, held)| {
                let period = match (&held.state.owner, held.owner_ended) {
                    (None, _) => periods.primary,
                    (Some(_), true) => periods.orphan,
                    (Some(_), false) => periods.owned,
                }?;
                let since = quiet_since(&open, &watched, session, 0)?;
                is_due(now, &since, period).then(|| Idle {
                    session: session.clone(),
                    harp: held.state.harp.clone(),
                    depth: held.state.depth,
                    evidence: IdleEvidence {
                        idle_since: since,
                        period_seconds: u32::try_from(period.as_secs()).unwrap_or(u32::MAX),
                        incarnation: held.state.incarnation,
                        owner_ended: held.owner_ended,
                    },
                })
            })
            .collect()
    }

    /// The board's open sessions, copied out with what the board alone says of
    /// each.
    fn open_sessions(&self) -> BTreeMap<String, Held> {
        let board = self.board.projector().board();
        board
            .sessions()
            .filter(|(_, state)| !state.closed)
            .map(|(id, state)| {
                let owner_ended = state.owner.as_ref().is_some_and(|owner| {
                    board
                        .session(&owner.session)
                        .is_none_or(|held| held.closed || held.open_incarnation.is_none())
                });
                let held = Held {
                    state: state.clone(),
                    still: matches!(board.agent(id), daemon_board::Agent::Idle),
                    owner_ended,
                };
                (id.to_string(), held)
            })
            .collect()
    }

    /// Send `idle`'s close. Whether it was recorded.
    async fn close_idle(&mut self, idle: Idle) -> bool {
        let Ok(root) = root_of(&idle.session) else {
            (self.say)(&format!(
                "{}: its idle close was not sent: no id",
                idle.harp
            ));
            return false;
        };
        let cover = Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(root),
            edition: None,
        };
        let key = format!("close:idle:{}:{}", idle.session, idle.evidence.incarnation);
        let (period, since) = (idle.evidence.period_seconds, idle.evidence.idle_since);
        let command = CloseSession {
            cause: CAUSE_IDLE.to_string(),
            requester: None,
            idle: Some(idle.evidence),
        };
        match self
            .edge
            .handle(sessions::keyed_book(cover, &command, &key))
            .await
        {
            Ok(answered) => {
                let applied = run_ports::delivery_of(&answered)
                    == angzarr_embedded::v1::DeliveryOutcome::Applied;
                if applied {
                    (self.say)(&format!(
                        "{}: closed, idle since {}s (period {})",
                        idle.harp,
                        since.seconds,
                        duration_text::format_exact(Duration::from_secs(u64::from(period)))
                    ));
                }
                applied
            }
            Err(error) => {
                (self.say)(&format!(
                    "{}: its idle close was refused: {error:?}",
                    idle.harp
                ));
                false
            }
        }
    }
}

/// An open session as the board says it.
struct Held {
    state: SessionState,
    /// No turn in flight and no restart parked or owed.
    still: bool,
    owner_ended: bool,
}

/// What the other projections say of the open sessions, copied out.
struct Watched {
    daemon_started: Option<Timestamp>,
    attached: BTreeSet<String>,
    owed: BTreeSet<String>,
    asking: BTreeSet<String>,
    active: BTreeMap<String, Timestamp>,
}

/// When `session` and everything it holds last showed life; none when any of
/// them is not quiet now (a turn in flight, a message owed, an ask open, a
/// frontend attached). A closed child is held
/// no longer and counts for nothing.
fn quiet_since(
    open: &BTreeMap<String, Held>,
    watched: &Watched,
    session: &str,
    depth: usize,
) -> Option<Timestamp> {
    let held = open.get(session)?;
    if depth > DEEPEST
        || !held.still
        || watched.attached.contains(session)
        || watched.owed.contains(session)
        || watched.asking.contains(session)
    {
        return None;
    }
    let mut since = [
        watched.active.get(session).copied(),
        Some(held.state.started_at),
        watched.daemon_started,
    ]
    .into_iter()
    .flatten()
    .fold(Timestamp::default(), later);
    for child in held
        .state
        .children
        .iter()
        .filter_map(|c| c.session.as_ref())
    {
        if open.contains_key(&child.session) {
            since = later(
                since,
                quiet_since(open, watched, &child.session, depth + 1)?,
            );
        }
    }
    Some(since)
}

/// The later of two instants.
fn later(a: Timestamp, b: Timestamp) -> Timestamp {
    if (b.seconds, b.nanos) > (a.seconds, a.nanos) {
        b
    } else {
        a
    }
}

#[cfg(test)]
#[path = "idle.test.rs"]
mod tests;
