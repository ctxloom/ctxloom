//! What a runner sends up its link: each record a fact is written as
//! ([`runner_core::written`]), as the runner protocol's `Record` of it. Each
//! goes up as the very book the daemon's recorder writes for it (its stream,
//! its fact and its key), so a child's facts are one record whichever hosts
//! it, and a resend is a DUPLICATE.

use angzarr_embedded::v1::{fact_page, ReferenceBook};
use daemon_proto::google::protobuf::Any;
use daemon_proto::runner::{
    self as v1, turn_request, Hello, OwnStream, RecordRequest, TurnRequest,
};
use run_control::frontend::{Fed, Taken};
use runner_core::Written;
use runs_application::Identity;

/// The `Record` of `written` by the runner of `who`.
pub fn record_of(written: &Written, who: &Identity) -> RecordRequest {
    let book = match written {
        Written::Runner(fact) => fact.book(who),
        Written::Observed(observation) => observation.book(&who.session, &who.run),
        Written::Fed(fed) => runs_application::turn_fed_book(&who.run, fed.turn, &fed.message_ids),
        Written::Unhanded(lost, ordinal) => {
            runs_application::held_lost_book(&who.run, lost.turn, &lost.message_ids, *ordinal)
        }
    };
    request_of(&book)
}

/// A fact book of the runner's own run or session as the `Record` of it.
fn request_of(book: &ReferenceBook) -> RecordRequest {
    let stream = match book.cover.as_ref().map(|cover| cover.aggregate.as_str()) {
        Some(runs::RUN_DOMAIN) => OwnStream::Run,
        Some(sessions::SESSION_DOMAIN) => OwnStream::Session,
        _ => OwnStream::Unspecified,
    };
    let page = book.page.as_ref();
    RecordRequest {
        stream: stream.into(),
        fact_id: match page.and_then(|page| page.provenance.as_ref()) {
            Some(fact_page::Provenance::External(origin)) => origin.external_id.clone(),
            _ => String::new(),
        },
        fact: page
            .and_then(|page| page.payload.as_ref())
            .map(|payload| Any {
                type_url: payload.type_url.clone(),
                value: payload.value.to_vec(),
            }),
        tree: String::new(),
    }
}

/// A feed down a Turn stream as the run client reads it.
pub(crate) fn fed_of(feed: &v1::Feed) -> Fed {
    Fed {
        sequence: feed.sequence,
        message_id: feed.message_id.clone(),
        text: feed.text.clone(),
        delivery: delivery_of(feed.delivery),
    }
}

/// The delivery a feed's wire number says; a missing one is a wake.
fn delivery_of(delivery: i32) -> sessions::Delivery {
    use daemon_proto::ctxloom::r#type::v1::Delivery as Wire;
    match Wire::try_from(delivery).unwrap_or(Wire::Wake) {
        Wire::Steer => sessions::Delivery::Steer,
        Wire::Urgent => sessions::Delivery::Urgent,
        Wire::Interrupt => sessions::Delivery::Interrupt,
        Wire::Wake | Wire::Unspecified => sessions::Delivery::Wake,
    }
}

/// The run client's first message up: its session, and the last sequence it
/// handled, so the daemon feeds only what came after.
pub(crate) fn hello_of(session: &str, resume_after: u64) -> Hello {
    Hello {
        session: session.to_string(),
        pid: std::process::id(),
        resume_after,
        ..Hello::default()
    }
}

/// How the client answers message `id` up the Turn stream. An already
/// handled feed is answered `Already`, so the daemon's keyed record of it is
/// a duplicate and nothing is posted twice.
pub(crate) fn took_of(id: &str, taken: &Taken) -> TurnRequest {
    let kind = match taken {
        Taken::Posted | Taken::Already => turn_request::Kind::Took(v1::Took {
            message_id: id.to_string(),
            queued: match taken {
                Taken::Already => v1::Queued::Already,
                _ => v1::Queued::Written,
            }
            .into(),
        }),
        Taken::Refused { why } => turn_request::Kind::Refused(v1::Refused {
            message_id: id.to_string(),
            why: why.clone(),
        }),
    };
    TurnRequest { kind: Some(kind) }
}

#[cfg(test)]
#[path = "up.test.rs"]
mod tests;
