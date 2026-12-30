//! The reading of a start for the new core: the role is admitted as every start admits it (the library, the settings, the trust), and what
//! came of it is handed to the start-maker as plain data. The commands, skills and hooks stand whole, each with its content id; an entry of
//! a server is read for its name and its content id alone, so that no secret of one reaches an event.

use std::sync::Arc;

use daemon_app::ports::{Admitted, Config, Whole};
use loadout::{Item, Kind, State};
use session::domain::StartWanted;
use session_app::{Admission, Making, Refused};
use sha2::{Digest as _, Sha256};
use words_v2::domain::{Piece, Place, Server, Waits};
use worker_ports::Refusal;

/// [inferred] The times a start is given; the settings hold no name for them yet.
const START_WITHIN: u32 = 120;
const SETTLE_WITHIN: u32 = 60;

/// How much a start may hold whole, together: guidance, commands, skills (all their files), hooks and denied tools. [inferred] 48 MiB: what
/// crosses to the runner may be 64 MiB, and the rest of the start, and the messages that are owed, need the room.
pub const START_LIMIT: usize = 48 * 1024 * 1024;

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

/// What the role gave of one kind, whole: the name, the content id and exactly the content that the id was made of (a skill with its
/// files). The runner turns them into what the program is given, and reads no library for them.
fn pieces(whole: &[Whole], kind: Kind) -> Vec<Piece> {
    whole
        .iter()
        .filter(|w| w.kind == kind)
        .map(crate::start_pieces::piece_of)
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
        // What is wrong in a file keeps its fields, as the person is told them (`role-invalid`, `config-invalid`): the unit separator
        // splits them, and the record separator the names that it may be.
        Refusal::RoleInvalid {
            role,
            file,
            key,
            allowed,
            problem,
        } => fields(
            "role-invalid",
            &[&role, &file, &key, &problem, &allowed.join(RS)],
        ),
        Refusal::ConfigInvalid {
            file,
            key,
            allowed,
            problem,
        } => fields(
            "config-invalid",
            &[&file, &key, &problem, &allowed.join(RS)],
        ),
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

/// The unit and the record separator of a refusal that carries fields.
const US: &str = "\u{1f}";
const RS: &str = "\u{1e}";

/// A refusal with fields: its code, then each field after the unit separator.
fn fields(code: &str, fields: &[&str]) -> String {
    std::iter::once(code)
        .chain(fields.iter().copied())
        .collect::<Vec<_>>()
        .join(US)
}

/// A start that cannot cross whole is refused, naming what is large: a text over the limit of a text (a skill's files count with the
/// whole only), and the whole over the limit of a start, named by the item that is the largest.
fn within_limits(admission: &Admission) -> Result<(), Refused> {
    let size = |piece: &Piece| {
        piece.text.len() + piece.files.iter().map(|f| f.content.len()).sum::<usize>()
    };
    let kinds = [
        ("guidance", &admission.guidance),
        ("command", &admission.commands),
        ("skill", &admission.skills),
        ("hook", &admission.hooks),
        ("denied tool", &admission.denied),
    ];
    let mut whole = 0;
    let mut largest: Option<(String, usize)> = None;
    for (kind, pieces) in kinds {
        for piece in pieces {
            if piece.text.len() > runner_wire::limits::TEXT_LIMIT {
                return Err(Refused::Other {
                    detail: fields(
                        "start-too-large",
                        &[
                            &format!("the {kind} {}", piece.name),
                            &piece.text.len().to_string(),
                            &runner_wire::limits::TEXT_LIMIT.to_string(),
                        ],
                    ),
                });
            }
            whole += size(piece);
            if largest.as_ref().is_none_or(|(_, most)| size(piece) > *most) {
                largest = Some((format!("the {kind} {}", piece.name), size(piece)));
            }
        }
    }
    match largest {
        Some((name, _)) if whole > START_LIMIT => Err(Refused::Other {
            detail: fields(
                "start-too-large",
                &[
                    &format!("the start, whose largest is {name}"),
                    &whole.to_string(),
                    &START_LIMIT.to_string(),
                ],
            ),
        }),
        _ => Ok(()),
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
            files: vec![],
        }]
    };
    // As every start says it: a role whose permission prompts are off runs so on the host only because the setting allows it.
    let mut notes = admitted.notes.clone();
    if admitted.prompts_off {
        notes.push(format!(
            "the role {} has its permission prompts off, and the setting allows that on the host",
            admitted.role.name
        ));
    }
    let admission = Admission {
        program: admitted.role.program.clone(),
        model: admitted.role.model.clone(),
        effort: admitted.role.effort.clone(),
        permissions: admitted.role.settings.clone().unwrap_or_default(),
        guidance,
        commands: pieces(&admitted.whole, Kind::Command),
        skills: pieces(&admitted.whole, Kind::Skill),
        hooks: pieces(&admitted.whole, Kind::Hook),
        // The tools that the profiles deny, whole: a name each, with the id of the name. A guard that is lost silently is the worst case.
        denied: admitted
            .denied
            .iter()
            .map(|tool| Piece {
                name: tool.clone(),
                id: id_of(tool),
                text: tool.clone(),
                files: vec![],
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
        missing: notes,
        trusted: admitted.trusted,
    };
    within_limits(&admission)?;
    Ok(admission)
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
