//! DefaultAgentDriver: the one thing that holds the agent. It starts the program, writes a text or an interrupt to it, and ends it; a write
//! it begins and returns, and what comes of it arrives later as a fact (the body's own report, `Facts`), so that a stop is never behind a
//! text that hangs. It keeps nothing: what it
//! needs is in the event it acts on. It acts only in the process that began the run, so that a repeat in another one does nothing.

use std::sync::{Arc, OnceLock};

use angzarr_embedded::Timestamp;
use run_v2::domain::{
    AskEnded, AskHow, CutAsked, EndBegun, MessageHandedOver, NotTaken, RunBegun, RunPrepared,
    StopAsked,
};
use words_v2::domain::Ending;
use worker_ports::{HandOver, MessageId, NotGiven};

use crate::domain::*;
use crate::driving::way_of;
use crate::{Driving, Held};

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
    /// The hold of the agent, if this process began the run: a process that did not begin it has none, and acts in nothing.
    fn active(&self) -> Option<&Arc<Driving>> {
        self.driving.get()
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
    /// conversation of a run that has none; a conversation that is gone on with tells what it holds of the guidance.
    async fn run_begun(&self, event: &RunBegun, _: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        // What the start says is missing is said, and what hears the agent's hooks is made; the library is read by the start itself, once,
        // and compared there with what was judged.
        let (reading, facts, launch) = (
            Arc::clone(&driving.reading),
            Arc::clone(&driving.facts),
            event.launch.clone(),
        );
        drop(driving.runtime.spawn(async move {
            let servers = launch.servers.clone();
            // A panic of the reading ends no run: the start reads again. What the conversation holds is read once, here, and is told to the
            // run by the fact that prepares it: the run keeps it, this keeps nothing.
            let holds = tokio::task::spawn_blocking(move || {
                reading.begun(&launch);
                reading.holds_of(&launch)
            })
            .await
            .unwrap_or_default();
            facts.prepared(servers, Vec::new(), holds).await
        }));
        Ok(nothing())
    }

    async fn run_prepared_verdict(&self, _: &RunPrepared, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(_) => Verdict::Deliver,
            None => Verdict::Skip(nothing()),
        })
    }

    /// The agent is started, and the reactor goes on when the process is born: what comes of it (`CouldNotStart` included) is told by the
    /// body as a fact. It waits for the start, which is no act that hangs, so that a stop that follows finds the agent there.
    async fn run_prepared(&self, event: &RunPrepared, _: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        // Read once and compared in this step, with the content ids that the event carries: a library that changed since it was judged
        // starts nothing, and the run is told.
        // A reading that fails (a panic) refuses the start: a guard never fails open.
        let reading = Arc::clone(&driving.reading);
        let launch = event.launch.clone();
        let readout =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || reading.read(&launch)))
                .unwrap_or_else(|_| crate::Readout {
                    differs: vec!["the comparison of the start's servers failed".to_owned()],
                    read: None,
                });
        if !readout.differs.is_empty() {
            let (facts, names) = (Arc::clone(&driving.facts), readout.differs);
            drop(
                driving
                    .runtime
                    .spawn(async move { facts.server_differs(&names).await }),
            );
            return Ok(nothing());
        }
        let mut order = driving.order(&event.launch);
        order.read = readout.read;
        let body = Arc::clone(&driving.body);
        let _ = driving
            .runtime
            .spawn_blocking(move || body.start(order))
            .await;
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

    /// The event says "look in these conversations": what one of them holds is never written, the run is told that it is given. Else the
    /// text is written, in the given way, under the message's own id. The write is begun here, in the order of the events, and what came
    /// of it is waited for apart from this stream.
    async fn message_handed_over(&self, event: &MessageHandedOver, _: &ReactorContext) -> Said {
        let Some(driving) = self.active() else {
            return Ok(nothing());
        };
        let item = &event.item;
        // Guidance is no message: the runner's door gives it as the answer to the hook that asked, so the reactor passes it over.
        if item.guidance {
            return Ok(nothing());
        }
        let message = MessageId::from(item.id.as_str());
        // Looked for where the program may hold it already; held, the agent knows it, and it is not written. Held and answered: the run
        // is told so. Not held, or nothing can be said: it is written, as new and under the same id.
        // What counts is the present conversation, the last that is named: what it holds, the agent has. An older one, from before a clear,
        // counts only for what it holds and has answered; what it holds unanswered was cut with it, and the new one does not have it.
        let last = event.look.len().saturating_sub(1);
        let held =
            event
                .look
                .iter()
                .enumerate()
                .fold(Held::default(), |found, (at, conversation)| {
                    let here = driving
                        .reading
                        .holds(&event.directory, conversation, &item.id);
                    let counts = here.held && (at == last || here.answered);
                    Held {
                        held: found.held || counts,
                        answered: found.answered || (counts && here.answered),
                    }
                });
        if held.held {
            let (facts, id) = (Arc::clone(&driving.facts), item.id.clone());
            drop(
                driving
                    .runtime
                    .spawn(async move { facts.given_found(&id, true, held.answered).await }),
            );
            return Ok(nothing());
        }
        let way = way_of(event.way);
        // What a person types into is given the message with its tag (its id, its sender, its way): the id is how its conversation is
        // known to hold it after a crash. A child is given the id as the uuid of the line it writes.
        let text = if driving.setting.at == worker_ports::WorkerAt::Terminal {
            worker_ports::message_tag(&item.id, &item.from, way, &item.text)
        } else {
            item.text.clone()
        };
        let written = driving.body.hand_over(HandOver {
            message: message.clone(),
            worker: driving.setting.worker.clone(),
            text,
            way,
        });
        let (facts, runtime) = (Arc::clone(&driving.facts), driving.runtime.clone());
        drop(driving.runtime.spawn_blocking(move || {
            let told = match written.wait() {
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

    async fn cut_asked_verdict(&self, _: &CutAsked, _: &ReactorContext) -> Judged {
        self.heard();
        Ok(match self.active() {
            Some(_) => Verdict::Deliver,
            None => Verdict::Skip(nothing()),
        })
    }

    /// The interrupt is written, in its place among the writes; the turn's end that follows comes from the program.
    async fn cut_asked(&self, _: &CutAsked, _: &ReactorContext) -> Said {
        if let Some(driving) = self.active() {
            drop(driving.body.interrupt());
        }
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
