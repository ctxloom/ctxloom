//! DefaultFeeder: gives the agent a text when the run records that it is handed over, and only then.
//!
//! It follows `RunBegun` and `MessagePosted` to keep, in its own memory, the texts it will be asked for, and
//! `MessageHandedOver` to give one. It never gives a text twice to one agent: the id is noted before the write is started, so
//! a second try of the same event (angzarr offers one again after a crash or a slow call) finds it tried, and its verdict is
//! `Skip`. It starts the write and returns; what came of it (refused, or perhaps given) is a fact from the body's report.

use std::sync::Arc;

use run::domain::{MessageHandedOver, MessagePosted, RunBegun};
use worker_ports::{HandOver, MessageId, NotGiven, Seen, Way};

use crate::domain::*;
use crate::Handling;

#[derive(Clone, Debug, Default)]
pub struct DefaultFeeder {
    pub handling: Arc<Handling>,
}

type Said = Result<Outputs<FeederSends>, Bug>;
type Judged = Result<Verdict<Outputs<FeederSends>>, Bug>;

impl Feeder for DefaultFeeder {
    async fn run_begun_verdict(&self, _: &RunBegun, _: &ReactorContext) -> Judged {
        Ok(Verdict::Deliver)
    }

    async fn run_begun(&self, event: &RunBegun, _: &ReactorContext) -> Said {
        for text in &event.texts {
            self.handling.keep(text);
        }
        Ok(Outputs::new())
    }

    async fn message_posted_verdict(&self, _: &MessagePosted, _: &ReactorContext) -> Judged {
        Ok(Verdict::Deliver)
    }

    /// The text is kept, and the run is told that the runner can take a hand-over, once the body can (a held body waits): what
    /// goes next is the run's to decide then, of everything that waits by that time, so that the order is of urgency and age
    /// and not of the order in which messages were posted. Nothing is handed over when none may be: the run records nothing.
    async fn message_posted(&self, event: &MessagePosted, _: &ReactorContext) -> Said {
        self.handling.keep(&event.text);
        if let Some(wiring) = self.handling.active() {
            let (body, facts) = (Arc::clone(&wiring.body), Arc::clone(&wiring.facts));
            let runtime = wiring.runtime.clone();
            drop(wiring.runtime.spawn_blocking(move || {
                body.ready_for_hand_over();
                runtime.block_on(facts.ready_until_recorded());
            }));
        }
        Ok(Outputs::new())
    }

    /// Asked before every act, a second try included: this process gives only in the run it began, and an id once.
    async fn message_handed_over_verdict(
        &self,
        event: &MessageHandedOver,
        _: &ReactorContext,
    ) -> Judged {
        Ok(match self.handling.active() {
            Some(_) if !self.handling.was_tried(&event.message) => Verdict::Deliver,
            _ => Verdict::Skip(Outputs::new()),
        })
    }

    async fn message_handed_over(&self, event: &MessageHandedOver, _: &ReactorContext) -> Said {
        let Some(wiring) = self.handling.active() else {
            return Ok(Outputs::new());
        };
        if !self.handling.first_try(&event.message) {
            return Ok(Outputs::new());
        }
        let message = MessageId::from(event.message.as_str());
        let Some(text) = self.handling.text(&event.message) else {
            // Not a thing an agent did: the text of a hand-over is kept before it is handed over. Said as a refusal, so that
            // the run offers it again when the agent next takes a prompt, instead of failing the stream.
            let facts = Arc::clone(&wiring.facts);
            drop(wiring.runtime.spawn(async move {
                let _ = worker_ports::RunRecord::tell(
                    facts.as_ref(),
                    Seen::MessageRefused {
                        message,
                        why: "the text of the message is not kept".to_owned(),
                    },
                )
                .await;
            }));
            return Ok(Outputs::new());
        };
        // The body knows of this hand-over and of those that the same decision makes after it before any is begun: the agent can end
        // its turn for the first before the others' events have been looked at here.
        let decided: Vec<MessageId> = std::iter::once(&event.message)
            .chain(&event.following)
            .map(|m| MessageId::from(m.as_str()))
            .collect();
        wiring.body.will_hand_over(&decided);
        let given = HandOver {
            message: message.clone(),
            text: crate::tag::as_given(&text),
            way: Way::from_wire(i32::from(event.way)),
            retry: text.retry,
        };
        let (body, facts) = (Arc::clone(&wiring.body), Arc::clone(&wiring.facts));
        let (runtime, handling) = (wiring.runtime.clone(), Arc::clone(&self.handling));
        drop(wiring.runtime.spawn_blocking(move || {
            let told = match body.hand_over(given) {
                Ok(()) => return,
                Err(NotGiven::NotTaken(e)) => {
                    // Certainly not given, and the run offers it again: that offer is a hand-over of its own, not a second
                    // try of this one.
                    handling.untry(message.as_str());
                    runtime.block_on(worker_ports::RunRecord::tell(
                        facts.as_ref(),
                        Seen::MessageRefused {
                            message,
                            why: e.why,
                        },
                    ))
                }
                Err(NotGiven::MaybeGiven(e)) => {
                    runtime.block_on(facts.maybe_given(message.to_string(), e.why))
                }
            };
            // A refusal of the record is the record's, which keeps it and offers it again with the next report.
            drop(told);
        }));
        Ok(Outputs::new())
    }

    async fn stream_deleted_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_deleted(&self, _: &ReactorContext) -> Said {
        Ok(Outputs::new())
    }

    async fn stream_ended_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_ended(&self, _: &ReactorContext) -> Said {
        Ok(Outputs::new())
    }
}
