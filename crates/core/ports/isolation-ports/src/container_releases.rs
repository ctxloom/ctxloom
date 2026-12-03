//! The container leg of what a sweep lets go of for a lost run.

/// What removing a run's containers came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ContainerReleased {
    /// The run left no container (or nothing was asked to look).
    #[default]
    Nothing,
    /// Every container the run left is removed.
    Removed,
    /// A container is left, and why.
    Left(String),
}

/// Removes the containers a run left under this ctxloom home. Only a
/// container ctxloom itself created, found by its labels, is ever removed:
/// never a volume, an image, or anything of the user's.
pub trait ContainerReleases: Send + Sync {
    /// Remove the containers labelled with `run`, idempotently.
    fn release(&self, run: &str) -> ContainerReleased;
}
