//! The library of a project folder, as today's program keeps it (`.ctxloom/config.yaml`, bundles, profiles), read here by the same
//! crates: a role of its `agents:` is admitted to a start, with the guidance of its profiles. Files are not converted and not written.
//! What a role says that ctxloom-next cannot do yet is refused, one thing at a time, and never passed over.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use client_args::{Flags, RunRequest};
use config_files::{find_app_dir, ConfigFilesFs, Surroundings};
use content_fs::ContentFs;
use ctxloom_ports::ConfigFiles;
use engine_ports::{Declared, GuardVerdict, Mode, ProjectSwitch};
use file_system::Fs;
use library::config::engines::DEFAULT_ENV;
use library::config::evaluated::LAYER_DEFAULT;
use library_application::{AgentRow, DryRun, Library, Materials};
use worker_config::{TrustedProject, GUARDS_ALLOW_LOST_FOR};
use worker_ports::outside::Admitted;
use worker_ports::{Place, Refusal, Role, GUARD_LOST};

use crate::companions::{Asked, By, Registered};

/// The only engine ctxloom-next drives: the name of the program that the root's list chooses. The programs of today's ctxloom that this
/// one does not have are known to the reader of the file (`programs::other_programs`) so that a role that names one is refused by name,
/// and no role that names one is ever given anything. [inferred] Not support: a role of one of them is refused at its admission
/// (`admit`), before anything else of it is read.
pub(crate) fn engine() -> &'static str {
    crate::programs::chosen().name()
}

/// The program that engine is run as, when the role names none.
pub(crate) fn program() -> &'static str {
    crate::programs::chosen().command()
}

/// Where the libraries are looked for: the user's data directory of today's program (its home library) and the folders given.
pub struct Libraries {
    fs: Arc<dyn Fs>,
    /// Today's data directory (`~/.ctxloom`): its home layer. [inferred] The daemon reads no data-directory variable of today's ctxloom.
    home: PathBuf,
    user_home: Option<PathBuf>,
    temp: PathBuf,
    /// The agent's program: what it can carry of what a role brings, and how it is started in a project that is not trusted. What a
    /// person agrees to when they trust a project is what this program would run, so `shown` and `trusts` both ask it.
    program: Arc<dyn engine_ports::Engine>,
}

/// The keys of an agent's binding that a role may say and that ctxloom-next passes over: it neither does nor refuses them. [inferred]
/// Found by listing the binding's keys of the schema against what `check` looks at (library-1c, 3); the owner decides which of them
/// become a refusal. `description` is only text for a person to choose a role by, and is not said at a start. The others are named at
/// the start: `approval_timeout` (the engine's block says it as well), `driving`, `may_delegate`, `surfaces` and `roots` are today's
/// program's own, and ctxloom-next has no use for them yet (the owner, 28 December: all but `description` are named at the start).
pub(crate) const PASSED_OVER: [(&str, &str); 6] = [
    ("description", "description: for the person\n"),
    ("approval_timeout", "approval_timeout: 1m\n"),
    ("driving", "driving: oneshot\n"),
    ("may_delegate", "may_delegate: [other]\n"),
    ("surfaces", "surfaces:\n      a: b\n"),
    ("roots", "roots:\n      a: b\n"),
];

/// The keys of `role` that some layer of `layers` says and that ctxloom-next passes over, but `description`: the key's name, in the order of
/// [`PASSED_OVER`]. `[inferred]` Read from the text of the layers, for a binding written as a block (as today's program writes it): the
/// key at the binding's own level, and `approval_timeout` anywhere inside it.
pub(crate) fn passed_over_keys(layers: &[String], role: &str) -> Vec<&'static str> {
    let header = format!("  {role}:");
    let says = |key: &str| {
        layers.iter().any(|text| {
            let mut in_agents = false;
            let mut in_role = false;
            for line in text.lines() {
                let indent = line.len() - line.trim_start().len();
                let body = line.trim_start();
                if body.is_empty() || body.starts_with('#') {
                    continue;
                }
                match indent {
                    0 => {
                        in_agents = body == "agents:";
                        in_role = false;
                    }
                    2 if in_agents => in_role = line.trim_end() == header,
                    _ if in_role
                        && body.starts_with(&format!("{key}:"))
                        && (indent == 4 || key == "approval_timeout") =>
                    {
                        return true;
                    }
                    _ => {}
                }
            }
            false
        })
    };
    PASSED_OVER
        .iter()
        .map(|(key, _)| *key)
        .filter(|key| *key != "description" && says(key))
        .collect()
}

/// Whether a layer's text names `role` directly under `agents:`.
fn says_role(text: &str, role: &str) -> bool {
    let header = format!("  {role}:");
    let mut in_agents = false;
    for line in text.lines() {
        let body = line.trim_start();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        match line.len() - body.len() {
            0 => in_agents = body == "agents:",
            2 if in_agents && line.trim_end() == header => return true,
            _ => {}
        }
    }
    false
}

/// Which layers of the folder's configuration are read.
pub(crate) enum View {
    /// All of them.
    Whole,
    /// Without the project's own layer, by its exact identity: what the person says, and the defaults. `bare` names a role that only
    /// the project has, to be given a binding that says nothing (see `trust::WithoutProject`).
    PersonsOwn { bare: Option<String> },
}

