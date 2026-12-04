//! The text renderings.

use std::io::{self, Write};

use daemon_proto::v1;

use crate::Prune;

/// Go's `renderContainerCheck`.
pub(crate) fn check(report: &v1::ContainerCapability, out: &mut dyn Write) -> io::Result<()> {
    writeln!(out, "Container capability (backend: {})", report.backend)?;
    if report.in_container {
        writeln!(
            out,
            "  in a container:  yes ({})",
            report.markers.join(", ")
        )?;
    } else {
        writeln!(out, "  in a container:  no")?;
    }
    if report.reachable {
        writeln!(out, "  runtime:         {} (reachable)", report.runtime)?;
    } else {
        writeln!(out, "  runtime:         {}", report.runtime)?;
    }
    if !report.image.is_empty() {
        let presence = if report.image_present {
            "present"
        } else {
            "absent"
        };
        writeln!(out, "  agent image:     {} ({presence})", report.image)?;
    }
    writeln!(out, "  shared fs:       {}", report.shared_fs)?;
    for line in &report.guidance {
        writeln!(out, "  -> {line}")?;
    }
    Ok(())
}

/// Go's `renderTooling`.
pub(crate) fn tooling(
    report: &v1::ListContainerToolingResponse,
    out: &mut dyn Write,
) -> io::Result<()> {
    if report.declarations.is_empty() {
        writeln!(
            out,
            "No registered companion declares container tooling (a companion declares it as `tooling` in its loadout's init section)."
        )?;
        return writeln!(
            out,
            "An unregistered companion is never run, so it declares nothing - register one with `ctxloom companion add`."
        );
    }
    writeln!(out, "{}", report.instructions)?;
    for declaration in &report.declarations {
        write!(
            out,
            "\n### {}\n\n{}\n",
            declaration.source, declaration.content
        )?;
    }
    Ok(())
}

/// `container build`: each line the runtime said as it comes, then what was
/// built, or that it was already there.
pub(crate) fn build_event(event: &v1::ImageBuildEvent, out: &mut dyn Write) -> io::Result<()> {
    match &event.event {
        Some(v1::image_build_event::Event::OutputLine(line)) => writeln!(out, "{line}"),
        Some(v1::image_build_event::Event::Built(built)) => {
            if built.outcome == v1::image_built::Outcome::AlreadyPresent as i32 {
                writeln!(
                    out,
                    "{} is already present under {}; nothing built.",
                    built.image, built.runtime
                )
            } else {
                writeln!(out, "Built {} under {}.", built.image, built.runtime)
            }
        }
        None => Ok(()),
    }
}

/// `container prune`: each image, as the daemon says what became of it.
pub(crate) fn prune_event(event: &v1::ImagePruneEvent, out: &mut dyn Write) -> io::Result<()> {
    match &event.event {
        Some(v1::image_prune_event::Event::Removed(removed)) if removed.applied => {
            writeln!(out, "Removed {}", removed.image)
        }
        Some(v1::image_prune_event::Event::Removed(removed)) => {
            writeln!(out, "Would remove {}", removed.image)
        }
        Some(v1::image_prune_event::Event::Kept(kept)) => {
            writeln!(out, "Could not remove {}", kept.image)
        }
        None => Ok(()),
    }
}

/// What closes a prune: nothing to remove, or that a plan removed nothing.
pub(crate) fn prune_end(seen: &Prune, apply: bool, out: &mut dyn Write) -> io::Result<()> {
    if seen.removed + seen.kept == 0 {
        return writeln!(out, "No superseded agent images.");
    }
    if !apply {
        writeln!(
            out,
            "Nothing was removed; run again with --yes to remove them."
        )?;
    }
    Ok(())
}

/// `container scaffold`: where it wrote and what to do next.
pub(crate) fn scaffold(
    report: &v1::ScaffoldDevcontainerResponse,
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(out, "Devcontainer: {}", report.dir)?;
    writeln!(
        out,
        "Edit its Dockerfile (the engine's agent stage layers on top), then run `ctxloom container build`."
    )
}
