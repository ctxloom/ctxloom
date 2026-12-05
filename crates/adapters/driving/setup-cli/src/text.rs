//! The text renderings.

use std::io::{self, Write};

use daemon_proto::v1;

use doctor_checks::{Report, Status};
use reclaim_application::CleanReport;

const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];

/// Whether a unit above `unit` exists. A u64 tops out at 16 EB, so the last
/// unit is never run past and this bound can only protect the index.
// Equivalent: no u64 reaches the end of UNITS, so the bound never decides.
#[cfg_attr(test, mutants::skip)]
fn has_larger_unit(unit: usize) -> bool {
    unit + 1 < UNITS.len()
}

/// A size as a person reads it.
pub(crate) fn human(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let (mut value, mut unit) = (bytes as f64 / 1024.0, 0);
    while value >= 1024.0 && has_larger_unit(unit) {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Go's cache plan: what would go (or went), and what rebuilds each.
pub(crate) fn clean(report: &CleanReport, out: &mut dyn Write) -> io::Result<()> {
    if report.targets.iter().all(|t| !t.present) {
        return writeln!(
            out,
            "Nothing to clean: this project's cache is already absent."
        );
    }
    let verb = if report.applied {
        "removed"
    } else {
        "would remove"
    };
    writeln!(
        out,
        "ctxloom {verb} {} of regenerable cache:\n",
        human(report.bytes)
    )?;
    for t in report.targets.iter().filter(|t| t.present) {
        writeln!(
            out,
            "  {:<42} {:>10}   rebuild: {}",
            t.rel,
            human(t.bytes),
            t.rebuild
        )?;
    }
    writeln!(out)
}

fn word(status: Status) -> &'static str {
    match status {
        Status::Ok => "ok",
        Status::Warn => "warn",
        Status::Fail => "fail",
        Status::Info => "info",
    }
}

/// The text report: every check, then one line counting the warnings and
/// failures and naming the first fix.
pub(crate) fn doctor(report: &Report, out: &mut dyn Write) -> io::Result<()> {
    writeln!(out, "ctxloom doctor")?;
    let (mut warnings, mut failures, mut first_fix) = (0, 0, String::new());
    for check in &report.checks {
        match check.status {
            Status::Fail => failures += 1,
            Status::Warn => warnings += 1,
            _ => {}
        }
        if first_fix.is_empty() && matches!(check.status, Status::Fail | Status::Warn) {
            first_fix = check.remedy.clone();
        }
        writeln!(
            out,
            "  [{}] {} {}: {}",
            word(check.status),
            check.check,
            check.name,
            check.detail
        )?;
        if !check.remedy.is_empty() && matches!(check.status, Status::Fail | Status::Warn) {
            writeln!(out, "      fix: {}", check.remedy)?;
        }
    }
    let fix = if first_fix.is_empty() {
        "see each row above for its fix".to_string()
    } else {
        format!("first fix: {first_fix}")
    };
    match (failures, warnings) {
        (0, 0) => writeln!(out, "No warnings."),
        (0, w) => writeln!(out, "{w} warning(s); {fix}"),
        (f, w) => writeln!(out, "{f} failure(s), {w} warning(s); {fix}"),
    }
}

/// What `init --dry-run` would do, from the preview the daemon answered: the
/// engine a new project's default agent runs on is `engine`, claude-code where
/// none was asked.
pub(crate) fn plan(
    preview: &v1::InitProjectResponse,
    engine: &str,
    no_pull: bool,
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(out, "init would:")?;
    if preview.existed {
        writeln!(out, "  - reuse existing .ctxloom: {}", preview.app_dir)?;
        writeln!(
            out,
            "  - update .ctxloom/.gitignore: {}/.gitignore",
            preview.app_dir
        )?;
        if !no_pull {
            writeln!(out, "  - pull the dependencies the project declares")?;
        }
    } else {
        let engine = if engine.is_empty() {
            "claude-code"
        } else {
            engine
        };
        writeln!(
            out,
            "  - scaffold .ctxloom: {} (engine: {engine})",
            preview.app_dir
        )?;
    }
    writeln!(out, "  - write no engine file: hooks, MCP and statusline reach an engine through a `ctxloom run` session's own home")
}

/// What a re-run's dependency pull did: nothing is said of a pull that
/// installed nothing.
pub(crate) fn pull(
    pull: &v1::InitPull,
    catalog: &presentation::Catalog,
    out: &mut dyn Write,
) -> io::Result<()> {
    match pull.status.as_str() {
        "skipped" => writeln!(
            out,
            "Dependencies were not pulled (--no-pull); run 'ctxloom deps pull' to install them."
        ),
        crate::PULLED if pull.installed > 0 => {
            writeln!(out, "Pulled {} dependencies", pull.installed)
        }
        "failed" => writeln!(
            out,
            "The dependency pull failed ({}); 'ctxloom deps pull' retries.",
            pull.error.as_ref().map_or_else(String::new, |error| catalog
                .message(&library_api::deps_wire::api::report_of(error)))
        ),
        _ => Ok(()),
    }
}
