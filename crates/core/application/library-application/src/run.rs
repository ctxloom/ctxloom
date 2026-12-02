//! `run --dry-run` (the launch a run would carry, without launching it) and
//! `context assemble` (the assembled context of a selection).
//!
//! The launch itself, the engines' surfaces and the isolation a launch settles
//! are later slices'; what a preview shows of them is left out here, and said.

use library::compose::{self, Options, Package, SelectRequest};
use library::config::engines::{self, Drive, Effective};
use library::findings::{Class, Finding};
use library::premise::Surface;
use library::profile::ResolvedProfile;
use library::tokens;

use crate::agents::engine_error;
use crate::config::Agent;
use crate::error::{AppError, Notice};
use crate::project::{Library, Outcome, Project};
use crate::views::{Assembled, DryRun, FindingRow, UsedFragment};
use crate::Flags;

/// What `run --dry-run` is asked.
#[derive(Clone, Debug, Default)]
pub struct RunRequest {
    pub agent: String,
    pub profile: String,
    pub fragments: Vec<String>,
    pub tags: Vec<String>,
    /// `--engine`: the engine to drive instead of the agent's.
    pub engine: String,
    /// An `--engine` was named though `engine` is empty: one this build
    /// does not drive, planned on the agent's own engine (ruling 73d). With
    /// no agent configured, as for `engine`, none is bound.
    pub engine_named: bool,
    pub prompt: String,
    /// `--command <name>`: the saved command whose body is the prompt.
    pub saved_command: String,
    pub workspace: String,
    /// `--no-context` (owner OD-38): nothing ctxloom assembles reaches the
    /// engine (no profile, fragment, premise index or companion guidance)
    /// and no MCP server, ctxloom's own included; the run's hooks, and the
    /// engine's own setup (its session home, credential and the agent's
    /// permissions), stay.
    pub no_context: bool,
}

/// What `context assemble` is asked.
#[derive(Clone, Debug)]
pub struct AssembleRequest {
    pub profiles: Vec<String>,
    pub fragments: Vec<String>,
    pub tags: Vec<String>,
    /// Where the assembly goes (s3-Q5), which words the premise index
    /// ending the context; none, the index is not rendered (E2, owner
    /// 2026-11-17: the daemon answers it as data, `Assembled::premised`,
    /// and the driving edge renders it).
    pub surface: Option<library::premise::Surface>,
}

/// Nothing asked, at rest: the index rendered for the CLI.
impl Default for AssembleRequest {
    fn default() -> AssembleRequest {
        AssembleRequest {
            profiles: Vec::new(),
            fragments: Vec::new(),
            tags: Vec::new(),
            surface: Some(library::premise::Surface::AtRest),
        }
    }
}

/// A dry run: the plan, and the findings the startup gate refuses on.
pub struct Previewed {
    pub plan: DryRun,
    /// The fatal findings: with these, the plan is shown and the run refused.
    pub fatal: Vec<FindingRow>,
}

impl Library {
    /// `run --dry-run`.
    pub fn dry_run(&self, flags: &Flags, request: &RunRequest) -> Outcome<Previewed> {
        self.run(flags, |p| p.dry_run(request))
    }

    /// `context assemble`.
    pub fn assemble(&self, flags: &Flags, request: &AssembleRequest) -> Outcome<Assembled> {
        self.run(flags, |p| p.assemble(request))
    }
}

/// What a run is bound to.
struct Selection {
    agent: Option<Agent>,
    profiles: Vec<String>,
    fragments: Vec<String>,
    tags: Vec<String>,
}

/// The engine a launch is on, the agent's model, effort and runtime for it,
/// how the engine is run, and the agent's settings with their sources.
struct Launch {
    engine: String,
    model: String,
    effort: String,
    permissions: Option<String>,
    runtime: Option<String>,
    drive: Drive,
    settings: Option<crate::AgentSettings>,
}

