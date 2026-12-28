//! Titles: what the worker decides about the call that makes one. The call is the daemon's, a side effect: it is wanted once for each
//! try (`TitleWanted`), recorded as made BEFORE it is (`TitleCalled`), so that a daemon that died in between asks no more, and it
//! is answered by a title or by its failure. A call that met a usage limit is wanted once more when the limit has lifted (an alarm).

use angzarr_embedded::markup::Failed;
use angzarr_embedded::Timestamp;

use crate::default_worker::DefaultWorker;
use crate::domain::*;

/// The alarm that says the limit that a title's call met has lifted.
pub const TITLE_RETRY: &str = "title-retry";

fn refuse<R: From<E>, E>(refusal: E) -> Failed<R> {
    Failed::from(R::from(refusal))
}

impl DefaultWorker {
    pub(crate) fn fold_title_wanted(&mut self, event: &TitleWanted) {
        self.title_asked.insert(event.key);
        self.title_text
            .entry(event.key)
            .or_insert_with(|| event.text.clone());
        let tried = self.title_try.entry(event.key).or_default();
        *tried = (*tried).max(event.attempt);
        if event.by_person {
            // The person asked anew: what was set by hand, or made before, gives way to the answer.
            self.title_over.remove(&event.key);
            if self.title_by_hand == Some(event.key) {
                self.title_by_hand = None;
            }
        }
    }

    pub(crate) fn fold_title_retry_due(&mut self, event: &TitleRetryDue) {
        self.title_retried.insert(event.key);
        self.title_over.remove(&event.key);
        self.title_retry = Some((event.key, event.attempt, event.at));
    }

    /// Whether the title of `key` may still be made: it is the present conversation, was asked for, and is neither made, nor failed,
    /// nor set by hand.
    fn title_open(&self, key: u32) -> bool {
        key == self.cleared
            && self.title_asked.contains(&key)
            && !self.title_over.contains(&key)
            && self.title_by_hand != Some(key)
    }

    /// The call of one try is recorded once, and only for the latest try of a title that may still be made.
    pub(crate) fn decide_title_called(&self, fact: &RecordTitleCalled) -> RecordTitleCalledEmits {
        match self.title_open(fact.key)
            && self.title_try.get(&fact.key) == Some(&fact.attempt)
            && !self.title_called.contains(&(fact.key, fact.attempt))
        {
            true => TitleCalled {
                key: fact.key,
                attempt: fact.attempt,
            }
            .into(),
            false => RecordTitleCalledEmits::none(),
        }
    }

    /// A call that came to no title ends the asking for its conversation, once; the worker goes without a title of its own making. A call
    /// that met a usage limit that lifts is tried once more then.
    pub(crate) fn decide_title_failed(&self, fact: &RecordTitleFailed) -> RecordTitleFailedEmits {
        if !self.title_asked.contains(&fact.key) || self.title_over.contains(&fact.key) {
            return RecordTitleFailedEmits::none();
        }
        let failed = TitleFailed {
            key: fact.key,
            why: fact.why.chars().take(200).collect(),
        };
        let lifts = fact.retry_at != Timestamp::UNIX_EPOCH;
        match lifts && fact.key == self.cleared && !self.title_retried.contains(&fact.key) {
            true => RecordTitleFailedEmits::from(failed).and(TitleRetryDue {
                key: fact.key,
                attempt: self.title_try.get(&fact.key).copied().unwrap_or(0) + 1,
                at: fact.retry_at,
            }),
            false => failed.into(),
        }
    }

    /// The alarm of a retry: it counts when the worker still waits for exactly that, by moment, for the present conversation, and the
    /// title is neither made nor set by hand meanwhile.
    pub(crate) fn decide_title_retry(&self, at: Timestamp) -> Option<TitleWanted> {
        let (key, attempt, due) = self.title_retry?;
        (due == at && self.title_open(key))
            .then(|| self.title_text.get(&key))
            .flatten()
            .map(|text| TitleWanted {
                key,
                text: text.clone(),
                attempt,
                by_person: false,
            })
    }

    /// A title that the person sets by hand stays until the next clear; none given asks the model anew for the present conversation,
    /// as a try of its own.
    pub(crate) fn decide_retitle(
        &self,
        cmd: &RetitleWorker,
    ) -> Result<RetitleWorkerEmits<Self>, Failed<RetitleWorkerRefuses>> {
        if !self.opened {
            return Err(refuse(NoSuchWorker {
                worker: self.name.clone(),
            }));
        }
        if self.shut() {
            return Err(refuse(IsClosed {
                worker: self.name.clone(),
            }));
        }
        if cmd.caller.origin != Origin::Person {
            return Err(refuse(NotThePerson {
                call: self.name.clone(),
            }));
        }
        if cmd.title.is_empty() {
            return Ok(match self.title_text.get(&self.cleared) {
                Some(text) => TitleWanted {
                    key: self.cleared,
                    text: text.clone(),
                    attempt: self.title_try.get(&self.cleared).copied().unwrap_or(0) + 1,
                    by_person: true,
                }
                .into(),
                None => RetitleWorkerEmits::none(),
            });
        }
        Ok(match worker_rules::title_made_of(&cmd.title) {
            Some(title) => TitleSet {
                key: self.cleared,
                title,
                by_hand: true,
            }
            .into(),
            None => RetitleWorkerEmits::none(),
        })
    }
}
