//! The cross-domain policies, in their wiring crate: each policy is an anchor message of
//! `proto/ctxloom/policies/v1`, generated through `angzarr_build::policies` (its interface, its
//! sends, its adapter and registration), and implemented here. A policy reads one event and
//! sends what it owes another aggregate; each module owns one policy or one family, and the
//! generated `register_<policy>` puts it on a registry.
//!
//! [`register`] registers every policy that runs in any core. The policies that arm and
//! deliver alarms run in the daemon's core alone (owner ruling 2026-11-16: the daemon commits
//! every alarm's trigger), so each family has its own entry: [`register_ask_expiry`], [`register_title_retry`], [`register_owed_lease`] and
//! [`register_title_handed`]. The test-only dummy's alarm policies
//! are not here: `scheduler-fixture-wiring` holds them, so production depends on no fixture.

/// The wiring layer: every policy's interface, its sends and its refusal choices.
pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/angzarr-policies.domain.rs"));
}
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
mod default_message_to_turn_policy {
    pub(crate) use crate::message_turn::MessageToTurn as DefaultMessageToTurnPolicy;
}
mod default_handed_over_policy {
    pub(crate) use crate::hand_over::HandedOverToRun as DefaultHandedOverPolicy;
}
mod default_gave_up_to_session_policy {
    pub(crate) use crate::hand_over::GaveUpToSession as DefaultGaveUpToSessionPolicy;
}
mod default_turn_end_to_hand_over_policy {
    pub(crate) use crate::hand_over::TurnEndToHandOver as DefaultTurnEndToHandOverPolicy;
}
mod default_run_end_to_incarnation_end_policy {
    pub(crate) use crate::run_end::RunEndToIncarnationEnd as DefaultRunEndToIncarnationEndPolicy;
}
mod default_close_cascade_policy {
    pub(crate) use crate::close_cascade::CloseCascade as DefaultCloseCascadePolicy;
}
mod default_mint_on_admission_policy {
    pub(crate) use crate::child_mint::MintOnAdmission as DefaultMintOnAdmissionPolicy;
}
mod default_owner_notice_policy {
    pub(crate) use crate::owner_notice::OwnerNotice as DefaultOwnerNoticePolicy;
}
mod default_rehost_given_up_notice_policy {
    pub(crate) use crate::owner_notice::RehostGivenUpNotice as DefaultRehostGivenUpNoticePolicy;
}
mod default_owner_turn_notice_policy {
    pub(crate) use crate::owner_notice::OwnerTurnNotice as DefaultOwnerTurnNoticePolicy;
}
mod default_merged_interrupt_notice_policy {
    pub(crate) use crate::owner_notice::MergedInterruptNotice as DefaultMergedInterruptNoticePolicy;
}
mod default_undeliverable_notice_policy {
    pub(crate) use crate::owner_notice::UndeliverableNotice as DefaultUndeliverableNoticePolicy;
}
mod default_close_stops_run_policy {
    pub(crate) use crate::run_stop::CloseStopsRun as DefaultCloseStopsRunPolicy;
}
mod default_open_views_policy {
    pub(crate) use crate::view_open_close::OpenViews as DefaultOpenViewsPolicy;
}
mod default_close_views_policy {
    pub(crate) use crate::view_open_close::CloseViews as DefaultCloseViewsPolicy;
}
mod default_announce_tree_change_policy {
    pub(crate) use crate::tree_announce::AnnounceTreeChange as DefaultAnnounceTreeChangePolicy;
}
mod default_announce_trust_change_policy {
    pub(crate) use crate::trust_announce::AnnounceTrustChange as DefaultAnnounceTrustChangePolicy;
}
mod default_fan_out_to_viewers_policy {
    pub(crate) use crate::viewers_fanout::FanOutToViewers as DefaultFanOutToViewersPolicy;
}
mod default_title_answer_policy {
    pub(crate) use crate::title_answer::TitleAnswer as DefaultTitleAnswerPolicy;
}
mod default_internal_close_policy {
    pub(crate) use crate::internal_close::InternalClose as DefaultInternalClosePolicy;
}
mod default_arms_expiry_policy {
    pub(crate) use crate::approval_expiry::ArmsExpiry as DefaultArmsExpiryPolicy;
}
mod default_arms_title_retry_policy {
    pub(crate) use crate::title_retry::ArmsTitleRetryOnFailure as DefaultArmsTitleRetryPolicy;
}
mod default_owed_lease_policy {
    pub(crate) use crate::owed_lease::OwedLease as DefaultOwedLeasePolicy;
}
mod default_scheduler_sessions_owed_delivery_policy {
    pub(crate) use crate::owed_lease::SessionsOwedDelivery as DefaultSchedulerSessionsOwedDeliveryPolicy;
}
mod default_title_handed_policy {
    pub(crate) use crate::title_handed::TitleHanded as DefaultTitleHandedPolicy;
}
mod default_scheduler_sessions_title_handed_delivery_policy {
    pub(crate) use crate::title_handed::SessionsTitleHandedDelivery as DefaultSchedulerSessionsTitleHandedDeliveryPolicy;
}
mod default_scheduler_runs_ask_delivery_policy {
    pub(crate) use crate::delivery::RunsAskDelivery as DefaultSchedulerRunsAskDeliveryPolicy;
}
/// The generated registration of every policy: `register` here registers all of them, the
/// alarm policies too, and `register_<policy>` one with an implementation of its own.
pub mod wiring {
    include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
}

