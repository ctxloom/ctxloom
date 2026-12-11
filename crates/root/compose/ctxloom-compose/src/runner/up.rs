//! What a runner sends up its link: each record a fact is written as
//! ([`runner_core::written`]), as the runner protocol's `Record` of it. Each
//! goes up as the very book the daemon's recorder writes for it (its stream,
//! its fact and its key), so a child's facts are one record whichever hosts
//! it, and a resend is a DUPLICATE.

use angzarr_embedded::v1::{command_page, CommandBook};
use daemon_proto::google::protobuf::Any;
use daemon_proto::runner::{OwnStream, RecordRequest};
use runner_core::Written;
use runs_application::Identity;

/// The `Record` of `written` by the runner of `who`.
pub fn record_of(written: &Written, who: &Identity) -> RecordRequest {
    let book = match written {
        Written::Runner(fact) => fact.book(who),
        Written::Observed(observation) => observation.book(&who.session),
        Written::Fed(fed) => runs_application::turn_fed_book(&who.run, fed.turn, &fed.message_ids),
    };
    request_of(&book)
}

/// A fact book of the runner's own run or session as the `Record` of it.
fn request_of(book: &CommandBook) -> RecordRequest {
    let stream = match book.cover.as_ref().map(|cover| cover.domain.as_str()) {
        Some(runs::RUN_DOMAIN) => OwnStream::Run,
        Some(sessions::SESSION_DOMAIN) => OwnStream::Session,
        _ => OwnStream::Unspecified,
    };
    let fact = match book.page.as_ref().and_then(|page| page.body.as_ref()) {
        Some(command_page::Body::Fact(fact)) => Some(fact),
        _ => None,
    };
    RecordRequest {
        stream: stream.into(),
        fact_id: fact
            .and_then(|fact| fact.origin.as_ref())
            .map(|origin| origin.external_id.clone())
            .unwrap_or_default(),
        fact: fact
            .and_then(|fact| fact.payload.as_ref())
            .map(|payload| Any {
                type_url: payload.type_url.clone(),
                value: payload.value.clone(),
            }),
    }
}

#[cfg(test)]
#[path = "up.test.rs"]
mod tests;