/// What the person's own settings say that an admission looks at.
#[derive(Clone, Copy, Debug, Default)]
pub struct Standing<'a> {
    /// A role with its prompts off may run on the host.
    pub allow_prompts_off: bool,
    /// The directory of today's program (`library.dir`); empty: the home the libraries were made with.
    pub home: &'a str,
    /// The projects that she has agreed to, and what she was shown.
    pub trusted: &'a [TrustedProject],
    /// The roles that may start without a guard that their program cannot carry.
    pub allowed_guards: &'a [String],
    /// The folder where the agent will work, when it is not the one the library is read from: what the program reads there counts, and is
    /// trusted only as far as it was shown.
    pub working: Option<&'a Path>,
    /// What her own settings leave out of this role (`leave-out.by-role`): references of fragments and servers.
    pub leave_out: &'a [String],
}

/// What a role is given at the start of a run, companions included.
pub(crate) struct RunGives {
    /// The guidance with them.
    pub guidance: String,
    /// Its blocks, in order: the start carries one piece for each.
    pub blocks: Vec<loadout::Block>,
    /// The names of its blocks, in order.
    pub fragments: Vec<String>,
    pub items: Vec<loadout::Item>,
    /// The commands, skills and hooks that are given, whole, the companions' among them: what a start carries.
    pub whole: Vec<worker_ports::outside::Whole>,
    /// The tools that the profiles, the companions' among them, deny the agent.
    pub denied: Vec<String>,
}

/// What the role gives as guidance now, and which names that an agent holds are out of it.
pub struct GuidanceReading {
    pub blocks: Vec<loadout::Block>,
    pub out: Vec<String>,
}

/// What a folder's library says of one role.
pub enum Found {
    /// The folder has no library, or its `agents:` do not name the role.
    No {
        roles: Vec<String>,
    },
    Yes(Box<Admitted>),
}

impl Libraries {
    /// The directory of today's program that the roles of a library are read from: `setting` (`library.dir`), else the home this was
    /// made with.
    /// The person's own home folder, where there is one.
    pub(crate) fn user_home(&self) -> Option<&Path> {
        self.user_home.as_deref()
    }

    pub fn home_for(&self, setting: &str) -> PathBuf {
        match setting.is_empty() {
            true => self.home.clone(),
            false => PathBuf::from(setting),
        }
    }

    pub(crate) fn fs(&self) -> &dyn Fs {
        self.fs.as_ref()
    }

    pub(crate) fn fs_arc(&self) -> &Arc<dyn Fs> {
        &self.fs
    }

    pub fn new(
        fs: Arc<dyn Fs>,
        home: PathBuf,
        user_home: Option<PathBuf>,
        temp: PathBuf,
    ) -> Libraries {
        Libraries {
            fs,
            home,
            user_home,
            temp,
            program: crate::programs::chosen().engine_calling("ctxloom-next"),
        }
    }

    /// These, for another program.
    #[cfg(test)]
    #[must_use]
    pub fn with_program(mut self, program: Arc<dyn engine_ports::Engine>) -> Libraries {
        self.program = program;
        self
    }

    /// The agent's program.
    pub(crate) fn program(&self) -> &dyn engine_ports::Engine {
        self.program.as_ref()
    }

    /// The library as the folder `folder` has it now: read afresh at every call, so an edit counts at the next one.
    pub(crate) fn open(&self, folder: &Path, home: &Path) -> Option<(Library, PathBuf)> {
        self.open_view(folder, home, View::Whole)
    }

    pub(crate) fn open_view(
        &self,
        folder: &Path,
        home: &Path,
        view: View,
    ) -> Option<(Library, PathBuf)> {
        self.open_view_with(folder, home, view, Vec::new())
    }

    /// The library as a command that changes it sees it: `environ` is what the editor of a change is looked for in (`VISUAL`, `EDITOR`).
    pub(crate) fn open_changing(
        &self,
        folder: &Path,
        home: &Path,
        environ: Vec<(String, String)>,
    ) -> Option<(Library, PathBuf)> {
        self.open_view_with(folder, home, View::Whole, environ)
    }

    fn open_view_with(
        &self,
        folder: &Path,
        home: &Path,
        view: View,
        environ: Vec<(String, String)>,
    ) -> Option<(Library, PathBuf)> {
        let (files, path) = self.files_of(folder, home)?;
        // The file is read with the names of the programs that other ctxloom programs have, so that a role of one of them is a role that
        // is refused by itself (`admit`) and the roles of the program that is here are read. They are not carried: a role that names one
        // never starts here.
        let mut engines = vec![self.program.declared()];
        engines.extend(
            crate::programs::other_programs()
                .iter()
                .map(|(name, auth)| engine_ports::DeclaredEngine::new(name, auth)),
        );
        let declared = Declared { engines };
        let files: Arc<dyn ConfigFiles> = match view {
            View::Whole => Arc::new(files),
            View::PersonsOwn { bare } => crate::trust::WithoutProject::of(Arc::new(files), bare),
        };
        // What the project has pulled is read here, in the one place that makes the library; nothing is fetched.
        let library = Library::new(
            Arc::new(ContentFs::new(Arc::clone(&self.fs), &path)),
            files,
            environ,
            declared,
        )
        .with_remotes(crate::pulled::pulled(&self.fs, &path));
        Some((library, path))
    }

    /// The configuration files of the folder's library, and where its `.ctxloom` is; none where the folder has no library (the home
    /// library is the app dir when there is no project, and that is not a project's library).
    fn files_of(&self, folder: &Path, home: &Path) -> Option<(ConfigFilesFs, PathBuf)> {
        let around = Surroundings {
            root_env: None,
            cwd: folder.to_path_buf(),
            home: home.to_path_buf(),
            user_home: self.user_home.clone(),
            root_pinned: false,
            temp_root: self.temp.clone(),
        };
        let place = find_app_dir(self.fs.as_ref(), &around);
        if place.path == config_files::home_library(home) {
            return None;
        }
        let path = place.path.clone();
        let mut files = ConfigFilesFs::new(Arc::clone(&self.fs), place, home);
        if let Some(user_home) = &self.user_home {
            files = files.with_user_home(user_home);
        }
        Some((files, path))
    }

