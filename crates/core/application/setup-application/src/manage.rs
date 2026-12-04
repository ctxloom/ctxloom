//! `manage`: scaffolding the project, taking the harness back out, and
//! reporting what is wired (Go's `internal/adapters/cli/manage.go`).
//!
//! plan supersedes Go (8.2): `manage uninstall` is `materialize --release` at
//! the project's directory for every registered engine; only what the
//! ownership record says ctxloom wrote is removed.

use client_args::Flags;
use library::model::HOOK_EVENTS;
use library_application::PackageRequest;
use serde::Serialize;
use surface_ports::Kind;

use crate::{Done, Setup, SetupError};

/// What `manage uninstall` did.
#[derive(Clone, Debug, Serialize)]
pub struct UninstallReport {
    pub status: String,
    pub backends: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    pub note: String,
}

/// One engine's wiring.
#[derive(Clone, Debug, Serialize)]
pub struct BackendStatus {
    pub backend: String,
    pub settings_exists: bool,
    pub hooks_present: bool,
    /// Whether a launched session carries the engine's hooks itself (owner
    /// ruling 2026-11-12), so none at rest is not a hook missing.
    pub hooks_at_launch: bool,
    #[serde(rename = "statusline")]
    pub status_line: bool,
    pub mcp_present: bool,
}

/// A kind ctxloom has delivered, and whether the file still shows it.
#[derive(Clone, Debug, Serialize)]
pub struct SurfaceCurrency {
    pub route: String,
    pub backend: String,
    pub status: String,
}

/// What `doctor --check engine-wiring` shows.
#[derive(Clone, Debug, Serialize)]
pub struct CheckReport {
    pub work_dir: String,
    pub manage_statusline: bool,
    pub backends: Vec<BackendStatus>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub surfaces: Vec<SurfaceCurrency>,
}

/// One hook of `manage hooks list`.
#[derive(Clone, Debug, Serialize)]
pub struct HookRow {
    pub position: usize,
    /// Where the merge put it before any reorder.
    pub declared: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
    pub source_kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
}

/// One event of `manage hooks list`.
#[derive(Clone, Debug, Serialize)]
pub struct HooksEvent {
    pub event: String,
    pub hooks: Vec<HookRow>,
}

/// What `manage hooks list` shows.
#[derive(Clone, Debug, Serialize)]
pub struct HooksList {
    pub events: Vec<HooksEvent>,
}

impl Setup {
    /// `manage uninstall`: everything an at-rest delivery wrote into the
    /// project's directory, for every engine, and nothing else.
    pub fn uninstall(&self) -> Result<UninstallReport, SetupError> {
        let mut backends = Vec::new();
        let mut errors = Vec::new();
        for name in self.engines.names() {
            let mut failed = false;
            for kind in Kind::ALL {
                if let Err(e) = self.store.release(&self.project_dir, &name, kind, false) {
                    failed = true;
                    errors.push(format!(
                        "{name}: {}",
                        coded_diagnostic::Diagnostic::code(&e)
                    ));
                }
            }
            if !failed {
                backends.push(name);
            }
        }
        Ok(UninstallReport {
            status: if errors.is_empty() {
                "released"
            } else {
                "partial"
            }
            .to_string(),
            backends,
            errors,
            note: "The .ctxloom directory and its contents were left in place.".to_string(),
        })
    }

