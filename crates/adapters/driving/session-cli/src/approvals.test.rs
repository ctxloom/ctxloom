//! `session asks` over a fake daemon: the listing and an answer. An
//! `allow-always` is answered like any option: ctxloom writes no rule.

use std::cell::RefCell;

use clap::FromArgMatches;
use daemon_api_client::{
    AnswerTarget, Answered, ApiRejection, ApprovalAnswers, CallError, Rejection,
};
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

    async fn approval(&self, target: &AnswerTarget) -> Result<v1::Approval, CallError> {
        let (kind, word) = match target {
            AnswerTarget::Ask(word) => ("ask", word),
            AnswerTarget::Session(word) => ("session", word),
        };
        self.calls
            .borrow_mut()
            .push(format!("approval {kind} {word}"));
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

/// `session <args>`: `answer ...` is the answer verb; anything else (a flag,
/// or nothing) is what `session asks` takes.
fn parsed(args: &[&str]) -> Session {
    try_parsed(args).expect("the line parses")
}

fn try_parsed(args: &[&str]) -> Result<Session, clap::Error> {
    let verb = if args.first() == Some(&"answer") {
        &[][..]
    } else {
        &["asks"][..]
    };
    let matches = noun().try_get_matches_from(
        ["session"]
            .into_iter()
            .chain(verb.iter().copied())
            .chain(args.iter().copied()),
    )?;
    Ok(Session::from_arg_matches(&matches).expect("the matches read"))
}

fn ran(args: &[&str], fake: &Fake, format: Format) -> (Result<bool, String>, String) {
    let mut out = Vec::new();
    let done = asks(&parsed(args), fake, &crate::speaker(format), &mut out);
    let out = String::from_utf8(out).unwrap();
    let done = done
        .map(|d| d.would_change)
        .map_err(|f| coded_diagnostic::Diagnostic::code(&*f.failure.cause).to_string());
    (done, out)
}

const ALWAYS: (&str, &str, &str) = ("allow-always", "allow_always", "Bash(rm -rf build/)");

/// `session asks` and `session answer` are recognised as the asks verb, while other verbs are not.
#[test]
fn asks_and_answer_are_their_own_verbs() {
    assert!(is_asks(&parsed(&[])));
    assert!(is_asks(&parsed(&["answer", "ask-a-b", "deny"])));
}

/// `session asks` lists the waiting asks, narrowed to a root session when one is named, in JSON and in text with each ask's options and the command that answers it.
#[test]
fn bare_it_lists_the_waiting_asks_under_a_root_when_named() {
    let fake = fake(waiting(ALWAYS));
    let (done, out) = ran(&["--session", "amber-quiet-heron"], &fake, Format::Json);
    assert_eq!(done, Ok(false));
    assert_eq!(fake.calls.borrow()[0], "list amber-quiet-heron");
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    let json = json["value"].clone();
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

/// With no ask waiting, the listing says so in words instead of printing nothing.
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
        async fn approval(&self, _: &AnswerTarget) -> Result<v1::Approval, CallError> {
            unreachable!()
        }
        async fn answer(&self, _: &v1::Approval, _: &str, _: &str) -> Result<Answered, CallError> {
            unreachable!()
        }
    }
    let mut out = Vec::new();
    asks(
        &parsed(&[]),
        &Empty,
        &crate::speaker(Format::Text),
        &mut out,
    )
    .unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "no ask is waiting\n");
}

/// An answer sends the chosen option and message for the named session's ask and says which option answered it.
#[test]
fn an_answer_names_its_option_and_message() {
    let fake = fake(waiting(ALWAYS));
    let (done, out) = ran(
        &[
            "answer",
            "--session",
            "brisk-copper-moth",
            "deny",
            "not yet",
        ],
        &fake,
        Format::Text,
    );
    assert_eq!(done, Ok(false));
    assert_eq!(
        *fake.calls.borrow(),
        ["approval session brisk-copper-moth", "answer deny not yet"]
    );
    assert_eq!(out, "ask-tidy-wren: answered deny\n");
}

/// An `allow-always` answer is relayed like any other option; ctxloom writes no permission rule of its own.
#[test]
fn allow_always_is_answered_like_any_option_and_ctxloom_writes_no_rule() {
    let fake = fake(waiting(ALWAYS));
    let (done, out) = ran(
        &["answer", "--session", "brisk-copper-moth", "allow-always"],
        &fake,
        Format::Text,
    );
    assert_eq!(done, Ok(false));
    assert_eq!(
        *fake.calls.borrow(),
        ["approval session brisk-copper-moth", "answer allow-always "]
    );
    assert_eq!(out, "ask-tidy-wren: answered allow-always\n");
}

