//! The run's turn gate (S-b): turns keyed by the session's messages. One turn
//! is in flight at a time; a steer, urgent or interrupt may be queued while one
//! is, and acts on it, once; a wake queues behind the open turn (no hand is
//! refused for one), and the feed gates on the oldest open item.

#[cfg(test)]
#[path = "turns.test.rs"]
mod tests;