mod approval_expiry;
mod bugs;
mod child_mint;
mod close_cascade;
mod delivery;
mod hand_over;
mod internal_close;
mod message_turn;
mod owed_lease;
mod owner_notice;
mod run_end;
mod run_stop;
mod title_answer;
mod title_handed;
mod title_retry;
mod tree_announce;
mod trust_announce;
mod view_open_close;
mod viewers_fanout;

#[cfg(any(test, feature = "test-support"))]
pub use bugs::diagnostic_samples;
pub use bugs::EN_US;
pub use internal_close::DISTILLED;

use angzarr_embedded::Registry;

/// Registers each named policy with its first implementation, once.
macro_rules! register_each {
    ($registry:expr, $($register:ident :: <$default:path> => $what:literal),+ $(,)?) => {
        $(
            wiring::$register::<$default>($registry, Default::default())
                .expect(concat!("the ", $what, " registers once"));
        )+
    };
}

/// Registers every cross-domain policy that is not an alarm's, on `registry`.
pub fn register(registry: &mut Registry) {
    register_each!(
        registry,
        register_message_to_turn_policy::<crate::default_message_to_turn_policy::DefaultMessageToTurnPolicy> => "message-to-turn policy",
        register_handed_over_policy::<crate::default_handed_over_policy::DefaultHandedOverPolicy> => "handed-over policy",
        register_gave_up_to_session_policy::<crate::default_gave_up_to_session_policy::DefaultGaveUpToSessionPolicy> => "gave-up policy",
        register_turn_end_to_hand_over_policy::<crate::default_turn_end_to_hand_over_policy::DefaultTurnEndToHandOverPolicy> => "turn-end hand-over policy",
        register_run_end_to_incarnation_end_policy::<crate::default_run_end_to_incarnation_end_policy::DefaultRunEndToIncarnationEndPolicy> => "run-end policy",
        register_close_cascade_policy::<crate::default_close_cascade_policy::DefaultCloseCascadePolicy> => "close-cascade policy",
        register_mint_on_admission_policy::<crate::default_mint_on_admission_policy::DefaultMintOnAdmissionPolicy> => "mint-on-admission policy",
        register_owner_notice_policy::<crate::default_owner_notice_policy::DefaultOwnerNoticePolicy> => "owner-notice policy",
        register_rehost_given_up_notice_policy::<crate::default_rehost_given_up_notice_policy::DefaultRehostGivenUpNoticePolicy> => "rehost-given-up notice policy",
        register_owner_turn_notice_policy::<crate::default_owner_turn_notice_policy::DefaultOwnerTurnNoticePolicy> => "owner turn-notice policy",
        register_merged_interrupt_notice_policy::<crate::default_merged_interrupt_notice_policy::DefaultMergedInterruptNoticePolicy> => "merged-interrupt notice policy",
        register_undeliverable_notice_policy::<crate::default_undeliverable_notice_policy::DefaultUndeliverableNoticePolicy> => "undeliverable notice policy",
        register_close_stops_run_policy::<crate::default_close_stops_run_policy::DefaultCloseStopsRunPolicy> => "close-stops-run policy",
        register_open_views_policy::<crate::default_open_views_policy::DefaultOpenViewsPolicy> => "open-views policy",
        register_close_views_policy::<crate::default_close_views_policy::DefaultCloseViewsPolicy> => "close-views policy",
        register_announce_tree_change_policy::<crate::default_announce_tree_change_policy::DefaultAnnounceTreeChangePolicy> => "tree-announce policy",
        register_announce_trust_change_policy::<crate::default_announce_trust_change_policy::DefaultAnnounceTrustChangePolicy> => "trust-announce policy",
        register_fan_out_to_viewers_policy::<crate::default_fan_out_to_viewers_policy::DefaultFanOutToViewersPolicy> => "viewers fan-out policy",
        register_title_answer_policy::<crate::default_title_answer_policy::DefaultTitleAnswerPolicy> => "title-answer policy",
        register_internal_close_policy::<crate::default_internal_close_policy::DefaultInternalClosePolicy> => "internal-close policy",
    );
}

