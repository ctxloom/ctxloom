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

#[cfg(test)]
#[path = "owner_outputs.test.rs"]
mod tests;