impl Project {
    /// The workspace and runtime a launch settles on: the flag or the
    /// workspace default, else none; for the runtime the agent's own, else
    /// its engine's default, else the project's, else the host (never merged,
    /// never a fallback to the other container ownership).
    fn axes(&self, request: &RunRequest, runtime: Option<String>) -> (String, String) {
        let first = |declared: &str, default: String, otherwise: &str| {
            [declared.to_string(), default]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or_else(|| otherwise.to_string())
        };
        (
            first(&request.workspace, self.config.text("workspace"), "none"),
            first(
                runtime.as_deref().unwrap_or(""),
                self.config.text("runtime"),
                "host",
            ),
        )
    }

    /// The prompt: the one given, else the saved command's body.
    fn prompt_of(&self, request: &RunRequest) -> Result<String, AppError> {
        if !request.prompt.is_empty() || request.saved_command.is_empty() {
            return Ok(request.prompt.clone());
        }
        let found = self
            .catalog
            .read_command(&request.saved_command)
            .ok()
            .and_then(|found| found.into_iter().next())
            .ok_or_else(|| AppError::SavedCommand {
                name: request.saved_command.clone(),
            })?;
        Ok(found.content)
    }

    /// The profiles, fragments and tags a run takes: the agent's binding, the
    /// hand-assembled flags, none for `--engine` where no agent is
    /// configured, or the default agent's binding.
    fn selection(&self, request: &RunRequest) -> Result<Selection, AppError> {
        if !request.agent.is_empty() {
            return self.binding(&request.agent);
        }
        let by_hand = !request.profile.is_empty()
            || !request.fragments.is_empty()
            || !request.tags.is_empty();
        if by_hand {
            return Ok(Selection {
                agent: None,
                profiles: if request.profile.is_empty() {
                    Vec::new()
                } else {
                    vec![request.profile.clone()]
                },
                fragments: request.fragments.clone(),
                tags: request.tags.clone(),
            });
        }
        // `--engine X` runs that engine with its defaults, no agent named:
        // with no agent configured there is none to bind, and the engine is
        // judged next (ruling 73's order), never refused for want of one.
        let named = !request.engine.is_empty() || request.engine_named;
        if named && self.config.agents().is_empty() && !self.no_project() {
            return Ok(Selection {
                agent: None,
                profiles: Vec::new(),
                fragments: Vec::new(),
                tags: Vec::new(),
            });
        }
        self.binding(&self.config.default_agent())
    }

    /// What a run with no context is bound to (OD-38): the agent asked
    /// for, else the default agent where there is one, else none (the
    /// default engine); never a profile, fragment or tag, and one asked for
    /// beside it is refused.
    fn contextless(&self, request: &RunRequest) -> Result<Selection, AppError> {
        let other = if !request.profile.is_empty() {
            Some("--profile")
        } else if !request.fragments.is_empty() {
            Some("--fragment")
        } else if !request.tags.is_empty() {
            Some("--tag")
        } else {
            None
        };
        if let Some(other) = other {
            return Err(AppError::NoContextExclusive {
                other: other.to_string(),
            });
        }
        let agent = if request.agent.is_empty() {
            self.config.agent(&self.config.default_agent())
        } else {
            self.binding(&request.agent)?.agent
        };
        Ok(Selection {
            agent,
            profiles: Vec::new(),
            fragments: Vec::new(),
            tags: Vec::new(),
        })
    }

    fn binding(&self, name: &str) -> Result<Selection, AppError> {
        match self.config.agent(name) {
            Some(agent) => Ok(Selection {
                profiles: agent.profiles.clone(),
                agent: Some(agent),
                fragments: Vec::new(),
                tags: Vec::new(),
            }),
            None if self.flags.degraded && name == self.config.default_agent() => Ok(Selection {
                agent: None,
                profiles: Vec::new(),
                fragments: Vec::new(),
                tags: Vec::new(),
            }),
            None if !name.is_empty() => Err(AppError::LaunchNoAgent {
                name: name.to_string(),
                known: self.known_agents(),
            }),
            None => Err(self.no_default_agent()),
        }
    }

