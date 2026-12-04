//! `session asks` over a fake daemon: the listing and an answer. An
//! `allow-always` is answered like any option: ctxloom writes no rule.

use std::cell::RefCell;

use clap::FromArgMatches;
use daemon_api_client::{Answered, ApiRejection, ApprovalAnswers, CallError, Rejection};
use daemon_proto::v1;
use presentation::Format;

use super::{asks, is_asks};
use crate::{noun, Session};

struct Fake {
    approval: v1::Approval,
    /// Refuse the answer, as the daemon does an ask that is no longer waiting.
    refused: bool,
    calls: RefCell<Vec<String>>,
}

fn waiting(option: (&str, &str, &str)) -> v1::Approval {
    v1::Approval {
        name: "projects/calm-otter/approvals/ask-tidy-wren".to_string(),
        child: "projects/calm-otter/sessions/brisk-copper-moth".to_string(),
        root: "projects/calm-otter/sessions/amber-quiet-heron".to_string(),
        engine: "claude-code".to_string(),
        tool_name: "Bash".to_string(),
        input_excerpt: "{\"command\":\"rm -rf build/\"}".to_string(),
        state: "waiting".to_string(),
        options: vec![
            v1::ApprovalOption {
                id: "allow-once".to_string(),
                kind: "allow_once".to_string(),
                ..v1::ApprovalOption::default()
            },
            v1::ApprovalOption {
                id: option.0.to_string(),
                kind: option.1.to_string(),
                rule: option.2.to_string(),
                ..v1::ApprovalOption::default()
            },
        ],
        ..v1::Approval::default()
    }
}

fn fake(approval: v1::Approval) -> Fake {
    Fake {
        approval,
        refused: false,
        calls: RefCell::new(Vec::new()),
    }
}

impl ApprovalAnswers for Fake {
    async fn list_approvals(
        &self,
        root: Option<&str>,
    ) -> Result<v1::ListApprovalsResponse, CallError> {
        self.calls
            .borrow_mut()
            .push(format!("list {}", root.unwrap_or("-")));
        Ok(v1::ListApprovalsResponse {
            approvals: vec![self.approval.clone()],
            ..v1::ListApprovalsResponse::default()
        })
    }

    async fn approval(&self, word: &str) -> Result<v1::Approval, CallError> {
        self.calls.borrow_mut().push(format!("approval {word}"));
        Ok(self.approval.clone())
    }

    async fn answer(
        &self,
        approval: &v1::Approval,
        option: &str,
        message: &str,
    ) -> Result<Answered, CallError> {
        self.calls
            .borrow_mut()
            .push(format!("answer {option} {message}"));
        if self.refused {
            return Err(CallError::Refused(Rejection::Api(
                ApiRejection::ApprovalNoneWaiting {
                    harp: daemon_api_client::ask_of(approval).to_string(),
                },
            )));
        }
        let mut answered = approval.clone();
        answered.state = "answered".to_string();
        answered.option = option.to_string();
        Ok(Answered {
            approval: answered,
            applied: true,
        })
    }
}

/// `session <args>`: `answer ...` is the answer verb; anything else (a harp,
/// or nothing) is what `session asks` takes.
fn parsed(args: &[&str]) -> Session {
    let verb = if args.first() == Some(&"answer") {
        &[][..]
    } else {
        &["asks"][..]
    };
    let matches = noun()
        .try_get_matches_from(
            ["session"]
                .into_iter()
                .chain(verb.iter().copied())
                .chain(args.iter().copied()),
        )
        .expect("the line parses");
    Session::from_arg_matches(&matches).expect("the matches read")
}

fn ran(args: &[&str], fake: &Fake, format: Format) -> (Result<bool, String>, String) {
    let mut out = Vec::new();
    let done = asks(&parsed(args), fake, format, &mut out);
    let out = String::from_utf8(out).unwrap();
    let done = done
        .map(|d| d.would_change)
        .map_err(|f| coded_diagnostic::Diagnostic::code(&*f.failure.cause).to_string());
    (done, out)
}

const ALWAYS: (&str, &str, &str) = ("allow-always", "allow_always", "Bash(rm -rf build/)");

#[test]
fn asks_and_answer_are_their_own_verbs() {
    assert!(is_asks(&parsed(&[])));
    assert!(is_asks(&parsed(&["answer", "ask-a-b", "deny"])));
}

