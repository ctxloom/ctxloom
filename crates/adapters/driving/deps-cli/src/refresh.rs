//! A pull's skipped project refresh, said in words (the text of `deps pull`).

use std::io::{self, Write};

use daemon_proto::v1;

/// The note: the directory nothing was written into, per engine the kinds it
/// would have written or released, each kind it would have been refused with
/// the reason and its fix, and the two ways to apply it: `rerun`, the
/// command's own `--materialize` form, and the `ctxloom project materialize` limited by
/// `--surface` to the kinds the refresh touches. With only refusals there is
/// nothing to apply, so no apply line.
pub fn text(out: &mut dyn Write, skipped: &v1::ProjectRefresh, rerun: &str) -> io::Result<()> {
    writeln!(
        out,
        "  Project refresh skipped: without --materialize nothing was written into {}.",
        skipped.target
    )?;
    let mut kinds: Vec<&str> = Vec::new();
    for engine in &skipped.engines {
        let id = id_of(&engine.engine);
        let mut parts = Vec::new();
        if !engine.written_kinds.is_empty() {
            parts.push(format!("would write {}", engine.written_kinds.join(", ")));
        }
        if !engine.released_kinds.is_empty() {
            parts.push(format!(
                "would release {}",
                engine.released_kinds.join(", ")
            ));
        }
        if !parts.is_empty() {
            writeln!(out, "    {id}: {}", parts.join("; "))?;
        }
        for refused in &engine.refused_kinds {
            writeln!(
                out,
                "    {id}: {} refused: {}",
                refused.kind, refused.reason
            )?;
            writeln!(out, "      fix: {}", refused.fix)?;
        }
        for kind in engine.written_kinds.iter().chain(&engine.released_kinds) {
            if !kinds.contains(&kind.as_str()) {
                kinds.push(kind);
            }
        }
    }
    if kinds.is_empty() {
        return Ok(());
    }
    let surfaces: String = kinds.iter().map(|k| format!(" --surface {k}")).collect();
    writeln!(
        out,
        "    Apply it with '{rerun}', or 'ctxloom project materialize --yes{surfaces}'."
    )
}

/// An engine by its ID: the last segment of its resource name.
fn id_of(name: &str) -> &str {
    name.rsplit_once("/engines/").map_or(name, |(_, id)| id)
}

#[cfg(test)]
#[path = "refresh.test.rs"]
mod tests;
