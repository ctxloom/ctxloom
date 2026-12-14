//! The scheduler aggregate, driven through its kernel as the binary drives it
//! (`Harness`, over an in-memory store).

#![allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#![allow(
    clippy::result_large_err,
    reason = "the generated `Failed` a decision answers is not ours to box"
)]

use angzarr_embedded::markup::TypedRefusal;
use angzarr_embedded::testing::{block_on_ready, Harness, Samples};
use angzarr_embedded::v1::{Cover, FactOrigin, ReferenceBook};
use angzarr_embedded::{
    Answer, Handled, Kernel, OnRetryable, Payload, ReferenceBookExt, Registry, Rejected, Timestamp,
};
use coded_diagnostic::{Arg, Diagnostic};

use crate::{
    alarm_external_id, stream_for, AlarmArmed, AlarmCancelled, AlarmFired, ArmAlarm, CancelAlarm,
    RecordAlarmDue, SchedulerAggregate, SchedulerCommand, SchedulerEvent, SchedulerFact, Stream,
    SCHEDULER_DOMAIN,
};

fn target() -> Stream {
    Stream {
        domain: "toy".to_string(),
        root: vec![7; 16],
        edition: None,
    }
}

fn at(seconds: i64) -> Timestamp {
    Timestamp { seconds, nanos: 0 }
}

fn cover_of(target: &Stream) -> Cover {
    Cover {
        aggregate: SCHEDULER_DOMAIN.to_string(),
        root: Some(stream_for(target)),
        edition: target.edition.clone(),
    }
}

fn arm(alarm_id: &str, seconds: i64) -> ArmAlarm {
    ArmAlarm {
        target: target(),
        alarm_id: alarm_id.to_string(),
        at: at(seconds),
    }
}

fn due(alarm_id: &str, seconds: i64) -> RecordAlarmDue {
    RecordAlarmDue {
        alarm_id: alarm_id.to_string(),
        at: at(seconds),
    }
}

/// A refusal's code and args.
type Refusal = (String, Vec<(String, String)>);

/// The scheduler aggregate as the kernel runs it: its generated adapter.
type Adapter = crate::adapters::Scheduler<SchedulerAggregate>;

struct Scheduler {
    harness: Harness<Adapter>,
    /// The clock the facts are recorded at, apart from the harness's.
    facts: Samples,
}

/// The typed refusal a rejection carries, of the scheduler's refusal messages.
fn typed(rejected: &Rejected) -> TypedRefusal {
    if let Some(refusal) = rejected.refusal::<crate::AlarmIdEmpty>() {
        return TypedRefusal::of(&refusal);
    }
    let refusal = rejected
        .refusal::<crate::TargetMismatch>()
        .expect("a scheduler refusal");
    TypedRefusal::of(&refusal)
}

impl Scheduler {
    fn for_target(target: &Stream) -> Scheduler {
        Scheduler::on(cover_of(target))
    }

    fn on(cover: Cover) -> Scheduler {
        let mut registry = Registry::new();
        crate::register_scheduler(&mut registry, SchedulerAggregate::default).unwrap();
        Scheduler {
            harness: Harness::new(registry, cover).with_samples(Samples::starting_at(100)),
            facts: Samples::starting_at(100_000),
        }
    }

    fn new() -> Scheduler {
        Scheduler::for_target(&target())
    }

    /// The events a command recorded, or its refusal's code and args.
    fn command(
        &mut self,
        command: impl Into<SchedulerCommand>,
    ) -> Result<Vec<SchedulerEvent>, Refusal> {
        let before = self.harness.pages().len();
        match self.harness.when(command).handled() {
            Ok(Answer::Accepted(Handled::Applied(_))) => Ok(self.harness.pages()[before..]
                .iter()
                .map(|page| SchedulerEvent::from_any(event_any(page)).expect("an event of ours"))
                .collect()),
            Ok(Answer::Refused(rejected)) => {
                let typed = typed(&rejected);
                let rejection =
                    crate::SchedulerRejection::try_from(&typed).expect("a scheduler refusal");
                Err((
                    rejection.code().to_string(),
                    rejection
                        .args()
                        .into_iter()
                        .map(|(name, arg)| {
                            let text = match arg {
                                Arg::Str(text) => text,
                                other => format!("{other:?}"),
                            };
                            (name.to_string(), text)
                        })
                        .collect(),
                ))
            }
            other => panic!("not a rejection: {other:?}"),
        }
    }

