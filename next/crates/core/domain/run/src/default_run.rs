//! DefaultRun: placeholder until the decisions are written.

use crate::domain::*;

#[derive(Clone, Debug, Default)]
pub struct DefaultRun;

impl Run for DefaultRun {
    fn begin_run(
        &self,
        _: &BeginRun,
        _: &Context,
    ) -> Result<BeginRunEmits<Self>, Failed<AlreadyBegun>> {
        Ok(BeginRunEmits::none())
    }
    fn post_message(
        &self,
        _: &PostMessage,
        _: &Context,
    ) -> Result<PostMessageEmits<Self>, Failed<RunIsOver>> {
        Ok(PostMessageEmits::none())
    }
    fn stop_run(
        &self,
        _: &StopRun,
        _: &Context,
    ) -> Result<StopRunEmits<Self>, Failed<Unrefusable>> {
        Ok(StopRunEmits::none())
    }
    fn record_agent_started(
        &self,
        _: &RecordAgentStarted,
        _: &Context,
    ) -> Result<RecordAgentStartedEmits, Bug> {
        Ok(RecordAgentStartedEmits::none())
    }
    fn record_turn_started(
        &self,
        _: &RecordTurnStarted,
        _: &Context,
    ) -> Result<RecordTurnStartedEmits, Bug> {
        Ok(RecordTurnStartedEmits::none())
    }
    fn record_turn_ended(
        &self,
        _: &RecordTurnEnded,
        _: &Context,
    ) -> Result<RecordTurnEndedEmits, Bug> {
        Ok(RecordTurnEndedEmits::none())
    }
    fn record_message_refused(
        &self,
        _: &RecordMessageRefused,
        _: &Context,
    ) -> Result<RecordMessageRefusedEmits, Bug> {
        Ok(RecordMessageRefusedEmits::none())
    }
    fn record_message_maybe_given(
        &self,
        _: &RecordMessageMaybeGiven,
        _: &Context,
    ) -> Result<RecordMessageMaybeGivenEmits, Bug> {
        Ok(RecordMessageMaybeGivenEmits::none())
    }
    fn record_run_over(&self, _: &RecordRunOver, _: &Context) -> Result<RecordRunOverEmits, Bug> {
        Ok(RecordRunOverEmits::none())
    }
    fn apply_run_begun(_: &mut Self, _: &RunBegun, _: &PageContext<'_>) {}
    fn apply_message_posted(_: &mut Self, _: &MessagePosted, _: &PageContext<'_>) {}
    fn apply_message_handed_over(_: &mut Self, _: &MessageHandedOver, _: &PageContext<'_>) {}
    fn apply_stop_asked(_: &mut Self, _: &StopAsked, _: &PageContext<'_>) {}
    fn apply_agent_started(_: &mut Self, _: &AgentStarted, _: &PageContext<'_>) {}
    fn apply_turn_started(_: &mut Self, _: &TurnStarted, _: &PageContext<'_>) {}
    fn apply_turn_ended(_: &mut Self, _: &TurnEnded, _: &PageContext<'_>) {}
    fn apply_message_refused(_: &mut Self, _: &MessageRefused, _: &PageContext<'_>) {}
    fn apply_message_maybe_given(_: &mut Self, _: &MessageMaybeGiven, _: &PageContext<'_>) {}
    fn apply_run_over(_: &mut Self, _: &RunOver, _: &PageContext<'_>) {}
}
