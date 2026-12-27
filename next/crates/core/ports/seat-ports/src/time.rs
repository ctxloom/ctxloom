use futures::future::BoxFuture;
use seat_rules::At;

/// Time, given in by the program.
pub trait Clock: Send + Sync {
    fn now(&self) -> At;
    /// Returns at once when `at` is not in the future.
    fn sleep_until(&self, at: At) -> BoxFuture<'_, ()>;
}

/// A named moment in the code. The name is the one a scenario holds or kills at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Moment(&'static str);

impl Moment {
    pub const fn new(name: &'static str) -> Moment {
        Moment(name)
    }
    pub const fn name(&self) -> &'static str {
        self.0
    }
}

/// Reached at a named moment. [`NoMoments`] does nothing; under `test-support` a scenario holds or kills the process there.
pub trait Moments: Send + Sync {
    fn reached(&self, moment: Moment);
}

/// What the real program passes.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoMoments;

impl Moments for NoMoments {
    fn reached(&self, _moment: Moment) {}
}
