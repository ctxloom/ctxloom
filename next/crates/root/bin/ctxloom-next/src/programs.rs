//! The one place that names an agent program's adapter. The composition root chooses by the program's name (the word a role's `engine`
//! carries: [`named`]); the runner and the rest of this program know the port (`engine_ports::AgentProgram`) and the types of the ports it
//! hands out, never an adapter's crate. The default program, the names that messages and the command line know, and the subcommands of
//! `hook` are made from the lists here. `next-gates` holds that: no code of the crates outside the driven adapters and this file names a
//! program.
//!
//! No setting chooses a program: [`chosen`] is the first of the list, the only one that an adapter here can run.

use container_app::ImageProgram;
use engine_ports::{AgentProgram, Lent, ProgramImage};
use worker_ports::{MessageId, WorkerName};

/// The adapters this program has.
static PROGRAMS: [&dyn AgentProgram; 1] = [&engine_claude::ClaudeCode];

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

/// OpenCode, a program of today's ctxloom that this one has no adapter to run: its name as a role names it, the credential types that it
/// declares as today's ctxloom has them, and the layer of the image it is installed by. `[inferred]` The layer is the file of the shared
/// crate `engine-opencode` that today's ctxloom builds its image from, read by its path: that crate cannot be a dependency here, because
/// its tree holds angzarr, which `next/old-crates.allow` does not let in.
mod opencode {
    use engine_ports::ProgramImage;

    pub const NAME: &str = "opencode";

    pub const CREDENTIAL_TYPES: [&str; 3] = ["provider-keys", "login", "none"];

    pub const CONTAINERFILE: &str = include_str!(
        "../../../../../../crates/adapters/driven/engine-opencode/assets/opencode.Containerfile"
    );

    pub fn image() -> ProgramImage {
        ProgramImage {
            name: NAME.to_owned(),
            layer: CONTAINERFILE.to_owned(),
            version_command: vec![NAME.to_owned(), "--version".to_owned()],
        }
    }

    /// The files of its own settings at the root of a project, which an agent in a container may not change. It does not start in a
    /// read-only `.opencode` that holds no `.gitignore`.
    pub fn protected_files() -> Vec<engine_ports::ProtectedFile> {
        let file = |name| engine_ports::ProtectedFile {
            name,
            directory: false,
            needs_ignore_file: false,
        };
        vec![
            file("opencode.json"),
            file("opencode.jsonc"),
            file("tui.json"),
            file("tui.jsonc"),
            engine_ports::ProtectedFile {
                name: ".opencode",
                directory: true,
                needs_ignore_file: true,
            },
        ]
    }
}

/// The programs of today's ctxloom that this one has no adapter to run, with the credential types each declares: known to the reader of
/// the file so that a role that names one is refused by name, and no role that names one is ever given anything.
pub fn other_programs() -> Vec<(&'static str, [&'static str; 3])> {
    vec![(opencode::NAME, opencode::CREDENTIAL_TYPES)]
}

/// The files of the assistants' own settings at the root of a project, of every program there is (the ones that cannot be run here
/// too: an agent of another program must not change them either), which an agent in a container may not change.
pub fn protected_files() -> Vec<engine_ports::ProtectedFile> {
    PROGRAMS
        .iter()
        .flat_map(|p| p.protected_files())
        .chain(opencode::protected_files())
        .collect()
}

/// What each program that an image can be built for says of it, in the order that they are said.
pub fn images() -> Vec<ProgramImage> {
    PROGRAMS
        .iter()
        .map(|p| p.image())
        .chain([opencode::image()])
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

/// The stand-in agent of a test home poses as the chosen program, which tells a program that waits out its limit by a variable of its
/// own: the test says which kind of program it is posing as.
#[cfg(feature = "test-support")]
pub fn tell_stand_in(env: &mut std::collections::BTreeMap<String, String>, worker: &WorkerName) {
    if let Some(home) = env.get(worker_test_support::TEST_HOME_VARIABLE) {
        let waits = worker_test_support::stand_in_waits_out_limit(
            std::path::Path::new(home),
            worker.as_str(),
        );
        env.insert(
            engine_claude::RETRY_WATCHDOG.to_owned(),
            if waits { "1" } else { "0" }.to_owned(),
        );
    }
}

/// What this program lends the adapters, which see ports alone.
pub fn lent() -> Lent {
    Lent {
        program_id: |worker, message| {
            worker_runner::program_id(&WorkerName::from(worker), &MessageId::from(message))
        },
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
