//! `ctxloom run --one-shot TEXT`: a role runs once on one request, with no worker. This process is its runner; the daemon opens it
//! for the run's sake, keeps it in no list, and records the run. What the command prints is the answer alone on standard output;
//! how it ended, and everything else, is on standard error, and its exit code is one of the table of `EXIT_CODES`.
//!
//! With `--format json` standard output holds one object: the answer, how it ended, and the exit code.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use door_proto::person::v1 as wire;
use door_proto::sessiondoor::v1 as sessions;
use prost_types::Timestamp;
use serde_json::{json, Value};

use crate::commands::{Context, OneOffEnd, OneOffHow, OneOffOrder, Outcome, StartRefusal};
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
        .sessions
        .open_session(sessions::OpenSessionRequest {
            call_id: (ctx.new_id)(),
            role: role.clone(),
            directory: ctx.directory.display().to_string(),
            text,
            degraded: false,
        })
        .await?;
    let opened = match answer.answer {
        Some(sessions::open_session_answer::Answer::Opened(opened)) => opened,
        Some(sessions::open_session_answer::Answer::Refused(refused)) => {
            let error = refused_open(refused, &role);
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
                call: "open_session_answer".to_owned(),
            })
        }
    };
    let mut notes = String::new();
    // What the role brings that is held back, or not given, is said here as at any start: on the error channel, never in the answer.
    for note in &opened.notes {
        notes.push_str(&format!("note: {}\n", plain::line(note)));
    }
    // A start that is refused after the session is opened (a file changed between the two readings) is told by the session's row.
    let refused: futures::future::BoxFuture<'_, StartRefusal> = {
        let session = opened.session.clone();
        // The desk is borrowed for the call, and the runner takes the future on: it is made here and followed to its end by the runner.
        let row = ctx.sessions.refused_start(session);
        Box::pin(async move {
            let row = row.await;
            // A session that ended with no run says nothing of why in its row: no start was made in its time, or no runner came.
            if row.state == "ended" {
                return StartRefusal {
                    why: "StartNotMade".to_owned(),
                    detail: String::new(),
                    advice: "the start was not made in its time: resume it again, or ask again"
                        .to_owned(),
                };
            }
            StartRefusal {
                why: row.why,
                detail: row.detail,
                advice: row.advice,
            }
        })
    };
    let order = OneOffOrder {
        noted: opened.notes.clone(),
        session: opened.session,
        run: opened.run,
        record: PathBuf::from(opened.record),
        directory: ctx.directory.clone(),
    };
    let end = ctx.runner.run_one_off(order, refused)?;
    Ok(outcome(ctx, end, notes).await)
}

/// What the daemon refuses when it opens the session, as the person is told it.
pub(crate) fn refused_open(refused: sessions::Refused, role: &str) -> CliError {
    // A refusal that is told late (a resume) names the role in its detail, after the unit separator.
    let named = refused.detail.split('\u{1f}').nth(1).unwrap_or_default();
    let role = if !refused.role.is_empty() {
        refused.role
    } else if matches!(
        refused.code.as_str(),
        "no-such-role" | "prompts-off" | "no-container"
    ) && !named.is_empty()
    {
        named.to_owned()
    } else {
        role.to_owned()
    };
    match refused.code.as_str() {
        "no-such-role" if refused.roles.is_empty() => CliError::NoRoles { role },
        "no-such-role" => CliError::NoSuchRole {
            role,
            roles: refused.roles.join(", "),
        },
        "too-large" => {
            let (size, limit) = refused.detail.split_once(' ').unwrap_or_default();
            CliError::TooLarge {
                what: "request".to_owned(),
                size: size.parse().unwrap_or_default(),
                limit: limit.parse().unwrap_or_default(),
            }
        }
        "role-invalid" | "config-invalid" | "start-too-large" => {
            from_fields(&refused.detail, &role).unwrap_or(CliError::StartRefused {
                why: plain::line(&refused.code),
                detail: String::new(),
                advice: String::new(),
            })
        }
        "no-container" => CliError::NoContainer { role },
        "prompts-off" => CliError::PromptsOff { role },
        _ => CliError::StartRefused {
            why: plain::line(&refused.code),
            detail: if refused.detail.is_empty() {
                String::new()
            } else {
                format!(" ({})", plain::line(&refused.detail))
            },
            advice: String::new(),
        },
    }
}

