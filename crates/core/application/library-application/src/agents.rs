//! `agent list|show`, `companion list` and `mcp server list|show`.

use std::collections::{BTreeMap, BTreeSet};

use coded_diagnostic::Diagnostic;
use library::config::engines::{self, Effective, EngineError};
use library::model::McpServer;
use library::premise::Surface;
use library::profile::ResolvedProfile;

use crate::config::{mcp_row, Agent};
use crate::error::AppError;
use crate::project::{Library, Outcome, Project};
use crate::views::{
    AgentRow, AgentShow, CompanionRow, McpList, McpListRow, McpRow, McpShow, Requirement,
    RequirementSource, ResolvedAgent,
};
use client_args::Flags;

/// Commands the container image stages itself (and so are not required of
/// the host).
const STAGED: [&str; 4] = ["ctxloom", "ltk", "taskloom", "reprise"];

impl Library {
    /// `agent list`.
    pub fn agent_list(&self, flags: &Flags) -> Outcome<Vec<AgentRow>> {
        self.run(flags, |p| {
            Ok(p.config.agents().iter().map(Agent::row).collect())
        })
    }

    /// The agent the config names for `function` (`infrastructure.<function>`);
    /// none where it names none, and the function is then off.
    pub fn infrastructure_agent(
        &self,
        flags: &Flags,
        function: crate::Function,
    ) -> Outcome<Option<AgentRow>> {
        self.run(flags, |p| {
            Ok(p.config
                .infrastructure(function)
                .and_then(|name| p.config.agent(&name))
                .map(|agent| agent.row()))
        })
    }

    /// `agent show <name>`; `say` words a diagnostic.
    pub fn agent_show(
        &self,
        flags: &Flags,
        name: &str,
        say: &dyn Fn(&dyn Diagnostic) -> String,
    ) -> Outcome<AgentShow> {
        self.run(flags, |p| p.agent_show(name, say))
    }

    /// The engine a bare command means: the default agent's, else the
    /// engine the project's agents are bound to first, else the default.
    pub fn default_engine(&self, flags: &Flags) -> Outcome<String> {
        self.run(flags, |p| {
            let default = p.config.agent(&p.config.default_agent());
            match default {
                Some(agent) => Ok(p.effective_of(&agent)?.engine.value),
                None => Ok(p.config.configured_engines().remove(0)),
            }
        })
    }

    /// The image base of the agent containers (`runtime.<container>.base`):
    /// `ctxloom`, `devcontainer` or an image ref, or none where the project
    /// does not say. The container variant read is the project's own
    /// `runtime.use` when that is one, else the first that says a base.
    pub fn image_base(&self, flags: &Flags) -> Outcome<Option<String>> {
        self.run(flags, |p| Ok(p.image_base()))
    }

    /// `companion list`.
    pub fn companion_list(&self, flags: &Flags) -> Outcome<Vec<CompanionRow>> {
        self.run(flags, |p| Ok(p.companion_list()))
    }

    /// `mcp server list`.
    pub fn mcp_list(&self, flags: &Flags) -> Outcome<McpList> {
        self.run(flags, |p| Ok(p.mcp_list()))
    }

    /// `bundle mcp-server show <name>`, or `<bundle>#mcp/<name>` (`bundle`
    /// named: that bundle's own server, whether or not the project registers it).
    pub fn mcp_show(&self, flags: &Flags, name: &str, bundle: &str) -> Outcome<McpShow> {
        self.run(flags, |p| p.mcp_show(name, bundle))
    }
}

/// A server a bundle ships and where from.
pub(crate) struct Served {
    pub server: McpServer,
    /// The canonical reference of the shipping bundle.
    pub source: String,
    /// The shipping bundle's name in the tree: the key of its secrets overlay.
    pub bundle: String,
}

impl Project {
    /// The registered companions, each with its program, whether that is on
    /// the `PATH` of the probe site (D1), and its state. Only that is
    /// checked: a companion is never run to list it.
    fn companion_list(&self) -> Vec<CompanionRow> {
        self.config
            .companions()
            .into_iter()
            .map(|companion| {
                let program = companion.program();
                CompanionRow {
                    exists: self
                        .companions
                        .as_ref()
                        .is_some_and(|probe| probe.find(&program, &self.probe_site).is_some()),
                    program,
                    name: companion.name,
                    state: companion.state,
                }
            })
            .collect()
    }

    /// The servers the profiles' whole bundles ship, a name claimed by two
    /// different bundles withheld from the second; those the profiles
    /// exclude left out. A bundle that cannot be read is a finding; an
    /// item-scoped reference (`<bundle>#fragments/<f>`) ships none and is
    /// none (`ResolvedProfile::whole_bundles`).
    pub(crate) fn served(
        &self,
        set: &[ResolvedProfile],
        findings: &mut Vec<library::findings::Finding>,
    ) -> BTreeMap<String, Served> {
        self.served_from(&self.catalog, set, findings)
    }

