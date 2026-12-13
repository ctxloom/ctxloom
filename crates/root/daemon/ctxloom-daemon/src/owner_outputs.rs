//! Where a child's outputs go: beside its owner's, under the same outputs
//! root, as the owner's recorded location says.

/// The outputs folder of the child `harp` of an owner whose own outputs
/// folder is `owner_output_dir`: its sibling. None when the owner records no
/// folder, or one with no parent to put a sibling in.
pub(crate) fn beside(owner_output_dir: &str, harp: &str) -> Option<String> {
    let parent = std::path::Path::new(owner_output_dir.trim_end_matches('/')).parent()?;
    (!owner_output_dir.is_empty() && !harp.is_empty() && !parent.as_os_str().is_empty()).then(
        || {
            format!(
                "{}/{harp}",
                parent.display().to_string().trim_end_matches('/')
            )
        },
    )
}

/// Where a launch's outputs folder comes from.
#[derive(Debug, PartialEq)]
pub(crate) enum Source {
    /// Beside the owner's: a child in its owner's project (none when the
    /// owner records no folder to sit beside).
    Owner(Option<String>),
    /// The target project's own config: a child launched into another
    /// project runs under that project's rules and configuration, its outputs
    /// folder included. The read belongs to the child's own runner (S14); the
    /// daemon makes it until that exists.
    TargetConfig,
}

/// The source of the outputs folder of the child `harp` rooted at
/// `child_root`, of an owner recorded at `(output_dir, project_dir)`; an owner
/// not recorded is read as another project's.
pub(crate) fn source(owner: Option<(&str, &str)>, child_root: &str, harp: &str) -> Source {
    match owner {
        Some((output_dir, project_dir)) if project_dir == child_root => {
            Source::Owner(beside(output_dir, harp))
        }
        _ => Source::TargetConfig,
    }
}

#[cfg(test)]
#[path = "owner_outputs.test.rs"]
mod tests;