/// A refusal that carries fields, as the start-maker says it: the code, then each field after the unit separator (`\u{1f}`), the names that
/// something may be after the record separator (`\u{1e}`). The texts, codes and exit codes are those of an open that was refused in place.
fn from_fields(detail: &str, role: &str) -> Option<CliError> {
    let mut parts = detail.split('\u{1f}');
    let code = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    let allowed = |s: &str| {
        s.split('\u{1e}')
            .filter(|n| !n.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match (code, rest.as_slice()) {
        ("role-invalid", [role, file, key, problem, names]) => Some(CliError::RoleInvalid {
            role: (*role).to_owned(),
            file: (*file).to_owned(),
            key: (*key).to_owned(),
            allowed: allowed(names),
            problem: (*problem).to_owned(),
        }),
        ("config-invalid", [file, key, problem, names]) => Some(CliError::ConfigInvalid {
            file: (*file).to_owned(),
            key: (*key).to_owned(),
            allowed: allowed(names),
            problem: (*problem).to_owned(),
        }),
        ("start-too-large", [what, size, limit]) => Some(CliError::TooLarge {
            what: (*what).to_owned(),
            size: size.parse().unwrap_or_default(),
            limit: limit.parse().unwrap_or_default(),
        }),
        _ => {
            let _ = role;
            None
        }
    }
}

fn stamp(at: SystemTime) -> Timestamp {
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    Timestamp {
        seconds: i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        nanos: i32::try_from(since.subsec_nanos()).unwrap_or(0),
    }
}

/// The name of the entry that the unanswered ask made, from the inbox, when the daemon can say, as the person finds it there; else the ask
/// is told by the call of the program.
async fn ask_named(ctx: &Context<'_>, run: &str, call: &str) -> String {
    let session = run.rsplit_once('.').map_or(run, |(session, _)| session);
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
        .find(|e| e.from == session && e.kind == wire::EntryKind::EntryPermission as i32)
        .map_or_else(|| call.to_owned(), |e| e.name.clone())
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
        OneOffHow::UnansweredAsk { call, tool, input } => {
            let ask = ask_named(ctx, &end.run, call).await;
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
        OneOffHow::Refused(refused) => (
            "refused",
            Some(
                from_fields(&refused.detail, "").unwrap_or_else(|| CliError::StartRefused {
                    why: plain::line(&refused.why),
                    detail: plain::line(&refused.detail),
                    advice: plain::line(&refused.advice),
                }),
            ),
            json!({}),
        ),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(code: &str, detail: &str) -> sessions::Refused {
        sessions::Refused {
            code: code.to_owned(),
            role: String::new(),
            roles: vec![],
            detail: detail.to_owned(),
        }
    }

    #[test]
    fn a_role_that_is_wrong_a_setting_that_is_wrong_and_an_item_that_is_large_are_told_as_they_always_were(
    ) {
        let said = refused_open(
            refused(
                "role-invalid",
                "role-invalid\u{1f}scribe\u{1f}/p/.ctxloom/config.yaml\u{1f}agents.scribe.mode\u{1f}bad-mode\u{1f}host\u{1e}container",
            ),
            "scribe",
        );
        assert_eq!(
            said,
            CliError::RoleInvalid {
                role: "scribe".into(),
                file: "/p/.ctxloom/config.yaml".into(),
                key: "agents.scribe.mode".into(),
                allowed: "host, container".into(),
                problem: "bad-mode".into(),
            }
        );
        assert_eq!(
            said.exit_code(),
            CliError::RoleInvalid {
                role: String::new(),
                file: String::new(),
                key: String::new(),
                allowed: String::new(),
                problem: String::new()
            }
            .exit_code()
        );
        let large = refused_open(
            refused(
                "start-too-large",
                "start-too-large\u{1f}the command big\u{1f}600000\u{1f}524288",
            ),
            "scribe",
        );
        assert_eq!(
            large,
            CliError::TooLarge {
                what: "the command big".into(),
                size: 600_000,
                limit: 524_288
            }
        );
        let config = refused_open(
            refused(
                "config-invalid",
                "config-invalid\u{1f}/h/config.json\u{1f}ask.wait\u{1f}bad-value\u{1f}a time",
            ),
            "scribe",
        );
        assert!(matches!(config, CliError::ConfigInvalid { .. }));
    }
}
