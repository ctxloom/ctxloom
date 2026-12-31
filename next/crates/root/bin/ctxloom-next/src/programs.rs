//! The one place that names an agent program's adapter. The composition root chooses by the program's name (the word a role's `engine`
//! carries: [`named`]); the runner and the rest of this program know the port (`program_ports::AgentProgram`) and the types of the ports it
//! hands out, never an adapter's crate. The default program, the names that messages and the command line know, and the subcommands of
//! `hook` are made from the lists here. `next-gates` holds that: no code of the crates outside the driven adapters and this file names a
//! program.
//!
//! No setting chooses a program: [`chosen`] is the first of the list, the only one that an adapter here can run.

use container_app::ImageProgram;
use program_ports::{AgentProgram, Lent, ProgramImage};

/// The adapters this program has.
static PROGRAMS: [&dyn AgentProgram; 1] = [&program_claude::ClaudeCode];

/// The program that `name` names (the engine of a role), if this program has an adapter for it.
pub fn named(name: &str) -> Option<&'static dyn AgentProgram> {
    PROGRAMS.iter().copied().find(|p| p.name() == name)
}

/// The program that is run when no other is named: the only one there is.
pub fn chosen() -> &'static dyn AgentProgram {
    PROGRAMS[0]
}

/// The names of the programs that can be run, as a role names them: the engines of `hook <engine> execute`.
pub fn runnable_names() -> Vec<&'static str> {
    PROGRAMS.iter().map(|p| p.name()).collect()
}

/// The programs of today's ctxloom that this one has no adapter to run, with the credential types each declares: known to the reader of
/// the file so that a role that names one is refused by name, and no role that names one is ever given anything.
pub fn other_programs() -> Vec<(&'static str, [&'static str; 3])> {
    vec![(program_opencode::NAME, program_opencode::CREDENTIAL_TYPES)]
}

/// The files of the assistants' own settings at the root of a project, of every program there is (the ones that cannot be run here
/// too: an agent of another program must not change them either), which an agent in a container may not change.
pub fn protected_files() -> Vec<program_ports::ProtectedFile> {
    PROGRAMS
        .iter()
        .flat_map(|p| p.protected_files())
        .chain(program_opencode::protected_files())
        .collect()
}

/// What each program that an image can be built for says of it, in the order that they are said.
pub fn images() -> Vec<ProgramImage> {
    PROGRAMS
        .iter()
        .map(|p| p.image())
        .chain([program_opencode::image()])
        .collect()
}

/// Every program that an image can be built for, in the order that they are said.
pub fn image_programs() -> Vec<ImageProgram> {
    images()
        .into_iter()
        .map(|image| ImageProgram {
            name: image.name,
            layer: image.layer,
            version_command: image.version_command,
        })
        .collect()
}

/// What this program lends the adapters, which see ports alone.
pub fn lent() -> Lent {
    Lent {
        program_id: worker_runner::program_id,
        ids_in: worker_ports::ids_in,
        clear: crate::links::clear_or_say,
    }
}

#[cfg(test)]
#[path = "programs.test.rs"]
mod tests;

#[cfg(test)]
#[path = "programs_images.test.rs"]
mod images_tests;
