use serde_json::json;

use super::*;

fn said() -> Say {
    Box::new(|d| {
        format!(
            "{} {:?}",
            d.code(),
            d.args().iter().map(|(k, _)| *k).collect::<Vec<_>>()
        )
    })
}

fn approval(state: &str, kind: &str, option: &str) -> v1::Approval {
    v1::Approval {
        engine: "claude-code".to_string(),
        state: state.to_string(),
        option: option.to_string(),
        option_kind: kind.to_string(),
        timeout_seconds: 300,
        options: vec![
            v1::ApprovalOption {
                id: "allow-session".to_string(),
                rule: "Bash(rm -rf build/)".to_string(),
                ..v1::ApprovalOption::default()
            },
            v1::ApprovalOption {
                id: "allow-always".to_string(),
                rule: "Bash(rm -rf build/)".to_string(),
                ..v1::ApprovalOption::default()
            },
            v1::ApprovalOption {
                id: "odd".to_string(),
                rule: "no rule".to_string(),
                ..v1::ApprovalOption::default()
            },
        ],
        ..v1::Approval::default()
    }
}

/// An allow-once answer lets the tool run with its input unchanged and adds no permission rule.
#[test]
fn an_allow_once_runs_the_input_unchanged() {
    let input = json!({"command": "rm -rf build/"});
    assert_eq!(
        answer_of(
            &approval("answered", "allow_once", "allow-once"),
            &input,
            &said()
        ),
        json!({"behavior": "allow", "updatedInput": input})
    );
}

fn rule_in(destination: &str) -> Value {
    json!([{
        "type": "addRules",
        "rules": [{"toolName": "Bash", "ruleContent": "rm -rf build/"}],
        "behavior": "allow",
        "destination": destination,
    }])
}

/// An allow-session answer carries the chosen option's rule as an addRules update scoped to the session.
#[test]
fn an_allow_session_carries_the_rule_for_the_session() {
    let input = json!({"command": "rm -rf build/"});
    assert_eq!(
        answer_of(
            &approval("answered", "allow_session", "allow-session"),
            &input,
            &said()
        ),
        json!({"behavior": "allow", "updatedInput": input, "updatedPermissions": rule_in("session")})
    );
}

/// An allow-always answer carries the rule as an addRules update for Claude's local settings.
#[test]
fn an_allow_always_carries_the_rule_for_claudes_local_settings() {
    let input = json!({"command": "rm -rf build/"});
    assert_eq!(
        answer_of(
            &approval("answered", "allow_always", "allow-always"),
            &input,
            &said()
        ),
        json!({"behavior": "allow", "updatedInput": input, "updatedPermissions": rule_in("localSettings")})
    );
}

/// An option whose rule is not `Tool(content)` allows the call but carries no rule at all, never one with null content.
#[test]
fn an_option_whose_rule_has_no_shape_carries_no_rule_and_never_a_null_content() {
    let input = json!({"command": "rm -rf build/"});
    for kind in ["allow_session", "allow_always"] {
        for rule in ["no rule", "Bash", "Bash(", "Bash()", ""] {
            let mut ask = approval("answered", kind, "odd");
            ask.options[2].rule = rule.to_string();
            assert_eq!(
                answer_of(&ask, &input, &said()),
                json!({"behavior": "allow", "updatedInput": input}),
                "{kind} {rule:?}"
            );
        }
    }
}

/// A deny carries the user's message, or ctxloom's own denied wording when none was given.
#[test]
fn a_deny_says_the_users_message_else_ctxlooms_words() {
    let input = json!({});
    let mut with = approval("answered", "reject_once", "deny");
    with.message = "not yet".to_string();
    assert_eq!(
        answer_of(&with, &input, &said()),
        json!({"behavior": "deny", "message": "not yet"})
    );
    assert_eq!(
        answer_of(
            &approval("answered", "reject_once", "deny"),
            &input,
            &said()
        ),
        json!({"behavior": "deny", "message": "mcp-server-approval-denied []"})
    );
}

/// B2: an ask withdrawn while it waited (its run ended; the engine's own
/// cancel is never read back) is told as the run's end, not as the user's
/// denial. This pinned "denied by the user" before.
#[test]
fn a_withdrawn_ask_is_told_as_the_runs_end_not_as_the_users_denial() {
    assert_eq!(
        answer_of(&approval("withdrawn", "", ""), &json!({}), &said()),
        json!({"behavior": "deny", "message": "mcp-server-approval-denied-run-ended []"})
    );
}

/// An ask on an ended run is denied in ctxloom's words, naming nothing.
#[test]
fn a_run_ended_denial_says_the_run_ended() {
    assert_eq!(
        said()(&Denied::RunEnded),
        "mcp-server-approval-denied-run-ended []"
    );
}

