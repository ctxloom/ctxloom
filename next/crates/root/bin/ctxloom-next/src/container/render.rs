//! What the commands print: the words of a person, or one JSON value for a reader of the program.

use container_app::{BaseSource, BuildReport, BuiltProxy, CheckReport, Tried, Verdict, WayTried};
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

/// The line that the way out of one runtime adds under the runtime's own.
fn way_text(way: &WayTried) -> String {
    match way {
        WayTried::Verdict {
            proxy,
            version,
            verdict: Verdict::Holds { refused, unjudged },
            ..
        } => {
            let mut line = format!("way out: {proxy} {version}, {refused} names of this machine refused");
            if !unjudged.is_empty() {
                line.push_str(&format!(
                    "; {} could not be judged, as {} not reached with the private ranges allowed either: {}",
                    unjudged.len(),
                    if unjudged.len() == 1 { "it was" } else { "they were" },
                    unjudged.iter().map(|a| a.target.said()).collect::<Vec<_>>().join(", ")
                ));
            }
            line
        }
        WayTried::Verdict {
            proxy,
            version,
            verdict: Verdict::DoesNotHold { reached },
            names,
        } => format!(
            "way out does not hold: {proxy} {version}, {} of {names} names of this machine got through, and reached: {}",
            reached.len(),
            reached.iter().map(|a| a.target.said()).collect::<Vec<_>>().join(", ")
        ),
        WayTried::Verdict {
            proxy,
            version,
            verdict: Verdict::ProvesNothing { .. },
            names,
        } => format!(
            "way out: the check proves nothing: {proxy} {version} reached none of {names} names of this machine even with the private ranges allowed, so it could not have failed"
        ),
        WayTried::NotTried(why) => format!("way out: not tried    {}", plain::line(&crate::messages::say(why))),
        WayTried::Failed(why) => format!("way out: failed    {}", plain::line(&crate::messages::say(why))),
    }
}

/// One line for each runtime that was looked at.
pub fn check_text(report: &CheckReport) -> Vec<String> {
    let mut lines: Vec<String> = report
        .runtimes
        .iter()
        .flat_map(|checked| {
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
            let mut lines = vec![format!("{name:<8} {words}")];
            if let Some(way) = &checked.way {
                lines.push(format!("{:<8} {}", "", way_text(way)));
            }
            lines
        })
        .collect();
    if report.cleared > 0 {
        lines.push(format!(
            "Removed what an earlier command left: {} of its containers and networks.",
            report.cleared
        ));
    }
    // A yes is for the runtimes that were tried, and says so where another was not.
    let untried = report.not_tried();
    if report.holds() && !untried.is_empty() {
        let names: Vec<&str> = untried.iter().map(|r| r.name()).collect();
        lines.push(format!(
            "Not tried: {}. What holds is said only of the runtimes above; ask for one alone with --runtime {}.",
            names.join(", "),
            names[0]
        ));
    }
    lines.extend(left_alone_line(&report.left_alone));
    lines.extend(kept_back_line(&report.kept_back));
    lines
}

fn way_json(way: &WayTried, said: &dyn Fn(&[container_app::Attempt]) -> Vec<String>) -> Value {
    match way {
        WayTried::Verdict {
            proxy,
            version,
            verdict,
            names,
        } => {
            let base = json!({"proxy": proxy, "version": version, "names": names});
            let more = match verdict {
                Verdict::Holds { refused, unjudged } => {
                    json!({"result": "holds", "refused": refused, "unjudged": said(unjudged)})
                }
                Verdict::DoesNotHold { reached } => {
                    json!({"result": "does_not_hold", "reached": said(reached)})
                }
                Verdict::ProvesNothing { unjudged } => {
                    json!({"result": "proves_nothing", "unjudged": said(unjudged)})
                }
            };
            let mut merged = base;
            merged
                .as_object_mut()
                .expect("an object")
                .extend(more.as_object().cloned().unwrap_or_default());
            merged
        }
        WayTried::NotTried(why) => {
            json!({"result": "not_tried", "reason": crate::messages::say(why)})
        }
        WayTried::Failed(why) => json!({"result": "failed", "reason": crate::messages::say(why)}),
    }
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
            let mut one = match &checked.tried {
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
            };
            if let Some(way) = &checked.way {
                one["way_out"] = way_json(way, &said);
            }
            one
        })
        .collect();
    let not_tried: Vec<&str> = report.not_tried().iter().map(|r| r.name()).collect();
    json!({"holds": report.holds(), "not_tried": not_tried, "cleared": report.cleared, "left_alone": report.left_alone, "kept_back": report.kept_back, "runtimes": runtimes})
}

#[cfg(test)]
#[path = "render.test.rs"]
mod tests;
