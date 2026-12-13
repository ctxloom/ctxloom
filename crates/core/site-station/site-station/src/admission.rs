//! Who a client of the station's loopback endpoint is: the seam the gate's
//! holder admission (S7) fills. D-tls-scope: the endpoint is bound to
//! loopback alone and never exported, so a client proves a token by the
//! challenge-response handshake and the stream carries no TLS. Which
//! class a token is of is decided here, on the server, by its digest, never by
//! anything the client says. A station serves only the runs ctxloom itself
//! launched: there is no host-wide hook token, and no session ctxloom did not
//! launch (the hand-started line is paused, R-hand-started-paused).

/// The class a client's token is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Class {
    /// A per-run hook token: valid for that run's hook calls alone.
    PerRun { run: String },
}

/// A client refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denied;

/// Admits the client whose opening bytes (the first thing its handshake sent)
/// are `opening`, or refuses it. S7's is the challenge handshake over the
/// station's token digests.
pub trait Admission: Send + Sync {
    fn admit(&self, opening: &[u8]) -> Result<Class, Denied>;
}

/// The stub that stands until S7: no client is admitted, whatever it sends.
pub struct RefusesEveryone;

impl Admission for RefusesEveryone {
    fn admit(&self, _: &[u8]) -> Result<Class, Denied> {
        Err(Denied)
    }
}

#[cfg(test)]
#[path = "admission.test.rs"]
mod tests;