    /// `doctor --check engine-wiring`: what is wired, read off the engines' own files.
    pub fn check(&self, flags: &Flags) -> Result<Done<CheckReport>, SetupError> {
        let outcome = self.library.package(flags, &PackageRequest::default());
        let statusline = outcome.result.map(|p| p.statusline).unwrap_or(true);
        let mut backends = Vec::new();
        let mut surfaces = Vec::new();
        for name in self.engines.names() {
            let Some(engine) = self.engines.get(&name) else {
                continue;
            };
            let wiring = engine
                .wiring(self.store.as_ref(), &self.project_dir)
                .map_err(SetupError::cause)?;
            backends.push(BackendStatus {
                backend: name.clone(),
                settings_exists: wiring.settings_exists,
                hooks_present: wiring.hooks_present,
                hooks_at_launch: engine.rides_launch(surface_ports::Kind::Hooks),
                status_line: wiring.statusline,
                mcp_present: wiring.mcp_present,
            });
            let claimed = self
                .store
                .claimed(&self.project_dir, &name)
                .map_err(SetupError::cause)?;
            let stale = self.stale_kinds(&name, &claimed, flags);
            for kind in claimed {
                let word = if stale.contains(&kind.name().to_string()) {
                    "stale"
                } else {
                    "materialized"
                };
                surfaces.push(SurfaceCurrency {
                    route: kind.name().to_string(),
                    backend: name.clone(),
                    status: word.to_string(),
                });
            }
        }
        Ok(Done {
            value: CheckReport {
                work_dir: self.project_dir.clone(),
                manage_statusline: statusline,
                backends,
                surfaces,
            },
            notices: outcome.notices,
        })
    }

    /// The kinds of `engine` an export in the project's directory holds that
    /// are no longer what `materialize --yes` would write there now (the
    /// default agent's profiles, every kind it claimed): a dry run of that
    /// materialize, which writes nothing, says which would change (be
    /// written anew, or taken out for want of anything to carry). An export
    /// whose currency cannot be told (the plan refused) is named stale by
    /// nothing.
    fn stale_kinds(&self, engine: &str, claimed: &[Kind], flags: &Flags) -> Vec<String> {
        if claimed.is_empty() {
            return Vec::new();
        }
        let request = crate::MaterializeRequest {
            yes: true,
            engines: vec![engine.to_string()],
            surfaces: claimed
                .iter()
                .map(|kind| crate::SurfaceSpec {
                    kind: *kind,
                    dest: String::new(),
                })
                .collect(),
            dry_run: true,
            flags: flags.clone(),
            ..crate::MaterializeRequest::default()
        };
        self.materialize(&request)
            .map(|done| {
                done.value
                    .engines
                    .into_iter()
                    .flat_map(|outcome| outcome.wrote.into_iter().chain(outcome.released))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `manage hooks list`: the hooks that will fire, per event, in the order
    /// they fire in, with where each came from.
    pub fn hooks_list(
        &self,
        event: Option<&str>,
        profiles: &[String],
        flags: &Flags,
    ) -> Result<Done<HooksList>, SetupError> {
        if let Some(event) = event.filter(|e| !HOOK_EVENTS.contains(e)) {
            return Err(SetupError::UnknownEvent {
                event: event.to_string(),
                known: HOOK_EVENTS.join(", "),
            });
        }
        let outcome = self.library.package(
            flags,
            &PackageRequest {
                profiles: profiles.to_vec(),
            },
        );
        let package = outcome.result.map_err(SetupError::classed)?;
        let events = HOOK_EVENTS
            .iter()
            .filter(|e| event.is_none_or(|wanted| wanted == **e))
            .map(|name| HooksEvent {
                event: (*name).to_string(),
                hooks: package
                    .hooks
                    .iter()
                    .filter(|h| h.event == *name)
                    .map(|h| HookRow {
                        position: h.position,
                        declared: h.position,
                        command: h.hook.command.clone(),
                        args: h.hook.args.clone(),
                        prompt: h.hook.prompt.clone(),
                        kind: h.hook.kind.clone(),
                        source_kind: h.source_kind.clone(),
                        source: h.source.clone(),
                    })
                    .collect(),
            })
            .collect();
        Ok(Done {
            value: HooksList { events },
            notices: outcome.notices,
        })
    }

    /// `manage statusline install|uninstall`: whether ctxloom manages the HUD
    /// statusline; it takes effect at the next materialize or run.
    pub fn set_statusline(&self, enabled: bool, flags: &Flags) -> Result<Done<bool>, SetupError> {
        let outcome = self.library.set_statusline(flags, enabled);
        outcome.result.map_err(SetupError::classed)?;
        Ok(Done {
            value: enabled,
            notices: outcome.notices,
        })
    }
}

#[cfg(test)]
#[path = "manage.test.rs"]
mod tests;
