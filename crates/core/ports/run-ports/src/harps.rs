//! The port that mints a session's harp: what a new session is named when
//! nothing names it.

/// Mints the harp a new session is named with.
pub trait SessionHarps: Send {
    /// A fresh session harp, `adjective-adjective-noun`.
    fn session_harp(&mut self) -> String;
}