    fn fact(&mut self, fact: RecordAlarmDue, external_id: &str) -> Handled {
        let book = fact_book(self.harness.cover().clone(), fact, external_id);
        let sampled = self.facts.next_sample();
        let kernel = Kernel::new(self.harness.registry()).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        block_on_ready(kernel.record::<Adapter, _>(self.harness.store(), book, &sampled))
            .expect("the fact is recorded")
    }

    fn pages(&self) -> usize {
        self.harness.pages().len()
    }
}

fn fact_book(cover: Cover, fact: RecordAlarmDue, external_id: &str) -> ReferenceBook {
    ReferenceBook::fact_of(
        cover,
        &SchedulerFact::from(fact),
        FactOrigin {
            external_id: external_id.to_string(),
            description: String::new(),
        },
    )
}

fn armed(alarm_id: &str, seconds: i64) -> SchedulerEvent {
    AlarmArmed {
        target: target(),
        alarm_id: alarm_id.to_string(),
        at: at(seconds),
    }
    .into()
}

fn fired(alarm_id: &str, seconds: i64) -> SchedulerEvent {
    AlarmFired {
        target: target(),
        alarm_id: alarm_id.to_string(),
        at: at(seconds),
    }
    .into()
}

fn cancelled(alarm_id: &str) -> SchedulerEvent {
    AlarmCancelled {
        alarm_id: alarm_id.to_string(),
    }
    .into()
}

/// What a command recorded, as plain values to compare.
fn shown(events: &[SchedulerEvent]) -> Vec<String> {
    events.iter().map(|e| format!("{e:?}")).collect()
}

fn same(left: &[SchedulerEvent], right: &[SchedulerEvent]) -> bool {
    shown(left) == shown(right)
}

/// Arming records the alarm and remembers its target on the stream.
#[test]
fn arm_records_the_alarm_for_its_target() {
    let mut s = Scheduler::new();
    let events = s.command(arm("deadline", 10)).unwrap();
    assert!(same(&events, &[armed("deadline", 10)]));
    assert_eq!(s.harness.state().state().target, Some(target()));
}

/// Arming for a target other than the one the stream belongs to is refused with the
/// stream and target named, and nothing is recorded.
#[test]
fn arm_addressed_to_another_targets_stream_is_refused_target_mismatch() {
    let mut other = target();
    other.root = vec![8; 16];
    // The stream is the scheduler stream for `target()`; the command names another.
    let mut s = Scheduler::new();
    let cmd = ArmAlarm {
        target: other.clone(),
        ..arm("deadline", 10)
    };
    let (code, args) = s.command(cmd).unwrap_err();
    assert_eq!(code, "scheduler-target-mismatch");
    assert_eq!(
        args,
        vec![
            (
                "stream".to_string(),
                crate::cover_text(&cover_of(&target()))
            ),
            ("target".to_string(), crate::stream_text(&other)),
        ]
    );
    assert_eq!(s.pages(), 0);
}

/// `arm` decided directly, in a stream at `cover`: an edition needs a fork
/// the kernel's store insists on, which this rule does not.
fn arm_in(cover: Cover, cmd: ArmAlarm) -> Result<Option<AlarmArmed>, String> {
    use angzarr_embedded::markup::{CommandContext, Context};
    let ctx = Context::new(at(1)).with_command(CommandContext {
        cover: Some(cover),
        ..CommandContext::default()
    });
    let decided = <SchedulerAggregate as crate::Scheduler>::arm_alarm(
        &SchedulerAggregate::default(),
        &cmd,
        &ctx,
    );
    match decided {
        Ok(crate::ArmAlarmEmits::AlarmArmed(armed)) => Ok(Some(armed)),
        Ok(crate::ArmAlarmEmits::Each(none)) if none.is_empty() => Ok(None),
        Ok(other) => panic!("not an arming: {other:?}"),
        Err(failed) => Err(match failed {
            angzarr_embedded::markup::Failed::Rejected(rejection) => {
                let typed: angzarr_embedded::markup::TypedRefusal = rejection.into();
                crate::SchedulerRejection::try_from(&typed)
                    .expect("a scheduler refusal")
                    .code()
                    .to_string()
            }
            _ => "not a refusal".to_string(),
        }),
    }
}

/// Arming a main-timeline target from a stream in an edition is refused as a target
/// mismatch.
#[test]
fn arm_in_another_edition_than_the_stream_is_refused_target_mismatch() {
    // The right root for the target, in an edition; the target is the main timeline's.
    let in_edition = Cover {
        edition: Some("what-if".to_string()),
        ..cover_of(&target())
    };
    assert_eq!(
        arm_in(in_edition, arm("deadline", 10)).unwrap_err(),
        "scheduler-target-mismatch"
    );
}

