//! The ask indicator opencode's TUI shows: a TUI plugin (opencode 1.18.4's
//! `tui.json`, a module that exports `tui` alone) beside the server plugin,
//! because a server plugin has no way to the TUI. The view shows the count
//! of permission asks waiting in a footer line and toasts each change; the
//! logic polls the `asks` hook event, which counts as the claude statusline
//! does.

use run_ports::HomeFile;

use crate::home::with_program;

/// The TUI config opencode reads from `OPENCODE_CONFIG_DIR`: it lists the
/// view by a path relative to it (opencode 1.18.4's
/// `packages/opencode/specs/tui-plugins.md`: "Relative path specs are
/// resolved relative to the config file that declared them"; there is no
/// directory auto-discovery for TUI plugins).
pub const CONFIG_FILE: &str = "tui.json";

/// The view's file, in the session home: outside `plugins/`, which opencode's
/// server loader scans, because a TUI module must not be loaded as a server
/// one.
pub const VIEW_FILE: &str = "tui/ctxloom-asks.tsx";

/// The logic's file, beside the view that imports it.
pub const LOGIC_FILE: &str = "tui/ctxloom-asks.js";

/// The TUI config as written.
pub const CONFIG: &str = "{\n  \"plugin\": [\n    \"./tui/ctxloom-asks.tsx\"\n  ]\n}\n";

/// The view as written.
pub const VIEW: &str = include_str!("tui_asks.tsx");

/// The logic as written, calling the program the plugin is told ([`logic`]).
pub const LOGIC: &str = include_str!("tui_asks.js");

/// The logic, running `program` (the running binary's file name) for the
/// hook event.
pub fn logic(program: &str) -> String {
    with_program(LOGIC, program)
}

/// The files of the indicator for a home whose plugins run `program`.
pub(crate) fn files(program: &str) -> Vec<HomeFile> {
    let file = |rel: &str, bytes: &[u8]| HomeFile {
        executable: false,
        rel: rel.to_string(),
        bytes: bytes.to_vec(),
    };
    vec![
        file(CONFIG_FILE, CONFIG.as_bytes()),
        file(VIEW_FILE, VIEW.as_bytes()),
        file(LOGIC_FILE, logic(program).as_bytes()),
    ]
}

#[cfg(test)]
#[path = "tui.test.rs"]
mod tests;
