//! A role with its prompts off is refused on the host unless the setting allows it, and what is refused is what claude would do:
//! the check reads the role's `settings` the way the launch writes them (as the `permissions` of the settings file claude is
//! given), so the two cannot part. For every form a role can carry, the file that claude is given is read for its own mode, and the
//! check must have said the same of the same text.

use std::collections::BTreeMap;
use std::path::Path;

#[path = "../src/claude_mode.rs"]
mod claude_mode;

use claude_mode::claude_mode;
use engine_claude::Claude;
use engine_ports::{Engine, LaunchSurfaces, PrepareRequest, SessionHome};
use test_dir::TestDir;
use worker_ports::Mode;

/// The modes of claude that never ask the person: `bypassPermissions` runs all, `auto` lets a classifier approve, `dontAsk`
/// denies what is not allowed.
const NEVER_ASKS: [&str; 3] = ["bypassPermissions", "auto", "dontAsk"];

/// The mode of the `permissions` of the settings file that claude is given for these role settings, read as claude reads it.
fn mode_given_to_claude(settings: &str) -> Option<String> {
    let prepared = Claude::new()
        .prepare(&PrepareRequest {
            home: "/h".to_string(),
            context: "c".to_string(),
            offered: Vec::new(),
            interactive: false,
            cwd: None,
            existing: BTreeMap::new(),
            permissions: Some(settings.to_string()),
            session_home: SessionHome::Session,
            surfaces: LaunchSurfaces::default(),
        })
        .unwrap();
    let file = prepared
        .files
        .iter()
        .find(|f| f.rel == "settings.json")
        .expect("the settings file claude is given");
    let doc: serde_json::Value = serde_json::from_slice(&file.bytes).unwrap();
    doc["permissions"]["defaultMode"]
        .as_str()
        .map(str::to_owned)
}

#[test]
fn the_check_and_the_file_claude_is_given_agree_for_every_mode() {
    let mut forms: Vec<(String, String)> = [
        "default",
        "manual",
        "acceptEdits",
        "plan",
        "bypassPermissions",
        "auto",
        "dontAsk",
        "yolo",
    ]
    .iter()
    .map(|m| (m.to_string(), format!(r#"{{"defaultMode":"{m}"}}"#)))
    .collect();
    forms.push(("none".into(), r#"{"allow":["Read"]}"#.into()));
    forms.push((
        "inside permissions".into(),
        r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#.into(),
    ));
    for (name, settings) in forms {
        let given = mode_given_to_claude(&settings);
        let never_asks = given.as_deref().is_some_and(|m| NEVER_ASKS.contains(&m));
        // What the start is refused on, for a role of `agents:` (`library::refuse_mode`), is what this says of the same text.
        match claude_mode(Some(&settings)) {
            Mode::NoPrompts => assert!(
                never_asks,
                "{name}: the check says prompts off, but claude is given {given:?}"
            ),
            Mode::Unsupported(_) => assert!(
                never_asks,
                "{name}: refused as not supported, but claude is given {given:?}"
            ),
            Mode::Asks | Mode::Unset => assert!(
                !never_asks,
                "{name}: the check says it asks, but claude is given {given:?}: its prompts are off and nothing says so"
            ),
            // A form that cannot be told is refused outright: nothing starts on it.
            Mode::Unknown { .. } => assert!(
                name == "yolo" || name == "inside permissions",
                "{name} was refused as invalid"
            ),
        }
    }
}