    /// The agents the project defines, sorted, comma separated; `none` where
    /// it defines none.
    fn known_agents(&self) -> String {
        let agents = self.config.agents();
        let names: Vec<&str> = agents.iter().map(|agent| agent.name.as_str()).collect();
        if names.is_empty() {
            "none".to_string()
        } else {
            names.join(", ")
        }
    }

    fn no_default_agent(&self) -> AppError {
        if self.no_project() {
            AppError::LaunchNoProject
        } else if !self.config.agents().is_empty() {
            AppError::LaunchNoDefault
        } else {
            AppError::LaunchNoAgents
        }
    }

    /// The selection of `set` and the caller's asks, assembled. Whether the
    /// premised fragments load or are indexed follows `config.premised`; the
    /// index is worded for `surface` (s3-Q5).
    pub(crate) fn assemble_set(
        &mut self,
        set: &[ResolvedProfile],
        fragments: &[String],
        tags: &[String],
        surface: Option<Surface>,
        findings: &mut Vec<Finding>,
    ) -> Package {
        let request = SelectRequest {
            fragments: fragments.to_vec(),
            tags: tags.to_vec(),
        };
        let selection = compose::select(set, &self.catalog, &request, findings);
        let options = Options {
            prefer_distilled: self.config.prefers_distilled(),
            premised: self.config.premised(),
            surface,
        };
        // The registered companions' fragments follow the selected ones, and
        // are read from a catalog that holds their loadouts.
        let catalog = self.catalog_with_companions();
        let selection = compose::with_companion_asks(selection, &catalog);
        let package = compose::assemble(&catalog, &selection, &options);
        findings.extend(package.findings.iter().cloned());
        package
    }

    /// The engine a launch is on and how, with or without an agent.
    fn launch_of(
        &mut self,
        request: &RunRequest,
        agent: Option<&Agent>,
    ) -> Result<Launch, AppError> {
        // An agent's engine, model, effort and permissions are its own; a
        // launch with no agent takes the default engine and passes none of them.
        // `--engine` runs the agent on that engine, with its block for it
        // (owner ruling 57); its runtime and env are kept.
        match agent {
            Some(agent) => {
                let effective = if request.engine.is_empty() {
                    self.effective_of(agent)?
                } else {
                    engines::effective_on(&self.config.value, &agent.name, &request.engine)
                        .map_err(engine_error)?
                };
                // The isolation rule: an agent's runtime stands exactly, and a
                // launch it makes less contained than the lower layers would
                // have is never silent.
                if let Some(notice) = runtime_notice(&effective) {
                    self.notices.push(notice);
                }
                // The engine's own permissions document, as written: passed
                // on verbatim and never checked (owner rulings 135, 137).
                let permissions = effective
                    .permissions
                    .as_ref()
                    .map(|document| crate::json::document_text(&document.value));
                // What the engine says of the plan, said as the runtime's
                // notice is (owner ruling 168): never a refusal.
                let planned = run_ports::Planned {
                    agent: agent.name.clone(),
                    model: effective
                        .model
                        .as_ref()
                        .map(|m| m.value.clone())
                        .unwrap_or_default(),
                    effort: effective
                        .effort
                        .as_ref()
                        .map(|e| e.value.clone())
                        .unwrap_or_default(),
                    permissions: permissions.clone(),
                    ..run_ports::Planned::default()
                };
                self.notices
                    .extend(advice_of(&self.engines, &effective.engine.value, &planned));
                let drive = Drive::from(&effective);
                let settings = crate::engine_noun::settings_of(&effective);
                Ok(Launch {
                    engine: effective.engine.value,
                    model: effective.model.map(|m| m.value).unwrap_or_default(),
                    effort: effective.effort.map(|e| e.value).unwrap_or_default(),
                    permissions,
                    runtime: Some(effective.runtime.value),
                    drive,
                    settings: Some(settings),
                })
            }
            None => {
                // A launch with no agent: the engine asked for, else the
                // default, on its own block.
                let engine = if request.engine.is_empty() {
                    engines::DEFAULT_ENGINE.to_string()
                } else {
                    request.engine.clone()
                };
                let drive =
                    engines::engine_drive(&self.config.value, &engine).map_err(engine_error)?;
                // A run that NAMES an engine and no agent says what every
                // agent of that engine shares: the engine block's own
                // settings, each with the layer that said it (owner ruling
                // 2026-11-27: a dry run says the environment's names and
                // where they come from). A run that names neither has none.
                let settings = (!request.engine.is_empty())
                    .then(|| engines::engine_settings(&self.config.value, &engine).ok())
                    .flatten()
                    .map(|shared| crate::engine_noun::settings_of(&shared));
                Ok(Launch {
                    engine,
                    model: String::new(),
                    effort: String::new(),
                    permissions: None,
                    runtime: None,
                    drive,
                    settings,
                })
            }
        }
    }

