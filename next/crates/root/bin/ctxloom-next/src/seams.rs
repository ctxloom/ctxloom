//! What a test may replace in the program: its clock, its named moments and what its nats-server must be. The real program
//! has the machine's clock, moments that do nothing and the pinned nats-server.
//!
//! Behind the program's `test-support` feature, and only when the environment names a test home, the clock is the one that
//! every process of that home shares and the moments are those a scenario holds or kills at. A build without the feature
//! does not hold the name of that variable at all. In a test home the nats-server is judged by its version alone, so that a
//! stand-in that ends at once can be the bus.

use std::sync::Arc;

use process_env::EnvSnapshot;
use worker_bus::Expected;
use worker_host::SystemClock;
use worker_ports::{Clock, Moments, NoMoments};

use crate::error::Failure;

/// The machine's own time zone, as the person's times are told in it. Read once, where the seams are made.
struct SystemZone(jiff::tz::TimeZone);

impl worker_cli::Zone for SystemZone {
    fn offset_seconds(&self, unix_seconds: i64) -> i32 {
        jiff::Timestamp::from_second(unix_seconds).map_or(0, |t| self.0.to_offset(t).seconds())
    }
}

/// The names of a test home, as the daemon asks for them.
#[cfg(feature = "test-support")]
struct TestHomeNames(worker_test_support::TestNames);

#[cfg(feature = "test-support")]
impl worker_ports::outside::WorkerNames for TestHomeNames {
    fn make(&self, _: &[u8], taken: &dyn Fn(&str) -> bool) -> Option<String> {
        self.0.next(taken)
    }
}

/// An ending that cannot end the processes that a test home names: for a process that runs where ctxloom cannot reach it (another
/// user's, a container whose runtime does not answer), which a test cannot make for real. A file named by the process's number in the
/// folder `cannot-end` of the home says so.
#[cfg(feature = "test-support")]
struct CannotEndWhereTold {
    inner: Arc<dyn worker_ports::Ending>,
    home: std::path::PathBuf,
}

#[cfg(feature = "test-support")]
impl worker_ports::Ending for CannotEndWhereTold {
    fn identify(&self, pid: u32) -> Result<worker_ports::Process, worker_ports::CannotIdentify> {
        self.inner.identify(pid)
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test's seam: it looks at a file of the test home, and is in no build that is given to anybody"
    )]
    fn end(
        &self,
        left: &worker_ports::Process,
        grace: std::time::Duration,
    ) -> Result<worker_ports::Ended, worker_ports::CannotEnd> {
        if self
            .home
            .join("cannot-end")
            .join(left.pid.to_string())
            .exists()
        {
            return Err(worker_ports::CannotEnd {
                pid: left.pid,
                ext_err_txt: "it runs where ctxloom cannot reach it".to_owned(),
            });
        }
        self.inner.end(left, grace)
    }

    fn end_started(&self, pid: u32) -> Result<worker_ports::Ended, worker_ports::CannotEnd> {
        self.inner.end_started(pid)
    }
}

#[derive(Clone)]
pub struct Seams {
    /// The zone of the person's times. A test gives one: the system's follows `TZ`, and the home of a test sets it.
    pub zone: Arc<dyn worker_cli::Zone>,
    pub clock: Arc<dyn Clock>,
    pub moments: Arc<dyn Moments>,
    /// What the nats-server must be: the pin of the install.
    pub nats: Expected,
    /// The nats-server a test home runs as the bus, in place of the one beside the program: `None` in the real program.
    pub nats_server: Option<std::path::PathBuf>,
    /// The names a test home gives its workers, in place of the daemon's own: `None` in the real program.
    #[cfg(feature = "test-support")]
    pub test_names: Option<worker_test_support::TestNames>,
    /// More for the environment of an agent that a runner starts: empty in the real program; a test home names itself here.
    pub agent_env: std::collections::BTreeMap<String, String>,
    /// The test home, when the program runs in one: `None` in the real program.
    #[cfg(feature = "test-support")]
    test_home: Option<std::path::PathBuf>,
}