    /// The text of each layer of the folder's configuration, the home's first.
    fn layer_texts(&self, folder: &Path, home: &Path) -> Vec<String> {
        self.files_of(folder, home)
            .and_then(|(files, _)| files.layers().ok())
            .map(|layers| layers.into_iter().map(|l| l.text).collect())
            .unwrap_or_default()
    }

    /// The configuration file of the folder's project, as it is shown.
    fn project_file(&self, folder: &Path, home: &Path) -> String {
        self.open(folder, home)
            .map(|(_, app)| app.join("config.yaml").display().to_string())
            .unwrap_or_default()
    }

    /// Whether the project's own configuration file says the role under its `agents:`, as its text says it.
    pub(crate) fn project_says(&self, folder: &Path, home: &Path, role: &str) -> bool {
        let Some((files, _)) = self.files_of(folder, home) else {
            return false;
        };
        let Some(project) = files.project_layer_path() else {
            return false;
        };
        files.layers().is_ok_and(|layers| {
            layers
                .iter()
                .filter(|layer| layer.path == project)
                .any(|layer| says_role(&layer.text, role))
        })
    }

    /// The folder's `agents:`, as the binding of each says it; a library that cannot be read is an error naming its file.
    pub(crate) fn rows(&self, folder: &Path, home: &Path) -> Result<Vec<AgentRow>, Refusal> {
        let Some((library, app)) = self.open(folder, home) else {
            return Ok(Vec::new());
        };
        let file = app.join("config.yaml").display().to_string();
        library
            .agent_list(&Flags::default())
            .result
            .map_err(|e| unreadable_or_refused(&library, "", &file, &e))
    }

    /// The blocks that the role gives now, read afresh from the files (the companions are not asked again in a run: their blocks stay as
    /// at the start), and which of the names that the run holds the reading says are out of the role. `held` is the names that the run
    /// holds: a fragment that had one keeps it. A name is out when the role no longer gives that block (left out by her settings, or no
    /// longer in the role) and the bundle that it is of can still be read; a library, a bundle or a companion that cannot be read now
    /// is not out, and neither is a block of a companion, which this reading does not have. `None` when the role or the library cannot be
    /// read now.
    pub fn guidance_reading(
        &self,
        role: &str,
        folder: &Path,
        held: &std::collections::BTreeSet<String>,
        (asked, leave_out): (&Asked, &[String]),
    ) -> Option<GuidanceReading> {
        let (library, _) = self.open(folder, &self.home)?;
        let materials = self.materials_of(&library, &flags(), role, asked)?;
        let gives = crate::gives::gives_named(&materials, leave_out, |references| {
            loadout::guidance::kept_names(references, held)
        });
        let out = held
            .iter()
            .filter(|name| gives.blocks.iter().all(|b| &b.name != *name))
            .filter(|name| {
                name.split_once('#')
                    .is_some_and(|(bundle, _)| materials.catalog.lookup(bundle).is_ok())
            })
            .cloned()
            .collect();
        Some(GuidanceReading {
            blocks: gives.blocks,
            out,
        })
    }

    /// The role's library as the files say it now, with the companions that were asked joined to its bundles.
    pub(crate) fn materials_of(
        &self,
        library: &Library,
        flags: &Flags,
        role: &str,
        asked: &Asked,
    ) -> Option<Materials> {
        let mut materials = library.materials(flags, role).result.ok()?;
        materials.catalog = asked.join(materials.catalog);
        Some(materials)
    }

    /// The companions that a run of `role` in the library of `folder` asks, by what the files and her own settings say: those that she
    /// registered, less those that her settings leave out for the role (`left_out`), and those of the project when it is trusted. What a
    /// project's files say of one of hers is said and does nothing: they may not turn off a companion of hers.
    pub(crate) fn registered_companions(
        &self,
        folder: &Path,
        home: &Path,
        trusted: bool,
        left_out: &[String],
    ) -> (Vec<Registered>, Vec<loadout::Item>) {
        let rows = |view| {
            self.open_view(folder, home, view)
                .and_then(|(library, _)| library.companion_list(&flags()).result.ok())
                .unwrap_or_default()
        };
        let own = rows(View::PersonsOwn { bare: None });
        let with_project = rows(View::Whole);
        let on = |row: &library_application::CompanionRow| {
            row.state == library_application::CompanionState::Enabled
        };
        let (mut registered, mut said) = (Vec::new(), Vec::new());
        for row in own.iter().filter(|row| on(row)) {
            if with_project.iter().any(|p| p.name == row.name && !on(p)) {
                said.push(Asked::project_cannot_say(&row.name));
            }
            registered.push(Registered {
                name: row.name.clone(),
                by: By::Person,
            });
        }
        // A project's own registrations count once the person has agreed to the project; a name that she turned off is hers.
        if trusted {
            for row in with_project
                .iter()
                .filter(|row| on(row) && !own.iter().any(|o| o.name == row.name))
            {
                registered.push(Registered {
                    name: row.name.clone(),
                    by: By::Project,
                });
            }
        }
        registered.retain(|r| !left_out.contains(&r.name));
        registered.sort_by(|a, b| a.name.cmp(&b.name));
        (registered, said)
    }

