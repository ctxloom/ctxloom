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
use worker_config::{admit_role, read_settings};
use worker_ports::Refusal;

fn fs() -> file_system::Os {
    file_system::Os::new(os::host(), Path::new("/")).unwrap()
}

fn put(dir: &TestDir, name: &str, text: &str) {
    use file_system::{Fs, Perms};
    let path = dir.path().join(name);
    fs().create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs().write_atomic(&path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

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
    let dir = TestDir::new("prompts-agree");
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
        put(
            &dir,
            "roles/r.json",
            &format!(r#"{{"program":"p","place":"host","settings":{settings}}}"#),
        );
        let given = mode_given_to_claude(&settings);
        let never_asks = given.as_deref().is_some_and(|m| NEVER_ASKS.contains(&m));
        for allow in [false, true] {
            put(
                &dir,
                "config.json",
                &format!(r#"{{"allow_prompts_off_on_host":{allow}}}"#),
            );
            let config = read_settings(&fs(), dir.path()).unwrap();
            let outcome = admit_role(&fs(), dir.path(), "r", &config, claude_mode);
            match outcome {
                Ok(admitted) => {
                    assert_eq!(
                        admitted.prompts_off, never_asks,
                        "{name}: claude is given {given:?}"
                    );
                    assert!(
                        !never_asks || allow,
                        "{name}: a role whose prompts are off was admitted without the setting"
                    );
                    // What the person is told is what claude does.
                    assert_eq!(admitted.file.prompts_off(), never_asks, "{name}");
                }
                Err(Refusal::PromptsOff { .. } | Refusal::ModeNotSupported { .. }) => {
                    assert!(never_asks, "{name}: refused, but claude is given {given:?}");
                }
                // A form that cannot be told is refused outright: nothing starts on it.
                Err(Refusal::RoleInvalid { .. }) => {
                    assert!(
                        name == "yolo" || name == "inside permissions",
                        "{name} was refused as invalid"
                    );
                }
                Err(other) => panic!("{name}: {other:?}"),
            }
        }
    }
}
