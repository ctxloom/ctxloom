//! DefaultAgentDriver: the one thing that holds the agent. It starts the program, gives it a text, and ends it; each act it begins and
//! returns, and what comes of it arrives later as a fact (the body's own report, `Facts`). A stop is therefore never behind a text that
//! hangs. It acts only in the process that began the run, so that a repeat in another one does nothing.

use std::sync::Arc;

use angzarr_embedded::Timestamp;
use run_v2::domain::{
    AskEnded, AskHow, EndBegun, EndRun, MessageHandedOver, NotTaken, RecordMessageGiven,
    RecordPrepared, RecordRunEnded, RunBegun, RunPrepared, RunRoot, StopAsked,
};
use words_v2::domain::Ending;
use worker_ports::{HandOver, MessageId, NotGiven};

use crate::domain::*;
use crate::driving::way_of;
use crate::{Driving, Hold};

#[derive(Clone, Default)]
pub struct DefaultAgentDriver {
    pub driving: Hold,
}

type Said = Result<Outputs<AgentDriverSends>, Bug>;
type Judged = Result<Verdict<Outputs<AgentDriverSends>>, Bug>;

fn nothing() -> Outputs<AgentDriverSends> {
    Outputs::new()
}

impl DefaultAgentDriver {
    fn active(&self) -> Option<&Arc<Driving>> {
        self.driving.get().filter(|d| d.active())
    }

    /// An event of the run has come to the reactor: whoever waits for the run's record looks again, after what this event causes is
    /// on it (the wait asks the application to be quiet first).
    fn heard(&self) {
        if let Some(driving) = self.driving.get() {
            driving.facts.notify();
        }
    }

    /// The agent is ended, once, and the run's end is told when the program has gone: `how` is what that end is. If nothing has been
    /// started there is no program to end, and the run ends at once.
    fn end(&self, driving: &Arc<Driving>, how: Ending, ctx: &ReactorContext) -> Said {
        driving.facts.ending(how);
        if !driving.first_stop() {
            return Ok(nothing());
        }
        if !driving.started() {
            // Nothing is started yet, and nothing will be: what the run is told after its end changes nothing.
            return Ok(Outputs::new().send_to(
                RunRoot::of(ctx.source_root().clone()),
                RecordRunEnded {
                    how,
                    code: 0,
                    signal: 0,
                    goes_on_as: String::new(),
                    run: driving.facts.run().to_owned(),
                },
            ));
        }
        let (body, grace) = (Arc::clone(&driving.body), driving.setting.grace);
        drop(driving.runtime.spawn_blocking(move || body.stop(grace)));
        Ok(nothing())
    }
}