/// Arming a target in its own edition's stream is recorded.
#[test]
fn arm_in_the_targets_own_edition_is_recorded() {
    let mut edition = target();
    edition.edition = Some("what-if".to_string());
    let cmd = ArmAlarm {
        target: edition.clone(),
        ..arm("deadline", 10)
    };
    assert!(arm_in(cover_of(&edition), cmd).unwrap().is_some());
}

/// Arming with an empty alarm id is refused.
#[test]
fn arm_with_an_empty_alarm_id_is_refused() {
    let mut s = Scheduler::new();
    let (code, args) = s.command(arm("", 10)).unwrap_err();
    assert_eq!(code, "scheduler-alarm-id-empty");
    assert!(args.is_empty());
}

/// Re-arming moves the alarm, and a due fact for the old instant records nothing while
/// the new instant fires.
#[test]
fn re_arm_moves_the_alarm_and_the_old_instant_is_never_fired() {
    let mut s = Scheduler::new();
    s.command(arm("deadline", 10)).unwrap();
    let moved = s.command(arm("deadline", 20)).unwrap();
    assert!(same(&moved, &[armed("deadline", 20)]));
    let old = s.fact(due("deadline", 10), "old");
    assert!(matches!(old, Handled::Applied(r) if r.books().iter().all(|b| b.pages.is_empty())));
    assert_eq!(s.pages(), 2);
    let new = s.fact(due("deadline", 20), "new");
    assert!(matches!(new, Handled::Applied(r) if r.books().iter().any(|b| b.pages.len() == 1)));
}

/// Arming an alarm at the instant it already has records nothing.
#[test]
fn re_arm_at_the_same_instant_records_nothing() {
    let mut s = Scheduler::new();
    s.command(arm("deadline", 10)).unwrap();
    assert!(s.command(arm("deadline", 10)).unwrap().is_empty());
}

/// Re-arming an alarm at the instant it already reached records nothing, so it cannot
/// fire twice.
#[test]
fn re_arm_of_a_reached_alarm_at_its_reached_instant_records_nothing() {
    let mut s = Scheduler::new();
    s.command(arm("deadline", 10)).unwrap();
    s.fact(due("deadline", 10), "a");
    assert!(s.command(arm("deadline", 10)).unwrap().is_empty());
}

/// A reached alarm armed at a new instant is armed again.
#[test]
fn re_arm_of_a_reached_alarm_at_a_new_instant_arms_it() {
    let mut s = Scheduler::new();
    s.command(arm("deadline", 10)).unwrap();
    s.fact(due("deadline", 10), "a");
    let events = s.command(arm("deadline", 20)).unwrap();
    assert!(same(&events, &[armed("deadline", 20)]));
}

/// Moving an alarm back to an instant it already reached records nothing, since the
/// clock's fact for it exists and the alarm would otherwise sit armed forever.
#[test]
fn re_arm_back_to_an_instant_already_reached_records_nothing() {
    // Reached at 10, moved to 20, moved back to 10: the clock's fact for
    // (deadline, 10) is already recorded, so a second would only be a
    // duplicate and the alarm would sit armed for ever.
    let mut s = Scheduler::new();
    s.command(arm("deadline", 10)).unwrap();
    s.fact(due("deadline", 10), "a");
    s.command(arm("deadline", 20)).unwrap();
    assert!(s.command(arm("deadline", 10)).unwrap().is_empty());
}

/// A cancelled alarm can be armed again.
#[test]
fn re_arm_of_a_cancelled_alarm_arms_it_again() {
    let mut s = Scheduler::new();
    s.command(arm("deadline", 10)).unwrap();
    s.command(CancelAlarm {
        alarm_id: "deadline".to_string(),
    })
    .unwrap();
    let events = s.command(arm("deadline", 10)).unwrap();
    assert!(same(&events, &[armed("deadline", 10)]));
}

/// Cancelling an armed alarm records the cancellation.
#[test]
fn cancel_of_an_armed_alarm_records_it() {
    let mut s = Scheduler::new();
    s.command(arm("deadline", 10)).unwrap();
    let events = s
        .command(CancelAlarm {
            alarm_id: "deadline".to_string(),
        })
        .unwrap();
    assert!(same(&events, &[cancelled("deadline")]));
}