/// An answer takes no `--yes` flag: the option named is sent as it is, with no confirmation step.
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

/// An `allow-always` option that carries no rule is still relayed as chosen, with nothing written.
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
        ["approval ask ask-tidy-wren", "answer allow-always "]
    );
}

/// When the daemon refuses an answer, such as for an ask no longer waiting, the command fails with that refusal and prints no success.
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

/// An ask of another project is answered by its full resource name, which is passed to the daemon as given.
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
            format!("approval ask {name}"),
            "answer allow-always ".to_string()
        ]
    );
}

/// A verb other than asks or answer is not routed to the asks handler.
#[test]
fn test_another_session_verb_is_not_asks() {
    let matches = noun()
        .try_get_matches_from(["session", "list"])
        .expect("the line parses");
    let session = Session::from_arg_matches(&matches).expect("the matches read");
    assert!(!is_asks(&session));
}

/// The harp is a `--session` flag wherever it is optional or the ask id is the positional: a bare
/// harp where a flag now goes is a usage error, not a guess at what the word is.
#[test]
fn asks_takes_its_root_as_a_session_flag_and_no_positional() {
    assert!(try_parsed(&["--session", "amber-quiet-heron"]).is_ok());
    assert!(
        try_parsed(&["amber-quiet-heron"]).is_err(),
        "a positional harp must be refused"
    );
}

/// `session answer <ask> <option> [message]` takes the ask id as its first positional.
#[test]
fn answer_takes_the_ask_id_as_its_positional() {
    let fake = fake(waiting(ALWAYS));
    let (done, _) = ran(
        &["answer", "ask-tidy-wren", "deny", "no"],
        &fake,
        Format::Text,
    );
    assert_eq!(done, Ok(false));
    assert_eq!(
        *fake.calls.borrow(),
        ["approval ask ask-tidy-wren", "answer deny no"]
    );
}

/// With `--session`, answer takes only the option and an optional message, and refuses a missing option or a surplus word.
#[test]
fn answer_with_a_session_flag_takes_the_option_and_message_only() {
    assert!(try_parsed(&["answer", "--session", "brisk-copper-moth"]).is_err());
    assert!(try_parsed(&[
        "answer",
        "--session",
        "brisk-copper-moth",
        "deny",
        "no",
        "extra"
    ])
    .is_err());
}

/// Without `--session`, answer needs both an ask id and an option.
#[test]
fn answer_without_a_session_flag_needs_an_ask_and_an_option() {
    assert!(try_parsed(&["answer", "ask-tidy-wren"]).is_err());
    assert!(try_parsed(&["answer"]).is_err());
}

/// A harp-shaped word in the ask slot is an ask id as far as the CLI is concerned (the daemon
/// refuses it); the CLI never reads the text to decide which it is.
#[test]
fn a_harp_shaped_word_in_the_ask_slot_is_still_an_ask() {
    let fake = fake(waiting(ALWAYS));
    let (_, _) = ran(
        &["answer", "brisk-copper-moth", "deny"],
        &fake,
        Format::Text,
    );
    assert_eq!(fake.calls.borrow()[0], "approval ask brisk-copper-moth");
}

/// Each verb's json is the `ctxloom.v2` message the daemon served, whole.
#[test]
fn the_listing_and_the_answer_print_the_served_v2_messages() {
    let fake = fake(waiting(ALWAYS));
    let (done, out) = ran(&[], &fake, Format::Json);
    assert!(done.is_ok(), "{done:?}");
    crate::assert_prints_served::<daemon_proto::v2::ListApprovalsResponse>(
        &out,
        &v1::ListApprovalsResponse {
            approvals: vec![fake.approval.clone()],
            ..v1::ListApprovalsResponse::default()
        },
    );
    let (done, out) = ran(
        &["answer", "--session", "brisk-copper-moth", "deny"],
        &fake,
        Format::Json,
    );
    assert!(done.is_ok(), "{done:?}");
    let mut settled = fake.approval.clone();
    settled.state = "answered".to_string();
    settled.option = "deny".to_string();
    crate::assert_prints_served::<daemon_proto::v2::GetApprovalResponse>(&out, &settled);
}