impl AgentDriver for DefaultAgentDriver {
    async fn run_begun_verdict(&self, _: &RunBegun, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(driving) if !driving.stopped() => Verdict::Deliver,
            _ => Verdict::Skip(nothing()),
        })
    }

    /// What is needed to start is read: the servers are those that were judged `[inferred]`, and the program's own record holds no
    /// conversation of a run that has none.
    async fn run_begun(&self, event: &RunBegun, ctx: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        driving.keep(&event.launch);
        Ok(Outputs::new().send_to(
            RunRoot::of(ctx.source_root().clone()),
            RecordPrepared {
                servers: event.launch.servers.clone(),
                held: Vec::new(),
                answered: Vec::new(),
                differs: Vec::new(),
            },
        ))
    }

    async fn run_prepared_verdict(&self, _: &RunPrepared, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(driving) if !driving.started() && !driving.stopped() => Verdict::Deliver,
            _ => Verdict::Skip(nothing()),
        })
    }

    async fn run_prepared(&self, _: &RunPrepared, _: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        if !driving.first_start() {
            return Ok(nothing());
        }
        let Some(launch) = driving.launch() else {
            return Ok(nothing());
        };
        let (body, order) = (Arc::clone(&driving.body), driving.order(launch));
        // The body tells what came of it (`CouldNotStart` included) to its record; the answer here is of no use.
        drop(driving.runtime.spawn_blocking(move || body.start(order)));
        Ok(nothing())
    }

    async fn message_handed_over_verdict(
        &self,
        _: &MessageHandedOver,
        _: &ReactorContext,
    ) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(driving) if !driving.stopped() => Verdict::Deliver,
            _ => Verdict::Skip(nothing()),
        })
    }

    async fn message_handed_over(&self, event: &MessageHandedOver, ctx: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        let item = &event.item;
        // [inferred] Guidance is given with the launch (the program's own start carries it), so it is given once it is handed over.
        if item.guidance {
            return Ok(Outputs::new().send_to(
                RunRoot::of(ctx.source_root().clone()),
                RecordMessageGiven {
                    id: item.id.clone(),
                },
            ));
        }
        let message = MessageId::from(item.id.as_str());
        // The body knows of this hand-over before it is begun: the agent can end its turn for it before it is looked at here.
        driving.body.will_hand_over(std::slice::from_ref(&message));
        let given = HandOver {
            message: message.clone(),
            text: item.text.clone(),
            way: way_of(event.way),
        };
        let (body, facts) = (Arc::clone(&driving.body), Arc::clone(&driving.facts));
        let runtime = driving.runtime.clone();
        drop(driving.runtime.spawn_blocking(move || {
            // The body does not give a message twice, so a second try of the same hand-over gives nothing.
            let told = match body.hand_over(given) {
                Ok(()) => runtime.block_on(facts.given(message.as_str())),
                Err(NotGiven::NotTaken(_)) => {
                    runtime.block_on(facts.not_taken(message.as_str(), NotTaken::Refused))
                }
                Err(NotGiven::MaybeGiven(_)) => {
                    runtime.block_on(facts.not_taken(message.as_str(), NotTaken::CannotBeTold))
                }
            };
            // A refusal of the record is the record's: the run offers it again with the next report.
            drop(told);
        }));
        Ok(nothing())
    }

    async fn stop_asked_verdict(&self, _: &StopAsked, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(driving) if !driving.stopped() => Verdict::Deliver,
            _ => Verdict::Skip(nothing()),
        })
    }

    async fn stop_asked(&self, _: &StopAsked, ctx: &ReactorContext) -> Said {
        match self.active() {
            Some(driving) => self.end(driving, Ending::Stopped, ctx),
            None => Ok(nothing()),
        }
    }

    async fn end_begun_verdict(&self, _: &EndBegun, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(driving) if !driving.stopped() => Verdict::Deliver,
            _ => Verdict::Skip(nothing()),
        })
    }

    async fn end_begun(&self, event: &EndBegun, ctx: &ReactorContext) -> Said {
        match self.active() {
            Some(driving) => self.end(driving, event.why, ctx),
            None => Ok(nothing()),
        }
    }

    async fn ask_ended_verdict(&self, _: &AskEnded, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(_) => Verdict::Deliver,
            None => Verdict::Skip(nothing()),
        })
    }

    /// The call of the agent that waits for its ask is told how the ask ended. [inferred] The page lists no such event for this reactor;
    /// the call is in this process, and a second reactor for it is not allowed.
    ///
    /// A one-off request whose ask nobody answered in time ends there: the run is asked to end, for that.
    async fn ask_ended(&self, event: &AskEnded, ctx: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        driving.desk.settle(&event.call, event.how, &event.option);
        if event.how == AskHow::Declined && driving.facts.one_off() {
            return Ok(Outputs::new().send_to(
                RunRoot::of(ctx.source_root().clone()),
                EndRun {
                    why: Ending::AskUnanswered,
                    until: Timestamp::UNIX_EPOCH,
                },
            ));
        }
        Ok(nothing())
    }

    /// The run refuses the end that was asked of it when it is over already: there is nothing more to do.
    async fn refused_verdict(
        &self,
        _: AgentDriverCommand,
        _: AgentDriverRefusal,
        _: &ReactorContext,
    ) -> Result<Verdict<Option<AgentDriverCompensation>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn refused(
        &self,
        _: AgentDriverCommand,
        _: AgentDriverRefusal,
        _: &ReactorContext,
    ) -> Result<Option<AgentDriverCompensation>, Bug> {
        Ok(None)
    }

    async fn stream_deleted_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_deleted(&self, _: &ReactorContext) -> Said {
        Ok(nothing())
    }

    async fn stream_ended_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended(&self, _: &ReactorContext) -> Said {
        Ok(nothing())
    }
}
