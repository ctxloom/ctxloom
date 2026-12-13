//! `mcp server set|edit` (Go's `operations.SetBundleMCP` and
//! `cli/bundle_items.go`): the servers a bundle ships live in the bundle, each
//! its one file `mcp/<n>.yaml` (owner T27); the project registers none of its
//! own.

use library::model::McpServer;
use library::write::mcp::{self as mcpfile, McpPatch};

use crate::error::AppError;
use crate::project::{Library, Outcome, Project};
use crate::write::editor::editor_command;
use crate::write::plan::Plan;
use crate::write::views::{McpEdited, McpSet};
use crate::write::WriteError;
use client_args::Flags;

impl Library {
    /// `mcp server set <bundle>#mcp/<name> ...`: the fields passed change, the
    /// rest keep their value, a name the bundle lacks is created. A server with
    /// not exactly one target is refused and nothing is saved.
    pub fn mcp_set(&self, flags: &Flags, reference: &str, patch: &McpPatch) -> Outcome<McpSet> {
        self.mcp_update(flags, reference, patch, true)
    }

    /// `UpdateMcpServer`: [`Library::mcp_set`], a name the bundle lacks
    /// created only when `allow_missing` (AIP-134); otherwise refused
    /// [`AppError::McpNotFound`], naming the reference, and nothing saved.
    pub fn mcp_update(
        &self,
        flags: &Flags,
        reference: &str,
        patch: &McpPatch,
        allow_missing: bool,
    ) -> Outcome<McpSet> {
        self.run(flags, |p| p.mcp_set(reference, patch, allow_missing))
    }

    /// `mcp server edit <bundle>#mcp/<name>`: the server through the editor.
    pub fn mcp_edit(&self, flags: &Flags, reference: &str) -> Outcome<McpEdited> {
        self.run(flags, |p| p.mcp_edit(reference))
    }
}

/// The bundle and server a `<bundle>#mcp/<name>` reference names.
fn split_reference(reference: &str) -> Result<(String, String), AppError> {
    let bad = || WriteError::McpReference {
        got: reference.to_string(),
    };
    let (bundle, selector) = reference.split_once('#').ok_or_else(bad)?;
    let name = selector.strip_prefix("mcp/").ok_or_else(bad)?;
    if bundle.is_empty() || !library::write::item::valid_name(name) {
        return Err(bad().into());
    }
    Ok((bundle.to_string(), name.to_string()))
}

impl Project {
    /// The server written into the plan: its one file. In a tree that keeps an overlay its
    /// values are split out as the migration splits them: the overlay is written FIRST (so the
    /// file never names a value that is not there), and the file the plan records, and the
    /// library commits, holds the references.
    fn write_server(
        &self,
        plan: &mut Plan,
        bundle: &str,
        name: &str,
        server: &McpServer,
    ) -> Result<(), AppError> {
        let text = mcpfile::content_file(server);
        let held = self
            .content
            .secret_overlay(bundle, name)
            .ok()
            .flatten()
            .map(|text| library::mcp_secrets::parse_overlay(&text))
            .unwrap_or_default();
        let (file, overlay) = library::mcp_secrets::split_for_write(&text, &held);
        // A server with no value to keep makes no overlay.
        let written = if overlay.is_empty() && held.is_empty() {
            true
        } else {
            self.content
                .write_secret_overlay(bundle, name, &library::mcp_secrets::overlay_text(&overlay))
                .map_err(AppError::Cause)?
        };
        let text = if written { file } else { text };
        plan.write(&mcpfile::content_path(name), text);
        Ok(())
    }
}

fn refuse_fault(name: &str, server: &McpServer) -> Result<(), AppError> {
    match mcpfile::fault(server) {
        Some(detail) => Err(WriteError::McpInvalid {
            name: name.to_string(),
            detail,
        }
        .into()),
        None => Ok(()),
    }
}

impl Project {
    fn mcp_set(
        &self,
        reference: &str,
        patch: &McpPatch,
        allow_missing: bool,
    ) -> Result<McpSet, AppError> {
        self.require_project()?;
        let (bundle, name) = split_reference(reference)?;
        let entry = self.bundle(&bundle)?;
        let held = entry.bundle.mcp.get(&name);
        if held.is_none() && !allow_missing {
            return Err(AppError::McpNotFound {
                name: reference.to_string(),
            });
        }
        if held.is_none() {
            // A server set creates is minted here, so its name is an ID.
            super::require_id("mcp server", &name)?;
        }
        let server = mcpfile::patched(&held.cloned().unwrap_or_default(), patch);
        refuse_fault(&name, &server)?;
        let mut plan = self.plan_of(&entry.name)?;
        self.write_server(&mut plan, &entry.name, &name, &server)?;
        self.commit(&entry.name, plan)?;
        Ok(McpSet {
            status: if held.is_some() { "updated" } else { "created" }.to_string(),
            bundle: bundle.clone(),
            name,
            path: entry.manifest_path.clone(),
        })
    }

    fn mcp_edit(&self, reference: &str) -> Result<McpEdited, AppError> {
        self.require_project()?;
        let (bundle, name) = split_reference(reference)?;
        let entry = self.bundle(&bundle)?;
        let Some(held) = entry.bundle.mcp.get(&name) else {
            return Err(WriteError::McpServerNotFound { name }.into());
        };
        let ports = self.write_ports()?;
        let text = mcpfile::editor_text(held);
        let command = editor_command(&self.config, &self.environ)?;
        let edited = ports
            .editor
            .edit(&command, &format!("{name}.yaml"), &text)
            .map_err(AppError::Cause)?;
        if edited == text {
            return Ok(McpEdited::Unchanged);
        }
        let server = mcpfile::parse_edited(&edited).map_err(|detail| {
            if edited.trim().is_empty() {
                WriteError::McpEditEmpty {
                    bundle: bundle.clone(),
                }
            } else {
                WriteError::McpEditInvalid { detail }
            }
        })?;
        refuse_fault(&name, &server)?;
        let mut plan = self.plan_of(&entry.name)?;
        self.write_server(&mut plan, &entry.name, &name, &server)?;
        self.commit(&entry.name, plan)?;
        Ok(McpEdited::Updated { name, bundle })
    }
}

#[cfg(test)]
#[path = "mcp.test.rs"]
mod tests;
