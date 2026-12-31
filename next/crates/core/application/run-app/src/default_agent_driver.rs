//! DefaultAgentDriver: the one thing that holds the agent. It starts the program, gives it a text, and ends it; each act it begins and
//! returns, and what comes of it arrives later as a fact (the body's own report, `Facts`). A stop is therefore never behind a text that
//! hangs. It acts only in the process that began the run, so that a repeat in another one does nothing.

use std::sync::{Arc, OnceLock};

use angzarr_embedded::Timestamp;
use run_v2::domain::{
    AskEnded, AskHow, EndBegun, MessageHandedOver, NotTaken, RunBegun, RunPrepared, StopAsked,
};
use words_v2::domain::Ending;
use worker_ports::{HandOver, MessageId, NotGiven};

use crate::domain::*;
use crate::driving::way_of;
use crate::Driving;

#[derive(Clone, Default)]
pub struct DefaultAgentDriver {
    /// The page's one private state: the hold of the agent, filled once the run's App is up (the reactor is registered before the App
    /// starts, and the facts that the body tells are sent through the App). A clone of it is the same hold.
    pub driving: Arc<OnceLock<Arc<Driving>>>,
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
}

impl AgentDriver for DefaultAgentDriver {
    async fn run_begun_verdict(&self, event: &RunBegun, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            // The agent of a run that took over is there already, with what it was started with: nothing is read or started for it.
            Some(_) if event.took_over == run_v2::domain::TookOver::default() => Verdict::Deliver,
            _ => Verdict::Skip(nothing()),
        })
    }

    /// What is needed to start is read: the servers are those that were judged `[inferred]`, and the program's own record holds no
    /// conversation of a run that has none.
    async fn run_begun(&self, event: &RunBegun, _: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        driving.keep(&event.launch);
        // The entries are read, and compared with those that were judged, apart from this event: the library is a file, and the run is
        // told what was found.
        let (reading, facts, launch) = (
            Arc::clone(&driving.reading),
            Arc::clone(&driving.facts),
            event.launch.clone(),
        );
        drop(driving.runtime.spawn(async move {
            let (servers, passed_on) = (launch.servers.clone(), launch.clone());
            let differs = tokio::task::spawn_blocking(move || reading.differs(&launch))
                .await
                // A comparison that fails (a panic) refuses the start: a guard never fails open.
                .unwrap_or_else(
                    |_| vec!["the comparison of the start's servers failed".to_owned()],
                );
            facts.prepared(servers, differs, passed_on).await
        }));
        Ok(nothing())
    }

    async fn run_prepared_verdict(&self, _: &RunPrepared, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(driving) if !driving.started() => Verdict::Deliver,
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
        // The start's event comes before the one that says to start: a run that has no launch here is a fault, and says so.
        let Some(launch) = driving.launch() else {
            return Err(Bug::new("run-app-without-launch"));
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
            Some(_) => Verdict::Deliver,
            _ => Verdict::Skip(nothing()),
        })
    }

    async fn message_handed_over(&self, event: &MessageHandedOver, _: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        let item = &event.item;
        // [inferred] Guidance is given with the launch (the program's own start carries it), so it is given once it is handed over.
        if item.guidance {
            let (facts, id) = (Arc::clone(&driving.facts), item.id.clone());
            drop(driving.runtime.spawn(async move { facts.given(&id).await }));
            return Ok(nothing());
        }
        let message = MessageId::from(item.id.as_str());
        // The body knows of this hand-over before it is begun: the agent can end its turn for it before it is looked at here.
        driving.body.will_hand_over(std::slice::from_ref(&message));
        let way = way_of(event.way);
        // What a person types into is given the message with its tag (its id, its sender, its way): the id is how its conversation is
        // known to hold it after a crash. A child is given the id as the uuid of the line it writes.
        let text = if driving.setting.at == worker_ports::WorkerAt::Terminal {
            worker_ports::message_tag(&item.id, &item.from, way, &item.text)
        } else {
            item.text.clone()
        };
        let given = HandOver {
            message: message.clone(),
            text,
            way,
        };
        let (body, facts) = (Arc::clone(&driving.body), Arc::clone(&driving.facts));
        let runtime = driving.runtime.clone();
        let (reading, launch, passed_before) = (
            Arc::clone(&driving.reading),
            driving.launched().cloned(),
            item.passed_before,
        );
        // Only an agent that goes on by itself with the turn that was cut has a turn that answers what the conversation holds.
        let goes_on = launch.as_ref().is_some_and(|l| driving.goes_on(l));
        drop(driving.runtime.spawn_blocking(move || {
            // One that was passed to a run before is looked for in the conversation now, when its turn to be given has come, and not
            // before the launch. Held: the agent knows it, and it is not given again; held and answered: the worker is told so. Not held,
            // or nothing can be said: it is given, as new and under the same id.
            if let (true, Some(launch)) = (passed_before, &launch) {
                let found = reading.holds(launch, message.as_str());
                if found.held {
                    // The run decided on it, and gives it no more: what the body noted of it is let go, or a turn that ends would go on for
                    // it for ever. Held and unanswered with a turn to go on with: it is the agent's, and that turn's end answers it.
                    if !found.answered && goes_on {
                        body.holds_already(&message);
                    } else {
                        body.not_handed(&message);
                    }
                    drop(runtime.block_on(facts.given_found(
                        message.as_str(),
                        true,
                        found.answered,
                    )));
                    return;
                }
            }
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
            Some(_) => Verdict::Deliver,
            _ => Verdict::Skip(nothing()),
        })
    }

    async fn stop_asked(&self, _: &StopAsked, _: &ReactorContext) -> Said {
        match self.active() {
            Some(driving) => {
                driving.end(Ending::Stopped);
                Ok(nothing())
            }
            None => Ok(nothing()),
        }
    }

    async fn end_begun_verdict(&self, _: &EndBegun, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(_) => Verdict::Deliver,
            _ => Verdict::Skip(nothing()),
        })
    }

    async fn end_begun(&self, event: &EndBegun, _: &ReactorContext) -> Said {
        match self.active() {
            Some(driving) => {
                driving.end(event.why);
                Ok(nothing())
            }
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
    /// A one-off request whose ask nobody answered in time ends there: the run is asked to end, and only when that is on record is the
    /// agent told, so that it cannot go on and answer first.
    async fn ask_ended(&self, event: &AskEnded, _: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        let (desk, call, how, option) = (
            Arc::clone(&driving.desk),
            event.call.clone(),
            event.how,
            event.option.clone(),
        );
        if how == AskHow::Declined && driving.facts.one_off() {
            let facts = Arc::clone(&driving.facts);
            drop(driving.runtime.spawn(async move {
                let _ = facts
                    .end_run(Ending::AskUnanswered, Timestamp::UNIX_EPOCH)
                    .await;
                desk.settle(&call, how, &option);
            }));
        } else {
            desk.settle(&call, how, &option);
        }
        Ok(nothing())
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
