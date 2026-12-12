//! The cross-domain policies. Each module owns one policy (or one family) and
//! its `register`; `register` here calls them all, so a policy slice edits its
//! own module and never this file.

mod approval_expiry;
mod child_mint;
mod close_cascade;
mod distill_answer;
mod internal_close;
mod message_turn;
mod owner_notice;
mod run_end;
mod run_stop;
mod title_answer;
mod tree_announce;
mod view_open_close;
mod viewers_fanout;

use angzarr_embedded::Registry;

/// Registers the ask-expiry policy, which arms and cancels an ask's alarm with
/// the scheduler. It is the daemon's alone (owner ruling 2026-11-16: the daemon
/// commits every alarm's trigger), so [`register`] leaves it out and the
/// daemon's alarm consumers register it.
pub use approval_expiry::register as register_ask_expiry;

/// Registers every cross-domain policy on `registry`.
pub fn register(registry: &mut Registry) {
    message_turn::register(registry);
    run_end::register(registry);
    close_cascade::register(registry);
    child_mint::register(registry);
    owner_notice::register(registry);
    run_stop::register(registry);
    view_open_close::register(registry);
    tree_announce::register(registry);
    viewers_fanout::register(registry);
    title_answer::register(registry);
    distill_answer::register(registry);
    internal_close::register(registry);
}

#[cfg(test)]
mod tests;
