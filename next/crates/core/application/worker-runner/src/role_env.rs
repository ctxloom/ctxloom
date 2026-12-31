//! A role's `env:` entries, applied to the environment that the agent's program is started with.

use std::collections::{BTreeMap, BTreeSet};

use engine_ports::{apply_env, EnvEntry, EnvWorld, Ignored, ProjectDotenv};

/// What a role names of the environment: each entry is a variable and a template that reads the command's environment or the project's
/// `.env`. Names and templates only: what a name came to is never kept here. A `Debug` shows no value.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RoleEnv {
    entries: Vec<EnvEntry>,
    dotenv: ProjectDotenv,
    user_home: Option<String>,
    project_root: Option<String>,
}

impl std::fmt::Debug for RoleEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoleEnv")
            .field("entries", &self.entries)
            .field("dotenv", &self.dotenv)
            .finish_non_exhaustive()
    }
}

impl RoleEnv {
    pub fn new(
        entries: Vec<EnvEntry>,
        dotenv: ProjectDotenv,
        user_home: Option<String>,
        project_root: Option<String>,
    ) -> RoleEnv {
        RoleEnv {
            entries,
            dotenv,
            user_home,
            project_root,
        }
    }

    /// The names of the variables that the role names.
    pub fn names(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.variable.clone()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Applies the entries over `env`, the agent's environment as it stands: each that can be filled is set, each that cannot is taken
    /// out; a name in `owned` (which ctxloom sets itself) is not replaced. `caller` is the environment of whoever starts the agent.
    pub fn apply(
        &self,
        caller: &BTreeMap<String, String>,
        env: &mut BTreeMap<String, String>,
        owned: &BTreeSet<String>,
    ) -> Vec<Ignored> {
        // A name that ctxloom sets itself is never taken from the project's file either.
        let file: Option<BTreeMap<String, String>> = self.dotenv.entries().map(|file| {
            file.iter()
                .filter(|(name, _)| !owned.contains(*name) && !name.starts_with("CTXLOOM_"))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect()
        });
        let world = EnvWorld {
            caller,
            dotenv: file.as_ref(),
            user_home: self.user_home.as_deref(),
            project_root: self.project_root.as_deref(),
            session_home: None,
        };
        apply_env(&self.entries, &world, self.dotenv.view(), env, owned)
    }

    /// What cannot be filled now, said by name and with what to do: for the check before a start, where a name that cannot be filled is
    /// missing like the rest.
    pub fn unfilled(&self, caller: &BTreeMap<String, String>) -> Vec<String> {
        let mut scratch = BTreeMap::new();
        self.apply(caller, &mut scratch, &BTreeSet::new())
            .iter()
            .filter_map(|told| match told {
                Ignored::Owned { .. } => None,
                Ignored::Unset {
                    variable,
                    reference,
                } => Some(format!(
                    "the role's variable {variable} reads {reference}, which is not set: set it in the environment of this command, or in the .env of the project"
                )),
                Ignored::UntrustedDotenv => Some(
                    "the role's variables that read the .env of the project cannot be filled: the file is held back until you trust the project (`ctxloom-next project trust`)"
                        .to_owned(),
                ),
            })
            .collect()
    }
}

/// What `apply` left unsaid-by-success, in words that name variables and references and no value.
pub fn said(told: &[Ignored]) -> Vec<String> {
    told.iter()
        .map(|t| match t {
            Ignored::Owned { variable } => format!(
                "the role names {variable}, which ctxloom sets itself: ctxloom's own is kept"
            ),
            Ignored::Unset {
                variable,
                reference,
            } => format!("the role's variable {variable} is left out: {reference} is not set"),
            Ignored::UntrustedDotenv => ".env of the project is held back until you trust the project (`ctxloom-next project trust`): the variables of the role that read it are left out".to_owned(),
        })
        .collect()
}

#[cfg(test)]
#[path = "role_env.test.rs"]
mod tests;