    /// The project's `.env` for the templates `entries` hold: held back where
    /// the project is not trusted (the file is not opened, and nothing of it
    /// is said); else, whether or not any template reads it, the text is
    /// scanned for a seal key it names (a notice, the file is no key source)
    /// and the entries those templates name are kept (the rest of the file
    /// never leaves the plan). An unreadable line is said by its number, never
    /// its text.
    fn dotenv_of(&mut self, entries: &[env_template::Entry]) -> run_ports::ProjectDotenv {
        let reads = entries.iter().any(|e| e.template.reads_dotenv());
        // An `env:` reference the caller's own environment satisfies reads
        // nothing of the file: only a name it does not hold needs it.
        let held = |name: &str| self.environ.iter().any(|(k, v)| k == name && !v.is_empty());
        let wanted: std::collections::BTreeSet<String> = entries
            .iter()
            .flat_map(|e| {
                e.template.parts().iter().filter_map(|part| match part {
                    env_template::Part::Ref {
                        source: env_template::Source::Dotenv,
                        name,
                        ..
                    } => Some(name.clone()),
                    env_template::Part::Ref {
                        source: env_template::Source::Env,
                        name,
                        ..
                    } if !held(name) => Some(name.clone()),
                    _ => None,
                })
            })
            .collect();
        // Untrusted, the file is not opened: only whether there is one is
        // asked, so a run with none says its reference is unset and not that
        // a file was held back. A run no template reads it for asks nothing.
        if !self.flags.trusted {
            if !reads || wanted.is_empty() {
                return run_ports::ProjectDotenv::Absent;
            }
            return match self.files.project_dotenv(false) {
                ctxloom_ports::ProjectDotenvText::Withheld => run_ports::ProjectDotenv::HeldBack,
                _ => run_ports::ProjectDotenv::Absent,
            };
        }
        let ctxloom_ports::ProjectDotenvText::Text(text) = self.files.project_dotenv(true) else {
            return run_ports::ProjectDotenv::Absent;
        };
        for variable in run_ports::seal_key_names_in(&text) {
            self.notices
                .push(Notice::DotenvSealKey(run_ports::DotenvSealKeyIgnored {
                    variable: variable.to_string(),
                }));
        }
        if !reads || wanted.is_empty() {
            return run_ports::ProjectDotenv::Absent;
        }
        let parsed = env_template::dotenv::parse(&text);
        if !parsed.skipped.is_empty() {
            let lines = parsed
                .skipped
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            self.notices.push(Notice::text(format!(
                "the project's .env has lines it could not read (line {lines}); they were skipped"
            )));
        }
        let read = parsed
            .entries
            .into_iter()
            .filter(|(name, _)| wanted.contains(name))
            .collect();
        run_ports::ProjectDotenv::Read(read)
    }