    /// What the role brings besides its fragments, judged for this start: in a project that is not trusted its servers and hooks are held
    /// back and named, and its program is started without the project's own settings by its own switch (the answer), or the start is
    /// refused for want of one. A hook that can forbid something and that the program cannot carry refuses a new worker, unless the
    /// person's own settings allow it for this role, whatever `--degraded` says. A worker that goes on (resumed, cleared, started again after a
    /// crash) is refused as a new one is: the daemon tells the person in the inbox.
    fn bring(
        &self,
        library: &Library,
        (role, file): (&str, &str),
        materials: &Materials,
        loadout: &mut loadout::Loadout,
        trust: bool,
        allowed_guards: &[String],
    ) -> Result<Option<ProjectSwitch>, Refusal> {
        let switch = ProjectSwitch::needed(self.program(), trust)
            .map_err(|e| invalid(role, file, "agents", &crate::messages::say(&e)))?;
        let carried =
            crate::brings::carried(self.program(), library, materials, loadout, trust, false);
        if let GuardVerdict::Refuse(lost) = engine_ports::judge_guards(
            role,
            &carried.answers,
            allowed_guards,
            GUARDS_ALLOW_LOST_FOR,
        ) {
            let said: Vec<String> = lost.iter().map(|l| crate::messages::say(l)).collect();
            return Err(invalid(
                role,
                file,
                &format!("agents.{role}.hooks"),
                &format!("{GUARD_LOST}: {}", said.join("; ")),
            ));
        }
        Ok(switch)
    }

    /// The folders of `hooks/` in the bundles that the role's profiles name whose name is no moment of ctxloom (a program's own word, say
    /// `PreToolUse`): nothing in them is read, and whoever wrote them believes to have hooks.
    fn hook_folder_notes(&self, materials: &Materials) -> Vec<String> {
        let catalog = &materials.catalog;
        let mut notes: Vec<String> = Vec::new();
        for written in materials.profiles.iter().flat_map(|p| &p.bundles) {
            if library::refs::item_selector(written).is_some() {
                continue;
            }
            let Ok(entry) = catalog.lookup(written) else {
                continue;
            };
            let Some(bundle_dir) = Path::new(&entry.manifest_path).parent() else {
                continue;
            };
            let Ok(folders) = self.fs().read_dir(&bundle_dir.join("hooks")) else {
                continue;
            };
            let mut unknown: Vec<String> = folders
                .into_iter()
                .filter(|f| f.kind == file_system::Kind::Dir)
                .filter_map(|f| f.name.to_str().map(str::to_owned))
                .filter(|name| !library::model::HOOK_EVENTS.contains(&name.as_str()))
                .collect();
            unknown.sort();
            for name in unknown {
                notes.push(format!(
                    "the bundle {} has hooks in the folder {name}, which is not a moment of ctxloom ({}): they are not given",
                    entry.name,
                    library::model::HOOK_EVENTS.join(", ")
                ));
            }
        }
        notes.sort();
        notes.dedup();
        notes
    }

    /// What the role's profiles deny the agent. A program that cannot carry the denial loses a guard: the start is refused, unless the
    /// person's own settings allow that for this role, and then it is said at the start.
    fn denials(
        &self,
        role: &str,
        file: &str,
        materials: &Materials,
        allowed_guards: &[String],
    ) -> Result<Vec<String>, Refusal> {
        let denied = crate::gives::deny_tools_of(materials);
        if denied.is_empty() || self.program().carries_deny_tools() {
            return Ok(Vec::new());
        }
        let program = self.program().name();
        let lost = format!(
            "deny_tools ({}) cannot be carried by {program}",
            denied.join(", ")
        );
        match allowed_guards.iter().any(|r| r == role) {
            true => Ok(vec![format!(
                "the role {role} denies tools, which is not given: {lost}; allowed for this role by {GUARDS_ALLOW_LOST_FOR}"
            )]),
            false => Err(invalid(
                role,
                file,
                &format!("agents.{role}.deny_tools"),
                &format!(
                    "{GUARD_LOST}: {lost}. Change the role, or allow it for this role in your own settings ({GUARDS_ALLOW_LOST_FOR})"
                ),
            )),
        }
    }

    /// What the agent of `role` is given of what the role brings (commands, skills, servers and hooks), made from the files as they are
    /// now, for the runner that launches it: `trusted` is the daemon's decision for this start. `None` where the library cannot be
    /// read now. A server's entry and a hook's command can hold a secret, so these are never sent anywhere: they are written into the
    /// worker's own home by the program's adapter, and that is all.
    pub fn launch_surfaces(
        &self,
        role: &str,
        folder: &Path,
        trusted: bool,
        (asked, leave_out): (&Asked, &[String]),
    ) -> Option<engine_ports::Carried> {
        self.launch_items(role, folder, trusted, (asked, leave_out))
            .map(|(carried, _)| carried)
    }

    /// As [`Libraries::launch_surfaces`], with the items of the role as the launch has them: the state of each, and its content id, which
    /// is what the runner compares with the order that the daemon judged.
    pub fn launch_items(
        &self,
        role: &str,
        folder: &Path,
        trusted: bool,
        (asked, leave_out): (&Asked, &[String]),
    ) -> Option<(engine_ports::Carried, Vec<loadout::Item>)> {
        let (library, _) = self.open(folder, &self.home)?;
        self.carried_with_items(&library, role, trusted, true, (asked, leave_out))
    }

    /// The servers of the role that the launch gives, from the files as they are now, with the values of their secrets files put into
    /// their entries: the runner that launches reads these and nothing else of the library for a start of the new core. `None` where the
    /// library cannot be read now.
    pub fn launch_servers(
        &self,
        role: &str,
        folder: &Path,
        trusted: bool,
        (asked, leave_out): (&Asked, &[String]),
    ) -> Option<Vec<engine_ports::Named<surface_ports::McpServer>>> {
        let (library, _) = self.open(folder, &self.home)?;
        let materials = self.materials_of(&library, &flags_for(trusted, true), role, asked)?;
        let mut loadout = crate::gives::loadout_of(&materials, leave_out);
        if !trusted {
            crate::brings::hold_back(&mut loadout);
        }
        crate::brings::mark_missing_secrets(&library, &materials, &mut loadout);
        Some(crate::brings::brings_of(&materials, &loadout, Some(&library)).servers)
    }

