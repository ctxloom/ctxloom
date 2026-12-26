use std::time::Duration;

use async_nats::ConnectOptions;
use bearer_token::Token;

/// How long the bus is given to answer one request of [`answers`].
const LOOK_BOUND: Duration = Duration::from_secs(2);

/// How a client of the bus presents itself: with the shared key, and willing to wait for a bus that is not up yet or
/// that went away (it connects in the background and goes on trying).
///
/// The key is copied into the client's own string, which async-nats keeps; it is in no log of this crate.
pub fn client_options(key: &Token) -> ConnectOptions {
    ConnectOptions::with_token(key.to_text().to_string())
        .retry_on_initial_connect()
        .connection_timeout(LOOK_BOUND)
}

/// Whether the bus at `url` takes `key` and answers JetStream: the account's info is asked and given.
pub async fn answers(url: &str, key: &Token) -> bool {
    let options =
        ConnectOptions::with_token(key.to_text().to_string()).connection_timeout(LOOK_BOUND);
    let Ok(Ok(client)) = tokio::time::timeout(LOOK_BOUND, options.connect(url)).await else {
        return false;
    };
    let jetstream = async_nats::jetstream::new(client);
    tokio::time::timeout(LOOK_BOUND, jetstream.query_account())
        .await
        .is_ok_and(|account| account.is_ok())
}
