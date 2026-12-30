//! What each agent program says of the image it runs in: the instructions that lay it on a base, and the command that tries its
//! version. The program's adapter is the one place that knows a program, and that is here: nothing else of the containers names one.
//!
//! The instructions are today's own (`container-application`), which pin each program by the checksum of the file that is fetched; the
//! base is the Debian image that they pin by its digest. `[inferred]` OpenCode has no adapter of its own in this program yet, so its
//! part is only this: its name, its layer and its version.

use container_app::ImageProgram;

/// The name that a role gives OpenCode.
const OPENCODE: &str = "opencode";

/// The instructions of the image that ctxloom brings: the base that every program is laid on when the project has no dev container.
pub fn own_base() -> &'static str {
    container_application::BASE
}

/// Every program that an image can be built for, in the order that they are said.
pub fn image_programs() -> Vec<ImageProgram> {
    vec![
        ImageProgram {
            name: engine_claude::NAME.to_owned(),
            layer: container_application::CLAUDE_CODE_LAYER.to_owned(),
            version_command: vec!["claude".to_owned(), "--version".to_owned()],
        },
        ImageProgram {
            name: OPENCODE.to_owned(),
            layer: container_application::OPENCODE_LAYER.to_owned(),
            version_command: vec![OPENCODE.to_owned(), "--version".to_owned()],
        },
    ]
}

#[cfg(test)]
#[path = "image.test.rs"]
mod tests;
