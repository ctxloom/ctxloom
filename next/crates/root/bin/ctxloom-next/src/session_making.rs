//! The reading of a start for the new core: the role is admitted as every start admits it (the library, the settings, the trust), and what
//! came of it is handed to the start-maker as plain data. The commands, skills and hooks stand whole, each with its content id; an entry of
//! a server is read for its name and its content id alone, so that no secret of one reaches an event.

use std::sync::Arc;

use loadout::{Item, Kind, State};
use session::domain::StartWanted;
use session_app::{Admission, Making, Refused};
use sha2::{Digest as _, Sha256};
use words_v2::domain::{Piece, Place, Server, Urgency, Waits};
use worker_ports::outside::{Admitted, Config, Whole};
use worker_ports::Refusal;

/// [inferred] The times a start is given; the settings hold no name for them yet.
const START_WITHIN: u32 = 120;
const SETTLE_WITHIN: u32 = 60;
/// How long the start of a program at a person's terminal may take before the program has started: none. A login or a dialog takes as
/// long as it takes; no alarm is set for such a start, and its way out is the lock and the runner's connection.
const AT_A_TERMINAL_START_WITHIN: u32 = 0;

/// How much a start may hold whole, together: guidance, commands, skills (all their files), hooks and denied tools. [inferred] 48 MiB: what
/// crosses to the runner may be 64 MiB, and the rest of the start, and the messages that are owed, need the room.
pub const START_LIMIT: usize = 48 * 1024 * 1024;

/// Where the agent of a role that runs in a container is put: the image of its program, and the kind of login it is given.
pub trait Placing: Send + Sync {
    /// The place of a start of `program` in a container, or what is missing for it, said as the person is told it.
    fn container(&self, program: &str) -> Result<Place, String>;
}

pub struct ConfigMaking {
    config: Arc<dyn Config>,
    /// Where a role in a container is put. None: containers are not available, and such a role is refused.
    placing: Option<Arc<dyn Placing>>,
    /// Where the companions are asked from. None: a making that asks none (a test's, and the reading of a role alone).
    asking: Option<crate::asked::Where>,
    /// The clock that the pause between two reads of a library is slept on. None: the system's own.
    clock: Option<Arc<dyn worker_ports::Clock>>,
}

/// A library that cannot be read is read again, a second apart, up to four times in all: a file that is being written is whole a moment
/// later. Then the role counts as refused.
const LIBRARY_READS: u32 = 4;
const LIBRARY_PAUSE: std::time::Duration = std::time::Duration::from_secs(1);

impl ConfigMaking {
    pub fn new(config: Arc<dyn Config>) -> ConfigMaking {
        ConfigMaking {
            config,
            placing: None,
            asking: None,
            clock: None,
        }
    }

    /// This, pausing between two reads of a library on `clock`.
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn worker_ports::Clock>) -> ConfigMaking {
        self.clock = Some(clock);
        self
    }

    /// One pause between two reads of the library. The caller is a thread of its own that may block (the start-maker's reading).
    fn pause(&self) {
        let Some(clock) = &self.clock else {
            std::thread::sleep(LIBRARY_PAUSE);
            return;
        };
        let now = clock.now();
        let until = now.checked_add(LIBRARY_PAUSE).unwrap_or(now);
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => handle.block_on(clock.sleep_until(until)),
            Err(_) => futures::executor::block_on(clock.sleep_until(until)),
        }
    }

    /// This, putting the agents of roles that run in a container where `placing` says.
    #[must_use]
    pub fn placing(mut self, placing: Arc<dyn Placing>) -> ConfigMaking {
        self.placing = Some(placing);
        self
    }

    /// This, asking the registered companions at each start, as every start of a run did.
    #[must_use]
    pub(crate) fn asking(mut self, at: crate::asked::Where) -> ConfigMaking {
        self.asking = Some(at);
        self
    }
}

