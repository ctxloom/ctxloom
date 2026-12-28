//! The permission asks of a worker: what the run told it (the ask, how it ended) and what the person decided (the answer, recorded
//! before it is passed on). The run holds the turn, so it decides how an ask ends; the worker only keeps that, once. The worker reads
//! no clock: every moment is the sender's.

use angzarr_embedded::markup::Failed;
use angzarr_embedded::Timestamp;

use crate::default_worker::DefaultWorker;
use crate::domain::*;

/// One ask of the worker. What the program sent is in the events; only what a decision needs is kept here.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WorkerAsk {
    run: String,
    options: Vec<String>,
    /// The person's answer, recorded; the run has not necessarily taken it.
    answered: Option<String>,
    ended: Option<(AskHow, Timestamp)>,
}

fn refuse<R: From<E>, E>(refusal: E) -> Failed<R> {
    Failed::from(R::from(refusal))
}

impl DefaultWorker {
    fn run_lives(&self, run: &str) -> bool {
        self.live().is_some_and(|live| live.id == run)
    }

    /// The ask that a run's runner tells of. Once for each call, and only for the run that lives: what a run before it says is late.
    pub(crate) fn decide_asked(&self, fact: &RecordAsked) -> RecordAskedEmits {
        if !self.run_lives(&fact.run) || self.asks.contains_key(&fact.call) {
            return RecordAskedEmits::none();
        }
        AskRaised {
            run: fact.run.clone(),
            call: fact.call.clone(),
            tool: fact.tool.clone(),
            input: fact.input.clone(),
            options: fact.options.clone(),
            at: fact.at,
            until: fact.until,
        }
        .into()
    }

    /// The end of an ask as its run says it: once. A run that ended meanwhile does not take it back, so any run counts.
    pub(crate) fn decide_ask_ended(&self, fact: &RecordAskEnded) -> RecordAskEndedEmits {
        match self.asks.get(&fact.call) {
            Some(WorkerAsk { ended: None, .. }) => AskEnded {
                run: fact.run.clone(),
                call: fact.call.clone(),
                how: fact.how,
                option: fact.option.clone(),
                at: fact.at,
            }
            .into(),
            _ => RecordAskEndedEmits::none(),
        }
    }

    /// The person's answer, recorded. An ask that ended is refused, and says how and when; one answered already with the same
    /// option is no second answer; one answered with another option waits for the run to take or refuse that.
    pub(crate) fn decide_answer(
        &self,
        cmd: &AnswerAsk,
    ) -> Result<AnswerAskEmits<Self>, Failed<AnswerAskRefuses>> {
        if cmd.caller.origin != Origin::Person {
            return Err(refuse(NotThePerson {
                call: cmd.call.clone(),
            }));
        }
        let Some(ask) = self.asks.get(&cmd.call) else {
            return Err(refuse(NoSuchAsk {
                call: cmd.call.clone(),
            }));
        };
        if let Some((how, at)) = ask.ended {
            return Err(refuse(AskOver {
                call: cmd.call.clone(),
                how,
                at,
            }));
        }
        if !ask.options.contains(&cmd.option) {
            return Err(refuse(NotAnOption {
                call: cmd.call.clone(),
                option: cmd.option.clone(),
                options: ask.options.clone(),
            }));
        }
        match &ask.answered {
            Some(option) if *option == cmd.option => Ok(AnswerAskEmits::none()),
            Some(option) => Err(refuse(AskTaken {
                call: cmd.call.clone(),
                option: option.clone(),
            })),
            None => Ok(AskAnswered {
                call: cmd.call.clone(),
                option: cmd.option.clone(),
                at: cmd.at,
                caller: cmd.caller.clone(),
                run: ask.run.clone(),
            }
            .into()),
        }
    }

    /// The end of every ask of `run` that is open, when the run itself ended.
    pub(crate) fn close_asks_of(&self, run: &str, at: Timestamp) -> Vec<AskEnded> {
        self.asks
            .iter()
            .filter(|(_, ask)| ask.run == run && ask.ended.is_none())
            .map(|(call, _)| AskEnded {
                run: run.to_owned(),
                call: call.clone(),
                how: AskHow::Closed,
                option: String::new(),
                at,
            })
            .collect()
    }

    pub(crate) fn fold_ask_raised(&mut self, event: &AskRaised) {
        self.asks
            .entry(event.call.clone())
            .or_insert_with(|| WorkerAsk {
                run: event.run.clone(),
                options: event.options.clone(),
                answered: None,
                ended: None,
            });
    }

    pub(crate) fn fold_ask_answered(&mut self, event: &AskAnswered) {
        if let Some(ask) = self.asks.get_mut(&event.call) {
            ask.answered.get_or_insert_with(|| event.option.clone());
        }
    }

    pub(crate) fn fold_ask_ended(&mut self, event: &AskEnded) {
        if let Some(ask) = self.asks.get_mut(&event.call) {
            ask.ended.get_or_insert((event.how, event.at));
        }
    }
}
