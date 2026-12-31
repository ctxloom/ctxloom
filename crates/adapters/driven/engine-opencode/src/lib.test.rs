//! opencode's surface half: its context at a directory's root, as a section
//! of `AGENTS.md`; nothing else is carried at rest.

use surface_ports::{Claim, EngineSurfaces, Inputs, Kind};

use super::*;

/// The context is planned as a section of `AGENTS.md`, or of the context file the inputs name instead.
#[test]
fn test_the_context_is_a_section_of_agents_md_or_the_file_asked_for() {
    let inputs = Inputs {
        context: "ctx".into(),
        ..Inputs::default()
    };
    assert_eq!(
        Opencode::new().plan(Kind::Context, &inputs).unwrap().claims,
        vec![Claim::Section {
            path: "AGENTS.md".into(),
            text: "ctx".into()
        }]
    );
    let named = Inputs {
        context_file: Some("docs/CONTEXT.md".into()),
        ..inputs
    };
    assert_eq!(
        Opencode::new().plan(Kind::Context, &named).unwrap().claims[0].path(),
        "docs/CONTEXT.md"
    );
}

/// At rest opencode carries only the context; every other kind plans nothing, and the context also rides the launch so a copy at rest would double it.
#[test]
fn test_it_carries_the_context_alone_and_a_launch_carries_it_itself() {
    let engine = Opencode::new();
    assert_eq!(engine.name(), "opencode");
    for kind in [
        Kind::Mcp,
        Kind::Settings,
        Kind::Hooks,
        Kind::Commands,
        Kind::Skills,
    ] {
        assert!(!engine.carries(kind), "{kind:?}");
        assert!(engine
            .plan(kind, &Inputs::default())
            .unwrap()
            .claims
            .is_empty());
    }
    assert!(engine.carries(Kind::Context));
    // The session home's AGENTS.md: a copy at rest would double it.
    assert!(engine.context_rides_launch());
    assert_eq!(engine.codec().unified_event("chat.message"), "turn_start");
}

/// The hook events opencode cannot fire are listed in order, each with the reason it is lost.
#[test]
fn test_its_losses_are_the_events_the_plugin_has_no_trigger_for_and_say_why() {
    let losses = Opencode::new().hook_losses();
    let events: Vec<&str> = losses.iter().map(|(e, _)| e.as_str()).collect();
    assert_eq!(
        events,
        [
            "session_end",
            "permission_ask",
            "post_tool_batch",
            "message_display",
            "compaction_before",
            "compaction_after",
        ]
    );
    let end = losses
        .iter()
        .find(|(e, _)| e == "session_end")
        .expect("session_end is lost");
    assert_eq!(end.1, "opencode has no native session_end event");
    let batch = losses.iter().find(|(e, _)| e == "post_tool_batch").unwrap();
    assert_eq!(
        batch.1,
        "ctxloom's opencode plugin runs no post_tool_batch hook"
    );
}

/// What a launcher sends for an opencode child keeps opencode's provider keys and the carriers of its credentials, and
/// never the variables opencode's own relocation sets (`OPENCODE_*`, `HOME`, `XDG_*`), the caller's hook variables nor a
/// variable nothing names: the filter is the engine's, not claude's.
#[test]
fn the_environment_a_launcher_sends_for_an_opencode_child_keeps_its_provider_keys() {
    let caller: std::collections::BTreeMap<String, String> = [
        ("PATH", "/bin"),
        ("OPENAI_API_KEY", "o"),
        ("ANTHROPIC_API_KEY", "a"),
        ("OPENCODE_PURE", "1"),
        ("HOME", "/home/u"),
        ("XDG_DATA_HOME", "/home/u/.local/share"),
        ("CTXLOOM_CHILD_FOO", "f"),
        ("CTXLOOM_ENDPOINT", "https://127.0.0.1:1"),
        ("SECRET_ELSE", "x"),
    ]
    .iter()
    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
    .collect();
    let sent = run_ports::launcher_environment(
        &Opencode::new(),
        &run_ports::EngineSettings::default(),
        &caller,
    );
    assert_eq!(
        sent.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "ANTHROPIC_API_KEY",
            "CTXLOOM_CHILD_FOO",
            "OPENAI_API_KEY",
            "PATH"
        ]
    );
}

/// The opencode layer pins the glibc tarball by version and checksum and verifies it, with no
/// musl or baseline build.
#[test]
fn the_opencode_layer_pins_the_glibc_tarball_by_checksum() {
    assert!(CONTAINERFILE.contains("ARG OPENCODE_VERSION=1.19.6\n"));
    assert!(CONTAINERFILE.contains(
        "ARG OPENCODE_SHA256=47734e08968b30cc22a0bffb6d9feeed76ad4aa743213a12122040392d09a057\n"
    ));
    assert!(CONTAINERFILE.contains("opencode-linux-x64.tar.gz"));
    assert!(!CONTAINERFILE.contains("musl") && !CONTAINERFILE.contains("baseline"));
    assert!(CONTAINERFILE.contains("sha256sum -c -"));
    assert!(CONTAINERFILE.contains("FROM ${BASE_IMAGE}\n"));
}