pub(crate) fn id_of(text: &str) -> String {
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
        // The role that is not there is named in the refusal, as a start that is refused later (a resume) tells it.
        Refusal::NoSuchRole { role, roles } => {
            return Refused::Role {
                detail: fields("no-such-role", &[&role]),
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
            "prompts-off: the role {role} has its permission prompts off, and the setting that allows that on the host is off{US}{role}"
        ),
        Refusal::NoContainer { role } => {
            format!("no-container: the role {role} says container, which is not built{US}{role}")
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

/// The ways of delivery that the adapter of `program` lists where its agent runs: the terminal's for a person's own worker, the pipe's
/// for a child. Every program takes a wake.
fn ways_of(program: &str, at_a_terminal: bool) -> Vec<Urgency> {
    let adapter = crate::programs::named(program).unwrap_or_else(crate::programs::chosen);
    let ways = if at_a_terminal {
        worker_runner::ways_of(adapter.wake().deliveries())
    } else {
        worker_runner::ways_of(adapter.child_deliveries())
    };
    ways.iter()
        .map(|way| match way {
            worker_rules::Way::Wake => Urgency::Wake,
            worker_rules::Way::Steer => Urgency::Steer,
            worker_rules::Way::Urgent => Urgency::Urgent,
            worker_rules::Way::Interrupt => Urgency::Interrupt,
        })
        .collect()
}

fn admission(
    admitted: Admitted,
    config: &dyn Config,
    at_a_terminal: bool,
) -> Result<Admission, Refused> {
    let times = config.times().map_err(refused)?;
    let seconds = |d: std::time::Duration| u32::try_from(d.as_secs()).unwrap_or(u32::MAX);
    // One piece for each block, so that a run can say which block changed: its name, the content id of the block as the agent reads it,
    // and the block whole.
    let guidance: Vec<Piece> = admitted
        .blocks
        .iter()
        .map(|block| Piece {
            name: block.name.clone(),
            id: id_of(&block.block),
            text: block.block.clone(),
            files: vec![],
        })
        .collect();
    // As every start says it: a role whose permission prompts are off runs so on the host only because the setting allows it.
    let mut notes = admitted.notes.clone();
    if admitted.prompts_off && admitted.role.place == worker_ports::Place::Host {
        notes.push(format!(
            "the role {} has its permission prompts off, and the setting allows that on the host",
            admitted.role.name
        ));
    }
    let admission = Admission {
        library_home: admitted.library_home.clone(),
        leave_out: Vec::new(),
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
            start: if at_a_terminal {
                AT_A_TERMINAL_START_WITHIN
            } else {
                START_WITHIN
            },
            stop: seconds(times.stop_wait),
            settle: SETTLE_WITHIN,
            first_retry: seconds(times.first_wait),
            longest_retry: seconds(times.longest_wait),
            give_up_after: seconds(times.give_up_after),
            ask: seconds(times.ask_wait),
        },
        ways: ways_of(&admitted.role.program, at_a_terminal),
        program_titles: false,
        model_for_titles: !config.title_model().is_empty(),
        missing: notes,
        trusted: admitted.trusted,
    };
    within_limits(&admission)?;
    Ok(admission)
}

impl ConfigMaking {
    /// The role as every start admits it, the program's prompts judged from the settings it will run with.
    pub(crate) fn judged(&self, wanted: &StartWanted) -> Result<Admitted, Refused> {
        let folder = std::path::PathBuf::from(&wanted.opening.project);
        let mut reads = 1;
        let mut admitted = loop {
            match self
                .config
                .admit_degraded(&wanted.opening.role, &folder, wanted.may_miss)
            {
                // The library itself could not be read (what is wrong inside a role names another key).
                Err(Refusal::RoleInvalid { ref key, .. })
                    if key == "agents" && reads < LIBRARY_READS =>
                {
                    reads += 1;
                    self.pause();
                }
                other => break other.map_err(refused)?,
            }
        };
        // The prompts are judged from the settings the program will run with, as every start judges them.
        admitted.prompts_off = self.config.prompts_off(admitted.role.settings.as_deref());
        Ok(admitted)
    }

    /// Where the role's agent runs: the host, or the image of its program and the kind of login. What is missing for a container is a
    /// refusal that says it, and nothing is made for it.
    fn placed(
        &self,
        role: &worker_ports::Role,
        kind: words_v2::domain::Kind,
    ) -> Result<Place, Refused> {
        if role.place != worker_ports::Place::Container {
            return Ok(Place::default());
        }
        // Only a one-off request is started in a container so far: a person's own worker and a child come after it, and are refused here,
        // before any worker is opened, and not by the runner's body when the start has been made.
        let Some(placing) = self
            .placing
            .as_ref()
            .filter(|_| kind == words_v2::domain::Kind::OneOff)
        else {
            return Err(refused(Refusal::NoContainer {
                role: role.name.clone(),
            }));
        };
        placing
            .container(crate::programs::chosen().name())
            .map_err(|lack| Refused::Other {
                detail: fields("container-not-ready", &[&lack]),
            })
    }

    /// What the registered companions bring joins what the role gives: their fragments among its guidance, their commands, skills,
    /// servers and hooks among its own, whole and each with its content id, and what could not be had said among the notes. A start that
    /// cannot go on for them (a guard that cannot be known) is refused as a lost guard is.
    fn with_companions(
        &self,
        admitted: &mut Admitted,
        wanted: &StartWanted,
    ) -> Result<Vec<String>, Refused> {
        let Some(at) = &self.asking else {
            return Ok(Vec::new());
        };
        let wants = crate::asked::Wants {
            role: &wanted.opening.role,
            folder: &wanted.opening.project,
            trusted: admitted.trusted,
            library_home: &admitted.library_home,
        };
        let gathered = crate::asked::gather(at, &wants).map_err(|why| {
            refused(Refusal::RoleInvalid {
                role: wanted.opening.role.clone(),
                file: admitted.library_home.clone(),
                key: format!("agents.{}.hooks", wanted.opening.role),
                allowed: Vec::new(),
                problem: why,
            })
        })?;
        let leave_out = gathered.held.leave_out.clone();
        if let Some(given) = gathered.given {
            admitted.guidance = given.guidance;
            admitted.fragments = given.fragments;
            admitted.blocks = given.blocks;
            admitted.items = given.items;
            admitted.whole = given.whole;
            admitted.denied = given.denied;
        }
        admitted.notes.extend(gathered.notes);
        Ok(leave_out)
    }
}

impl Making for ConfigMaking {
    fn admit(&self, wanted: &StartWanted) -> Result<Admission, Refused> {
        let mut admitted = self.judged(wanted)?;
        let leave_out = self.with_companions(&mut admitted, wanted)?;
        let place = self.placed(&admitted.role, wanted.opening.kind)?;
        let mut made = admission(
            admitted,
            self.config.as_ref(),
            wanted.opening.kind == words_v2::domain::Kind::Own,
        )?;
        made.leave_out = leave_out;
        made.place = place;
        Ok(made)
    }

    fn judge(&self, wanted: &StartWanted) -> Result<Admission, Refused> {
        let admitted = self.judged(wanted)?;
        let place = self.placed(&admitted.role, wanted.opening.kind)?;
        let mut made = admission(
            admitted,
            self.config.as_ref(),
            wanted.opening.kind == words_v2::domain::Kind::Own,
        )?;
        made.place = place;
        Ok(made)
    }
}

#[cfg(test)]
#[path = "session_making.test.rs"]
mod tests;