    /// What the role names of the environment, as the runner that starts the agent has it: the entries of `env:` and what the project's
    /// `.env` holds of the names they read, from the files as they are now. `environ` is the environment of whoever starts the agent: a
    /// name that it holds is not looked for in the file. What a project says of `env` and what its `.env` holds count only where the
    /// person has agreed to the project (`trusted`): the library holds them back, and says so, otherwise. What ctxloom's own defaults
    /// say (`DEFAULT_ENV`) is not here: the companions and the runner set those. An error where the folder has no library now, and where
    /// the library cannot be read now: the two are told apart, since a start that holds nothing of a library need not have one.
    pub fn launch_env(
        &self,
        role: &str,
        folder: &Path,
        trusted: bool,
        environ: Vec<(String, String)>,
    ) -> Result<worker_runner::RoleEnv, EnvLack> {
        let (library, _) = self
            .open_changing(folder, &self.home, environ)
            .ok_or(EnvLack::NoLibrary)?;
        let request = RunRequest {
            agent: role.to_owned(),
            ..RunRequest::default()
        };
        let plan = library
            .dry_run(&flags_for(trusted, true), &request)
            .result
            .map_err(|_| EnvLack::Unreadable)?
            .plan;
        let defaults: Vec<(&str, String)> = DEFAULT_ENV
            .iter()
            .filter_map(|(variable, template)| {
                Some((
                    *variable,
                    engine_ports::EnvTemplate::parse(template).ok()?.from(),
                ))
            })
            .collect();
        let entries = plan
            .drive
            .env
            .into_iter()
            .filter(|e| {
                !defaults
                    .iter()
                    .any(|(variable, from)| *variable == e.variable && *from == e.template.from())
            })
            .collect();
        Ok(worker_runner::RoleEnv::new(
            entries,
            plan.dotenv,
            self.user_home.as_ref().map(|h| h.display().to_string()),
            Some(folder.display().to_string()),
        ))
    }

    /// What the program is given of what `role` brings, as the launch works it out and as the person is shown it before her yes: from the
    /// files as they are, a profile that was broken since not stopping it, the companions that were asked joined. `launching` is the runner
    /// that starts the agent (only there the values of a server's secrets file are put into its entry). `None` where the role cannot be
    /// read now.
    pub(crate) fn carried_for(
        &self,
        library: &Library,
        role: &str,
        trusted: bool,
        launching: bool,
        besides: (&Asked, &[String]),
    ) -> Option<engine_ports::Carried> {
        self.carried_with_items(library, role, trusted, launching, besides)
            .map(|(carried, _)| carried)
    }

    fn carried_with_items(
        &self,
        library: &Library,
        role: &str,
        trusted: bool,
        launching: bool,
        (asked, leave_out): (&Asked, &[String]),
    ) -> Option<(engine_ports::Carried, Vec<loadout::Item>)> {
        // A worker that goes on is not stopped by a profile that was broken since: it launches with what is there.
        let materials = self.materials_of(library, &flags_for(trusted, true), role, asked)?;
        let mut loadout = crate::gives::loadout_of(&materials, leave_out);
        let carried = crate::brings::carried(
            self.program(),
            library,
            &materials,
            &mut loadout,
            trusted,
            launching,
        );
        Some((carried, loadout.items))
    }