    /// As [`Self::served`], from `catalog`: the companions it holds claim
    /// their servers first (Go's `ResolveBundleMCPServersFor`), so a profile
    /// bundle declaring a name a companion holds is the contest's loser.
    pub(crate) fn served_from(
        &self,
        catalog: &library::catalog::Catalog,
        set: &[ResolvedProfile],
        findings: &mut Vec<library::findings::Finding>,
    ) -> BTreeMap<String, Served> {
        // A mask names a server as `<bundle>#mcp/<name>`, the bundle in its
        // canonical spelling; a bare name withholds it from every bundle.
        let excluded: BTreeSet<String> = set
            .iter()
            .flat_map(|p| &p.exclude_mcp)
            .map(|mask| match mask.split_once("#mcp/") {
                Some((bundle, name)) => format!("{}#mcp/{name}", canonical_bundle(bundle)),
                None => mask.clone(),
            })
            .collect();
        let mut out: BTreeMap<String, Served> = BTreeMap::new();
        let mut note = |finding: library::findings::Finding| {
            if !findings.contains(&finding) {
                findings.push(finding);
            }
        };
        let companions = catalog.companion_entries();
        let profile_bundles = set
            .iter()
            .flat_map(ResolvedProfile::whole_bundles)
            .map(|reference| (reference.as_str(), catalog.lookup(reference)));
        let companions = companions
            .into_iter()
            .map(|(_, entry)| (entry.name.as_str(), Ok(entry)));
        for (reference, entry) in companions.chain(profile_bundles) {
            let Ok(entry) = entry else {
                note(
                    library::findings::Finding::fail(
                        "bundle",
                        &library::findings::Found::BundleNotLoaded {
                            reference: reference.to_string(),
                        },
                    )
                    .about(reference),
                );
                continue;
            };
            let source = catalog.source_of(entry);
            for (name, server) in &entry.bundle.mcp {
                if excluded.contains(name.as_str())
                    || excluded.contains(&format!("{}#mcp/{name}", canonical_bundle(reference)))
                {
                    continue;
                }
                match out.get(name) {
                    Some(held) if held.source != source => {
                        note(contest(name, &held.source, &source))
                    }
                    Some(_) => {}
                    None => {
                        out.insert(
                            name.clone(),
                            Served {
                                server: server.clone(),
                                source: source.clone(),
                                bundle: entry.name.clone(),
                            },
                        );
                    }
                }
            }
        }
        out
    }

    /// The servers of the default agent's profiles, as the project registers them.
    pub(crate) fn registered(&self) -> BTreeMap<String, Served> {
        let mut findings = Vec::new();
        let names = self.config.default_agent_profiles();
        let set = self
            .resolve_profiles(&names, &mut findings)
            .unwrap_or_default();
        self.served(&set, &mut findings)
    }

    fn mcp_list(&self) -> McpList {
        let mut servers: Vec<McpListRow> = self
            .registered()
            .into_iter()
            .map(|(name, s)| McpListRow {
                name,
                command: s.server.command,
                args: s.server.args,
                url: s.server.url,
                served_by: s.server.served_by,
                source: s.source,
            })
            .collect();
        servers.sort_by_key(|row| row.name.to_lowercase());
        McpList { servers }
    }

    fn mcp_show(&self, name: &str, bundle: &str) -> Result<McpShow, AppError> {
        let found = if bundle.is_empty() {
            self.registered().remove(name)
        } else {
            let entry = self.bundle(bundle)?;
            entry.bundle.mcp.get(name).map(|server| Served {
                server: server.clone(),
                source: self.catalog.source_of(entry),
                bundle: entry.name.clone(),
            })
        };
        let Some(found) = found else {
            return Err(AppError::McpNotFound {
                name: name.to_string(),
            });
        };
        let entries: Vec<McpRow> = vec![mcp_row(name, &found.server, &found.source)];
        Ok(McpShow {
            name: name.to_string(),
            found: true,
            entries,
        })
    }

    /// What `agent` launches with: its engine, model, effort, permissions,
    /// runtime, env and the engine block's shared settings, each with the
    /// layer that said it.
    pub(crate) fn effective_of(&self, agent: &Agent) -> Result<Effective, AppError> {
        engines::effective(&self.config.evaluated, &agent.name).map_err(engine_error)
    }

    fn agent_show(
        &mut self,
        name: &str,
        say: &dyn Fn(&dyn Diagnostic) -> String,
    ) -> Result<AgentShow, AppError> {
        let Some(agent) = self.config.agent(name) else {
            return Err(AppError::AgentNotFound {
                name: name.to_string(),
            });
        };
        let definition = agent.row();
        let engine = crate::losses::engine_or_default(&agent.engine);
        let not_carried = self.losses_on(&agent.profiles, &engine);
        match self.resolve_agent(&agent) {
            Ok((resolved, requirements, requirements_error)) => Ok(AgentShow {
                definition,
                resolved: Some(resolved),
                resolution_error: String::new(),
                requirements,
                requirements_error,
                not_carried,
            }),
            Err(error) => Ok(AgentShow {
                definition,
                resolved: None,
                resolution_error: format!("agent {name:?}: {}", why(&error, say)),
                requirements: Vec::new(),
                requirements_error: String::new(),
                not_carried,
            }),
        }
    }

