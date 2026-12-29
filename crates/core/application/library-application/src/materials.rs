//! What the loadout of a role is made of: the library's catalog, the role's profiles resolved with their parents, the parents that could
//! not be loaded, and the way fragments are put into words. Handed to `ctxloom-next`, which decides what a role is given (its `loadout`
//! crate is pure and knows no file); this only reads.

use std::collections::{BTreeMap, BTreeSet};

use client_args::Flags;
use library::catalog::Catalog;
use library::compose::{self, FragmentAsk, Options, Premised, Selection};
use library::profile::{self, ResolvedProfile};

use crate::error::AppError;
use crate::project::{Library, Outcome, Project};

/// One fragment put into words: the profile variables in, trimmed, and the form that is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    pub reference: String,
    pub text: String,
}

/// The library as a role's loadout is made from it.
#[derive(Clone, Debug)]
pub struct Materials {
    /// Every bundle, the registered companions' loadouts among them.
    pub catalog: Catalog,
    /// The role's profiles, each with its parents folded in, in the order the role names them.
    pub profiles: Vec<ResolvedProfile>,
    /// For each of `profiles`, the parents (at any depth) that could not be loaded.
    pub missing_parents: Vec<Vec<String>>,
    /// Whether distilled forms are preferred (`config.content_form`).
    pub prefer_distilled: bool,
}

impl Materials {
    /// The fragments `references` (full references, as `loadout` gives them), in that order, put into words: the variables of all the
    /// profiles in, the distilled form where it is preferred and fresh. A premise is no reason to hold one back.
    pub fn render(&self, references: &[String]) -> Vec<Rendered> {
        let mut variables: BTreeMap<String, String> = BTreeMap::new();
        for profile in &self.profiles {
            for (name, value) in &profile.variables {
                variables.insert(name.clone(), value.clone());
            }
        }
        let selection = Selection {
            fragments: references
                .iter()
                .map(|name| FragmentAsk {
                    name: name.clone(),
                    version: String::new(),
                    priority: 0,
                })
                .collect(),
            explicit: references.to_vec(),
            variables,
            ..Selection::default()
        };
        let options = Options {
            prefer_distilled: self.prefer_distilled,
            premised: Premised::Always,
            surface: None,
        };
        compose::assemble(&self.catalog, &selection, &options)
            .fragments
            .into_iter()
            .map(|d| Rendered {
                reference: d.reference,
                text: d.body,
            })
            .collect()
    }
}

impl Library {
    /// What the loadout of the agent `agent` is made of.
    pub fn materials(&self, flags: &Flags, agent: &str) -> Outcome<Materials> {
        self.run(flags, |p| p.materials(agent))
    }

    /// What the loadout of the profiles `profiles` is made of, as if one agent named exactly them: what `profile show` works out for one
    /// profile. No profiles: the library alone.
    pub fn materials_of_profiles(&self, flags: &Flags, profiles: &[String]) -> Outcome<Materials> {
        self.run(flags, |p| p.materials_of(profiles.to_vec()))
    }
}

impl Project {
    fn materials(&mut self, agent: &str) -> Result<Materials, AppError> {
        let profiles = match self.config.agent(agent) {
            Some(bound) => bound.profiles,
            None => Vec::new(),
        };
        self.materials_of(profiles)
    }

    fn materials_of(&mut self, profiles: Vec<String>) -> Result<Materials, AppError> {
        let mut findings = Vec::new();
        let resolved = self.resolve_profiles(&profiles, &mut findings)?;
        let known = self.profiles();
        let missing_parents = profiles
            .iter()
            .map(|name| {
                let mut missing: Vec<String> = Vec::new();
                let mut seen = BTreeSet::new();
                let mut stack = vec![name.clone()];
                while let Some(next) = stack.pop() {
                    let key = profile::canonical_key(&self.spelled_out(&next))
                        .unwrap_or_else(|_| next.clone());
                    if !seen.insert(key.clone()) {
                        continue;
                    }
                    let Some((found, _)) = known.by_key.get(&key) else {
                        continue;
                    };
                    for parent in &found.parents {
                        let parent_key = profile::canonical_key(&self.spelled_out(parent))
                            .unwrap_or_else(|_| parent.clone());
                        match known.by_key.contains_key(&parent_key) {
                            true => stack.push(parent.clone()),
                            false if !missing.contains(parent) => missing.push(parent.clone()),
                            false => {}
                        }
                    }
                }
                missing
            })
            .collect();
        Ok(Materials {
            catalog: self.catalog_with_companions(),
            profiles: resolved,
            missing_parents,
            prefer_distilled: self.config.prefers_distilled(),
        })
    }
}

#[cfg(test)]
#[path = "materials.test.rs"]
mod tests;