    /// What the role is given at the start of a run that has asked its companions: its guidance with their fragments among the rest, in the
    /// one order, and every item it reaches with its state, the companions that could not be had said among them. Its `plain` is the
    /// guidance without them, which is what the daemon put into the order: the runner puts the new guidance where that was. `None` where
    /// the library cannot be read now.
    pub(crate) fn run_gives(
        &self,
        role: &str,
        folder: &Path,
        trusted: bool,
        (asked, leave_out, allowed_guards): (&Asked, &[String], &[String]),
    ) -> Result<Option<RunGives>, String> {
        let Some((library, _)) = self.open(folder, &self.home) else {
            return Ok(None);
        };
        let flags = flags_for(trusted, true);
        let Some(with) = self.materials_of(&library, &flags, role, asked) else {
            return Ok(None);
        };
        let mut gives = crate::gives::gives(&with, &BTreeMap::new(), leave_out);
        // The companions' commands, skills, servers and hooks go the way of every bundle's: held back unless trusted (a companion's are not:
        // registering it is her own consent), asked of the program (`carry`) and marked where it cannot take them.
        let carried = crate::brings::carried(
            self.program(),
            &library,
            &with,
            &mut gives.loadout,
            trusted,
            false,
        );
        // A hook that can forbid something, which the program cannot carry, ends the start unless her own settings allow it for the role:
        // the same judgement as for every bundle's.
        if let GuardVerdict::Refuse(lost) = engine_ports::judge_guards(
            role,
            &carried.answers,
            allowed_guards,
            GUARDS_ALLOW_LOST_FOR,
        ) {
            let said: Vec<String> = lost.iter().map(|l| crate::messages::say(l)).collect();
            return Err(format!("{GUARD_LOST}: {}", said.join("; ")));
        }
        let joined = |blocks: &[loadout::Block]| {
            blocks
                .iter()
                .map(|b| b.block.as_str())
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        let whole = crate::brings::wholes_of(&with, &gives.loadout);
        let denied = crate::gives::deny_tools_of(&with);
        let mut items = gives.loadout.items;
        items.extend(asked.said.iter().cloned());
        Ok(Some(RunGives {
            whole,
            denied,
            guidance: joined(&gives.blocks),
            fragments: gives.blocks.iter().map(|b| b.name.clone()).collect(),
            blocks: gives.blocks,
            items,
        }))
    }

    /// The role `role` of the folder's library, admitted: its guidance is the text of its profiles. `home` is the setting of the
    /// directory of today's program (`library.dir`); empty: the home this was made with. What is read from is recorded on the result,
    /// for the runner to read the same place.
    #[expect(
        clippy::too_many_lines,
        reason = "the one reading of a role, whole: what it gives, what it holds back, what it forbids"
    )]
    pub fn admit(
        &self,
        role: &str,
        folder: &Path,
        standing: &Standing<'_>,
        degraded: bool,
    ) -> Result<Found, Refusal> {
        let Standing {
            allow_prompts_off,
            home,
            trusted,
            allowed_guards,
            working,
            leave_out,
        } = *standing;
        let home = if home.is_empty() {
            self.home.as_path()
        } else {
            Path::new(home)
        };
        let rows = self.rows(folder, home)?;
        let Some(row) = rows.iter().find(|row| row.name == role) else {
            return Ok(Found::No {
                roles: rows.iter().map(|row| row.name.clone()).collect(),
            });
        };
        let roles: Vec<String> = rows.iter().map(|row| row.name.clone()).collect();
        // A role of a program that is not here is refused by itself, before anything of it is read; a role that cannot be read never
        // comes back with fewer restrictions than a refusal.
        if !row.engine.is_empty() && row.engine != engine() {
            return Err(Refusal::RoleInvalid {
                role: role.to_owned(),
                file: self.project_file(folder, home),
                key: format!("agents.{role}.engine"),
                allowed: vec![engine().to_owned()],
                problem: "library-not-supported".to_owned(),
            });
        }
        let Some((library, app)) = self.open(folder, home) else {
            return Ok(Found::No { roles });
        };
        let file = app.join("config.yaml").display().to_string();
        let request = RunRequest {
            agent: role.to_owned(),
            ..RunRequest::default()
        };
        // What the project says counts only where the person has agreed to the project: the one yes. With it the library puts
        // in force what a project's layer says that only a trusted project may (`env`, `command`, `network`, `session_home`, `auth`),
        // and `check` refuses each of them by its key: ctxloom-next does none of them yet. Without it they are held back and named.
        let trust = self.trusts_at(folder, home, trusted, working);
        let unreadable = |e| unreadable_or_refused(&library, role, &file, &e);
        let flags = flags_for(trust, degraded);
        let previewed = library
            .dry_run(&flags, &request)
            .result
            .map_err(unreadable)?;
        let materials = library.materials(&flags, role).result.map_err(unreadable)?;
        let mut gives = crate::gives::gives(&materials, &BTreeMap::new(), leave_out);
        // A profile that cannot be put together as it is written refuses a new worker, saying which (all of what is wrong, not the first);
        // with `--degraded` the worker starts without, and says so. What is only said (a command, a skill, a tag, an out-of-date distilled
        // form) refuses nothing.
        let broken: Vec<String> = gives
            .loadout
            .refusals()
            .map(|item| says(item, &|bundle| materials.catalog.lookup(bundle).is_ok()))
            .collect();
        if !broken.is_empty() && !degraded {
            return Err(invalid(
                role,
                &file,
                &format!("agents.{role}.profiles"),
                &broken.join("; "),
            ));
        }
        if let Some(fatal) = previewed.fatal.first() {
            return Err(invalid(role, &file, "agents", &fatal.text));
        }
        let switch = self.bring(
            &library,
            (role, &file),
            &materials,
            &mut gives.loadout,
            trust,
            allowed_guards,
        )?;
        let plan = previewed.plan;
        let held = self.held_back_permissions(role, &plan, trust, folder, home);
        let (permissions, role_body, mut notes) = check(role, &file, row, &plan, held)?;
        notes.extend(self.denials(role, &file, &materials, allowed_guards)?);
        notes.extend(crate::gives::profile_hook_notes(&materials, engine()));
        notes.extend(self.hook_folder_notes(&materials));
        notes.extend(self.held_back_notes(&library, &plan, trust));
        // The yes to the project covers its folders, whatever their files; what is never read whole is the one exception.
        if !trust && working.is_some() && self.trusts(folder, home, trusted) {
            notes.push(format!(
                "{} reads more program files in {} than are read, so the project is not trusted for this start: see `ctxloom-next project trust` there",
                program(),
                working.map_or_else(String::new, |w| w.display().to_string())
            ));
        }
        let mode = crate::programs::chosen().mode(permissions.as_deref());
        // A role in a container needs no leave to have its prompts off: nothing there reaches the machine (ISO-ONCE-002).
        let leave = allow_prompts_off || role_body.place == Place::Container;
        refuse_mode(role, file, &mode, leave)?;
        notes.extend(bringing_notes(
            &gives.loadout.items,
            switch.as_ref(),
            &|bundle| materials.catalog.lookup(bundle).is_ok(),
        ));
        notes.extend(passed_over_keys(&self.layer_texts(folder, home), role).into_iter().map(|key| {
            format!("the role {role} says {key}: this version of ctxloom-next does not act on it")
        }));
        let whole = crate::brings::wholes_of(&materials, &gives.loadout);
        Ok(Found::Yes(Box::new(Admitted {
            role: role_body,
            guidance: gives
                .blocks
                .iter()
                .map(|block| block.block.as_str())
                .collect::<Vec<_>>()
                .join("\n\n"),
            prompts_off: mode == Mode::NoPrompts,
            fragments: gives
                .blocks
                .iter()
                .map(|block| block.name.clone())
                .collect(),
            blocks: gives.blocks,
            items: gives.loadout.items,
            library_home: home.display().to_string(),
            trusted: trust,
            notes,
            denied: crate::gives::deny_tools_of(&materials),
            whole,
        })))
    }
}

