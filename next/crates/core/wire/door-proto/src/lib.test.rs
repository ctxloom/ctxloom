use super::*;

/// The scenario "The calls that an agent can make to its runner are these and no others":
/// three rpcs, each of the three things, and no other.
#[test]
fn the_agent_service_offers_a_report_an_ask_and_a_tool_and_no_other_call() {
    let methods: Vec<String> = calls_offered().rpcs.into_iter().map(|r| r.method).collect();
    assert_eq!(methods, vec!["AskPermission", "Report", "UseTool"]);
}

/// A tool added later shows here first, and with it the places that must judge it.
#[test]
fn the_tools_are_those_of_the_tool_choice() {
    let mut tools = calls_offered().tools;
    tools.sort();
    assert_eq!(
        tools,
        vec![
            "close_child",
            "launch_child",
            "list_seats",
            "send_message",
            "stop_child"
        ]
    );
}

/// RUN-PLACE-001's reason: who calls is told by the key and by nothing a caller writes.
#[test]
fn no_field_of_a_request_names_the_caller() {
    let named = [
        "from",
        "sender",
        "caller",
        "run",
        "run_id",
        "as",
        "who",
        "identity",
        "orchestrator",
        "key",
        "token",
    ];
    let offending: Vec<String> = calls_offered()
        .request_fields
        .into_iter()
        .filter(|f| named.contains(&f.split('.').nth(1).unwrap_or_default()))
        .collect();
    assert_eq!(offending, Vec::<String>::new());
}

/// The test above looks at the messages that callers send, and that there are some.
#[test]
fn the_request_fields_include_those_of_every_tool_and_every_rpc() {
    let fields = calls_offered().request_fields;
    for expected in [
        "ReportRequest.call_id",
        "AskRequest.call_id",
        "ToolRequest.call_id",
        "SendMessage.to",
        "StopChild.seat",
        "CloseChild.seat",
        "LaunchChild.role",
    ] {
        assert!(
            fields.iter().any(|f| f == expected),
            "{expected} is missing"
        );
    }
}