#[test]
fn bare_it_lists_the_waiting_asks_under_a_root_when_named() {
    let fake = fake(waiting(ALWAYS));
    let (done, out) = ran(&["amber-quiet-heron"], &fake, Format::Json);
    assert_eq!(done, Ok(false));
    assert_eq!(fake.calls.borrow()[0], "list amber-quiet-heron");
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["approvals"][0]["tool_name"], "Bash");
    let (_, text) = ran(&[], &fake, Format::Text);
    assert!(
        text.contains("brisk-copper-moth asks to run Bash"),
        "{text}"
    );
    assert!(
        text.contains("ask ask-tidy-wren, under amber-quiet-heron"),
        "{text}"
    );
    assert!(text.contains("allow-once      Allow once"), "{text}");
    assert!(
        text.contains("Always allow Bash(rm -rf build/): claude keeps it in this repo's .claude/settings.local.json"),
        "{text}"
    );
    assert!(
        text.contains("answer: ctxloom session answer ask-tidy-wren <option>"),
        "{text}"
    );
    assert_eq!(fake.calls.borrow()[1], "list -");
}

#[test]
fn an_empty_listing_says_nothing_waits() {
    struct Empty;
    impl ApprovalAnswers for Empty {
        async fn list_approvals(
            &self,
            _: Option<&str>,
        ) -> Result<v1::ListApprovalsResponse, CallError> {
            Ok(v1::ListApprovalsResponse::default())
        }
        async fn approval(&self, _: &str) -> Result<v1::Approval, CallError> {
            unreachable!()
        }
        async fn answer(&self, _: &v1::Approval, _: &str, _: &str) -> Result<Answered, CallError> {
            unreachable!()
        }
    }
    let mut out = Vec::new();
    asks(&parsed(&[]), &Empty, Format::Text, &mut out).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "no ask is waiting\n");
}

#[test]
fn an_answer_names_its_option_and_message() {
    let fake = fake(waiting(ALWAYS));
    let (done, out) = ran(
        &["answer", "brisk-copper-moth", "deny", "not yet"],
        &fake,
        Format::Text,
    );
    assert_eq!(done, Ok(false));
    assert_eq!(
        *fake.calls.borrow(),
        ["approval brisk-copper-moth", "answer deny not yet"]
    );
    assert_eq!(out, "ask-tidy-wren: answered deny\n");
}

#[test]
fn allow_always_is_answered_like_any_option_and_ctxloom_writes_no_rule() {
    let fake = fake(waiting(ALWAYS));
    let (done, out) = ran(
        &["answer", "brisk-copper-moth", "allow-always"],
        &fake,
        Format::Text,
    );
    assert_eq!(done, Ok(false));
    assert_eq!(
        *fake.calls.borrow(),
        ["approval brisk-copper-moth", "answer allow-always "]
    );
    assert_eq!(out, "ask-tidy-wren: answered allow-always\n");
}

#[test]
fn an_answer_takes_no_yes_flag() {
    let matches = noun().try_get_matches_from([
        "session",
        "answer",
        "ask-tidy-wren",
        "allow-always",
        "--yes",
    ]);
    assert!(matches.is_err());
}

#[test]
fn an_always_without_a_rule_is_relayed() {
    // ACP's allow_always (Q4): no rule, so nothing written.
    let fake = fake(waiting(("allow-always", "allow_always", "")));
    let (done, _) = ran(
        &["answer", "ask-tidy-wren", "allow-always"],
        &fake,
        Format::Text,
    );
    assert_eq!(done, Ok(false));
    assert_eq!(
        *fake.calls.borrow(),
        ["approval ask-tidy-wren", "answer allow-always "]
    );
}

#[test]
fn a_refused_answer_is_the_refusal_and_nothing_is_said() {
    let mut fake = fake(waiting(ALWAYS));
    fake.refused = true;
    let (done, _) = ran(
        &["answer", "ask-tidy-wren", "allow-once"],
        &fake,
        Format::Text,
    );
    assert_eq!(
        done,
        Err("daemon-api-contract-approval-none-waiting".to_string())
    );
}

#[test]
fn an_ask_of_another_project_is_answered_by_its_full_name() {
    let mut other = fake(waiting(ALWAYS));
    other.approval.name = "projects/stipulate-unmade-pedicure/approvals/ask-broken-pursuit".into();
    let name = other.approval.name.clone();
    let (done, _) = ran(&["answer", &name, "allow-always"], &other, Format::Json);
    assert_eq!(done, Ok(false));
    assert_eq!(
        *other.calls.borrow(),
        [
            format!("approval {name}"),
            "answer allow-always ".to_string()
        ]
    );
}

// The extension drives the CLI with `--format json`: a successful answer is
// the settled Approval as proto3 JSON, not prose.
#[test]
fn a_successful_answer_in_json_is_the_approval() {
    let fake = fake(waiting(ALWAYS));
    let (done, out) = ran(
        &["answer", "brisk-copper-moth", "deny"],
        &fake,
        Format::Json,
    );
    assert!(done.is_ok(), "{done:?}");
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        json["name"].as_str().unwrap().contains("approvals/"),
        "{out}"
    );
}

#[test]
fn test_another_session_verb_is_not_asks() {
    let matches = noun()
        .try_get_matches_from(["session", "list"])
        .expect("the line parses");
    let session = Session::from_arg_matches(&matches).expect("the matches read");
    assert!(!is_asks(&session));
}