    /// ctxloom's own MCP server keeps its name in every session (OD-6): a
    /// server `surfaces` carries of that name is shadowed, and said.
    fn say_shadowed(&mut self, surfaces: &surface_ports::Inputs) {
        for server in &surfaces.mcp {
            if server.name == surface_ports::CTXLOOM_SERVER {
                self.notices.push(Notice::McpServerShadowed {
                    name: server.name.clone(),
                });
            }
        }
    }

    pub(crate) fn dry_run(&mut self, request: &RunRequest) -> Result<Previewed, AppError> {
        if !request.agent.is_empty() {
            let other = if !request.profile.is_empty() {
                Some("profile")
            } else if !request.fragments.is_empty() {
                Some("fragment")
            } else if !request.tags.is_empty() {
                Some("tag")
            } else {
                None
            };
            if let Some(other) = other {
                return Err(AppError::AgentExclusive {
                    other: other.to_string(),
                });
            }
        }
        if !matches!(request.workspace.as_str(), "" | "none" | "worktree") {
            return Err(AppError::Workspace {
                value: request.workspace.clone(),
            });
        }
        if !request.engine.is_empty()
            && !crate::engine_noun::listed().contains(&request.engine.as_str())
        {
            return Err(AppError::UnknownEngine {
                engine: request.engine.clone(),
                known: crate::engine_noun::listed().join(", "),
            });
        }
        let prompt = self.prompt_of(request)?;
        let mut findings = Vec::new();
        let (selection, package) = self.selected(request, &mut findings)?;
        let Launch {
            engine,
            model,
            effort,
            permissions,
            runtime,
            drive,
            settings,
        } = self.launch_of(request, selection.agent.as_ref())?;
        self.notices.extend(host_notice(
            &drive,
            &engine,
            selection.agent.as_ref(),
            settings.as_ref(),
        ));
        let degraded = self.flags.degraded;
        // Each finding is said once: a fatal one by the refusal that lists
        // it, any other as a warning.
        for finding in library::findings::said(&findings) {
            if degraded || finding.class != Class::Fail {
                self.notices.push(Notice::finding(finding));
            }
        }
        let rows: Vec<FindingRow> = findings
            .iter()
            .filter(|f| f.class == Class::Fail)
            .map(|f| FindingRow {
                kind: f.kind.clone(),
                text: f.text.clone(),
                remedy: f.remedy.clone(),
                fatal: !degraded,
            })
            .collect();
        let fatal = rows.iter().filter(|r| r.fatal).cloned().collect();
        let surfaces = self.surfaces_of(request, &selection, &package);
        self.say_shadowed(&surfaces);
        let settings_agent = selection
            .agent
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let untrusted = read_by_launch(&self.config.held_back, &engine, &settings_agent);
        let dotenv = self.dotenv_of(&drive.env);
        let plan = DryRun {
            agent: request.agent.clone(),
            workspace: request.workspace.clone(),
            runtime: selection
                .agent
                .as_ref()
                .map(|a| a.runtime.clone())
                .unwrap_or_default(),
            engine,
            profiles: package.selection.profiles.clone(),
            fragments: package.loaded.clone(),
            tokens: tokens::estimate(&package.context) as u64,
            context: package.context,
            prompt,
            findings: rows,
            axes: self.axes(request, runtime),
            model,
            effort,
            permissions,
            drive,
            settings,
            settings_agent,
            surfaces,
            untrusted,
            dotenv,
        };
        Ok(Previewed { plan, fatal })
    }

    /// What a run is bound to, and the package it composes. No context
    /// (OD-38) composes nothing, not even the companions' guidance or the
    /// premise index.
    fn selected(
        &mut self,
        request: &RunRequest,
        findings: &mut Vec<Finding>,
    ) -> Result<(Selection, Package), AppError> {
        if request.no_context {
            return Ok((self.contextless(request)?, Package::default()));
        }
        let selection = self.selection(request)?;
        // The plan's context rides the launch, where ctxloom's server is
        // offered (s3-Q5).
        let package = self.compose(&selection, Some(Surface::Launch), findings)?;
        Ok((selection, package))
    }

