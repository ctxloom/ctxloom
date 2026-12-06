//! A companion's registration (OD-9, OD-10, owner 2026-11-13): a NAME, never a
//! path or a command, so it holds wherever the program is installed (a
//! container's paths are not the host's). The program a name stands for is
//! found where the agent runs, on that place's `PATH`, each time it is asked.

/// The companions ctxloom ships, each its own program (`ltk`, not
/// `ctxloom-companion-ltk`), in the order init offers them.
pub const SHIPPED: [&str; 3] = ["ltk", "taskloom", "reprise"];

/// The companion for developing a Rust project against local checkouts of
/// its git dependencies. Not shipped with ctxloom: its own tool, so its
/// program is `ctxloom-companion-local-pins`. Init knows of it only for a
/// Rust project.
pub const LOCAL_PINS: &str = "local-pins";

/// The file at a project's root that makes it a Rust project.
pub const RUST_MARKER: &str = "Cargo.toml";

/// A companion init knows of: its name and the command that installs its
/// program. What it does is said in the catalog, by name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Known {
    pub name: &'static str,
    pub install: &'static str,
}

const KNOWN_SHIPPED: [Known; 3] = [
    Known {
        name: "ltk",
        install: "cargo install --git https://github.com/ctxloom/llm-tool-killer --locked ltk",
    },
    Known {
        name: "taskloom",
        install: "cargo install --git https://github.com/ctxloom/taskloom --locked taskloom",
    },
    Known {
        name: "reprise",
        install: "brew install ctxloom/tap/reprise",
    },
];

const KNOWN_LOCAL_PINS: Known = Known {
    name: LOCAL_PINS,
    install: "cargo install --git https://github.com/benjaminabbitt/cargo-local-pins --locked",
};

/// The companions init knows of, in the order it offers them: the shipped
/// ones always, local-pins when the project is a Rust project (`rust`).
pub fn known(rust: bool) -> Vec<&'static Known> {
    let mut known: Vec<&'static Known> = KNOWN_SHIPPED.iter().collect();
    if rust {
        known.push(&KNOWN_LOCAL_PINS);
    }
    known
}

/// The program a companion's name stands for: a shipped companion's own
/// name, any other name `<n>` the program `ctxloom-companion-<n>`.
pub fn program(name: &str) -> String {
    if SHIPPED.contains(&name) {
        name.to_string()
    } else {
        format!("ctxloom-companion-{name}")
    }
}

/// Whether a registered companion contributes (`companions.<n>.state`, a
/// word: rulings 59, 60).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    /// It is asked for its loadout, and what it gives is used: the default.
    #[default]
    Enabled,
    /// It stays registered and is listed, and contributes nothing.
    Disabled,
}

impl State {
    /// The word the config holds.
    pub fn word(self) -> &'static str {
        match self {
            State::Enabled => "enabled",
            State::Disabled => "disabled",
        }
    }

    /// The state a config's word says: `disabled`, else enabled (the
    /// default; the schema refuses any other word).
    pub fn of(word: &str) -> State {
        if word == "disabled" {
            State::Disabled
        } else {
            State::Enabled
        }
    }
}

/// The words `companions.<n>.state` takes.
pub const STATE_WORDS: [&str; 2] = ["enabled", "disabled"];

#[cfg(test)]
#[path = "companion.test.rs"]
mod tests;
