use std::time::Duration;

/// A moment, as the time since the Unix epoch. The core reads no clock and may not name `SystemTime`, so a moment is data
/// that comes in with a command or a fact; the adapter turns its clock's `SystemTime`, or a `Timestamp`, into one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct At(Duration);

impl At {
    pub const EPOCH: At = At(Duration::ZERO);

    pub fn from_unix(since_epoch: Duration) -> Self {
        Self(since_epoch)
    }

    pub fn since_epoch(self) -> Duration {
        self.0
    }

    /// `None` where the sum cannot be represented.
    pub fn checked_add(self, by: Duration) -> Option<At> {
        self.0.checked_add(by).map(At)
    }
}
