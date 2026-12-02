//! What the `container` commands ask of the application, and the answers they
//! render. The frontend owns this shape; the use cases behind it live in the
//! composition (`ctxloom-compose`'s `container_admin`), which the wiring
//! adapts to [`ContainerUse`], so no frontend crate sees an application crate.

use cli_support::Failure;
use serde::Serialize;

/// The container-capability report (`container check`).
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct CheckReport {
    /// The backend the report is about; `(unresolved)` when none could be
    /// resolved. Shown in the text report's heading, not in json.
    #[serde(skip)]
    pub backend: String,
    pub in_container: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<String>,
    /// The runtime's name, or `none`.
    pub runtime: String,
    pub reachable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    pub image_present: bool,
    /// `ok`, `mismatch: ...` or `unprobed: ...`.
    pub shared_fs: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guidance: Vec<String>,
}

/// What a scaffold wrote.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScaffoldReport {
    /// The `.devcontainer` directory.
    pub dir: String,
}

/// One companion's declaration.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Declaration {
    pub source: String,
    pub content: String,
}

/// The tooling the registered companions declare, with the instructions for
/// the LLM that folds it in.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ToolingReport {
    pub instructions: String,
    pub declarations: Vec<Declaration>,
}

/// What the `container` commands call. A refusal or failure comes back as the
/// [`Failure`] the command ends with.
pub trait ContainerUse {
    fn check(&self, backend: Option<&str>) -> Result<CheckReport, Failure>;
    fn build(&self, backend: Option<&str>, runtime: Option<&str>) -> Result<(), Failure>;
    fn prune(&self, runtime: Option<&str>, yes: bool) -> Failure;
    fn scaffold(&self) -> Result<ScaffoldReport, Failure>;
    fn tooling(&self) -> Result<ToolingReport, Failure>;
}
