//! Where a launched child's outputs go: beside its owner's, under the same
//! outputs root, as the owner's recorded location says, for a child in its
//! owner's project; in its target project's own config's root for a child
//! launched into another.

/// What an owner's record says of where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerPlace {
    /// The owner's outputs folder.
    pub output_dir: String,
    /// The project it belongs to, by id: two paths to one project are one
    /// project.
    pub project_id: String,
}

/// A harp that cannot name a folder under the outputs root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HarpNotASegment {
    pub harp: String,
}

/// Where a launch's outputs folder comes from.
#[derive(Debug, PartialEq)]
pub enum Source {
    /// Beside the owner's: a child in its owner's project. An error where
    /// the harp is no single path segment, `None` where the owner records no
    /// folder to sit beside.
    Owner(Result<Option<String>, HarpNotASegment>),
    /// The target project's own config: a child launched into another
    /// project runs under that project's rules and configuration, its outputs
    /// folder included (R-xproj-config). The read belongs to the child's own
    /// runner (S14); the daemon makes it until that exists.
    TargetConfig,
}

/// Whether `harp` is one ordinary path segment: what a folder under the
/// outputs root may be named.
pub fn harp_segment(harp: &str) -> Result<(), HarpNotASegment> {
    let one_segment =
        !harp.is_empty() && harp != "." && harp != ".." && !harp.contains(['/', '\\', '\0']);
    one_segment.then_some(()).ok_or_else(|| HarpNotASegment {
        harp: harp.to_string(),
    })
}

/// The outputs folder of the child `harp` of an owner whose own folder is
/// `owner_output_dir`: its sibling. The harp is the client's choice, so it must
/// be one ordinary segment: `..`, `.`, a separator or nothing is refused.
pub fn beside(owner_output_dir: &str, harp: &str) -> Result<Option<String>, HarpNotASegment> {
    harp_segment(harp)?;
    let trimmed = owner_output_dir.trim_end_matches('/');
    let parent = std::path::Path::new(trimmed).parent();
    Ok(parent
        .filter(|parent| !trimmed.is_empty() && !parent.as_os_str().is_empty())
        .map(|parent| {
            format!(
                "{}/{harp}",
                parent.display().to_string().trim_end_matches('/')
            )
        }))
}

/// The source of the outputs folder of the child `harp` of the project
/// `child_project`, of an owner at `owner`; an owner not recorded is read as
/// another project's.
pub fn source(owner: Option<&OwnerPlace>, child_project: &str, harp: &str) -> Source {
    match owner {
        Some(owner) if owner.project_id == child_project => {
            Source::Owner(beside(&owner.output_dir, harp))
        }
        _ => Source::TargetConfig,
    }
}

#[cfg(test)]
#[path = "outputs.test.rs"]
mod tests;
