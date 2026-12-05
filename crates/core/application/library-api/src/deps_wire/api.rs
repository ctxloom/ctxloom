//! What every deps message's mapping shares.

use coded_diagnostic::{Diagnostic, Report};
use daemon_proto::v1;

/// The kind a view's word names (`mcp` is an MCP server, OQ-B5); a word
/// the API has no kind for is unspecified.
pub fn item_kind(word: &str) -> i32 {
    (match word {
        "bundle" => v1::ItemKind::Bundle,
        "fragment" => v1::ItemKind::Fragment,
        "command" => v1::ItemKind::Command,
        "skill" => v1::ItemKind::Skill,
        "mcp" => v1::ItemKind::McpServer,
        "profile" => v1::ItemKind::Profile,
        "hook" => v1::ItemKind::Hook,
        _ => v1::ItemKind::Unspecified,
    }) as i32
}

/// `cause` as the API says a diagnostic: its code and flattened args (a
/// wrapped cause's under `<name>.<arg>`), and its display.
pub fn notice_of(cause: &dyn Diagnostic) -> v1::Notice {
    v1::Notice {
        code: cause.code().to_string(),
        args: run_control::client::flat_args(cause),
        text: cause.to_string(),
    }
}

/// A notice of the API as the diagnostic it was: its own code and args,
/// to be rendered from the catalog.
pub fn report_of(notice: &v1::Notice) -> Report {
    run_control::client::report_of(&notice.code, &notice.args)
}

/// A count as the API's 32-bit one (OQ-12), saturating.
pub fn count(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[path = "api.test.rs"]
mod tests;
