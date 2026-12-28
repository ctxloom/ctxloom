//! The worker's moments and durations as the rules read them: the rules hold no clock and name no `SystemTime`, so
//! a moment is the time since the epoch, and the generated types hold jiff's.

use std::time::Duration;

use angzarr_embedded::{SignedDuration, Timestamp};
use worker_rules::{At, MessageId, Patience, Way as RuleWay};

use crate::domain::Times;
use words::domain::Way;

pub(crate) fn at_of(moment: Timestamp) -> At {
    let since = moment.duration_since(Timestamp::UNIX_EPOCH);
    At::from_unix(Duration::try_from(since).unwrap_or_default())
}

pub(crate) fn stamp(at: At) -> Timestamp {
    Timestamp::UNIX_EPOCH
        .checked_add(at.since_epoch())
        .unwrap_or(Timestamp::MAX)
}

pub(crate) fn signed(of: Duration) -> SignedDuration {
    SignedDuration::try_from(of).unwrap_or(SignedDuration::MAX)
}

fn unsigned(of: SignedDuration) -> Duration {
    Duration::try_from(of).unwrap_or_default()
}

/// The patience that `times` set; none when they were not given, which a zero time of giving up is: a worker
/// would be given up at its first crash.
pub(crate) fn patience_of(times: &Times) -> Option<Patience> {
    let give_up_after = unsigned(times.give_up_after);
    (!give_up_after.is_zero()).then(|| Patience {
        first: unsigned(times.first_wait),
        longest: unsigned(times.longest_wait),
        give_up_after,
    })
}

pub(crate) fn times_of(patience: &Patience) -> Times {
    Times {
        first_wait: signed(patience.first),
        longest_wait: signed(patience.longest),
        give_up_after: signed(patience.give_up_after),
    }
}

pub(crate) fn rule_way(way: Way) -> RuleWay {
    match way {
        Way::Wake => RuleWay::Wake,
        Way::Steer => RuleWay::Steer,
        Way::Urgent => RuleWay::Urgent,
        Way::Interrupt => RuleWay::Interrupt,
    }
}

pub(crate) fn ids(of: &[MessageId]) -> Vec<String> {
    of.iter().map(ToString::to_string).collect()
}

pub(crate) fn message_ids(of: &[String]) -> Vec<MessageId> {
    of.iter().map(|id| MessageId::from(id.as_str())).collect()
}
