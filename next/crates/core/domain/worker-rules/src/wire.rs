use crate::Way;

impl Way {
    /// The number of this way in `words.proto` (`Urgency`): the one place where a way and its wire word meet.
    pub fn to_wire(self) -> i32 {
        match self {
            Way::Wake => 1,
            Way::Steer => 2,
            Way::Urgent => 3,
            Way::Interrupt => 4,
        }
    }

    /// The way that `words.proto` numbers `wire`. A number that names none (the unspecified one, or a newer one) is a wake, the
    /// way every agent takes, so a message is never lost for its way.
    pub fn from_wire(wire: i32) -> Way {
        match wire {
            2 => Way::Steer,
            3 => Way::Urgent,
            4 => Way::Interrupt,
            _ => Way::Wake,
        }
    }
}

#[cfg(test)]
#[path = "wire.test.rs"]
mod tests;
