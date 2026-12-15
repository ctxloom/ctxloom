//! The statusline hook (`ctxloom hook <engine> execute statusline`): the active agent's statusline
//! JSON on stdin, one formatted line out. Rendering only, and it records
//! nothing: the context-occupancy sample Go also wrote here is out of the
//! port (D5, 2026-11-02). Go: `hook_hud.go` (release/0.7).
//!
//! The counts it shows are read by its caller, never by this crate: the
//! waiting asks from a daemon already serving, and the records the session's
//! outbox holds from the local spool on disk (read-only, no daemon, so the
//! count shows while the daemon is down; owner ruling 2026-12-04). The
//! caller builds no application and starts no daemon for either.
//!
//! Claude Code runs the command on its own events and, when the settings
//! carry `statusLine.refreshInterval`, on a timer while the TUI is idle;
//! ctxloom writes that interval (`engine_claude::STATUSLINE_REFRESH_SECONDS`),
//! so an ask that arrives while the human waits shows within a few seconds.

use serde::Deserialize;

/// ANSI colors.
pub const RESET: &str = "\x1b[0m";
pub const DIM: &str = "\x1b[2m";
pub const CYAN: &str = "\x1b[36m";
pub const YELLOW: &str = "\x1b[33m";
pub const GREEN: &str = "\x1b[32m";
pub const RED: &str = "\x1b[31m";

/// The common statusline JSON an agent pipes to the hook. Claude Code emits
/// exactly this shape; other agents map onto it. `model` is kept raw: an
/// object (`display_name`, `name` or `id`) or a bare string.
#[derive(Deserialize, Default, Debug)]
pub struct StatusPayload {
    #[serde(default)]
    pub model: serde_json::Value,
    #[serde(default)]
    pub context_window: ContextWindow,
    #[serde(default)]
    pub cost: Cost,
    #[serde(default)]
    pub worktree: Worktree,
}

/// `used_percentage` is optional because the engine sends JSON null, with
/// nothing used yet, until a session has accumulated usage; 0 would read as
/// "the context is empty" when it means "nobody has looked".
#[derive(Deserialize, Default, Debug)]
pub struct ContextWindow {
    pub used_percentage: Option<f64>,
}

#[derive(Deserialize, Default, Debug)]
pub struct Cost {
    #[serde(default)]
    pub total_cost_usd: f64,
}

#[derive(Deserialize, Default, Debug)]
pub struct Worktree {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub branch: String,
}

impl StatusPayload {
    /// The label of the model: `display_name`, else `name`, else `id` of an
    /// object, or a bare string; empty when there is none.
    pub fn model_name(&self) -> String {
        if let Some(object) = self.model.as_object() {
            for key in ["display_name", "name", "id"] {
                if let Some(label) = object.get(key).and_then(|v| v.as_str()) {
                    if !label.is_empty() {
                        return label.to_string();
                    }
                }
            }
        }
        self.model.as_str().unwrap_or_default().to_string()
    }
}

/// The color of a context bar at `pct` percent: red from 80, yellow from 60.
pub fn bar_color(pct: f64) -> &'static str {
    if pct >= 80.0 {
        RED
    } else if pct >= 60.0 {
        YELLOW
    } else {
        GREEN
    }
}

/// How many cells the context bar has.
const BAR_WIDTH: usize = 8;

/// An eight-cell bar filled to `pct` percent, clamped.
pub fn context_bar(pct: f64) -> String {
    // Truncated, as Go's int(): a bar fills a cell only when it is full.
    let filled = ((pct / 100.0 * BAR_WIDTH as f64) as usize).min(BAR_WIDTH);
    "\u{2588}".repeat(filled) + &"\u{2591}".repeat(BAR_WIDTH - filled)
}

/// What the statusline says of `asks` waiting permission asks (a DRAFT for
/// the owner): nothing when none wait. The count is the project's, so it is
/// the one place a person at a TUI learns an ask is waiting.
pub fn asks_waiting(asks: u32) -> Option<String> {
    let noun = if asks == 1 { "ask" } else { "asks" };
    (asks > 0).then(|| format!("{YELLOW}\u{26a0} {asks} {noun} waiting: ctxloom deck{RESET}"))
}

/// What the statusline says of `held` records (facts and commands) a session
/// process kept in the session's outbox because no daemon took them (a DRAFT
/// for the owner): nothing when none are held. The count is read from the
/// local outbox, so it shows while the daemon is down.
pub fn held_waiting(held: u32) -> Option<String> {
    (held > 0).then(|| format!("{YELLOW}\u{29d6} {held} held, sent when the daemon serves{RESET}"))
}

/// The statusline for `payload`: the model, the context bar, the cost, the
/// session's `harp`, the worktree, then the `asks` waiting and the `held`
/// outbox records; `ctxloom` when there is nothing to show, so a sparse payload
/// never formats to zero bytes.
pub fn render(payload: &StatusPayload, harp: &str, asks: u32, held: u32) -> String {
    let mut parts: Vec<String> = Vec::new();
    let model = payload.model_name();
    if !model.is_empty() {
        parts.push(format!("{CYAN}{model}{RESET}"));
    }
    // A null used_percentage (no usage yet) renders nothing, as a zero does.
    if let Some(pct) = payload.context_window.used_percentage.filter(|p| *p > 0.0) {
        parts.push(format!(
            "{}{} {pct:.0}%{RESET}",
            bar_color(pct),
            context_bar(pct)
        ));
    }
    if payload.cost.total_cost_usd > 0.0 {
        parts.push(format!("{DIM}${:.2}{RESET}", payload.cost.total_cost_usd));
    }
    if !harp.is_empty() {
        parts.push(format!("{DIM}\u{2301} {harp}{RESET}"));
    }
    if !payload.worktree.name.is_empty() {
        let branch = match payload.worktree.branch.as_str() {
            "" => &payload.worktree.name,
            branch => branch,
        };
        parts.push(format!("{DIM}\u{2387} {branch}{RESET}"));
    }
    parts.extend(asks_waiting(asks));
    parts.extend(held_waiting(held));
    if parts.is_empty() {
        return "ctxloom".to_string();
    }
    parts.join(" \u{2502} ")
}

/// The hook: `input` is whatever was read from stdin. A payload that is not
/// the statusline JSON still gets the `ctxloom` sentinel, never an error: the
/// statusline must not break the engine's screen.
pub fn hud(input: &str, harp: &str, asks: u32, held: u32) -> String {
    match serde_json::from_str::<StatusPayload>(input) {
        Ok(payload) => render(&payload, harp, asks, held),
        Err(_) => [asks_waiting(asks), held_waiting(held)]
            .into_iter()
            .flatten()
            .reduce(|said, more| format!("{said} \u{2502} {more}"))
            .unwrap_or_else(|| "ctxloom".to_string()),
    }
}

#[cfg(test)]
#[path = "hud.test.rs"]
mod tests;
