//! DefaultTitle: a title is wanted of a conversation, and the model is asked once. The work is on a task (a reaction that waits
//! for a model would be given up by angzarr after thirty seconds); what came of it is a fact of the worker.
//!
//! What stops a second call: the worker records the call BEFORE it is made (`RecordTitleCalled`), and says nothing for a try that
//! was recorded, is stale or is over; this process also asks for each try once. So a daemon that dies between the record and the
//! answer leaves a conversation with no title that nothing asks for again: the call's process dies with the daemon.

use worker::domain::{TitleWanted, WorkerClient};
use worker_ports::{ModelFailure, Moment};

use crate::domain::*;
use crate::facts::WorkerFacts;
use crate::shop::{cover_of, events, root, LIMIT};
use crate::work::{stamp, Work};

/// Reached after the call is recorded and before it is made: a scenario holds the daemon there.
pub const TITLE_CALLED: Moment = Moment::new("title-called");

#[derive(Clone, Default)]
pub struct DefaultTitle {
    pub work: Option<Work>,
}

fn nothing() -> Outputs<TitleSends> {
    Outputs::new()
}

/// The facts of the worker whose event this follows (its name is in them): the reactor sees the root of the stream and no name.
async fn facts_of_source(work: &Work, ctx: &ReactorContext) -> Result<WorkerFacts, Bug> {
    let shop = work.handle.need()?;
    Ok(WorkerFacts::of(
        &events(&shop, &cover_of(ctx.source_root())).await?,
    ))
}

impl DefaultTitle {
    fn work(&self) -> Result<&Work, Bug> {
        self.work
            .as_ref()
            .ok_or_else(|| Bug::new("daemon-app-without-work"))
    }
}

/// One try of a title: recorded, asked, and answered as a fact. Nothing here is told to a person; a failure is the worker's own
/// record, without a title.
async fn make(work: Work, worker: String, wanted: TitleWanted) {
    let model = work.outside.config.title_model();
    if model.is_empty() {
        return;
    }
    let Some(shop) = work.handle.shop() else {
        return;
    };
    let client = || WorkerClient::new(shop.clone());
    let called = |facts: &WorkerFacts| facts.title_called.contains(&(wanted.key, wanted.attempt));
    // A try that was recorded before (by a daemon that died, or a reaction told twice) is not made again.
    match work.facts(&worker).await {
        Ok(facts) if called(&facts) => return,
        Ok(_) => {}
        Err(why) => {
            work.log("a title's call could not be judged", why);
            return;
        }
    }
    let id = format!("title-{worker}-{}-{}", wanted.key, wanted.attempt);
    let told = client()
        .record_title_called(root(&worker))
        .key(wanted.key)
        .attempt(wanted.attempt)
        .send(&format!("{id}-called"), LIMIT)
        .await;
    if let Err(why) = told {
        work.log(
            "the call of a title could not be recorded, and is not made",
            why,
        );
        return;
    }
    // Whether it was this try that the worker took: a stale or a repeated one is nothing, and no call is made for it.
    match work.facts(&worker).await {
        Ok(facts) if called(&facts) => {}
        Ok(_) => return,
        Err(why) => {
            work.log("a title's call could not be judged", why);
            return;
        }
    }
    work.outside.moments.reached(TITLE_CALLED);
    let request = worker_rules::title_request(&wanted.text);
    let asked = {
        let model_port = work.outside.model.clone();
        tokio::task::spawn_blocking(move || model_port.ask(&model, &request))
            .await
            .unwrap_or_else(|e| Err(ModelFailure::Failed { why: e.to_string() }))
    };
    let told = match asked {
        Ok(answer) => client()
            .record_title(root(&worker))
            .key(wanted.key)
            .title(answer)
            .send(&format!("{id}-answer"), LIMIT)
            .await
            .map(|_| ()),
        Err(failure) => {
            let retry_at = match &failure {
                ModelFailure::UsageLimit { lifts_at: Some(at) } => Some(stamp(*at)),
                _ => None,
            };
            client()
                .record_title_failed(root(&worker))
                .key(wanted.key)
                .why(failure.to_string())
                .retry_at(retry_at.unwrap_or(angzarr_embedded::Timestamp::UNIX_EPOCH))
                .send(&format!("{id}-answer"), LIMIT)
                .await
                .map(|_| ())
        }
    };
    if let Err(why) = told {
        work.log("the answer to a title's call could not be recorded", why);
    }
}

impl Title for DefaultTitle {
    /// A try that was recorded before is not made again: not by a replay, and not by a daemon that was killed in the middle.
    async fn title_wanted_verdict(
        &self,
        event: &TitleWanted,
        ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<TitleSends>>, Bug> {
        let work = self.work()?;
        let facts = facts_of_source(work, ctx).await?;
        Ok(
            match facts.title_called.contains(&(event.key, event.attempt)) {
                true => Verdict::Skip(nothing()),
                false => Verdict::Deliver,
            },
        )
    }

    async fn title_wanted(
        &self,
        event: &TitleWanted,
        ctx: &ReactorContext,
    ) -> Result<Outputs<TitleSends>, Bug> {
        let work = self.work()?;
        let worker = facts_of_source(work, ctx).await?.name;
        if work.first_title(&worker, event.key, event.attempt) {
            tokio::spawn(make(work.clone(), worker, event.clone()));
        }
        Ok(nothing())
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<TitleSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<TitleSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}