/// How the library is asked: a fragment with a premise is given at the start like any other (the premise is ignored: there is no index
/// and no tool to ask for one).
pub(crate) fn flags() -> Flags {
    flags_for(false, false)
}

/// The same, for a project that the person has agreed to (`trusted`) or not: only then does the library put in force what a project's
/// layer says that a project may not say on its own (its `env`, `command`, `network`, ...).
/// With `degraded` the library does not refuse over what it cannot find: the worker goes on without it, and says so.
pub(crate) fn flags_for(trusted: bool, degraded: bool) -> Flags {
    Flags {
        config_set: vec!["config.premised=always".to_owned()],
        trusted,
        degraded,
        ..Flags::default()
    }
}

/// What an item says of itself; one that is missing because the bundle or profile that the project names by a remote's address is not on
/// the machine says also how it comes there: today's program pulls (nothing is fetched here). `there` tells whether the catalog has the
/// bundle of that address; an item that is missing in a bundle that is there is said as that and nothing more.
fn says(item: &loadout::Item, there: &dyn Fn(&str) -> bool) -> String {
    let said = item.say();
    let remote = |name: &str| name.starts_with("ctxloom+git://");
    let not_on_the_machine = item.state == loadout::State::Missing
        && match item.kind {
            loadout::Kind::Bundle | loadout::Kind::Profile => remote(&item.name),
            _ => remote(&item.bundle) && !there(&item.bundle),
        };
    match not_on_the_machine {
        true => format!(
            "{said}; if it is pinned and not on this machine, `ctxloom deps pull` brings it"
        ),
        false => said,
    }
}

/// Why a role's environment cannot be made from the library.
#[derive(Debug, PartialEq, Eq)]
pub enum EnvLack {
    /// The folder has no library.
    NoLibrary,
    /// It has one, and it cannot be read.
    Unreadable,
}

/// A library that cannot be read as it stands. Where the file itself could not be read or parsed, the key is `agents`: a file that is
/// being written is whole a moment later, and the start reads it again. Where the file was read and what it says is refused (a key the
/// schema does not know, a value it forbids, a format of another time), no later read mends it: the key is where it stands (`agents.ROLE`,
/// or `config` where no role is asked) and the start is refused at once. `[inferred]`: the key is the only thing the refusal carries
/// for the difference.
fn unreadable_or_refused(
    library: &Library,
    role: &str,
    file: &str,
    e: &dyn coded_diagnostic::Diagnostic,
) -> Refusal {
    const SAID_BY_THE_FILE: [&str; 4] = [
        "config-breaks-schema",
        "config-unknown-key",
        "config-newer",
        "config-older",
    ];
    let key = match SAID_BY_THE_FILE.iter().any(|c| e.code().ends_with(c)) {
        false => "agents".to_owned(),
        true if role.is_empty() => "config".to_owned(),
        true => format!("agents.{role}"),
    };
    invalid(role, file, &key, &library.say(e))
}

fn invalid(role: &str, file: &str, key: &str, problem: &str) -> Refusal {
    Refusal::RoleInvalid {
        role: role.to_owned(),
        file: file.to_owned(),
        key: key.to_owned(),
        allowed: Vec::new(),
        problem: problem.to_owned(),
    }
}

/// What the project holds back until the person trusts it, as the start names it: before the yes, what this role would have used (its
/// keys, never a value); after it, the project's own `ctxloom` bundle, which is the one thing in force that ctxloom-next does not give.
impl Libraries {
    pub(crate) fn held_back_notes(
        &self,
        library: &Library,
        plan: &DryRun,
        trusted: bool,
    ) -> Vec<String> {
        let bundle = library_application::CTXLOOM_BUNDLE_PATH;
        let mut notes: Vec<String> = match trusted {
            true => Vec::new(),
            false => plan
                .untrusted
                .iter()
                .map(|key| {
                    format!("held back until you trust it (`ctxloom-next project trust`): {key}")
                })
                .collect(),
        };
        match library.trust_settings() {
            Ok(held) if held.iter().any(|h| h.path == bundle) => notes.push(match trusted {
                true => format!(
                    "the project's own {bundle} replaces the prompts of ctxloom's own work: this version of ctxloom-next does not give it, and says so"
                ),
                false => format!(
                    "held back until you trust it (`ctxloom-next project trust`): {bundle}"
                ),
            }),
            Ok(_) => {}
            Err(e) => notes.push(format!(
                "what the project holds back could not be read: {}",
                library.say(&e)
            )),
        }
        notes
    }
}

/// A permission mode that ctxloom-next cannot start the program in, or that the person's setting does not allow on the host, refuses the
/// start.
fn refuse_mode(
    role: &str,
    file: String,
    mode: &Mode,
    allow_prompts_off: bool,
) -> Result<(), Refusal> {
    match mode {
        Mode::Unknown { allowed } => Err(Refusal::RoleInvalid {
            role: role.to_owned(),
            file,
            key: format!("agents.{role}.engines.{}.permissions.defaultMode", engine()),
            allowed: allowed.clone(),
            problem: "library-mode-unknown".to_owned(),
        }),
        Mode::Unsupported(mode) => Err(Refusal::ModeNotSupported {
            role: role.to_owned(),
            mode: mode.clone(),
        }),
        Mode::NoPrompts if !allow_prompts_off => Err(Refusal::PromptsOff {
            role: role.to_owned(),
        }),
        _ => Ok(()),
    }
}