    /// What the launch carries besides its context. No context carries no
    /// surface of the profiles' either, and no MCP server at all (OD-38: a
    /// server's instructions are context); the statusline is the engine's
    /// own setup and stays as configured.
    fn surfaces_of(
        &mut self,
        request: &RunRequest,
        selection: &Selection,
        package: &Package,
    ) -> surface_ports::Inputs {
        if request.no_context {
            return surface_ports::Inputs {
                statusline: self.config.statusline(),
                no_context: true,
                ..surface_ports::Inputs::default()
            };
        }
        self.launch_surfaces(&selection.profiles, &package.selection)
    }

    /// The package of a selection: profiles resolved, the bundles they name
    /// checked, fragments selected and assembled; a selection that asked for
    /// fragments or tags and got none is refused.
    fn compose(
        &mut self,
        selection: &Selection,
        surface: Option<Surface>,
        findings: &mut Vec<Finding>,
    ) -> Result<Package, AppError> {
        if selection.profiles.is_empty()
            && selection.fragments.is_empty()
            && selection.tags.is_empty()
            && self
                .catalog_with_companions()
                .companion_fragments()
                .is_empty()
        {
            // Nothing selected and no companion to add to it. (With one, the
            // assembly goes on: Go assembles the companions' fragments
            // whatever the selection.)
            return Ok(Package::default());
        }
        let set = self.resolve_profiles(&selection.profiles, findings)?;
        self.served(&set, findings);
        let package = self.assemble_set(
            &set,
            &selection.fragments,
            &selection.tags,
            surface,
            findings,
        );
        refuse_empty(selection, &package)?;
        self.say_stale(&package);
        Ok(package)
    }

    /// Each fragment `package` delivered as its original because its
    /// distilled form is stale, said (T30, S51): judged at this use, so a
    /// dry run, a launch and `context assemble` say it alike.
    pub(crate) fn say_stale(&mut self, package: &Package) {
        for delivered in package.fragments.iter().filter(|d| d.stale) {
            self.notices.push(Notice::StaleDistilled {
                kind: "fragment".to_string(),
                reference: delivered.reference.clone(),
            });
        }
    }

    fn assemble(&mut self, request: &AssembleRequest) -> Result<Assembled, AppError> {
        let selection = Selection {
            agent: None,
            profiles: request.profiles.clone(),
            fragments: request.fragments.clone(),
            tags: request.tags.clone(),
        };
        let mut findings = Vec::new();
        let by_default = selection.profiles.is_empty()
            && selection.fragments.is_empty()
            && selection.tags.is_empty();
        let selection = if by_default {
            Selection {
                profiles: self.config.default_agent_profiles(),
                ..selection
            }
        } else {
            selection
        };
        let package = self.compose(&selection, request.surface, &mut findings)?;
        for finding in library::findings::said(&findings) {
            self.notices.push(Notice::finding(finding));
        }
        let missing_fragments = package
            .selection
            .explicit
            .iter()
            .filter(|asked| !package.loaded.contains(asked))
            .cloned()
            .collect();
        // Where each profile and fragment is (OD-40): a profile by the key
        // its ask resolved to, a fragment by the reference it loaded by.
        let profiles_located = package
            .selection
            .profiles
            .iter()
            .map(|ask| {
                let key = library::profile::canonical_key(&self.spelled_out(ask)).ok()?;
                self.locate(&key)
            })
            .collect();
        let used = package
            .loaded
            .iter()
            .map(|reference| UsedFragment {
                located: self.locate(reference),
                distilled: package
                    .fragments
                    .iter()
                    .any(|d| d.reference == *reference && d.distilled),
            })
            .collect();
        Ok(Assembled {
            profiles: package.selection.profiles.clone(),
            context: package.context.clone(),
            fragments_loaded: package.loaded.clone(),
            missing_fragments,
            missing_tags: package.selection.missing_tags.clone(),
            profiles_located,
            used,
            tokens: tokens::estimate(&package.context) as u64,
            premised: library::compose::index_of(&package.premised),
        })
    }
}

