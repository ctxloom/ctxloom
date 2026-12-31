use super::*;

fn hook(command: &str) -> Hook {
    Hook {
        command: command.into(),
        ..Hook::default()
    }
}

fn callback(verb: &str) -> Hook {
    Hook {
        command: "ctxloom".into(),
        args: vec!["hook".into(), verb.into()],
        timeout: 15,
        ..Hook::default()
    }
}

fn one(unified: &str, hook: Hook) -> JsonOp {
    let mut hooks = BTreeMap::new();
    hooks.insert(unified.to_string(), vec![hook]);
    ops(&hooks, "ctxloom").unwrap().remove(0)
}

fn matcher_of_op(op: &JsonOp) -> Option<String> {
    match op {
        JsonOp::HookEntry { matcher, .. } => matcher.clone(),
        other => panic!("{other:?}"),
    }
}

/// A ctxloom callback is installed as `hook claude-code execute <native event>` whatever verb its author wrote, using the native event its unified event routes to.
#[test]
fn test_a_ctxloom_callback_executes_the_native_hook_of_its_event() {
    for (unified, native) in [
        ("session_start", "SessionStart"),
        ("turn_end", "Stop"),
        ("post_tool", "PostToolUse"),
    ] {
        let JsonOp::HookEntry { event, value, .. } = one(unified, callback("any-verb")) else {
            panic!()
        };
        assert_eq!(event, native);
        assert_eq!(
            value.pretty(),
            Json::parse(&format!(
                r#"{{"type":"command","command":"ctxloom","args":["hook","claude-code","execute","{native}"],"timeout":15}}"#
            ))
            .unwrap()
            .pretty(),
            "{unified}"
        );
    }
}

/// Every unified event routes to a native hook event that the codec maps back to the same unified event, so hook files and decoded payloads agree.
#[test]
fn test_every_unified_event_routes_to_the_native_one_the_codec_maps_back() {
    use surface_ports::HookCodec;
    for unified in [
        "pre_tool",
        "post_tool",
        "session_start",
        "session_end",
        "turn_end",
        "turn_start",
        "permission_ask",
        "post_tool_batch",
        "message_display",
        "compaction_before",
        "compaction_after",
    ] {
        let (native, _, _) = route(unified).unwrap_or_else(|| panic!("{unified} has no route"));
        assert_eq!(crate::Codec.unified_event(native), unified, "{native}");
    }
}

