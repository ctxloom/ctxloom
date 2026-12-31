//! The one judgement of a start of a worker that was opened before: its first run, a resume, a clear, a restart after a crash, a wake by
//! a message. Every such start asks the runner's door (`Answerer::start`) or the person's (`Keeper::resume`), and both come here, so
//! that what one lets through the other does not refuse.

use std::time::Duration;

use worker_ports::Refusal;

use crate::core::Core;
use crate::facts::WorkerFacts;
use worker_ports::outside::Admitted;

/// How often a role is asked for when its library cannot be read, and how long the daemon waits between two tries (ctxloom's clock): a
/// file that is half written is whole a moment later, so a start is not refused for ever for it.
pub const TRIES: u32 = 4;
pub const PAUSE: Duration = Duration::from_secs(1);

/// The role as it was stored with the worker (its program, model, effort and settings are those of the opening).
fn stored_role(loadout: &words::domain::Loadout) -> worker_ports::Role {
    worker_ports::Role {
        name: loadout.role.clone(),
        program: loadout.program.clone(),
        model: loadout.model.clone(),
        effort: loadout.effort.clone(),
        settings: Some(loadout.settings.clone()).filter(|s| !s.is_empty()),
        same_folder: false,
        place: worker_ports::Place::Host,
    }
}

/// A refusal that the next try may not repeat: the library or a file could not be read, which is what a file half written is.
fn may_pass(refusal: &Refusal) -> bool {
    matches!(refusal, Refusal::RoleInvalid { .. }) && !refusal.is_guard_lost()
}

impl Core {
    /// What the worker goes on with, or why it does not.
    /// What runs is the loadout stored with the worker (its program, model, effort and settings are those of the opening); the role as
    /// it is now gives its guidance, fragments, items and whether the person has agreed to the project, and must still be there. A role
    /// that now leaves its prompts off is no matter for a worker that runs stored settings that ask; a worker that runs stored settings
    /// that leave them off is refused when the person's setting does not allow that any more, the library having said it or not.
    pub async fn judge_start(&self, facts: &WorkerFacts) -> Result<Admitted, Refusal> {
        let config = &self.work.outside.config;
        let clock = &self.work.outside.clock;
        let stored = &facts.loadout;
        let folder = facts.library_folder();
        let mut tried = 0;
        let now = loop {
            tried += 1;
            // The agent works where its record says: what its program reads there is part of what the person agreed to.
            let found = config.admit_working(
                &stored.role,
                std::path::Path::new(&folder),
                std::path::Path::new(&facts.folder()),
                true,
            );
            match found {
                Err(refusal) if may_pass(&refusal) && tried < TRIES => {
                    let at = clock.now();
                    clock.sleep_until(at.checked_add(PAUSE).unwrap_or(at)).await;
                }
                other => break other,
            }
        };
        let settings = config.times()?;
        let admitted = match now {
            Ok(now) => now,
            Err(Refusal::PromptsOff { .. }) => Admitted {
                role: stored_role(stored),
                guidance: stored.guidance.clone(),
                // Judged below from the settings that will run, like every other arm.
                prompts_off: false,
                fragments: stored.fragments.clone(),
                items: stored.items.iter().filter_map(crate::items::item).collect(),
                library_home: stored.library_home.clone(),
                // Not judged: the library refused before it could say, and a yes is never carried over from an earlier start.
                trusted: false,
                notes: Vec::new(),

                denied: Vec::new(),
                whole: Vec::new(),
            },
            Err(other) => return Err(other),
        };
        // What the worker runs is the settings stored with it, except what a project's own permissions said: those counted because the
        // person had agreed to the project, and count at a later start only while she has. Without it the role has what the library
        // says of it now (the person's own, or none), and its prompts are as that says.
        let lapsed = stored.trusted && !admitted.trusted;
        let settings_to_run = match lapsed {
            true => admitted.role.settings.clone(),
            false => Some(stored.settings.clone()).filter(|s| !s.is_empty()),
        };
        // Whether the prompts are off is read from the settings that will run, never from a flag that the library or an arm carried
        // beside them: the arm that goes on after the library's refusal carries none that is true.
        let prompts_off = config.prompts_off(settings_to_run.as_deref());
        let admitted = Admitted {
            role: worker_ports::Role {
                name: stored.role.clone(),
                program: stored.program.clone(),
                model: stored.model.clone(),
                effort: stored.effort.clone(),
                settings: settings_to_run,
                ..admitted.role
            },
            prompts_off,
            ..admitted
        };
        if admitted.prompts_off && !settings.allow_prompts_off_on_host {
            return Err(Refusal::PromptsOff {
                role: stored.role.clone(),
            });
        }
        Ok(admitted)
    }
}