/// An explicit selection that matched nothing is refused: asked for fragments
/// by name or tag and would get none.
fn refuse_empty(selection: &Selection, package: &Package) -> Result<(), AppError> {
    let missing: Vec<&String> = package
        .selection
        .explicit
        .iter()
        .filter(|asked| !package.loaded.contains(asked))
        .collect();
    if !selection.fragments.is_empty() && missing.len() == selection.fragments.len() {
        return Err(AppError::NoFragments {
            detail: format!(
                "requested fragments not found: {}",
                missing
                    .iter()
                    .map(|m| m.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    let missing_tags = &package.selection.missing_tags;
    if !selection.tags.is_empty() && missing_tags.len() == selection.tags.len() {
        return Err(AppError::NoFragments {
            detail: format!("no fragment matches tag(s): {}", missing_tags.join(", ")),
        });
    }
    Ok(())
}

/// What the engine named `engine`, of `engines`, says of `planned`, as
/// notices; an engine not among them says nothing.
fn advice_of(
    engines: &[std::sync::Arc<dyn run_ports::Engine>],
    engine: &str,
    planned: &run_ports::Planned,
) -> Vec<Notice> {
    engines
        .iter()
        .filter(|candidate| candidate.name() == engine)
        .flat_map(|candidate| candidate.advise(planned))
        .map(Notice::Engine)
        .collect()
}

/// A launch on the user's own engine setup is never silent (j002200): a
/// session home is a relocation, not confinement, and `host` gives up even
/// that. Said from the plan, so a dry run and a launch alike, naming the
/// place that said it: the agent's own key, else its engine block's (owner
/// ruling of 2026-11-13).
fn host_notice(
    drive: &Drive,
    engine: &str,
    agent: Option<&Agent>,
    settings: Option<&crate::AgentSettings>,
) -> Option<Notice> {
    if drive.session_home != "host" {
        return None;
    }
    let place = match (agent, settings) {
        (Some(agent), Some(settings)) if settings.session_home.source == "agent" => {
            format!("agents.{}", agent.name)
        }
        _ => format!("engines.{engine}"),
    };
    Some(Notice::SessionHomeHost {
        engine: engine.to_string(),
        place,
    })
}

/// The notice for a runtime the agent chose that is not the one the lower
/// layers gave: a runtime replaced by one lower in isolation-axes' order
/// weakens isolation. A stronger runtime needs no word.
fn runtime_notice(effective: &Effective) -> Option<Notice> {
    let engines::Override::Replaced { replaced, change } = &effective.runtime_override else {
        return None;
    };
    let from = match replaced.source {
        engines::Source::Engine => format!("engines.{}.runtime", effective.engine.value),
        _ => "runtime".to_string(),
    };
    let (what, remedy) = match change {
        engines::Change::Strengthens => return None,
        engines::Change::Weakens => (
            "weakens isolation",
            format!(
                "remove `runtime` from agent {} to keep {}",
                effective.agent, replaced.value
            ),
        ),
    };
    Some(Notice::Finding {
        text: format!(
            "runtime {} replaces {from} {}: {what}",
            effective.runtime.value, replaced.value
        ),
        remedy,
    })
}

/// Of the settings an untrusted project held back (`held`), the ones a
/// launch on `engine` for the agent `agent` reads (owner Q8): its engine's
/// block and its agent's; another engine's or agent's refuses nothing.
/// Sorted, each once.
fn read_by_launch(held: &[String], engine: &str, agent: &str) -> Vec<String> {
    let engine_block = format!("engines.{engine}.");
    let agent_block = format!("agents.{agent}.");
    let mut read: Vec<String> = held
        .iter()
        .filter(|path| {
            path.starts_with(&engine_block) || (!agent.is_empty() && path.starts_with(&agent_block))
        })
        .cloned()
        .collect();
    read.sort();
    read.dedup();
    read
}

#[cfg(test)]
#[path = "run.test.rs"]
mod tests;