/// Cancelling an alarm that was never armed, is already cancelled or has been reached
/// records nothing.
#[test]
fn cancel_of_an_unarmed_alarm_records_nothing() {
    let mut s = Scheduler::new();
    let never = CancelAlarm {
        alarm_id: "deadline".to_string(),
    };
    assert!(s.command(never.clone()).unwrap().is_empty());
    s.command(arm("deadline", 10)).unwrap();
    s.command(never.clone()).unwrap();
    assert!(
        s.command(never.clone()).unwrap().is_empty(),
        "cancelled already"
    );
    s.command(arm("deadline", 10)).unwrap();
    s.fact(due("deadline", 10), "a");
    assert!(s.command(never).unwrap().is_empty(), "reached");
}

/// A due fact at the armed instant records the alarm as fired.
#[test]
fn alarm_due_at_the_armed_instant_records_alarm_fired() {
    let mut s = Scheduler::new();
    s.command(arm("deadline", 10)).unwrap();
    s.fact(due("deadline", 10), "a");
    let pages = s.harness.pages();
    let event = SchedulerEvent::from_any(event_any(&pages[1])).unwrap();
    assert!(same(&[event], &[fired("deadline", 10)]));
}

/// A due fact for an alarm that was never armed, was moved, was cancelled or already
/// fired records nothing.
#[test]
fn alarm_due_for_a_moved_cancelled_or_reached_alarm_records_nothing() {
    let mut s = Scheduler::new();
    // Never armed.
    s.fact(due("deadline", 10), "never");
    assert_eq!(s.pages(), 0);
    s.command(arm("deadline", 10)).unwrap();
    // Moved.
    s.fact(due("deadline", 11), "moved");
    assert_eq!(s.pages(), 1);
    // Reached: a second, distinct fact for the same instant.
    s.fact(due("deadline", 10), "first");
    assert_eq!(s.pages(), 2);
    s.fact(due("deadline", 10), "second");
    assert_eq!(s.pages(), 2);
    // Cancelled.
    s.command(arm("other", 30)).unwrap();
    s.command(CancelAlarm {
        alarm_id: "other".to_string(),
    })
    .unwrap();
    let before = s.pages();
    s.fact(due("other", 30), "cancelled");
    assert_eq!(s.pages(), before);
}

/// A resend of the same clock fact under its external id is a DUPLICATE.
#[test]
fn a_resent_alarm_due_is_duplicate() {
    let mut s = Scheduler::new();
    s.command(arm("deadline", 10)).unwrap();
    let id = alarm_external_id(&target(), "deadline", &at(10));
    assert!(matches!(
        s.fact(due("deadline", 10), &id),
        Handled::Applied(_)
    ));
    assert!(matches!(
        s.fact(due("deadline", 10), &id),
        Handled::Duplicate(..)
    ));
    assert_eq!(s.pages(), 2);
}

/// The domain event a page carries.
fn event_any(page: &angzarr_embedded::v1::EventPage) -> &angzarr_embedded::Any {
    match &page.body {
        Some(angzarr_embedded::v1::event_page::Body::Event(event)) => event,
        other => panic!("not a domain event: {other:?}"),
    }
}

/// Every part of the folded stream survives its anchor: the target, armed, cancelled
/// and reached alarms with their instants.
#[test]
fn a_stream_with_alarms_in_every_condition_is_the_stream_its_anchor_restores() {
    let state = crate::SchedulerState {
        target: Some(target()),
        alarms: [
            (
                "armed".to_string(),
                crate::AlarmState {
                    armed: Some(at(30)),
                    reached: [(10, 0), (20, 7)].into(),
                },
            ),
            ("cancelled".to_string(), crate::AlarmState::default()),
        ]
        .into(),
    };
    let restored = crate::aggregate::state_of(crate::aggregate::anchor_of(&state));
    assert_eq!(restored, state);
    let empty = crate::SchedulerState::default();
    assert_eq!(
        crate::aggregate::state_of(crate::aggregate::anchor_of(&empty)),
        empty
    );
}

/// Restoring a snapshot of a folded stream yields the stream the fold made.
#[test]
fn a_stream_restored_from_its_snapshot_is_the_stream_the_fold_made() {
    let mut s = Scheduler::new();
    s.command(arm("a", 10)).unwrap();
    s.command(arm("b", 40)).unwrap();
    s.fact(due("a", 10), "reached");
    let folded = s.harness.state();
    assert_eq!(folded.state().alarms.len(), 2);
    let anchor = crate::Scheduler::snapshot(&folded.0).expect("a stream offers a snapshot");
    let mut restored = SchedulerAggregate::default();
    crate::Scheduler::restore(&mut restored, anchor).unwrap();
    assert_eq!(restored.state(), folded.state());
}
