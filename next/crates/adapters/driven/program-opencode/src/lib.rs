//! OpenCode as an agent program, as far as ctxloom-next knows it. `[inferred]` It has no adapter of its own in this program yet, so its
//! part is only this: its name, its layer of the image, its version command and the credential types that it declares. It is not an
//! [`program_ports::AgentProgram`]: nothing runs it.
//!
//! The layer is the file of the shared crate `engine-opencode` that today's ctxloom builds its image from, read by its path: that crate
//! cannot be a dependency here, because its tree holds angzarr, which `next/old-crates.allow` does not let in.

use program_ports::ProgramImage;

/// The name that a role gives OpenCode.
pub const NAME: &str = "opencode";

/// The credential types that OpenCode declares, as today's ctxloom has them: a role that names it is refused by name, and none is given
/// anything.
pub const CREDENTIAL_TYPES: [&str; 3] = ["provider-keys", "login", "none"];

/// The instructions of the layer that installs OpenCode on a base, pinned by the checksum of the file that is fetched.
pub const CONTAINERFILE: &str = include_str!(
    "../../../../../../crates/adapters/driven/engine-opencode/assets/opencode.Containerfile"
);

/// What the program says of the image it runs in.
pub fn image() -> ProgramImage {
    ProgramImage {
        name: NAME.to_owned(),
        layer: CONTAINERFILE.to_owned(),
        version_command: vec![NAME.to_owned(), "--version".to_owned()],
    }
}

/// The files of its own settings at the root of a project, which an agent in a container may not change. It does not start in a
/// read-only `.opencode` that holds no `.gitignore`.
pub fn protected_files() -> Vec<program_ports::ProtectedFile> {
    let file = |name| program_ports::ProtectedFile {
        name,
        directory: false,
        needs_ignore_file: false,
    };
    vec![
        file("opencode.json"),
        file("opencode.jsonc"),
        file("tui.json"),
        file("tui.jsonc"),
        program_ports::ProtectedFile {
            name: ".opencode",
            directory: true,
            needs_ignore_file: true,
        },
    ]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
