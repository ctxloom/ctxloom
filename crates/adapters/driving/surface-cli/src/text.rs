//! The setup commands' answers as words (Go's `manage.go` renderers).

use std::io::{self, Write};

use daemon_proto::v1;
use setup_application::{HooksList, MaterializeDiff};

pub(crate) fn uninstall(
    w: &mut dyn Write,
    report: &v1::UninstallManageResponse,
    applied: bool,
) -> io::Result<()> {
    let verb = if applied { "Removed" } else { "Would remove" };
    writeln!(w, "{verb} ctxloom harness from: {:?}", report.backends)?;
    writeln!(w, "{}", report.note)?;
    if !applied {
        writeln!(w, "Nothing was removed. Pass --yes to remove it.")?;
    }
    Ok(())
}

pub(crate) fn hooks(w: &mut dyn Write, list: &HooksList) -> io::Result<()> {
    for event in &list.events {
        writeln!(w, "{}", event.event)?;
        if event.hooks.is_empty() {
            writeln!(w, "  (none)")?;
            continue;
        }
        for h in &event.hooks {
            let label = if !h.command.is_empty() {
                std::iter::once(h.command.as_str())
                    .chain(h.args.iter().map(String::as_str))
                    .collect::<Vec<_>>()
                    .join(" ")
            } else if !h.prompt.is_empty() {
                h.prompt.clone()
            } else {
                "(hook)".to_string()
            };
            let origin = if h.source.is_empty() {
                h.source_kind.clone()
            } else {
                format!("{} {}", h.source_kind, h.source)
            };
            writeln!(w, "  {}. {:<24} [{}]", h.position, label, origin)?;
        }
    }
    Ok(())
}

pub(crate) fn materialize(w: &mut dyn Write, result: &v1::MaterializeResponse) -> io::Result<()> {
    writeln!(w, "Target: {}", result.target)?;
    for warning in &result.warnings {
        writeln!(w, "{warning}")?;
    }
    for engine in &result.engines {
        if !engine.wrote.is_empty() {
            writeln!(w, "{}: wrote {}", engine.engine, engine.wrote.join(", "))?;
        }
        if !engine.released.is_empty() {
            writeln!(
                w,
                "{}: released {}",
                engine.engine,
                engine.released.join(", ")
            )?;
        }
        for lost in &engine.not_carried {
            writeln!(
                w,
                "{}: NOT carried: {} ({})",
                engine.engine, lost.surface, lost.reason
            )?;
        }
        for skipped in &engine.skipped {
            writeln!(w, "{}: {skipped}", engine.engine)?;
        }
    }
    for error in &result.errors {
        writeln!(w, "error: {error}")?;
    }
    writeln!(w, "Status: {}", result.status)
}

/// `materialize --diff`: that the two match, or the diff naming what is on one
/// side and not the other.
pub(crate) fn materialize_diff(w: &mut dyn Write, found: &MaterializeDiff) -> io::Result<()> {
    if found.identical {
        return writeln!(
            w,
            "{}'s materialized context matches {}: no difference.",
            found.label, found.compared_to
        );
    }
    writeln!(
        w,
        "Comparing {}'s materialized context with {} \u{2014} content present on one side and absent on the other:",
        found.label, found.compared_to
    )?;
    write!(w, "{}", found.diff)
}

#[cfg(test)]
#[path = "text.test.rs"]
mod tests;
