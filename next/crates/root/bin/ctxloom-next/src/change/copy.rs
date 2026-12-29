//! `copy`: a fragment, a profile or a role made again under a new name, with what the old one says. No use case of the library does
//! this, so the new file is shaped here: a file written over none (so that one that appears meanwhile is not written over), or the
//! role's entry set again under the new name in the configuration it stands in.
//! `[inferred]` The design names a copy only of a bundle (LIB-NAME-001); the others are made the same way.

use library::write::section::{section, set_section, stamped, upgraded};

use super::error::ChangeError;
use super::shape::{bundle_path, content_id, Lands, Shaped, Step, CONFIG};
use super::work::{Made, Writing};

fn refused(why: impl Into<String>) -> ChangeError {
    ChangeError::Refused { why: why.into() }
}

/// `bundle#kind/name` as its parts; a reference that is not that is refused, with what it should look like.
fn parts<'a>(kind: &str, reference: &'a str) -> Result<(&'a str, &'a str), ChangeError> {
    let (bundle, rest) = reference
        .split_once('#')
        .ok_or_else(|| refused(format!("{reference}: name it as bundle#{kind}/name")))?;
    let name = rest
        .strip_prefix(&format!("{kind}/"))
        .ok_or_else(|| refused(format!("{reference}: name it as bundle#{kind}/name")))?;
    let valid = library::write::item::valid_id;
    if !valid(bundle) || !valid(name) {
        return Err(refused(format!(
            "{reference}: a name is lower-case words and digits with dashes"
        )));
    }
    Ok((bundle, name))
}

impl Writing<'_> {
    /// A file of a bundle copied to a new name in a bundle that is there: `kind` is what a reference calls it (`fragments`, `commands`,
    /// `profiles`, `mcp`), `dir` the folder it is kept in (a command's is `prompts`), `ext` its ending.
    pub fn copy_file(
        &self,
        (kind, dir, ext): (&str, &str, &str),
        from: &str,
        to: &str,
    ) -> Result<Made<()>, ChangeError> {
        let app = self.here()?;
        let (from_bundle, from_name) = parts(kind, from)?;
        let (to_bundle, to_name) = parts(kind, to)?;
        let source = bundle_path(from_bundle) + &format!("/{dir}/{from_name}{ext}");
        let bytes = self
            .fs
            .read(&app.join(&source))
            .map_err(|_| refused(format!("{from}: there is no such file")))?;
        if !self
            .fs
            .exists(&app.join(bundle_path(to_bundle)).join("bundle.yaml"))
            .unwrap_or(false)
        {
            return Err(refused(format!("{to_bundle}: there is no such bundle")));
        }
        let shaped = Shaped {
            lands: Lands::Content,
            steps: vec![Step::Replace {
                path: bundle_path(to_bundle) + &format!("/{dir}/{to_name}{ext}"),
                bytes,
                executable: false,
                base_oid: String::new(),
            }],
        };
        self.make(&app, &shaped, (), Vec::new())
    }

    /// A role's entry set again under a new name, in the project's configuration or, with `home`, in the home's.
    pub fn copy_role(&self, from: &str, to: &str, home: bool) -> Result<Made<()>, ChangeError> {
        let app = self.here()?;
        let lands = Lands::Layer(match home {
            true => ctxloom_ports::Scope::Home,
            false => ctxloom_ports::Scope::Project,
        });
        let tree = match home {
            true => config_files::home_library(self.home),
            false => app.clone(),
        };
        if !library::write::item::valid_id(to) {
            return Err(refused(format!(
                "{to}: a name is lower-case words and digits with dashes"
            )));
        }
        let held = self.fs.read(&tree.join(CONFIG)).unwrap_or_default();
        let original = String::from_utf8_lossy(&held).into_owned();
        let broken = |e: &dyn std::fmt::Display| refused(format!("{CONFIG}: {e}"));
        let text = upgraded(&original).map_err(|e| broken(&e))?;
        let mut agents = section(&text, "agents")
            .map_err(|e| broken(&e))?
            .ok_or_else(|| refused(format!("{from}: this configuration has no roles")))?;
        let entry = agents.entry(from).cloned().ok_or_else(|| {
            refused(format!(
                "{from}: there is no such role in this configuration"
            ))
        })?;
        if agents.entry(to).is_some() {
            return Err(refused(format!(
                "{to}: there is a role of that name already"
            )));
        }
        library::config::value_ops::set(&mut agents, to, entry);
        let base = stamped(&text).map_err(|e| broken(&e))?;
        let next = set_section(&base, "agents", &agents).map_err(|e| broken(&e))?;
        let shaped = Shaped {
            lands,
            steps: vec![Step::Replace {
                path: CONFIG.to_string(),
                bytes: next.into_bytes(),
                executable: false,
                base_oid: content_id(&held),
            }],
        };
        self.make(&app, &shaped, (), Vec::new())
    }
}

#[cfg(test)]
#[path = "copy.test.rs"]
mod tests;
