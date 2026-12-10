//! Who the daemon's one listener admits at its transport (design 3.6, owner
//! ruling 2026-12-09, section 14): the user's bearer, as it always has, or a
//! runner's `<run>.<token>`, judged by the runner gate. A runner's bearer is
//! its attach key, or its bootstrap token until the exchange has spent it:
//! that one buys nothing but the exchange, which the runner service makes.
//!
//! This is the transport's admission only. Each service gates every request
//! again by its own gate, so a runner's bearer reaches nothing of the user's
//! and the user's nothing of a runner's.

use std::sync::Arc;

use angzarr_coordinator::{Arrival, Credential, Gate as _};
use bearer_token::{Token, TokenDigest};
use local_serve::{BearerVerifier, Judging, Verdict};
use runs_application::RunGate;
use tonic::codegen::http::Extensions;

/// The daemon listener's bearers: the user's digest and, when the daemon
/// hosts runners, every runner the gate admits.
#[derive(Clone)]
pub struct DaemonBearers {
    user: TokenDigest,
    runners: Option<Arc<RunGate>>,
}

impl DaemonBearers {
    /// The user's bearer alone.
    pub fn user(user: TokenDigest) -> DaemonBearers {
        DaemonBearers {
            user,
            runners: None,
        }
    }

    /// The user's bearer, and every runner `gate` admits or may exchange.
    pub fn with_runners(self, gate: Arc<RunGate>) -> DaemonBearers {
        DaemonBearers {
            runners: Some(gate),
            ..self
        }
    }
}

impl BearerVerifier for DaemonBearers {
    fn verify<'a>(&'a self, bearer: &'a str) -> Judging<'a> {
        Box::pin(async move {
            let user = Token::from_text(bearer).is_ok_and(|token| self.user.matches(&token));
            if user || self.runner(bearer).await {
                Verdict::Admit(Extensions::new())
            } else {
                Verdict::Refuse
            }
        })
    }
}

impl DaemonBearers {
    /// Whether `bearer` is a runner's attach key, or its bootstrap token not
    /// yet exchanged.
    async fn runner(&self, bearer: &str) -> bool {
        let Some(gate) = &self.runners else {
            return false;
        };
        let credential = Credential::bearer(bearer.as_bytes());
        gate.identify(Arrival::Loopback, Some(&credential))
            .await
            .is_ok()
            || gate.bootstrap(&credential).await.is_ok()
    }
}

#[cfg(test)]
#[path = "bearers.test.rs"]
mod tests;
