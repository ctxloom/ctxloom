//! local-serve's gate over the runners' door reads the header and asks [`RunVerifier`], which asks [`RunKeys::identify`]; angzarr's gate
//! for a run's own stream is [`crate::SessionGate`], given the same bearer and the same judgement.

use local_serve::{BearerVerifier, Judging, Verdict};
use tonic::codegen::http::Extensions;

use crate::keys::RunKeys;

/// local-serve's judgement: a key of a live run is admitted, and the request carries who it names ([`crate::RunCaller`]).
pub struct RunVerifier(pub RunKeys);

impl BearerVerifier for RunVerifier {
    fn verify<'a>(&'a self, bearer: &'a str) -> Judging<'a> {
        let verdict = match self.0.identify(bearer) {
            Some(caller) => {
                let mut extensions = Extensions::new();
                extensions.insert(caller);
                Verdict::Admit(extensions)
            }
            None => Verdict::Refuse,
        };
        Box::pin(std::future::ready(verdict))
    }
}
