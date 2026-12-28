//! The ways a program takes a message, as the program's adapter lists its deliveries.

use agent_feed_port::MessageDelivery;
use worker_rules::Way;

/// The ways of `deliveries`, as a static list: a wake is always taken, and a list of the adapter's that leaves out the
/// wake still has one.
pub(crate) fn ways_of(deliveries: &[MessageDelivery]) -> &'static [Way] {
    let has = |d| deliveries.contains(&d);
    match (
        has(MessageDelivery::Steer),
        has(MessageDelivery::Urgent),
        has(MessageDelivery::Interrupt),
    ) {
        (false, false, false) => &[Way::Wake],
        (true, false, false) => &[Way::Wake, Way::Steer],
        (false, true, false) => &[Way::Wake, Way::Urgent],
        (false, false, true) => &[Way::Wake, Way::Interrupt],
        (true, true, false) => &[Way::Wake, Way::Steer, Way::Urgent],
        (true, false, true) => &[Way::Wake, Way::Steer, Way::Interrupt],
        (false, true, true) => &[Way::Wake, Way::Urgent, Way::Interrupt],
        (true, true, true) => &[Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt],
    }
}

#[cfg(test)]
#[path = "ways.test.rs"]
mod tests;
