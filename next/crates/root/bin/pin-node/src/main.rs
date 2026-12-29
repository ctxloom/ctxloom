//! One process of the spike: `pin-node daemon|runner --dir D --nats URL --key-file F [...]`. It says `ready` on
//! its first line once its command receiver answers a request on its own connection, takes one command a
//! line on its input and ends on `quit` or at the end of its input.

#![allow(
    clippy::disallowed_methods,
    reason = "a program's own main reads its arguments and its working directory; the spike is removed again"
)]

use pin_node::{Role, Settings};

fn flag(args: &[String], name: &str) -> Option<String> {
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).cloned()
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let role = match args.first().map(String::as_str) {
        Some("daemon") => Role::Daemon,
        Some("runner") => Role::Runner,
        other => return Err(format!("a role, daemon or runner, not {other:?}").into()),
    };
    let need = |name: &str| flag(&args, name).ok_or(format!("{name} is needed"));
    let millis = |name: &str| flag(&args, name).and_then(|v| v.parse::<u64>().ok());
    let settings = Settings {
        role,
        dir: need("--dir")?.into(),
        nats: need("--nats")?,
        key_file: need("--key-file")?.into(),
        clock_home: flag(&args, "--clock-home").map(Into::into),
        app_on_test_clock: args.iter().any(|a| a == "--app-on-test-clock"),
        put_back_after_ms: millis("--put-back-after-ms"),
        limit_ms: millis("--limit-ms").unwrap_or(30_000),
        aggregates_only: args.iter().any(|a| a == "--aggregates-only"),
        stall: flag(&args, "--stall"),
    };
    pin_node::run(settings).await
}
