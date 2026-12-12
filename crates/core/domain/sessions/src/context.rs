//! Which paths of a library tree a loadout draws on: the bundles it names
//! and the tree's config. Pure: nothing here reads a file or a clock.

use std::collections::BTreeSet;

/// Where a bundle's directory is in its tree.
const BUNDLES: &str = "content/bundles/v2/";

/// The config file's path in its tree, which every loadout draws on.
const CONFIG: &str = "config.yaml";

/// What [`touched`] names a config change by.
pub const CONFIG_CHANGED: &str = "config";

/// What of a loadout drawing on `bundles` a change of `paths` (relative to
/// its tree) touches: each bundle it names that a path is in, and
/// [`CONFIG_CHANGED`] for the tree's config; sorted, each once. Empty: the
/// change is none of its.
pub fn touched(bundles: &[String], paths: &[String]) -> Vec<String> {
    let mut named = BTreeSet::new();
    for path in paths {
        if path == CONFIG {
            named.insert(CONFIG_CHANGED.to_string());
            continue;
        }
        let Some(bundle) = path
            .strip_prefix(BUNDLES)
            .and_then(|rest| rest.split('/').next())
        else {
            continue;
        };
        if bundles.iter().any(|named| named == bundle) {
            named.insert(bundle.to_string());
        }
    }
    named.into_iter().collect()
}

/// Of `paths`, those a loadout drawing on `bundles` draws on, sorted, each
/// once.
pub fn drawn_on(bundles: &[String], paths: &[String]) -> Vec<String> {
    let kept: BTreeSet<&String> = paths
        .iter()
        .filter(|path| !touched(bundles, std::slice::from_ref(*path)).is_empty())
        .collect();
    kept.into_iter().cloned().collect()
}

#[cfg(test)]
#[path = "context.test.rs"]
mod tests;