/// A callback counts as ctxloom wiring only in the `hook claude-code execute` form; the earlier stale forms, other verbs and other commands do not.
#[test]
fn test_a_callback_is_found_by_its_execute_form_only() {
    let settings = |args: &str| {
        Json::parse(&format!(
            r#"{{"hooks":{{"Stop":[{{"hooks":[{{"command":"ctxloom","args":{args}}}]}}]}}}}"#
        ))
        .unwrap()
    };
    assert!(has_callback(
        &settings(r#"["hook","claude-code","execute","Stop"]"#),
        "ctxloom"
    ));
    // The earlier forms are stale: the next surface apply rewrites them.
    assert!(!has_callback(
        &settings(r#"["hook","skill-mates"]"#),
        "ctxloom"
    ));
    assert!(!has_callback(
        &settings(r#"["hook","session-start","--engine","claude-code"]"#),
        "ctxloom"
    ));
    // Another command, or another verb of ours, is not a callback.
    assert!(!has_callback(
        &settings(r#"["hook","claude-code","other","Stop"]"#),
        "ctxloom"
    ));
    assert!(!has_callback(&settings(r#"["profile","list"]"#), "ctxloom"));
}

/// A user's own hook is written as authored, with no ctxloom arguments added.
#[test]
fn test_a_hook_of_the_users_is_not_given_an_engine_flag() {
    let JsonOp::HookEntry { value, .. } = one("session_start", hook("echo hi")) else {
        panic!()
    };
    assert_eq!(value.get("args"), None);
    assert_eq!(value.get("command").and_then(Json::as_str), Some("echo hi"));
}

/// A tool class (shell, file edit, skill) becomes claude's matcher of its tool names.
#[test]
fn test_a_tool_class_becomes_claudes_matcher() {
    for (class, matcher) in [
        ("shell", "Bash|PowerShell"),
        ("file_edit", "Edit|Write|MultiEdit|NotebookEdit"),
        ("skill", "Skill"),
    ] {
        let mut h = hook("x");
        h.tool = class.into();
        assert_eq!(
            matcher_of_op(&one("post_tool", h)).as_deref(),
            Some(matcher)
        );
    }
}

/// A hook's own matcher overrides the one derived from its tool class.
#[test]
fn test_a_matcher_of_the_hooks_own_wins_over_its_class() {
    let mut h = hook("x");
    h.tool = "shell".into();
    h.matcher = "Mine".into();
    assert_eq!(matcher_of_op(&one("pre_tool", h)).as_deref(), Some("Mine"));
}

/// A tool class claude has no tool for is refused as unsupported instead of silently matching every tool.
#[test]
fn test_a_class_claude_has_no_tool_for_is_refused_not_widened() {
    let mut h = hook("x");
    h.tool = "teleport".into();
    let mut hooks = BTreeMap::new();
    hooks.insert("pre_tool".to_string(), vec![h]);
    assert!(matches!(
        ops(&hooks, "ctxloom"),
        Err(SurfaceError::Unsupported { .. })
    ));
}

/// Events narrowed to a tool kind (`pre_shell`, `post_file_edit`) carry their matcher, tool-free events carry none even if one is set, and `turn_start` maps to `UserPromptSubmit`.
#[test]
fn test_events_narrowed_by_name_carry_their_matcher_and_the_tool_free_ones_none() {
    assert_eq!(
        matcher_of_op(&one("pre_shell", hook("x"))).as_deref(),
        Some("Bash|PowerShell")
    );
    assert_eq!(
        matcher_of_op(&one("post_file_edit", hook("x"))).as_deref(),
        Some("Edit|Write|MultiEdit|NotebookEdit")
    );
    let mut h = hook("x");
    h.matcher = "Ignored".into();
    assert_eq!(matcher_of_op(&one("turn_end", h)), None);
    let JsonOp::HookEntry { event, .. } = one("turn_start", hook("x")) else {
        panic!()
    };
    assert_eq!(event, "UserPromptSubmit");
}

/// Known unified events map to their native hook names, and an unknown event plans no hook at all.
#[test]
fn test_every_unified_event_has_a_native_one_and_an_unknown_has_none() {
    for (unified, native) in [
        ("pre_tool", "PreToolUse"),
        ("post_tool", "PostToolUse"),
        ("session_end", "SessionEnd"),
        ("turn_end", "Stop"),
        ("permission_ask", "PermissionRequest"),
    ] {
        let JsonOp::HookEntry { event, .. } = one(unified, hook("x")) else {
            panic!()
        };
        assert_eq!(event, native);
    }
    let mut hooks = BTreeMap::new();
    hooks.insert("nonesuch".to_string(), vec![hook("x")]);
    assert!(ops(&hooks, "ctxloom").unwrap().is_empty());
}

/// A hook that routes to the same native entry twice is claimed once.
#[test]
fn test_a_hook_routed_twice_is_claimed_once() {
    let mut hooks = BTreeMap::new();
    hooks.insert("pre_tool".to_string(), vec![hook("x"), hook("x")]);
    assert_eq!(ops(&hooks, "ctxloom").unwrap().len(), 1);
}

/// A hook's type, prompt, timeout and async fields are written only when set.
#[test]
fn test_the_optional_fields_are_written_only_when_set() {
    let h = Hook {
        kind: "prompt".into(),
        prompt: "check".into(),
        timeout: 5,
        is_async: true,
        ..Hook::default()
    };
    let JsonOp::HookEntry { value, .. } = one("pre_tool", h) else {
        panic!()
    };
    assert_eq!(
        value.pretty(),
        Json::parse(r#"{"type":"prompt","prompt":"check","timeout":5,"async":true}"#)
            .unwrap()
            .pretty()
    );
}

/// A settings document counts as wired only when it holds a ctxloom callback in the execute form, not when empty or holding only other commands or a bare ctxloom entry.
#[test]
fn test_a_settings_document_with_a_ctxloom_callback_is_wired() {
    let wired = Json::parse(
        r#"{"hooks":{"Stop":[{"hooks":[{"command":"ctxloom","args":["hook","claude-code","execute","Stop"]}]}]}}"#,
    )
    .unwrap();
    assert!(has_callback(&wired, "ctxloom"));
    for not in [
        r#"{}"#,
        r#"{"hooks":{"Stop":[{"hooks":[{"command":"ctxloom","args":["profile","list"]}]}]}}"#,
        r#"{"hooks":{"Stop":[{"hooks":[{"command":"mine","args":["hook"]}]}]}}"#,
        r#"{"hooks":{"Stop":[{"hooks":[{"command":"ctxloom"}]}]}}"#,
    ] {
        assert!(
            !has_callback(&Json::parse(not).unwrap(), "ctxloom"),
            "{not}"
        );
    }
}

/// A timeout is written only when positive, so zero and negative mean none.
#[test]
fn test_a_timeout_is_written_only_when_it_is_positive() {
    let with = |timeout| {
        value(&Hook {
            timeout,
            ..hook("x")
        })
    };
    assert_eq!(with(1).get("timeout"), Some(&Json::Number("1".into())));
    assert_eq!(with(0).get("timeout"), None);
    assert_eq!(with(-1).get("timeout"), None);
}

/// The session home's hook callbacks run the program the engine was told to call, and only that program's entries count as wiring.
#[test]
fn test_a_home_calls_the_program_it_is_given_and_its_wiring_is_that_programs() {
    let settings = Json::parse(&home_settings(false, "ctxloom-other")).unwrap();
    let Some(Json::Object(events)) = settings.get("hooks").cloned() else {
        panic!("no hooks: {settings:?}");
    };
    assert!(!events.is_empty());
    for (event, groups) in events {
        let hook = groups.as_array().unwrap()[0]
            .get("hooks")
            .and_then(Json::as_array)
            .unwrap()[0]
            .clone();
        assert_eq!(
            hook.get("command").and_then(Json::as_str),
            Some("ctxloom-other"),
            "{event}"
        );
    }
    assert!(has_callback(&settings, "ctxloom-other"));
    assert!(
        !has_callback(&settings, "ctxloom"),
        "another binary's wiring"
    );
}

/// An authored ctxloom callback is installed to call the program the engine was given, not the authored name.
#[test]
fn test_an_authored_callback_is_installed_to_call_the_program_it_is_given() {
    let mut hooks = BTreeMap::new();
    hooks.insert(
        "session_start".to_string(),
        vec![Hook {
            command: "ctxloom".to_string(),
            args: vec!["hook".to_string(), "session-start".to_string()],
            ..Hook::default()
        }],
    );
    let JsonOp::HookEntry { value, .. } = ops(&hooks, "ctxloom-other").unwrap().remove(0) else {
        panic!()
    };
    assert_eq!(
        value.get("command").and_then(Json::as_str),
        Some("ctxloom-other")
    );
}

/// No session home registers a ctxloom `PermissionRequest` hook, because it would race the approval prompt, while stop is always wired and session start only for interactive homes.
#[test]
fn test_no_home_registers_a_permission_request_hook_of_ctxlooms() {
    for interactive in [false, true] {
        let settings = Json::parse(&home_settings(interactive, "ctxloom")).unwrap();
        let hooks = settings.get("hooks").expect("hooks");
        assert!(
            hooks.get("SessionStart").is_some() == interactive,
            "{settings:?}"
        );
        assert!(hooks.get("Stop").is_some(), "{settings:?}");
        assert!(
            hooks.get("PermissionRequest").is_none(),
            "interactive {interactive}: {settings:?}"
        );
    }
}

/// `on_failure: deny` is Claude's `onFailure: "block"`; allow and not set write no key (Claude's own default is to go on).
#[test]
fn test_deny_on_failure_is_written_as_block_and_allow_or_unset_as_nothing() {
    use hook_entries::OnFailure;
    let with = |on_failure| {
        value(&Hook {
            on_failure,
            ..hook("x")
        })
    };
    assert_eq!(
        with(Some(OnFailure::Deny))
            .get("onFailure")
            .and_then(Json::as_str),
        Some("block")
    );
    assert_eq!(with(Some(OnFailure::Allow)).get("onFailure"), None);
    assert_eq!(with(None).get("onFailure"), None);
}

/// Hooks of several bundles for one moment are all written, side by side, in the order they were handed over; none replaces another.
#[test]
fn test_several_authored_hooks_for_one_moment_are_all_written_in_order() {
    let mut hooks = BTreeMap::new();
    hooks.insert(
        "post_file_edit".to_string(),
        vec![hook("fmt-a"), hook("lint-b"), hook("audit-c")],
    );
    let ops = ops(&hooks, "ctxloom").unwrap();
    let commands: Vec<String> = ops
        .iter()
        .map(|op| match op {
            JsonOp::HookEntry { value, .. } => value
                .get("command")
                .and_then(Json::as_str)
                .unwrap()
                .to_string(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(commands, ["fmt-a", "lint-b", "audit-c"]);
    let mut doc = Json::Object(Vec::new());
    for op in ops {
        lay(&mut doc, op);
    }
    let entries = doc
        .get("hooks")
        .and_then(|h| h.get("PostToolUse"))
        .and_then(Json::as_array)
        .unwrap()[0]
        .get("hooks")
        .and_then(Json::as_array)
        .unwrap()
        .len();
    assert_eq!(entries, 3, "one group, three entries: {doc:?}");
}

/// A terminal's home calls ctxloom for `Interrupt` (Esc ends a turn with no `Stop`, measured 5/5 on 2.1.358); a child's turn is ended by its
/// `result`, so its home does not.
#[test]
fn test_the_interrupt_hook_is_wired_for_a_terminals_home_only() {
    for interactive in [false, true] {
        let settings = Json::parse(&home_settings(interactive, "ctxloom")).unwrap();
        let hooks = settings.get("hooks").expect("hooks");
        assert!(
            hooks.get("Interrupt").is_some() == interactive,
            "interactive {interactive}: {settings:?}"
        );
    }
}

#[test]
fn test_the_interrupt_is_a_unified_event_of_its_own() {
    use surface_ports::HookCodec;
    assert_eq!(crate::Codec.unified_event("Interrupt"), "interrupt");
}
