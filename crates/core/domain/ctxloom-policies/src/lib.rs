//! The cross-domain policies, in their wiring crate: each policy is an anchor message of
//! `proto/ctxloom/policies/v1`, generated through `angzarr_build::policies` (its interface, its
//! sends, its adapter and registration), and implemented here. A policy reads one event and
//! sends what it owes another aggregate; each module owns one policy or one family, and the
//! generated `register_<policy>` puts it on a registry.
//!
//! [`register`] registers every policy that runs in any core. The policies that arm and
//! deliver alarms run in the daemon's core alone (owner ruling 2026-11-16: the daemon commits
//! every alarm's trigger), so each family has its own entry: [`register_ask_expiry`],
//! [`register_runs_lease`], [`register_title_retry`] and, for the scheduler's end-to-end tests,
//! [`register_dummy_alarms`].

/// The wiring layer: every policy's interface, its sends and its refusal choices.
pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/angzarr-policies.domain.rs"));
}
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
mod default_message_to_turn_policy {
    pub(crate) use crate::message_turn::MessageToTurn as DefaultMessageToTurnPolicy;
}
mod default_handed_to_turns_policy {
    pub(crate) use crate::hand_over::HandedToTurns as DefaultHandedToTurnsPolicy;
}
mod default_clears_to_queue_policy {
    pub(crate) use crate::hand_over::ClearsToQueue as DefaultClearsToQueuePolicy;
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
mod default_admission_to_child_policy {
    pub(crate) use crate::child_mint::AdmissionToChild as DefaultAdmissionToChildPolicy;
}
mod default_claim_on_admission_policy {
    pub(crate) use crate::child_mint::ClaimOnAdmission as DefaultClaimOnAdmissionPolicy;
}
mod default_mint_on_claim_policy {
    pub(crate) use crate::child_mint::MintOnClaim as DefaultMintOnClaimPolicy;
}
mod default_owner_notice_policy {
    pub(crate) use crate::owner_notice::OwnerNotice as DefaultOwnerNoticePolicy;
}
mod default_owner_turn_notice_policy {
    pub(crate) use crate::owner_notice::OwnerTurnNotice as DefaultOwnerTurnNoticePolicy;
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
mod default_arms_deadline_policy {
    pub(crate) use crate::arms_deadline::ArmsDeadline as DefaultArmsDeadlinePolicy;
}
mod default_scheduler_sessions_title_delivery_policy {
    pub(crate) use crate::delivery::SessionsTitleDelivery as DefaultSchedulerSessionsTitleDeliveryPolicy;
}
mod default_scheduler_runs_lease_delivery_policy {
    pub(crate) use crate::delivery::RunsLeaseDelivery as DefaultSchedulerRunsLeaseDeliveryPolicy;
}
mod default_scheduler_runs_ask_delivery_policy {
    pub(crate) use crate::delivery::RunsAskDelivery as DefaultSchedulerRunsAskDeliveryPolicy;
}
mod default_scheduler_dummy_delivery_policy {
    pub(crate) use crate::delivery::DummyDelivery as DefaultSchedulerDummyDeliveryPolicy;
}
/// The generated registration of every policy: `register` here registers all of them, the
/// alarm policies too, and `register_<policy>` one with an implementation of its own.
pub mod wiring {
    include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
}

mod approval_expiry;
mod arms_deadline;
mod bugs;
mod child_mint;
mod close_cascade;
mod delivery;
mod hand_over;
mod internal_close;
mod message_turn;
mod owner_notice;
mod run_end;
mod run_stop;
mod title_answer;
mod title_retry;
mod tree_announce;
mod view_open_close;
mod viewers_fanout;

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
        register_handed_to_turns_policy::<crate::default_handed_to_turns_policy::DefaultHandedToTurnsPolicy> => "handed-to-turns policy",
        register_clears_to_queue_policy::<crate::default_clears_to_queue_policy::DefaultClearsToQueuePolicy> => "clears-to-queue policy",
        register_gave_up_to_session_policy::<crate::default_gave_up_to_session_policy::DefaultGaveUpToSessionPolicy> => "gave-up policy",
        register_turn_end_to_hand_over_policy::<crate::default_turn_end_to_hand_over_policy::DefaultTurnEndToHandOverPolicy> => "turn-end hand-over policy",
        register_run_end_to_incarnation_end_policy::<crate::default_run_end_to_incarnation_end_policy::DefaultRunEndToIncarnationEndPolicy> => "run-end policy",
        register_close_cascade_policy::<crate::default_close_cascade_policy::DefaultCloseCascadePolicy> => "close-cascade policy",
        register_admission_to_child_policy::<crate::default_admission_to_child_policy::DefaultAdmissionToChildPolicy> => "child-admission policy",
        register_claim_on_admission_policy::<crate::default_claim_on_admission_policy::DefaultClaimOnAdmissionPolicy> => "child-claim policy",
        register_mint_on_claim_policy::<crate::default_mint_on_claim_policy::DefaultMintOnClaimPolicy> => "mint-on-claim policy",
        register_owner_notice_policy::<crate::default_owner_notice_policy::DefaultOwnerNoticePolicy> => "owner-notice policy",
        register_owner_turn_notice_policy::<crate::default_owner_turn_notice_policy::DefaultOwnerTurnNoticePolicy> => "owner turn-notice policy",
        register_close_stops_run_policy::<crate::default_close_stops_run_policy::DefaultCloseStopsRunPolicy> => "close-stops-run policy",
        register_open_views_policy::<crate::default_open_views_policy::DefaultOpenViewsPolicy> => "open-views policy",
        register_close_views_policy::<crate::default_close_views_policy::DefaultCloseViewsPolicy> => "close-views policy",
        register_announce_tree_change_policy::<crate::default_announce_tree_change_policy::DefaultAnnounceTreeChangePolicy> => "tree-announce policy",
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

/// Registers the delivery of the lease alarms an earlier store armed to their run, which
/// settles them as nothing: no alarm is armed for a lease now.
pub fn register_runs_lease(registry: &mut Registry) {
    register_each!(
        registry,
        register_scheduler_runs_lease_delivery_policy::<crate::default_scheduler_runs_lease_delivery_policy::DefaultSchedulerRunsLeaseDeliveryPolicy> => "lease-alarm delivery policy",
    );
}

/// Registers a titler's backoff: a retryable failure arms its retry alarm, and the alarm
/// reached is delivered to the session, which records the retry due if the failure is still
/// the one held.
pub fn register_title_retry(registry: &mut Registry) {
    register_each!(
        registry,
        register_arms_title_retry_policy::<crate::default_arms_title_retry_policy::DefaultArmsTitleRetryPolicy> => "title-retry arming policy",
        register_scheduler_sessions_title_delivery_policy::<crate::default_scheduler_sessions_title_delivery_policy::DefaultSchedulerSessionsTitleDeliveryPolicy> => "title-alarm delivery policy",
    );
}

/// Registers the test-only dummy's alarm: its deadline arms it, its close cancels it, and the
/// alarm reached is delivered to the dummy.
pub fn register_dummy_alarms(registry: &mut Registry) {
    register_each!(
        registry,
        register_arms_deadline_policy::<crate::default_arms_deadline_policy::DefaultArmsDeadlinePolicy> => "dummy deadline policy",
        register_scheduler_dummy_delivery_policy::<crate::default_scheduler_dummy_delivery_policy::DefaultSchedulerDummyDeliveryPolicy> => "dummy alarm delivery policy",
    );
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
