use futures::future::BoxFuture;
use worker_rules::At;

/// Time, given in by the program.
pub trait Clock: Send + Sync {
    fn now(&self) -> At;
    /// Returns at once when `at` is not in the future.
    fn sleep_until(&self, at: At) -> BoxFuture<'_, ()>;
}

/// A named moment in the code. The name is the one a scenario holds or kills at.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Moment(std::borrow::Cow<'static, str>);

impl Moment {
    pub const fn new(name: &'static str) -> Moment {
        Moment(std::borrow::Cow::Borrowed(name))
    }

    /// A moment of one worker's own: the name has the worker in it (`runner-WORKER-end-recorded`), so that two workers do not meet at one.
    pub fn of_worker(worker: &str, what: &str) -> Moment {
        Moment(std::borrow::Cow::Owned(format!("runner-{worker}-{what}")))
    }

    pub fn name(&self) -> &str {
        &self.0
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
