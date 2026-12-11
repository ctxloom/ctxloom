//! The statusline. Go: `hook_hud_test.go` (release/0.7) and
//! session_hooks.feature ("The statusline reports the engine's session and
//! ctxloom's own").

use super::{
    asks_waiting, bar_color, context_bar, held_waiting, hud, render, ContextWindow, Cost,
    StatusPayload, Worktree, CYAN, DIM, GREEN, RED, RESET, YELLOW,
};

fn model(raw: &str) -> StatusPayload {
    StatusPayload {
        model: serde_json::from_str(raw).unwrap_or(serde_json::Value::Null),
        ..StatusPayload::default()
    }
}

/// An agent may send `model` as an object or as a bare string; the name is display_name, then name,
/// then id, and empty when absent.
#[test]
fn the_model_name_is_resolved_from_an_object_or_a_bare_string() {
    for (raw, want) in [
        (
            r#"{"display_name":"Claude Sonnet","id":"claude-x"}"#,
            "Claude Sonnet",
        ),
        (r#"{"name":"gemini-3-flash"}"#, "gemini-3-flash"),
        (r#"{"id":"o3-mini"}"#, "o3-mini"),
        (r#""gpt-5-codex""#, "gpt-5-codex"),
        ("", ""),
    ] {
        assert_eq!(model(raw).model_name(), want, "{raw}");
    }
}

/// The harp appears in the statusline with its glyph when set, and no harp section appears when it
/// is empty.
#[test]
fn the_harp_is_shown_with_its_glyph_when_there_is_one() {
    let out = render(&StatusPayload::default(), "swift-amber-falcon", 0, 0);
    assert!(out.contains("swift-amber-falcon"), "{out}");
    assert!(
        out.contains('\u{2301}'),
        "the harp section is prefixed with the glyph: {out}"
    );
    let out = render(&StatusPayload::default(), "", 0, 0);
    assert!(!out.contains('\u{2301}'), "no harp, no section: {out}");
}

/// The full line is exact: ANSI colours, sections joined with " │ " (U+2502), in model, context
/// bar, cost, harp, worktree order.
#[test]
fn the_line_is_gos_byte_for_byte() {
    let payload = StatusPayload {
        model: serde_json::json!({"display_name": "Opus 5"}),
        context_window: ContextWindow {
            used_percentage: Some(42.0),
        },
        cost: Cost {
            total_cost_usd: 1.5,
        },
        worktree: Worktree {
            name: "wt".to_string(),
            branch: "feature".to_string(),
        },
    };
    let want = [
        format!("{CYAN}Opus 5{RESET}"),
        format!(
            "{GREEN}\u{2588}\u{2588}\u{2588}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591} 42%{RESET}"
        ),
        format!("{DIM}$1.50{RESET}"),
        format!("{DIM}\u{2301} brisk-copper-moth{RESET}"),
        format!("{DIM}\u{2387} feature{RESET}"),
    ]
    .join(" \u{2502} ");
    assert_eq!(render(&payload, "brisk-copper-moth", 0, 0), want);
}

/// A worktree with no branch shows its name in the branch slot.
#[test]
fn a_worktree_without_a_branch_shows_its_name() {
    let payload = StatusPayload {
        worktree: Worktree {
            name: "wt".to_string(),
            branch: String::new(),
        },
        ..StatusPayload::default()
    };
    assert_eq!(
        render(&payload, "", 0, 0),
        format!("{DIM}\u{2387} wt{RESET}")
    );
}

/// A sparse payload with no resolvable sections still prints `ctxloom`, because an empty statusline
/// looks identical to a broken install.
#[test]
fn a_sparse_payload_still_says_ctxloom() {
    assert_eq!(render(&StatusPayload::default(), "", 0, 0), "ctxloom");
}

/// A null or zero used_percentage (a session with no usage yet) renders no bar.
#[test]
fn a_null_or_zero_usage_renders_no_bar() {
    assert_eq!(
        hud(r#"{"context_window":{"used_percentage":null}}"#, "", 0, 0),
        "ctxloom"
    );
    assert_eq!(
        hud(r#"{"context_window":{"used_percentage":0}}"#, "", 0, 0),
        "ctxloom"
    );
}

/// A payload that is empty or not JSON yields the `ctxloom` sentinel: the statusline is fault
/// tolerant on read and parse errors.
#[test]
fn a_payload_that_is_not_json_is_the_sentinel() {
    assert_eq!(hud("not json", "amber-swift-owl", 0, 0), "ctxloom");
    assert_eq!(hud("", "amber-swift-owl", 0, 0), "ctxloom");
}

/// The statusline carries the engine's model and context from the payload and the harp from
/// ctxloom's own.
#[test]
fn the_engine_s_half_and_ctxloom_s_are_both_there() {
    let out = hud(
        r#"{"model":{"display_name":"Opus 5"},"context_window":{"used_percentage":42}}"#,
        "brisk-copper-moth",
        0,
        0,
    );
    for want in ["Opus 5", "42%", "brisk-copper-moth"] {
        assert!(out.contains(want), "{want:?} in {out:?}");
    }
}

/// The context bar is eight cells filled in proportion to usage and clamped at full above 100%.
#[test]
fn the_bar_is_eight_cells_filled_in_proportion_and_clamped() {
    for (pct, filled, unfilled) in [(0.0, 0, 8), (50.0, 4, 4), (100.0, 8, 0), (125.0, 8, 0)] {
        let bar = context_bar(pct);
        assert_eq!(
            bar.chars().filter(|c| *c == '\u{2588}').count(),
            filled,
            "{pct}"
        );
        assert_eq!(
            bar.chars().filter(|c| *c == '\u{2591}').count(),
            unfilled,
            "{pct}"
        );
    }
}

/// The bar is green below 60%, yellow from 60% to below 80%, and red from 80%.
#[test]
fn the_color_follows_the_thresholds() {
    assert_eq!(bar_color(0.0), GREEN);
    assert_eq!(bar_color(59.0), GREEN);
    assert_eq!(bar_color(60.0), YELLOW);
    assert_eq!(bar_color(79.0), YELLOW);
    assert_eq!(bar_color(80.0), RED);
    assert_eq!(bar_color(99.0), RED);
}

/// The count of the project's waiting asks closes the line, in the singular for one (owner ruling
/// 2026-11-24).
#[test]
fn one_waiting_ask_is_said_in_the_singular_after_the_rest() {
    let out = hud(r#"{"model":{"display_name":"Opus 5"}}"#, "", 1, 0);
    assert!(
        out.starts_with(&format!("{CYAN}Opus 5{RESET} \u{2502} ")),
        "{out:?}"
    );
    assert!(
        out.ends_with(&format!(
            "{YELLOW}\u{26a0} 1 ask waiting: ctxloom deck{RESET}"
        )),
        "{out:?}"
    );
}

/// Several waiting asks are said in the plural.
#[test]
fn several_waiting_asks_are_said_in_the_plural() {
    let out = hud("{}", "", 3, 0);
    assert_eq!(
        out,
        format!("{YELLOW}\u{26a0} 3 asks waiting: ctxloom deck{RESET}")
    );
}

/// With no waiting ask the line gains no asks section.
#[test]
fn no_waiting_ask_adds_nothing() {
    assert_eq!(asks_waiting(0), None);
    assert!(!hud(r#"{"model":{"display_name":"Opus 5"}}"#, "", 0, 0).contains("waiting"));
}

/// A payload that is not JSON still carries the waiting-asks count, so asks are never hidden by a
/// bad payload.
#[test]
fn a_payload_that_is_not_json_still_says_the_waiting_asks() {
    assert_eq!(
        hud("not json", "", 2, 0),
        format!("{YELLOW}\u{26a0} 2 asks waiting: ctxloom deck{RESET}")
    );
}

/// The outbox's count of held records is said in the line, so a person at the TUI learns records
/// are held, with the daemon down or up.
#[test]
fn held_records_are_said_with_their_count() {
    let said = held_waiting(3).expect("three held say something");
    assert!(said.contains('3') && said.contains("held"), "{said}");
    assert!(
        hud(r#"{"model":{"display_name":"Opus 5"}}"#, "", 0, 3).contains(&said),
        "the line carries it"
    );
}

/// With nothing held the line gains no held section.
#[test]
fn nothing_held_adds_nothing() {
    assert_eq!(held_waiting(0), None);
    assert_eq!(hud("{}", "", 0, 0), "ctxloom");
}

/// Held records show on a payload that is not statusline JSON, alongside the waiting asks when both
/// exist.
#[test]
fn held_records_show_on_a_payload_that_is_not_statusline_json() {
    let said = held_waiting(2).unwrap();
    assert_eq!(hud("not json", "", 0, 2), said);
    let both = hud("not json", "", 1, 2);
    assert!(both.contains(&said) && both.contains("waiting"), "{both}");
}
