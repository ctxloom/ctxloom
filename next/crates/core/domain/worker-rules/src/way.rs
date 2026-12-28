use std::fmt;

/// How a message is sent, from the gentlest to the most urgent; the order of the
/// variants is the order of urgency (`Wake < Steer < Urgent < Interrupt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Way {
    Wake,
    Steer,
    Urgent,
    Interrupt,
}

/// The id a sender gave a message; the same id is the same message.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MessageId(String);

impl MessageId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl From<&str> for MessageId {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}
impl From<String> for MessageId {
    fn from(s: String) -> Self {
        Self(s)
    }
}
impl fmt::Display for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The way a message is delivered by an agent that has the ways `has`.
///
/// A way that it lacks becomes the nearest less urgent one, step by step, and never a more urgent one.
/// Every agent takes a wake, so a list without one, or an empty list, ends at a wake and never fails.
pub fn lowered(way: Way, has: &[Way]) -> Way {
    match way {
        Way::Wake => Way::Wake,
        w if has.contains(&w) => w,
        Way::Steer => Way::Wake,
        Way::Urgent => lowered(Way::Steer, has),
        Way::Interrupt => lowered(Way::Urgent, has),
    }
}

#[cfg(test)]
#[path = "way.test.rs"]
mod tests;
