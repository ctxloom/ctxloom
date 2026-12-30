//! The reading of a start for the new core: the role is admitted as every start admits it (the library, the settings, the trust), and what
//! came of it is handed to the start-maker as plain data. An entry of a server is read for its name and its content id: the library's own
//! judgement has no text of an entry to give, so none can reach an event.

use std::sync::Arc;

use daemon_app::ports::{Admitted, Config};
use loadout::{Item, Kind, State};
use session::domain::StartWanted;
use session_app::{Admission, Making, Refused};
use sha2::{Digest as _, Sha256};
use words_v2::domain::{Piece, Place, Server, Waits};
use worker_ports::Refusal;

/// [inferred] The times a start is given; the settings hold no name for them yet.
const START_WITHIN: u32 = 120;
const SETTLE_WITHIN: u32 = 60;

pub struct ConfigMaking {
    config: Arc<dyn Config>,
}

impl ConfigMaking {
    pub fn new(config: Arc<dyn Config>) -> ConfigMaking {
        ConfigMaking { config }
    }
}

fn id_of(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What the role gave of one kind, as pieces: the name and the content id, and no text (the runner reads the library for it).
fn pieces(items: &[Item], kind: Kind) -> Vec<Piece> {
    items
        .iter()
        .filter(|i| i.kind == kind && i.state == State::Given)
        .map(|i| Piece {
            name: i.name.clone(),
            id: i.id.clone(),
            text: String::new(),
        })
        .collect()
}

/// The servers that are given, each a name and a content id and nothing of its entry.
fn servers_of(items: &[Item]) -> Vec<Server> {
    items
        .iter()
        .filter(|i| i.kind == Kind::Server && i.state == State::Given)
        .map(|i| Server {
            name: i.name.clone(),
            id: i.id.clone(),
        })
        .collect()
}

fn refused(refusal: Refusal) -> Refused {
    let detail = match refusal {
        Refusal::NoSuchRole { roles, .. } => {
            return Refused::Role {
                detail: "no-such-role".to_owned(),
                roles,
            }
        }
        // What is wrong in a file keeps the file, the key, what it may be and the code of the problem: the person is told them as they were.
        Refusal::RoleInvalid {
            role,
            file,
            key,
            allowed,
            problem,
        } => format!(
            "{problem}: the role {role}, {file}, {key}{}",
            allowed_words(&allowed)
        ),
        Refusal::ConfigInvalid {
            file,
            key,
            allowed,
            problem,
        } => format!("{problem}: {file}, {key}{}", allowed_words(&allowed)),
        Refusal::PromptsOff { role } => format!(
            "prompts-off: the role {role} has its permission prompts off, and the setting that allows that on the host is off"
        ),
        Refusal::NoContainer { role } => {
            format!("no-container: the role {role} says container, which is not built")
        }
        other => {
            let said = format!("{other:?}");
            said.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap_or("refused")
                .to_owned()
        }
    };
    Refused::Role {
        detail,
        roles: Vec::new(),
    }
}

fn allowed_words(allowed: &[String]) -> String {
    if allowed.is_empty() {
        String::new()
    } else {
        format!(" (it may be {})", allowed.join(", "))
    }
}

fn admission(admitted: Admitted, config: &dyn Config) -> Result<Admission, Refused> {
    let times = config.times().map_err(refused)?;
    let seconds = |d: std::time::Duration| u32::try_from(d.as_secs()).unwrap_or(u32::MAX);
    let guidance = if admitted.guidance.is_empty() {
        vec![]
    } else {
        vec![Piece {
            name: admitted.role.name.clone(),
            id: id_of(&admitted.guidance),
            text: admitted.guidance.clone(),
        }]
    };
    Ok(Admission {
        program: admitted.role.program.clone(),
        model: admitted.role.model.clone(),
        effort: admitted.role.effort.clone(),
        permissions: admitted.role.settings.clone().unwrap_or_default(),
        guidance,
        commands: pieces(&admitted.items, Kind::Command),
        skills: pieces(&admitted.items, Kind::Skill),
        hooks: pieces(&admitted.items, Kind::Hook),
        // The tools that the profiles deny, whole: a name each, with the id of the name. A guard that is lost silently is the worst case.
        denied: admitted
            .denied
            .iter()
            .map(|tool| Piece {
                name: tool.clone(),
                id: id_of(tool),
                text: tool.clone(),
            })
            .collect(),
        servers: servers_of(&admitted.items),
        place: Place::default(),
        waits: Waits {
            start: START_WITHIN,
            stop: seconds(times.stop_wait),
            settle: SETTLE_WITHIN,
            first_retry: seconds(times.first_wait),
            longest_retry: seconds(times.longest_wait),
            give_up_after: seconds(times.give_up_after),
            ask: seconds(times.ask_wait),
        },
        program_titles: false,
        model_for_titles: !config.title_model().is_empty(),
        missing: admitted.notes,
        trusted: admitted.trusted,
    })
}

impl Making for ConfigMaking {
    fn admit(&self, wanted: &StartWanted) -> Result<Admission, Refused> {
        let folder = std::path::PathBuf::from(&wanted.opening.directory);
        let admitted = self
            .config
            .admit_degraded(&wanted.opening.role, &folder, wanted.may_miss)
            .map_err(refused)?;
        // The prompts are judged from the settings the program will run with, as every start judges them.
        let mut admitted = admitted;
        admitted.prompts_off = self.config.prompts_off(admitted.role.settings.as_deref());
        admission(admitted, self.config.as_ref())
    }
}

#[cfg(test)]
#[path = "session_making.test.rs"]
mod tests;