/// What the start says of what the role brings: each command, skill, server and hook, given or not, and why; whatever else is not simply
/// given; and that the program is started without the project's own settings, where it is.
fn bringing_notes(
    items: &[loadout::Item],
    switch: Option<&ProjectSwitch>,
    there: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    // What is simply given is one line for each kind (`the servers search and docs are given`); what is not given, or is said for another
    // reason, has a line of its own.
    let simply_given = |item: &&loadout::Item| {
        brings_something(item.kind) && item.state == loadout::State::Given && !item.is_said()
    };
    let mut notes: Vec<String> = Vec::new();
    for kind in [
        loadout::Kind::Command,
        loadout::Kind::Skill,
        loadout::Kind::Server,
        loadout::Kind::Hook,
    ] {
        let names: Vec<&str> = items
            .iter()
            .filter(simply_given)
            .filter(|item| item.kind == kind)
            .map(|item| item.name.as_str())
            .collect();
        match names.as_slice() {
            [] => {}
            [one] => notes.push(format!("the {} {one} is given", kind.word())),
            many => notes.push(format!(
                "the {}s {} are given",
                kind.word(),
                many.join(", ")
            )),
        }
    }
    notes.extend(
        items
            .iter()
            .filter(|item| {
                item.state != loadout::State::LeftOut && !simply_given(item) && item.is_said()
            })
            .map(|item| says(item, there)),
    );
    if let Some(switch) = switch {
        notes.push(format!(
            "the project is not trusted, so {} is started without the project's own settings ({}): see what it would run and say yes with `ctxloom-next project trust`",
            program(),
            switch.leaves_out.join(", ")
        ));
    }
    notes
}

/// Whether an item of this kind is said at every start, given or not: what the role brings besides its fragments.
fn brings_something(kind: loadout::Kind) -> bool {
    matches!(
        kind,
        loadout::Kind::Command | loadout::Kind::Skill | loadout::Kind::Server | loadout::Kind::Hook
    )
}

/// What the role says that ctxloom-next does not do: each is a refusal that names the key. Else the role and its permissions, and what
/// is to be said about them: the project's own permissions do not count while the person has not agreed to the project.
fn check(
    role: &str,
    file: &str,
    row: &AgentRow,
    plan: &DryRun,
    held: Option<Option<String>>,
) -> Result<(Option<String>, Role, Vec<String>), Refusal> {
    let no = |key: &str, allowed: &[&str]| Refusal::RoleInvalid {
        role: role.to_owned(),
        file: file.to_owned(),
        key: format!("agents.{role}.{key}"),
        allowed: allowed.iter().map(|a| (*a).to_owned()).collect(),
        problem: "library-not-supported".to_owned(),
    };
    if plan.engine != engine() {
        return Err(no("engine", &[engine()]));
    }
    // A role that names no place is refused like one that names a wrong one: neither is taken by accident (RUN-ROLE-PLACE).
    if row.runtime.is_empty() {
        return Err(no("runtime", &["host", "container"]));
    }
    // An agent in a container has no administrator's rights (ISO-WALL-001): a role that asks for them is not taken.
    let place = match row.runtime.as_str() {
        "host" => Place::Host,
        "container-rootless" => Place::Container,
        _ => return Err(no("runtime", &["host", "container-rootless"])),
    };
    // `env`, `auth`, `command`, `network` and `session_home` ARE keys of today's schema (an agent's binding and an engine's block):
    // each is refused here by its key where ctxloom-next does not do it, never passed over. See `PASSED_OVER` for what is passed over.
    // The engine's own program is run by the session home of the role; `host` would run it in the person's own home, which only a
    // trust check allows, and ctxloom-next has none yet.
    if plan.drive.session_home != "session"
        || plan
            .untrusted
            .iter()
            .any(|key| key.ends_with("session_home"))
    {
        return Err(no("session_home", &["session"]));
    }
    // What the role says of its environment is done by the runner that starts the agent (`launch_env`), from the same files; here it is
    // let through. The program that is its agent and the ports it may reach are not done by ctxloom-next yet: refused by their keys,
    // never passed over. (A project that is not trusted has those held back by the library, which says so.)
    if !plan.drive.command.is_empty() && plan.drive.command != program() {
        return Err(no("command", &[]));
    }
    if !plan.drive.host_ports.is_empty() {
        return Err(no("network", &[]));
    }
    // Which credential the engine runs on is the role's own word (or its engine block's): ctxloom-next gives the program the login of
    // its session home and does not choose another. Only that it is said is looked at, never what: no value of it is read or printed.
    if plan.drive.auth.layer != LAYER_DEFAULT {
        return Err(no("auth", &[]));
    }
    let mut notes = Vec::new();
    let permissions = match held {
        Some(own) => {
            notes.push(format!(
                "the project is not trusted: what its role {role} says of permissions does not count, and the role runs on what you say of them, else as the program's own defaults do. See what it would run and say yes with `ctxloom-next project trust`"
            ));
            own
        }
        None => plan.permissions.clone(),
    };
    Ok((
        permissions.clone(),
        Role {
            name: role.to_owned(),
            program: program().to_owned(),
            model: plan.model.clone(),
            effort: plan.effort.clone(),
            settings: permissions,
            same_folder: false,
            place,
        },
        notes,
    ))
}

#[cfg(test)]
#[path = "library.test.rs"]
mod tests;
