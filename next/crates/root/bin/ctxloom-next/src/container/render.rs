//! What the commands print: the words of a person, or one JSON value for a reader of the program.

use container_app::{BaseSource, BuildReport, CheckReport, Tried, Verdict};
use serde_json::{json, Value};
use worker_cli::plain;

/// A size as a person reads it: `1.2 GB`.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} B"),
        n => format!("{value:.1} {}", UNITS[n]),
    }
}

/// The lines that come after the images of a build.
pub fn build_text(report: &BuildReport) -> Vec<String> {
    let mut lines = Vec::new();
    for image in &report.images {
        lines.push(format!(
            "{}: {} runs in it ({})",
            image.program,
            plain::line(&image.version),
            size(image.size)
        ));
        lines.push(format!("  image {}", image.id));
    }
    if let BaseSource::OwnHeldBack { devcontainer } = &report.base {
        lines.push(format!(
            "Held back: the project's dev container ({}) would run what the project's files say, and the project is not trusted: ctxloom's own image was built. See `ctxloom-next project trust`.",
            plain::line(devcontainer)
        ));
    }
    if !report.left_out.is_empty() {
        lines.push(format!(
            "Not taken over from the dev container: {}",
            report.left_out.join(", ")
        ));
    }
    if report.cleared > 0 {
        lines.push(format!(
            "Removed what an earlier command left: {} of its containers and networks.",
            report.cleared
        ));
    }
    lines
}

pub fn build_json(report: &BuildReport) -> Value {
    let base = match &report.base {
        BaseSource::Own => json!({"kind": "own"}),
        BaseSource::OwnHeldBack { devcontainer } => {
            json!({"kind": "own", "held_back": devcontainer})
        }
        BaseSource::Dockerfile { path } => json!({"kind": "dockerfile", "path": path}),
        BaseSource::Image { name } => json!({"kind": "image", "name": name}),
    };
    json!({
        "runtime": report.runtime.name(),
        "base": base,
        "left_out": report.left_out,
        "cleared": report.cleared,
        "images": report.images.iter().map(|image| json!({
            "program": image.program,
            "tag": image.tag,
            "id": image.id,
            "size_bytes": image.size,
            "version": image.version,
        })).collect::<Vec<_>>(),
    })
}

/// One line for each runtime that was looked at.
pub fn check_text(report: &CheckReport) -> Vec<String> {
    let mut lines: Vec<String> = report
        .runtimes
        .iter()
        .map(|checked| {
            let name = checked.runtime.name();
            let words = match &checked.tried {
                Tried::Verdict {
                    verdict: Verdict::Holds { refused, unjudged },
                    attempts,
                } => {
                    let mut line = format!("holds the wall    {refused} of {attempts} attempts refused");
                    if !unjudged.is_empty() {
                        line.push_str(&format!(
                            "; {} could not be judged, as {} not reached without the wall either: {}",
                            unjudged.len(),
                            if unjudged.len() == 1 { "it was" } else { "they were" },
                            unjudged.iter().map(|a| a.said()).collect::<Vec<_>>().join(", ")
                        ));
                    }
                    line
                }
                Tried::Verdict {
                    verdict: Verdict::DoesNotHold { reached },
                    attempts,
                } => format!(
                    "the wall does not hold    {} of {attempts} attempts got through, and reached: {}",
                    reached.len(),
                    reached.iter().map(|a| a.said()).collect::<Vec<_>>().join(", ")
                ),
                Tried::Verdict {
                    verdict: Verdict::ProvesNothing { .. },
                    attempts,
                } => format!(
                    "the check proves nothing    none of {attempts} attempts was reached without the wall either, so it could not have failed; containers are refused"
                ),
                Tried::Refused(why) => format!("not tried    {}", plain::line(&crate::messages::say(why))),
                Tried::NoImage => format!(
                    "not tried    no image of ctxloom's here; build one: ctxloom-next container build --runtime {name}"
                ),
            };
            format!("{name:<8} {words}")
        })
        .collect();
    if report.cleared > 0 {
        lines.push(format!(
            "Removed what an earlier command left: {} of its containers and networks.",
            report.cleared
        ));
    }
    lines
}

pub fn check_json(report: &CheckReport) -> Value {
    let said = |attempts: &[container_app::Attempt]| {
        attempts
            .iter()
            .map(container_app::Attempt::said)
            .collect::<Vec<_>>()
    };
    let runtimes: Vec<Value> = report
        .runtimes
        .iter()
        .map(|checked| {
            let name = checked.runtime.name();
            match &checked.tried {
                Tried::Verdict { verdict, attempts } => match verdict {
                    Verdict::Holds { refused, unjudged } => json!({
                        "runtime": name, "result": "holds", "attempts": attempts,
                        "refused": refused, "unjudged": said(unjudged),
                    }),
                    Verdict::DoesNotHold { reached } => json!({
                        "runtime": name, "result": "does_not_hold", "attempts": attempts,
                        "reached": said(reached),
                    }),
                    Verdict::ProvesNothing { unjudged } => json!({
                        "runtime": name, "result": "proves_nothing", "attempts": attempts,
                        "unjudged": said(unjudged),
                    }),
                },
                Tried::Refused(why) => {
                    json!({"runtime": name, "result": "refused", "reason": crate::messages::say(why)})
                }
                Tried::NoImage => json!({"runtime": name, "result": "no_image"}),
            }
        })
        .collect();
    json!({"holds": report.holds(), "cleared": report.cleared, "runtimes": runtimes})
}

#[cfg(test)]
#[path = "render.test.rs"]
mod tests;
