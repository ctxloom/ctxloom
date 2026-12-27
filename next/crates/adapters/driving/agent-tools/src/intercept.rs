//! What the engine's input holds that rmcp does not know: Claude sends `server/discover` before
//! `initialize`, and waits for an answer. It is answered `{}` here, as today's server does, and
//! never passed on. Everything else goes on as it came, a `notifications/cancelled` included
//! (rmcp ends the call it names).

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt};

/// What one line of the engine's input is to the transport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Intercepted {
    /// Answered here, never passed on: this line is the answer.
    Answer(String),
    Pass,
}

pub(crate) fn intercepted(line: &str) -> Intercepted {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Intercepted::Pass;
    };
    match (
        message.get("method").and_then(Value::as_str),
        message.get("id"),
    ) {
        (Some("server/discover"), Some(id)) => {
            Intercepted::Answer(json!({"jsonrpc": "2.0", "id": id, "result": {}}).to_string())
        }
        _ => Intercepted::Pass,
    }
}

/// Pump the engine's `input` into `feed`, a line at a time; `answer` takes what is answered here.
/// `feed` is shut down when the input ends.
pub(crate) async fn pump<R, W>(
    input: R,
    mut feed: W,
    answer: impl Fn(String),
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = tokio::io::BufReader::new(input).lines();
    while let Some(line) = lines.next_line().await? {
        if let Intercepted::Answer(answered) = intercepted(&line) {
            answer(answered + "\n");
            continue;
        }
        feed.write_all(line.as_bytes()).await?;
        feed.write_all(b"\n").await?;
        feed.flush().await?;
    }
    feed.shutdown().await
}
