//! What the commands print: the words of a person, or one JSON value for a reader of the program.

use container_app::{BaseSource, BuildReport, BuiltProxy};
use serde_json::{json, Value};
use worker_cli::plain;

/// The line that names what another data directory made and was left alone.
fn left_alone_line(names: &[String]) -> Option<String> {
    (!names.is_empty()).then(|| {
        format!(
            "Left alone, as another data directory's and perhaps living: {}.",
            names.join(", ")
        )
    })
}

/// The line that names what stayed because its record could not be kept first.
fn kept_back_line(names: &[String]) -> Option<String> {
    (!names.is_empty()).then(|| {
        format!(
            "Not removed, as what the proxy told of its connections could not be kept first: {}. Each stays, with its networks, until the record can be kept: put right what the reason says and run the command again; or give the record up and remove the box and its networks by hand with the runtime.",
            names.join(", ")
        )
    })
}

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
    lines.extend(left_alone_line(&report.left_alone));
    lines.extend(kept_back_line(&report.kept_back));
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
        "left_alone": report.left_alone,
        "kept_back": report.kept_back,
        "images": report.images.iter().map(|image| json!({
            "program": image.program,
            "tag": image.tag,
            "id": image.id,
            "size_bytes": image.size,
            "version": image.version,
        })).collect::<Vec<_>>(),
    })
}

/// The lines that say that the proxy's image is made.
pub fn proxy_text(built: &BuiltProxy) -> Vec<String> {
    let mut lines = vec![
        format!(
            "{} {}: image made for {} ({})",
            built.proxy,
            built.version,
            built.runtime.name(),
            size(built.size)
        ),
        format!("  image {}", built.id),
    ];
    if built.cleared > 0 {
        lines.push(format!(
            "Removed what an earlier command left: {} of its containers and networks.",
            built.cleared
        ));
    }
    lines.extend(left_alone_line(&built.left_alone));
    lines.extend(kept_back_line(&built.kept_back));
    lines
}

pub fn proxy_json(built: &BuiltProxy) -> Value {
    json!({
        "runtime": built.runtime.name(),
        "proxy": built.proxy,
        "version": built.version,
        "tag": built.tag,
        "id": built.id,
        "size_bytes": built.size,
        "cleared": built.cleared,
        "left_alone": built.left_alone,
        "kept_back": built.kept_back,
    })
}

#[cfg(test)]
#[path = "render.test.rs"]
mod tests;