/// Registers a run's ask expiry: an ask arms its alarm for its time, its answer or withdrawal
/// cancels it, and the alarm reached is delivered to the run, which expires the ask if it
/// still waits.
pub fn register_ask_expiry(registry: &mut Registry) {
    register_each!(
        registry,
        register_arms_expiry_policy::<crate::default_arms_expiry_policy::DefaultArmsExpiryPolicy> => "ask-expiry policy",
        register_scheduler_runs_ask_delivery_policy::<crate::default_scheduler_runs_ask_delivery_policy::DefaultSchedulerRunsAskDeliveryPolicy> => "ask-alarm delivery policy",
    );
}

/// Registers a titler's backoff: a retryable failure arms its retry alarm, whose firing wakes
/// the daemon's round.
pub fn register_title_retry(registry: &mut Registry) {
    register_each!(
        registry,
        register_arms_title_retry_policy::<crate::default_arms_title_retry_policy::DefaultArmsTitleRetryPolicy> => "title-retry arming policy",
    );
}

/// Registers the owed incarnation's lease: an incarnation owed arms its alarm, the run's lease
/// taken cancels it, and the alarm fired ends the incarnation `orphaned`.
pub fn register_owed_lease(registry: &mut Registry) {
    register_each!(
        registry,
        register_owed_lease_policy::<crate::default_owed_lease_policy::DefaultOwedLeasePolicy> => "owed-lease policy",
        register_scheduler_sessions_owed_delivery_policy::<crate::default_scheduler_sessions_owed_delivery_policy::DefaultSchedulerSessionsOwedDeliveryPolicy> => "owed-lease delivery policy",
    );
}

/// Registers a handed titler launch's alarm: a launch handed arms it, the run enqueued for the
/// attempt cancels it, and the alarm fired records the attempt as a lost launch, a failed
/// attempt the title's retry follows.
pub fn register_title_handed(registry: &mut Registry) {
    register_each!(
        registry,
        register_title_handed_policy::<crate::default_title_handed_policy::DefaultTitleHandedPolicy> => "title-handed policy",
        register_scheduler_sessions_title_handed_delivery_policy::<crate::default_scheduler_sessions_title_handed_delivery_policy::DefaultSchedulerSessionsTitleHandedDeliveryPolicy> => "title-handed delivery policy",
    );
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
