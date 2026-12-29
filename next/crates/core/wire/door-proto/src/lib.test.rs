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
            "clear_child",
            "close_child",
            "launch_child",
            "list_workers",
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
        "StopChild.worker",
        "CloseChild.worker",
        "ClearChild.worker",
        "LaunchChild.role",
    ] {
        assert!(
            fields.iter().any(|f| f == expected),
            "{expected} is missing"
        );
    }
}

// --- the person's service ---------------------------------------------------------------------------------------------

/// What the person may call, and nothing else.
#[test]
fn the_person_service_offers_these_calls() {
    let mut methods: Vec<String> = person_calls_offered()
        .rpcs
        .into_iter()
        .map(|r| r.method)
        .collect();
    methods.sort();
    assert_eq!(
        methods,
        vec![
            "AnswerEntry",
            "ClearWorker",
            "CloseWorker",
            "DismissEntry",
            "ListInbox",
            "ListWorkers",
            "ObserveLibrary",
            "OpenWorker",
            "RecordLibraryChange",
            "ResendEntry",
            "ResumeWorker",
            "RetitleWorker",
            "SendToWorker",
            "ShowEntry",
            "ShowSettings",
            "ShowWorker",
            "StopDaemon",
            "StopWorker",
            "Transcript",
            "WaitStopped",
            "WatchWorker"
        ]
    );
}

/// Two services, two keys: no call of the person's has the name of one of the agent's, and the services
/// are two, so that a key of the one cannot be taken for a key of the other by a path.
#[test]
fn no_call_of_the_person_is_one_of_the_agent() {
    let agent = calls_offered();
    let person = person_calls_offered();
    for rpc in &person.rpcs {
        assert!(
            agent.rpcs.iter().all(|a| a.method != rpc.method),
            "{} is a call of both",
            rpc.method
        );
        assert!(!rpc.service.starts_with(AGENT_PACKAGE));
    }
    assert!(person.tools.is_empty());
}

/// A call that changes something carries an id the client made once; a question carries none.
#[test]
fn a_call_that_changes_something_carries_a_call_id_and_a_question_does_not() {
    let fields = person_calls_offered().request_fields;
    let has = |message: &str| fields.iter().any(|f| *f == format!("{message}.call_id"));
    for changes in [
        "OpenWorkerRequest",
        "ResumeWorkerRequest",
        "SendRequest",
        "StopWorkerRequest",
        "CloseWorkerRequest",
        "AnswerEntryRequest",
        "ResendEntryRequest",
        "DismissEntryRequest",
        "StopDaemonRequest",
    ] {
        assert!(has(changes), "{changes} has no call_id");
    }
    for asks in [
        "ListWorkersRequest",
        "ShowWorkerRequest",
        "TranscriptRequest",
        "WaitStoppedRequest",
        "ListInboxRequest",
        "ShowEntryRequest",
        "ShowSettingsRequest",
    ] {
        assert!(!has(asks), "{asks} has a call_id");
    }
}

/// What the person calls says who calls by the key and by nothing written in the call.
#[test]
fn no_field_of_a_request_of_the_person_names_the_caller() {
    let named = [
        "from", "sender", "caller", "as", "who", "identity", "key", "token",
    ];
    let offending: Vec<String> = person_calls_offered()
        .request_fields
        .into_iter()
        .filter(|f| named.contains(&f.split('.').nth(1).unwrap_or_default()))
        .collect();
    assert_eq!(offending, Vec::<String>::new());
}

/// No sentence is on the wire: a refusal is a reason and the names a sentence needs, and no field of
/// it is a text for a person to read.
#[test]
fn a_refusal_holds_a_reason_and_names_and_no_sentence() {
    use prost::Message as _;
    let set = prost_types::FileDescriptorSet::decode(DESCRIPTOR_SET).expect("the set decodes");
    let refused = set
        .file
        .iter()
        .filter(|f| f.package() == PERSON_PACKAGE)
        .flat_map(|f| f.message_type.iter())
        .find(|m| m.name() == "Refused")
        .expect("Refused is in the person's package");
    let names: Vec<&str> = refused.field.iter().map(|f| f.name()).collect();
    for sentence in ["why", "message", "what_to_do", "text", "sentence", "advice"] {
        assert!(!names.contains(&sentence), "Refused has a field {sentence}");
    }
    assert!(names.contains(&"reason"));
}
