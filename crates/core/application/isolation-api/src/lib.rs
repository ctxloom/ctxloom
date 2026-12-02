//! The isolation axes as a frontend renders them. A frontend (a driving
//! adapter) may not depend on `isolation-axes`; the words it prints in help
//! text and accepts as values come through here, so the axes' vocabulary has
//! one home and one route to every frontend.

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

/// The words that name a runtime, host first.
pub fn runtime_words() -> &'static [&'static str] {
    &isolation_axes::Runtime::WORDS
}

/// The words that name a workspace.
pub fn workspace_words() -> &'static [&'static str] {
    &isolation_axes::Workspace::WORDS
}
