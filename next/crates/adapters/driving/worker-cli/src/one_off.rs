//! `ctxloom run --one-shot TEXT`: a role runs once on one request, with no worker. This process is its runner; the daemon opens it
//! for the run's sake, keeps it in no list, and records the run. What the command prints is the answer alone on standard output;
//! how it ended, and everything else, is on standard error, and its exit code is one of the table of `EXIT_CODES`.
//!
//! With `--format json` standard output holds one object: the answer, how it ended, and the exit code.

use std::time::{SystemTime, UNIX_EPOCH};

use door_proto::person::v1 as wire;
use prost_types::Timestamp;
use serde_json::{json, Value};

use crate::commands::{refusal, Context, OneOffEnd, OneOffHow, Outcome};
use crate::error::CliError;
use crate::plain;
use crate::render;

/// The request: the text, or standard input when it is `-`. A request is never empty.
fn request(ctx: &Context<'_>, given: String) -> Result<String, CliError> {
    let text = if given == "-" {
        if ctx.stdin.is_terminal() {
            return Err(CliError::NoRequest);
        }
        let read = ctx
            .stdin
            .read_all()
            .map_err(|e| CliError::StdinUnreadable {
                ext_err_txt: e.to_string(),
            })?;
        // A text that ends a line does not carry the line's end.
        read.strip_suffix('\n').unwrap_or(&read).to_owned()
    } else {
        given
    };
    if text.trim().is_empty() {
        return Err(CliError::NoRequest);
    }
    Ok(text)
}

pub(crate) async fn run(
    ctx: &Context<'_>,
    role: String,
    text: String,
) -> Result<Outcome, CliError> {
    let text = request(ctx, text)?;
    let answer = ctx
        .desk
        .open_worker(wire::OpenWorkerRequest {
            call_id: (ctx.new_id)(),
            role,
            title: String::new(),
            directory: ctx.directory.display().to_string(),
            one_off: true,
            text,
            degraded: false,
        })
        .await?;
    let started = match answer.answer {
        Some(wire::open_worker_answer::Answer::Started(started)) => started,
        Some(wire::open_worker_answer::Answer::Refused(refused)) => {
            let error = refusal(refused, ctx.zone);
            // A request that is too large is a request written wrongly: nothing was started, and another text is the remedy.
            if matches!(error, CliError::TooLarge { .. }) {
                let mut out = Outcome::refused(&error);
                out.code = crate::commands::WRITTEN_WRONGLY;
                return Ok(out);
            }
            return Err(error);
        }
        None => {
            return Err(CliError::EmptyAnswer {
                call: "open_worker_answer".to_owned(),
            })
        }
    };
    let Some(order) = started.order else {
        return Err(CliError::EmptyAnswer {
            call: "open_worker_answer".to_owned(),
        });
    };
    let mut notes = String::new();
    if started.prompts_off {
        let role = order
            .loadout
            .as_ref()
            .map(|l| l.role.as_str())
            .unwrap_or_default();
        notes.push_str(&format!(
            "note: the role {} has its permission prompts off, and the setting allows that on the host\n",
            plain::line(role)
        ));
    }
    // What the role brings that is held back, or not given, is said here as at any start: on the error channel, never in the answer.
    for note in &started.notes {
        notes.push_str(&format!("note: {}\n", plain::line(note)));
    }
    let end = ctx.runner.run_one_off(order)?;
    Ok(outcome(ctx, end, notes).await)
}

fn stamp(at: SystemTime) -> Timestamp {
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    Timestamp {
        seconds: i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        nanos: i32::try_from(since.subsec_nanos()).unwrap_or(0),
    }
}

/// The name of the entry that the unanswered ask made, from the inbox, when the daemon can say; else the ask is "of this run".
async fn ask_named(ctx: &Context<'_>, run: &str) -> String {
    let listed = ctx
        .desk
        .list_inbox(wire::ListInboxRequest { ended: true })
        .await
        .ok()
        .map(|l| l.entries)
        .unwrap_or_default();
    listed
        .iter()
        .rev()
        .find(|e| e.from == run && e.kind == wire::EntryKind::EntryPermission as i32)
        .map_or_else(|| format!("of the run {run}"), |e| e.name.clone())
}

async fn outcome(ctx: &Context<'_>, end: OneOffEnd, notes: String) -> Outcome {
    let (word, error, extra) = match &end.how {
        OneOffHow::Answered => ("answered", None, json!({})),
        OneOffHow::Failed { why } => (
            "failed",
            Some(CliError::OneOffFailed {
                why: plain::line(why),
            }),
            json!({}),
        ),
        OneOffHow::UsageLimit { lifts_at } => {
            let lifts = match lifts_at {
                Some(at) => format!("it lifts at {}", render::clock(&stamp(*at), ctx.zone)),
                None => "it is not known when it lifts".to_owned(),
            };
            let extra = lifts_at.map_or_else(
                || json!({"lifts_at": Value::Null}),
                |at| json!({"lifts_at": render::rfc3339(&stamp(at))}),
            );
            ("usage-limit", Some(CliError::UsageLimit { lifts }), extra)
        }
        OneOffHow::UnansweredAsk { tool, input } => {
            let ask = ask_named(ctx, &end.run).await;
            (
                "unanswered-ask",
                Some(CliError::AskUnanswered {
                    ask: ask.clone(),
                    tool: plain::line(tool),
                    input: plain::line(input),
                }),
                json!({"ask": ask, "tool": tool}),
            )
        }
        OneOffHow::Signalled { signal } => (
            "interrupted",
            Some(CliError::Interrupted { signal: *signal }),
            json!({"signal": signal}),
        ),
    };
    let code = error.as_ref().map_or(0, CliError::exit_code);
    let mut stderr = notes;
    if let Some(error) = &error {
        stderr.push_str(&Outcome::refused(error).stderr);
    }
    let stdout = if ctx.json {
        let mut object = json!({
            "run": end.run,
            "answer": end.answer,
            "ended": word,
            "code": code,
        });
        if let (Some(into), Some(more)) = (object.as_object_mut(), extra.as_object()) {
            into.extend(more.clone());
        }
        render::pretty(&object)
    } else if error.is_none() {
        // What the agent wrote is the answer, as it wrote it; a text that does not end its line gets the line's end.
        let mut text = plain::block(&end.answer);
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text
    } else {
        String::new()
    };
    Outcome {
        code,
        stdout,
        stderr,
    }
}
