//! The hooks of the agent as its body hears them: what they say of the turns goes to the body, and a hook that takes a text into the
//! conversation is answered with the guidance that the run decided is due (`guide`).

use std::sync::Arc;

use futures::future::BoxFuture;
use worker_ports::CallId;
use worker_runner::RunnerBody;

use super::door::HookSink;
use super::guide::Guides;
use crate::programs;

/// The hooks of the agent, as the body hears them: read by Claude's adapter into what the agent's stream would say. It holds the body and
/// the guides, which are handles: what the agent holds of the guidance is the run's.
pub(super) struct BodyHooks(pub(super) Arc<RunnerBody>, pub(super) Arc<Guides>);

impl HookSink for BodyHooks {
    fn heard(&self, call: CallId, event: String, payload: Vec<u8>) -> BoxFuture<'static, Vec<u8>> {
        let (body, guides) = (Arc::clone(&self.0), Arc::clone(&self.1));
        Box::pin(async move {
            let named = event.clone();
            // What the hook says of a turn is told as it is; the run knows whether a turn runs. The body tells the record from the thread it
            // is on, which waits: not a thread of the runtime's.
            let (guidance, compacted) = tokio::task::spawn_blocking(move || {
                let payload = String::from_utf8_lossy(&payload);
                let heard = programs::chosen().hear(&named, &payload, &worker_ports::ids_in);
                if let Some(word) = heard.word {
                    body.word(word);
                }
                if let Some(seen) = heard.seen {
                    body.observe(seen);
                }
                (heard.guidance, heard.compacted)
            })
            .await
            .unwrap_or_default();
            if compacted {
                if let Some(guide) = guides.current().await {
                    guide.shortened().await;
                }
            }
            let Some(hook) = guidance else {
                return Vec::new();
            };
            let Some(guide) = guides.current().await else {
                return Vec::new();
            };
            guide
                .answer(call.as_str(), hook)
                .await
                .map(|text| programs::chosen().hook_answer(&event, &text))
                .unwrap_or_default()
        })
    }
}
