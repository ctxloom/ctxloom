//! Reading the engine's settings: which hook entries are ctxloom's, and which
//! of them run a subcommand this ctxloom lacks.

use crate::hooks::{registered, stale};

const SETTINGS: &str = r#"{
  "permissions": {"allow": ["Bash(ls)"]},
  "hooks": {
    "SessionStart": [
      {"matcher": "", "hooks": [
        {"type": "command", "command": "'ctxloom' hook inject-context --part 1 --of 2 abc123"},
        {"type": "command", "command": "ctxloom hook claude-code execute SessionStart"}
      ]}
    ],
    "Stop": [
      {"hooks": [{"type": "command", "command": "my-tool hook inject-context"}]}
    ]
  }
}"#;

#[test]
fn only_ctxloom_hooks_that_are_gone_are_stale() {
    let found = stale(SETTINGS, "ctxloom");
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].event.as_str(), found[0].sub.as_str()),
        ("SessionStart", "inject-context")
    );
}

#[test]
fn a_live_hook_and_a_foreign_program_are_not_stale() {
    let live = r#"{"hooks":{"SessionStart":[{"hooks":[
        {"type":"command","command":"ctxloom hook claude-code execute SessionStart"},
        {"type":"command","command":"my-tool hook inject-context"},
        {"type":"command","command":"/usr/bin/ctxloom hook claude-code execute statusline"}]}]}}"#;
    assert!(stale(live, "ctxloom").is_empty());
}

#[test]
fn registered_means_any_ctxloom_hook_entry() {
    assert!(registered(SETTINGS, "ctxloom"));
    assert!(!registered(
        r#"{"hooks":{"Stop":[{"hooks":[{"command":"my-tool hook x"}]}]}}"#,
        "ctxloom"
    ));
    assert!(!registered("not json", "ctxloom"));
}

// The engine-neutral verbs became `hook <engine> execute <name>`: an entry
// still running one of them fails at every event.
#[test]
fn the_retired_neutral_verbs_are_stale() {
    let old = r#"{"hooks":{"SessionStart":[{"hooks":[
        {"type":"command","command":"ctxloom hook session-start"},
        {"type":"command","command":"ctxloom hook skill-mates --engine claude-code"},
        {"type":"command","command":"ctxloom hook hud"}]}]}}"#;
    let subs: Vec<String> = stale(old, "ctxloom").into_iter().map(|s| s.sub).collect();
    assert_eq!(subs, ["session-start", "skill-mates", "hud"]);
}

// A live entry is EXACTLY `ctxloom hook <engine> execute <Event>` (what
// `prepare` writes, as one command line or as `command: ctxloom` with the
// words in `args`); every other `ctxloom hook ...` entry is stale.
#[test]
fn a_live_entry_is_exactly_the_execute_form() {
    let live = r#"{"hooks":{"Stop":[{"hooks":[
        {"command":"ctxloom hook claude-code execute Stop"},
        {"command":"'/opt/bin/ctxloom' hook opencode execute Stop"},
        {"command":"ctxloom","args":["hook","claude-code","execute","Stop"]}]}]}}"#;
    assert!(stale(live, "ctxloom").is_empty());
    let gone = r#"{"hooks":{"Stop":[{"hooks":[
        {"command":"ctxloom hook stamp-plan"},
        {"command":"ctxloom hook claude-code execute"},
        {"command":"ctxloom hook claude-code execute Stop --more"},
        {"command":"ctxloom hook claude-code other Stop"},
        {"command":"ctxloom","args":["hook","session-start","--engine","claude-code"]}]}]}}"#;
    let subs: Vec<String> = stale(gone, "ctxloom").into_iter().map(|s| s.sub).collect();
    assert_eq!(
        subs,
        [
            "stamp-plan",
            "claude-code",
            "claude-code",
            "claude-code",
            "session-start"
        ]
    );
}

// An entry with its words in `args` is a ctxloom hook too: registered, and
// stale when it is not the execute form.
#[test]
fn an_entry_in_args_form_is_read() {
    let args = r#"{"hooks":{"Stop":[{"hooks":[
        {"command":"ctxloom","args":["hook","claude-code","execute","Stop"]},
        {"command":"ctxloom","args":["hook","hud"]}]}]}}"#;
    assert!(registered(args, "ctxloom"));
    let found = stale(args, "ctxloom");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].sub, "hud");
    // a command that is not ctxloom is not ours, whatever its args
    assert!(!registered(
        r#"{"hooks":{"Stop":[{"hooks":[{"command":"my-tool","args":["hook","x"]}]}]}}"#,
        "ctxloom"
    ));
}

// Owner ruling 163: the running binary's own name is ctxloom too, for every
// reading of its entries; `ctxloom` stays ctxloom's. Its live form is
// `<name> hook <engine> execute <Event>`; anything else it runs is stale.
#[test]
fn an_entry_running_the_binarys_own_name_is_ctxloom() {
    let settings = r#"{"hooks":{"SessionStart":[{"hooks":[
        {"type":"command","command":"ctxloom-other hook inject-context"},
        {"type":"command","command":"/home/a/.local/lib/x/ctxloom-other hook claude-code execute SessionStart"},
        {"type":"command","command":"ctxloom hook hud"}]}]}}"#;
    let subs: Vec<String> = stale(settings, "ctxloom-other")
        .into_iter()
        .map(|s| s.sub)
        .collect();
    assert_eq!(subs, ["inject-context", "hud"]);
    let live = r#"{"hooks":{"Stop":[{"hooks":[{"command":"ctxloom-other hook claude-code execute Stop"}]}]}}"#;
    assert!(registered(live, "ctxloom-other"));
    assert!(!registered(live, "ctxloom"), "another program's entry");
    assert!(stale(live, "ctxloom-other").is_empty());
}
