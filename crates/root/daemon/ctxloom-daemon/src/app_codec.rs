//! The application's codec: every message of every domain the daemon's core registers, by type
//! URL, as angzarr's registry reads the store back through it and a byte transport carries pages
//! with it. Each domain crate generates a codec of its own layers (`codec()`); the application's is
//! the layers' together, a message looked up in the first that knows it.

use angzarr_embedded::Any;
use angzarr_embedded::Message;
use angzarr_embedded::{Codec, CodecError, MessageCodec};

/// The domains' codecs, side by side.
pub(crate) struct AppCodec {
    layers: Vec<MessageCodec>,
}

/// The codec of every domain the daemon's core registers.
pub(crate) fn app_codec() -> AppCodec {
    AppCodec {
        layers: vec![
            sessions::codec(),
            runs::codec(),
            projects::codec(),
            trust::codec(),
            station::codec(),
            library_tree::codec(),
            user_settings::codec(),
            distill_runs::codec(),
            tree_viewers::codec(),
            approvals::codec(),
            scheduler::codec(),
        ],
    }
}

impl Codec for AppCodec {
    fn decode(&self, any: &Any) -> Result<Message, CodecError> {
        let mut refused = CodecError::UnknownType {
            type_url: any.type_url.clone(),
        };
        for layer in &self.layers {
            match layer.decode(any) {
                Err(unknown @ CodecError::UnknownType { .. }) => refused = unknown,
                answered => return answered,
            }
        }
        Err(refused)
    }

    fn encode(&self, message: &Message) -> Result<Any, CodecError> {
        let mut refused = CodecError::Unencodable {
            type_url: message.type_url().to_string(),
        };
        for layer in &self.layers {
            match layer.encode(message) {
                Err(unencodable @ CodecError::Unencodable { .. }) => refused = unencodable,
                answered => return answered,
            }
        }
        Err(refused)
    }
}

#[cfg(test)]
#[path = "app_codec.test.rs"]
mod tests;
