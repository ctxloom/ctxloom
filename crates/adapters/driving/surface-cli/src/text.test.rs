//! The setup commands' words, exactly as they are printed.

use daemon_proto::v1::{
    MaterializeResponse, MaterializedEngine, NotCarried, UninstallManageResponse,
};
use setup_application::{HookRow, HooksEvent, HooksList};

use super::*;

fn words(f: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> String {
    let mut out = Vec::new();
    f(&mut out).expect("written");
    String::from_utf8(out).expect("text")
}

/// Uninstall words the applied removal and the --yes-less preview differently, both naming the
/// backends and the note.
#[test]
fn uninstall_names_the_backends_and_the_note() {
    let report = UninstallManageResponse {
        status: "ok".into(),
        backends: vec!["claude-code".into()],
        errors: vec![],
        note: "the note".into(),
        ..UninstallManageResponse::default()
    };
    assert_eq!(
        words(|w| uninstall(w, &report, true)),
        "Removed ctxloom harness from: [\"claude-code\"]\nthe note\n"
    );
    assert_eq!(
        words(|w| uninstall(w, &report, false)),
        "Would remove ctxloom harness from: [\"claude-code\"]\nthe note\nNothing was removed. Pass --yes to remove it.\n"
    );
}

fn hook(command: &str, prompt: &str, source: &str) -> HookRow {
    HookRow {
        position: 2,
        declared: 2,
        command: command.into(),
        args: vec!["a".into()],
        prompt: prompt.into(),
        kind: String::new(),
        source_kind: "bundle".into(),
        source: source.into(),
    }
}

/// A hook row is labelled by its command, else its prompt, else a placeholder, followed by its
/// source.
#[test]
fn a_hook_is_labelled_by_its_command_then_its_prompt_then_a_placeholder() {
    let list = HooksList {
        events: vec![HooksEvent {
            event: "pre_tool".into(),
            hooks: vec![
                hook("run", "ignored", "x:y"),
                hook("", "say hi", ""),
                hook("", "", ""),
            ],
        }],
    };
    assert_eq!(
        words(|w| hooks(w, &list)),
        "pre_tool\n  2. run a                    [bundle x:y]\n  2. say hi                   [bundle]\n  2. (hook)                   [bundle]\n"
    );
}

fn engine(
    wrote: &[&str],
    released: &[&str],
    not_carried: &[(&str, &str)],
    skipped: &[&str],
) -> MaterializedEngine {
    let own = |v: &[&str]| v.iter().map(ToString::to_string).collect();
    MaterializedEngine {
        engine: "claude-code".into(),
        wrote: own(wrote),
        released: own(released),
        not_carried: not_carried
            .iter()
            .map(|(s, r)| NotCarried {
                surface: s.to_string(),
                reason: r.to_string(),
                ..NotCarried::default()
            })
            .collect(),
        skipped: own(skipped),
        ..MaterializedEngine::default()
    }
}

fn result(engines: Vec<MaterializedEngine>) -> MaterializeResponse {
    MaterializeResponse {
        target: "/out".into(),
        engines,
        status: "ok".into(),
        ..MaterializeResponse::default()
    }
}

/// The materialize report prints a line only for what each engine did (wrote, released, not
/// carried, skipped), then errors and status.
#[test]
fn materialize_lists_only_what_each_engine_did() {
    let mut r = result(vec![
        engine(&["a.md", "b.md"], &[], &[], &[]),
        engine(&[], &["c.md"], &[("hooks", "no hooks")], &["unchanged"]),
        engine(&[], &[], &[], &[]),
    ]);
    r.warnings = vec!["careful".into()];
    r.errors = vec!["boom".into()];
    assert_eq!(
        words(|w| materialize(w, &r)),
        "Target: /out\ncareful\n\
         claude-code: wrote a.md, b.md\n\
         claude-code: released c.md\n\
         claude-code: NOT carried: hooks (no hooks)\n\
         claude-code: unchanged\n\
         error: boom\n\
         Status: ok\n"
    );
}

fn diff_found(identical: bool) -> setup_application::MaterializeDiff {
    setup_application::MaterializeDiff {
        profiles: vec!["a".into(), "b".into()],
        compared_to: "../bob/CLAUDE.md".into(),
        identical,
        diff: if identical {
            String::new()
        } else {
            "--- ../bob/CLAUDE.md\n+++ a+b (materialized here)\n@@ -1 +1,2 @@\n x\n+y\n".into()
        },
        label: "a+b".into(),
    }
}

/// When the materialized context equals the file, the diff says there is no difference.
#[test]
fn materialize_diff_says_when_the_two_match() {
    assert_eq!(
        words(|w| materialize_diff(w, &diff_found(true))),
        "a+b's materialized context matches ../bob/CLAUDE.md: no difference.\n"
    );
}

/// A differing materialize diff is introduced with a comparison line and then printed whole.
#[test]
fn materialize_diff_introduces_the_diff_and_prints_it_whole() {
    assert_eq!(
        words(|w| materialize_diff(w, &diff_found(false))),
        "Comparing a+b's materialized context with ../bob/CLAUDE.md \u{2014} content present on one side and absent on the other:\n--- ../bob/CLAUDE.md\n+++ a+b (materialized here)\n@@ -1 +1,2 @@\n x\n+y\n"
    );
}