    /// The engine and context an agent resolves to, and what it requires.
    fn resolve_agent(
        &mut self,
        agent: &Agent,
    ) -> Result<(ResolvedAgent, Vec<Requirement>, String), AppError> {
        let mut findings = Vec::new();
        let names = if agent.profiles.is_empty() {
            self.config.default_agent_profiles()
        } else {
            agent.profiles.clone()
        };
        let set = self.resolve_profiles(&names, &mut findings)?;
        let assembled = self.assemble_set(&set, &[], &[], Some(Surface::AtRest), &mut findings);
        let effective = self.effective_of(agent)?;
        let resolved = ResolvedAgent {
            name: agent.name.clone(),
            profiles: agent.profiles.clone(),
            engine: effective.engine.value.clone(),
            settings: crate::engine_noun::settings_of(&effective),
            context: assembled.context.clone(),
            fragments: assembled.loaded.clone(),
            driving: agent.driving.clone(),
            command: effective.command.value.clone(),
        };
        let (requirements, requirements_error) = self.requirements(&set);
        Ok((resolved, requirements, requirements_error))
    }

    /// The commands an agent needs on its PATH and who asks for each.
    fn requirements(&self, set: &[ResolvedProfile]) -> (Vec<Requirement>, String) {
        let mut found: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
        for profile in set {
            for reference in profile.whole_bundles() {
                match self.catalog.lookup(reference) {
                    Ok(entry) => {
                        for command in &entry.bundle.requires_commands {
                            found
                                .entry(command.clone())
                                .or_default()
                                .insert(("bundle".to_string(), reference.clone()));
                        }
                    }
                    Err(_) => {
                        return (
                            Vec::new(),
                            format!(
                                "reading bundle {reference} for its requirements: bundle not found: {reference}"
                            ),
                        )
                    }
                }
            }
        }
        for (name, served) in self.served(set, &mut Vec::new()) {
            if !served.server.url.is_empty() || !served.server.served_by.is_empty() {
                continue;
            }
            let Some(first) = served.server.command.split_whitespace().next() else {
                continue;
            };
            if STAGED.contains(&first) {
                continue;
            }
            found
                .entry(first.to_string())
                .or_default()
                .insert(("mcp".to_string(), name));
        }
        let requirements = found
            .into_iter()
            .map(|(command, sources)| Requirement {
                command,
                sources: sources
                    .into_iter()
                    .map(|(kind, reference)| RequirementSource { kind, reference })
                    .collect(),
            })
            .collect();
        (requirements, String::new())
    }
}

/// Why an agent did not resolve, in the words Go gives.
fn why(error: &AppError, say: &dyn Fn(&dyn Diagnostic) -> String) -> String {
    match error {
        AppError::Compose { profile, cause } => {
            format!(
                "compose profiles: profile {profile}: {}",
                say(cause.as_ref())
            )
        }
        other => say(other),
    }
}

/// A server name two different bundles declare: the second is withheld.
fn contest(name: &str, first: &str, second: &str) -> library::findings::Finding {
    library::findings::Finding::fail(
        "bundle",
        &library::findings::Found::ServerNameClaimed {
            name: name.to_string(),
            first: first.to_string(),
            second: second.to_string(),
        },
    )
}

impl Project {
    /// See [`Library::image_base`].
    fn image_base(&self) -> Option<String> {
        use isolation_axes::Runtime;
        let evaluated = &self.config.evaluated;
        let chosen = evaluated
            .optional(&ply::path!("runtime.use"))
            .ok()
            .flatten()
            .map(|said| (*said).clone());
        let variants = Runtime::CONTAINER_WORDS
            .iter()
            .copied()
            .filter(|word| chosen.as_deref().is_none_or(|chosen| chosen == *word))
            .chain(Runtime::CONTAINER_WORDS);
        for variant in variants {
            let kind = evaluated
                .optional(&ply::path!("runtime.{variant}.base.use"))
                .ok()
                .flatten()
                .map(|said| (*said).clone());
            match kind.as_deref() {
                Some("image") => {
                    let at = ply::path!("runtime.{variant}.base.image.ref");
                    if let Ok(Some(reference)) = evaluated.optional(&at) {
                        return Some((*reference).clone());
                    }
                }
                Some(word) => return Some(word.to_string()),
                None => {}
            }
        }
        None
    }
}

/// An agent's settings that cannot be resolved, as the refusal that says why.
pub(crate) fn engine_error(error: EngineError) -> AppError {
    match error {
        EngineError::AgentNotFound { name } => AppError::AgentNotFound { name },
        EngineError::UnknownEngine { engine, known } => AppError::UnknownEngine {
            engine,
            known: known.join(", "),
        },
        EngineError::Setting { path, reason } => AppError::EngineAuth {
            engine: path,
            why: reason,
        },
        EngineError::Config(error) => AppError::cause(error),
    }
}

/// `reference` as the library spells a bundle canonically, so two spellings
/// of one bundle compare equal; as written where it is no reference.
fn canonical_bundle(reference: &str) -> String {
    library::refs::bundle_ref_and_version(reference)
        .map_or_else(|_| reference.to_string(), |(canonical, _)| canonical)
}
