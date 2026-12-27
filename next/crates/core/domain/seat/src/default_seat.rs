//! DefaultSeat: the state of a seat and its generated interface, which only delegates.

use angzarr_embedded::Timestamp;
use seat_rules::{Mailbox, MessageId, Patience};

use crate::domain::*;

/// The run that the seat wished last: the only one whose reports count.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Live {
    pub id: String,
    pub since: Timestamp,
    pub connected: bool,
    /// Its end was recorded; what it still reports is late.
    pub ended: bool,
}

/// What the seat waits for in order to do the next thing by itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Due {
    /// A new run, at this moment.
    Restart { at: Timestamp },
    /// Giving up, at this moment: a try that would fall at or after it is no try.
    GiveUp { at: Timestamp },
}

/// The crashes in a row, since the last turn that was answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Streak {
    pub first: Option<Timestamp>,
    pub tries: u32,
}

#[derive(Clone, Debug, Default)]
pub struct DefaultSeat {
    pub(crate) opened: bool,
    pub(crate) name: String,
    pub(crate) kind: Option<Kind>,
    pub(crate) orchestrator: String,
    pub(crate) worktree: Option<Worktree>,
    pub(crate) conversation: String,
    pub(crate) run: Option<Live>,
    /// Runs wished so far: the alarm makes the id of the next one from it.
    pub(crate) runs: u32,
    pub(crate) mail: Mailbox,
    /// What a crash gave back, until a run is wished that is given it.
    pub(crate) again: Vec<MessageId>,
    pub(crate) stopped: bool,
    pub(crate) closing: bool,
    pub(crate) closed: bool,
    /// The stop that is waited for: its run and the moment it is ended by force.
    pub(crate) stop_by: Option<(String, Timestamp)>,
    pub(crate) streak: Streak,
    /// When the last run ended, which is when a crash of it counts from.
    pub(crate) ended_at: Option<Timestamp>,
    pub(crate) due: Option<Due>,
    pub(crate) given_up: bool,
    pub(crate) patience: Patience,
}

impl Seat for DefaultSeat {
    fn open_seat(
        &self,
        _: &OpenSeat,
        _: &Context,
    ) -> Result<OpenSeatEmits<Self>, Failed<OpenSeatRefuses>> {
        Ok(OpenSeatEmits::none())
    }
    fn resume_seat(
        &self,
        _: &ResumeSeat,
        _: &Context,
    ) -> Result<ResumeSeatEmits<Self>, Failed<ResumeSeatRefuses>> {
        Ok(ResumeSeatEmits::none())
    }
    fn send_to_seat(
        &self,
        _: &SendToSeat,
        _: &Context,
    ) -> Result<SendToSeatEmits<Self>, Failed<SendToSeatRefuses>> {
        Ok(SendToSeatEmits::none())
    }
    fn stop_seat(
        &self,
        _: &StopSeat,
        _: &Context,
    ) -> Result<StopSeatEmits<Self>, Failed<StopSeatRefuses>> {
        Ok(StopSeatEmits::none())
    }
    fn close_seat(
        &self,
        _: &CloseSeat,
        _: &Context,
    ) -> Result<CloseSeatEmits<Self>, Failed<CloseSeatRefuses>> {
        Ok(CloseSeatEmits::none())
    }
    fn record_runner_connected(
        &self,
        _: &RecordRunnerConnected,
        _: &Context,
    ) -> Result<RecordRunnerConnectedEmits, Bug> {
        Ok(RecordRunnerConnectedEmits::none())
    }
    fn record_handed_over(
        &self,
        _: &RecordHandedOver,
        _: &Context,
    ) -> Result<RecordHandedOverEmits, Bug> {
        Ok(RecordHandedOverEmits::none())
    }
    fn record_turn_done(
        &self,
        _: &RecordTurnDone,
        _: &Context,
    ) -> Result<RecordTurnDoneEmits, Bug> {
        Ok(RecordTurnDoneEmits::none())
    }
    fn record_run_ended(
        &self,
        _: &RecordRunEnded,
        _: &Context,
    ) -> Result<RecordRunEndedEmits, Bug> {
        Ok(RecordRunEndedEmits::none())
    }
    fn record_not_posted(
        &self,
        _: &RecordNotPosted,
        _: &Context,
    ) -> Result<RecordNotPostedEmits, Bug> {
        Ok(RecordNotPostedEmits::none())
    }
    fn record_runner_gone(
        &self,
        _: &RecordRunnerGone,
        _: &Context,
    ) -> Result<RecordRunnerGoneEmits, Bug> {
        Ok(RecordRunnerGoneEmits::none())
    }
    fn record_alarm(&self, _: &RecordAlarm, _: &Context) -> Result<SeatRecordAlarmEmits, Bug> {
        Ok(SeatRecordAlarmEmits::none())
    }

    fn apply_seat_opened(_: &mut Self, _: &SeatOpened, _: &PageContext<'_>) {}
    fn apply_message_accepted(_: &mut Self, _: &MessageAccepted, _: &PageContext<'_>) {}
    fn apply_run_wished(_: &mut Self, _: &RunWished, _: &PageContext<'_>) {}
    fn apply_times_set(_: &mut Self, _: &TimesSet, _: &PageContext<'_>) {}
    fn apply_post_wished(_: &mut Self, _: &PostWished, _: &PageContext<'_>) {}
    fn apply_stop_wished(_: &mut Self, _: &StopWished, _: &PageContext<'_>) {}
    fn apply_stop_overdue(_: &mut Self, _: &StopOverdue, _: &PageContext<'_>) {}
    fn apply_seat_stopped(_: &mut Self, _: &SeatStopped, _: &PageContext<'_>) {}
    fn apply_close_asked(_: &mut Self, _: &CloseAsked, _: &PageContext<'_>) {}
    fn apply_seat_closed(_: &mut Self, _: &SeatClosed, _: &PageContext<'_>) {}
    fn apply_runner_connected(_: &mut Self, _: &RunnerConnected, _: &PageContext<'_>) {}
    fn apply_handed_over(_: &mut Self, _: &HandedOver, _: &PageContext<'_>) {}
    fn apply_turn_done(_: &mut Self, _: &TurnDone, _: &PageContext<'_>) {}
    fn apply_run_ended(_: &mut Self, _: &RunEnded, _: &PageContext<'_>) {}
    fn apply_restart_due(_: &mut Self, _: &RestartDue, _: &PageContext<'_>) {}
    fn apply_give_up_due(_: &mut Self, _: &GiveUpDue, _: &PageContext<'_>) {}
    fn apply_seat_given_up(_: &mut Self, _: &SeatGivenUp, _: &PageContext<'_>) {}
    fn apply_not_posted(_: &mut Self, _: &NotPosted, _: &PageContext<'_>) {}
}
