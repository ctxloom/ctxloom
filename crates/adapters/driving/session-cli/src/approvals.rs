//! `session asks` and `session answer` (step 8 U4, ruling 142): the permission asks of the
//! sessions the user's daemon runs, listed and answered by the user (S25).
//!
//! ```text
//! ctxloom session asks [--session <harp>]                (this project's waiting asks; under a root)
//! ctxloom session answer <ask> <option> ["<message>"]
//! ctxloom session answer --session <harp> <option> ["<message>"]  (the session's one waiting ask)
//! ```
//!
//! Each is a client of the daemon ([`daemon_api_client::ApprovalAnswers`]). An
//! answer is the ask answered, nothing more: an `allow-always` of a claude
//! ask is kept by claude itself (the answer carries the rule), never written
//! by ctxloom.

use std::io::Write;

use daemon_api_client::ApprovalAnswers;
use daemon_proto::v1;
use presentation::{write_json, Format};

use crate::error::CliFault;
use crate::run::{call_failure, fault, wrote, Done, Failure};
use crate::text::Text;
use crate::{AnswerArgs, AsksArgs, Session, SessionVerb};

/// Whether `session`'s command is `session asks` or `session answer`, which
/// [`asks`] runs.
pub fn is_asks(session: &Session) -> bool {
    matches!(
        session.verb,
        Some(SessionVerb::Asks(_) | SessionVerb::Answer(_))
    )
}

/// Run `session asks` or `session answer` on the user's `answers`.
pub fn asks<A: ApprovalAnswers>(
    session: &Session,
    answers: &A,
    format: Format,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    let Some(verb) = &session.verb else {
        unreachable!("only `session asks` and `session answer`: session_cli::is_asks")
    };
    // Time and I/O: the daemon is called over the network.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            fault(CliFault::Runtime {
                ext_err_txt: e.to_string(),
            })
        })?;
    runtime.block_on(async {
        match verb {
            SessionVerb::Asks(command) => listed(command, answers, format, out).await,
            SessionVerb::Answer(args) => answered(args, answers, format, out).await,
            _ => unreachable!("only `session asks` and `session answer`: session_cli::is_asks"),
        }
    })
}

async fn listed<A: ApprovalAnswers>(
    command: &AsksArgs,
    answers: &A,
    format: Format,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    let listed = answers
        .list_approvals(command.harp.as_deref())
        .await
        .map_err(call_failure)?;
    wrote(match format {
        Format::Text => listing_text(&listed, out),
        _ => write_json(out, &listed),
    })?;
    Ok(Done::default())
}

async fn answered<A: ApprovalAnswers>(
    args: &AnswerArgs,
    answers: &A,
    format: Format,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    let approval = answers
        .approval(&args.target())
        .await
        .map_err(call_failure)?;
    let ask = daemon_api_client::ask_of(&approval).to_string();
    let message = args.message().unwrap_or_default();
    let answered = answers
        .answer(&approval, args.option(), message)
        .await
        .map_err(call_failure)?;
    wrote(match format {
        Format::Text => writeln!(
            out,
            "{}",
            Text::Answered {
                ask,
                option: args.option().to_string(),
            }
            .said()
        ),
        _ => write_json(out, &answered.approval),
    })?;
    Ok(Done::default())
}

/// The words a claude option is shown with (texts.md §6), or an
/// ACP option's own label.
fn label(option: &v1::ApprovalOption) -> String {
    if !option.label.is_empty() {
        return option.label.clone();
    }
    let text = match option.id.as_str() {
        "allow-once" => Text::LabelAllowOnce,
        "allow-session" => Text::LabelAllowSession {
            rule: option.rule.clone(),
        },
        "allow-always" => Text::LabelAllowAlways {
            rule: option.rule.clone(),
        },
        "deny" => Text::LabelDeny,
        other => return other.to_string(),
    };
    text.said()
}

/// The harp a session's resource name ends with.
fn harp_of(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or_default()
}

/// The listing in text (texts.md §6): each ask, what it asks to
/// run, its options and how to answer it.
fn listing_text(listed: &v1::ListApprovalsResponse, out: &mut dyn Write) -> std::io::Result<()> {
    if listed.approvals.is_empty() {
        return writeln!(out, "{}", Text::NoneWaiting.said());
    }
    for approval in &listed.approvals {
        let ask = daemon_api_client::ask_of(approval);
        let asks = Text::Asks {
            child: harp_of(&approval.child).to_string(),
            tool: approval.tool_name.clone(),
            input: approval.input_excerpt.clone(),
        };
        writeln!(out, "{}", asks.said())?;
        let (ask, root) = (ask.to_string(), harp_of(&approval.root).to_string());
        let under = match approval.expire_time.as_ref() {
            Some(t) => Text::AskUnderUntil {
                ask: ask.clone(),
                root,
                seconds: t.seconds,
            },
            None => Text::AskUnder {
                ask: ask.clone(),
                root,
            },
        };
        writeln!(out, "  {}", under.said())?;
        for option in &approval.options {
            writeln!(out, "  {:<15} {}", option.id, label(option))?;
        }
        writeln!(out, "  {}", Text::AnswerWith { ask }.said())?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "approvals.test.rs"]
mod tests;