impl Seams {
    /// The machine's clock, and moments that do nothing.
    pub fn real() -> Seams {
        Seams {
            zone: Arc::new(SystemZone(jiff::tz::TimeZone::system())),
            clock: Arc::new(SystemClock),
            moments: Arc::new(NoMoments),
            nats: Expected::pinned(),
            nats_server: None,
            #[cfg(feature = "test-support")]
            test_names: None,
            agent_env: std::collections::BTreeMap::new(),
            #[cfg(feature = "test-support")]
            test_home: None,
        }
    }

    /// What ends the agents that a run leaves: `ending` itself in the real program; in a test home, one that cannot end what the home
    /// says is out of its reach.
    #[allow(
        clippy::unused_self,
        reason = "one signature, with and without the test feature"
    )]
    pub fn ending(&self, ending: Arc<dyn worker_ports::Ending>) -> Arc<dyn worker_ports::Ending> {
        #[cfg(feature = "test-support")]
        if let Some(home) = &self.test_home {
            return Arc::new(CannotEndWhereTold {
                inner: ending,
                home: home.clone(),
            });
        }
        ending
    }

    /// Where the daemon's workers get their names: its own, unless a test home gives them.
    pub fn names(&self) -> Arc<dyn worker_ports::outside::WorkerNames> {
        #[cfg(feature = "test-support")]
        if let Some(names) = &self.test_names {
            return Arc::new(TestHomeNames(names.clone()));
        }
        Arc::new(worker_ports::outside::OwnNames)
    }

    /// The seams of the program started in `env`.
    #[cfg(not(feature = "test-support"))]
    #[allow(
        clippy::unnecessary_wraps,
        reason = "one signature, with and without the feature"
    )]
    pub fn of(_env: &EnvSnapshot) -> Result<Seams, Failure> {
        Ok(Seams::real())
    }

    /// The seams of the program started in `env`: those of the test home it names, when it names one.
    #[cfg(feature = "test-support")]
    pub fn of(env: &EnvSnapshot) -> Result<Seams, Failure> {
        use crate::error::{boxed, NextError};
        let Some(home) = env.non_empty(worker_test_support::TEST_HOME_VARIABLE) else {
            return Ok(Seams::real());
        };
        let home = std::path::Path::new(home);
        // The version this process speaks: the home's, as it stands now. A process that runs goes on with the one it began with.
        if let Some(version) = worker_test_support::protocol_of(home) {
            runner_wire::speak(version);
        }
        let failed = |e: std::io::Error| {
            boxed(NextError::TestHome {
                path: home.display().to_string(),
                ext_err_txt: e.to_string(),
            })
        };
        Ok(Seams {
            zone: Seams::real().zone,
            clock: Arc::new(worker_test_support::SharedClock::open(home).map_err(failed)?),
            moments: Arc::new(worker_test_support::TestMoments::open(home).map_err(failed)?),
            // A test home runs a stand-in nats-server: the version the pin names is judged, its file's checksum is not.
            nats: Expected {
                sha256: None,
                ..Expected::pinned()
            },
            nats_server: env
                .non_empty(worker_test_support::NATS_SERVER_VARIABLE)
                .map(std::path::PathBuf::from),
            test_names: Some(worker_test_support::TestNames::open(home)),
            agent_env: std::collections::BTreeMap::from([(
                worker_test_support::TEST_HOME_VARIABLE.to_owned(),
                home.display().to_string(),
            )]),
            test_home: Some(home.to_path_buf()),
        })
    }
}

#[cfg(all(test, feature = "test-support"))]
#[path = "seams.test.rs"]
mod tests;

/// The program that a person gets speaks the one protocol it has, whatever a test home or an environment says: no call can tell it
/// another. (A build with the test feature has the call, and its tests are in `seams.test.rs`.)
#[cfg(all(test, not(feature = "test-support")))]
mod real_speaks_one {
    use super::*;

    #[test]
    fn a_program_without_the_test_feature_speaks_its_own_protocol_whatever_a_home_says() {
        let env = EnvSnapshot::from_process();
        Seams::of(&env).unwrap();
        assert_eq!(runner_wire::spoken(), runner_wire::PROTOCOL);
    }
}