/// An expired ask is denied naming its wait, or as denied-at-once when its timeout was zero.
#[test]
fn an_expired_ask_is_denied_for_its_time_or_at_once() {
    let say: Say = Box::new(|d| format!("{d}"));
    let input = json!({});
    assert_eq!(
        answer_of(&approval("expired", "", ""), &input, &say),
        json!({"behavior": "deny", "message": "mcp-server-approval-expired timeout=5m"})
    );
    let mut now = approval("expired", "", "");
    now.timeout_seconds = 0;
    assert_eq!(
        answer_of(&now, &input, &say),
        json!({"behavior": "deny", "message": "mcp-server-approval-denied-at-once engine=claude-code"})
    );
}

/// An expired ask names its wait in the one span grammar (seconds, minutes, hours).
#[test]
fn an_expired_asks_wait_is_named_as_the_one_grammar_writes_a_span() {
    let say: Say = Box::new(|d| format!("{d}"));
    let mut asked = approval("expired", "", "");
    for (seconds, text) in [
        (300, "5m"),
        (90, "1m 30s"),
        (3600, "1h"),
        (3660, "1h 1m"),
        (59, "59s"),
    ] {
        asked.timeout_seconds = seconds;
        assert_eq!(
            answer_of(&asked, &json!({}), &say),
            json!({"behavior": "deny", "message": format!("mcp-server-approval-expired timeout={}", coded_diagnostic::quote(text))}),
            "{seconds}"
        );
    }
}

/// A `Tool(content)` string becomes an addRules update for the destination; a string without a bracketed content gives no rule.
#[test]
fn a_rule_is_its_tool_and_content_for_the_destination() {
    for destination in ["session", "localSettings"] {
        assert_eq!(
            rule_for("Edit(src/main.rs)", destination),
            Some(json!({
                "type": "addRules",
                "rules": [{"toolName": "Edit", "ruleContent": "src/main.rs"}],
                "behavior": "allow",
                "destination": destination,
            }))
        );
    }
    assert_eq!(rule_for("Bash", "session"), None);
    assert_eq!(rule_for("Bash(x", "session"), None);
    assert_eq!(rule_for("Bash()", "localSettings"), None);
}

/// The transport answers a `server/discover` probe itself, reports a cancel notification with its request id and reason, and passes everything else, malformed input included, through.
#[test]
fn the_transport_answers_discovery_hears_a_cancel_and_passes_the_rest() {
    assert_eq!(
        intercepted(
            r#"{"jsonrpc":"2.0","id":"server-discover-probe-1","method":"server/discover","params":{}}"#
        ),
        Intercepted::Answer(
            r#"{"jsonrpc":"2.0","id":"server-discover-probe-1","result":{}}"#.to_string()
        )
    );
    assert_eq!(
        intercepted(r#"{"jsonrpc":"2.0","method":"server/discover"}"#),
        Intercepted::Pass
    );
    assert_eq!(
        intercepted(
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2,"reason":"AbortError"}}"#
        ),
        Intercepted::Cancelled {
            id: "2".to_string(),
            reason: "AbortError".to_string()
        }
    );
    assert_eq!(
        intercepted(
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"x"}}"#
        ),
        Intercepted::Cancelled {
            id: "\"x\"".to_string(),
            reason: String::new()
        }
    );
    assert_eq!(
        intercepted(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{}}"#),
        Intercepted::Pass
    );
    assert_eq!(
        intercepted(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#),
        Intercepted::Pass
    );
    assert_eq!(intercepted("not json"), Intercepted::Pass);
}

/// A cancel's reason is read once per request id, so a later read finds none.
#[test]
fn a_cancels_reason_is_read_once() {
    let cancels = Cancels::default();
    cancels.heard("2".to_string(), "AbortError".to_string());
    assert_eq!(cancels.reason("3"), "");
    assert_eq!(cancels.reason("2"), "AbortError");
    assert_eq!(cancels.reason("2"), "");
}

/// Each denial's display is its code and args, and a user denial has no args.
#[test]
fn each_denial_reports_its_args() {
    let expired = Denied::Expired {
        timeout: "5m".to_string(),
    };
    assert_eq!(
        expired.to_string(),
        "mcp-server-approval-expired timeout=5m"
    );
    assert_eq!(Denied::ByUser.args().len(), 0);
}

/// The wait ends at the ask's recorded expiry plus a margin, an instant, so a retry on a new daemon cannot wait a second span.
#[test]
fn the_wait_ends_at_the_recorded_expiry_and_the_margin() {
    let mut asked = approval("waiting", "", "");
    asked.timeout_seconds = 300;
    asked.expire_time = Some(daemon_api_client::Until {
        seconds: 1_300,
        nanos: 7,
    });
    assert_eq!(
        wait_until(&asked),
        daemon_api_client::Until {
            seconds: 1_360,
            nanos: 7
        }
    );
}
