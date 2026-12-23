//! How long a child that keeps failing is retried before it is given up: the
//! user's setting, read each time a retry is asked for, so an edit takes
//! effect without a restart and applies to a streak already running.
//!
//! The session reads no configuration: the limit rides on `RehostSession` as
//! evidence, set here by the code that asks for the retry.

use std::time::Duration;

use crate::idle::{non_zero_span, IdleConfigError};

/// The configuration key that sets the limit.
pub const KEY: &str = "child_retry_give_up";

const OFF: &str = "off";

/// Why the key's text was not taken.
pub mod errmsg {
    pub const ZERO: &str =
        "is zero: a zero limit would give up at the first failure; use off for no time limit";
}

/// The limit a text sets: unset is the default of 24 hours, `off` is none
/// (the child is never given up for time; the hourly budget still holds), and
/// anything else is a span that is not zero. A text that is no span is
/// refused by the key's name: no retry is asked on a guess.
pub fn parse(text: Option<&str>) -> Result<Option<Duration>, IdleConfigError> {
    match text {
        None => Ok(Some(Duration::from_secs(
            sessions::DEFAULT_RETRY_GIVE_UP_SECONDS.unsigned_abs(),
        ))),
        Some(OFF) => Ok(None),
        Some(text) => non_zero_span(KEY, text, errmsg::ZERO).map(Some),
    }
}

/// Where the limit is read from, each retry: the layered configuration.
pub trait RetryConfig: Send {
    /// The limit now in force, none for no time limit; the reason it cannot be
    /// read, said as is.
    fn give_up_after(&mut self) -> Result<Option<Duration>, String>;
}

/// The retry's own state: where its limit comes from, and the refusal of the
/// last read so a configuration that cannot be read is not read again each
/// round.
#[derive(Default)]
pub(crate) struct RetryWatch {
    pub(crate) config: Option<Box<dyn RetryConfig>>,
    refused: Option<(Duration, String)>,
}

/// How long a refusal stands before the configuration is read again.
const LOOK_AGAIN: Duration = Duration::from_secs(60);

impl RetryWatch {
    /// The limit to send with a retry, in seconds as `RehostSession` carries it (0: none), or
    /// the refusal when the configuration cannot be read: `at` is the daemon's clock now. None
    /// where no configuration is wired: the session's default holds.
    pub(crate) fn evidence(&mut self, at: Option<Duration>) -> Result<Option<u64>, Refused> {
        let Some(config) = self.config.as_mut() else {
            return Ok(None);
        };
        if let (Some((since, _)), Some(at)) = (&self.refused, at) {
            if at < *since + LOOK_AGAIN {
                return Err(Refused::Standing);
            }
        }
        match config.give_up_after() {
            Ok(limit) => {
                self.refused = None;
                Ok(Some(limit.map_or(0, |limit| limit.as_secs())))
            }
            Err(why) => {
                let new = self.refused.as_ref().is_none_or(|(_, held)| *held != why);
                self.refused = Some((at.unwrap_or_default(), why.clone()));
                Err(if new {
                    Refused::New(why)
                } else {
                    Refused::Standing
                })
            }
        }
    }
}

/// A configuration that cannot be read.
pub(crate) enum Refused {
    /// Not said yet.
    New(String),
    /// Said already.
    Standing,
}

#[cfg(test)]
#[path = "give_up.test.rs"]
mod tests;
