//! The mount plan: a pure function of the run's shape, the user's and the
//! layers' choices, and what the host tree holds. It writes nothing; what a
//! launch would have to make first is listed in [`MountPlan::ensure`].
//!
//! The passes, in order, each over the previous one's output:
//! 1. BASE: the project (or checkout and live project), each layer mount and
//!    each user map, whose source and target are judged here. A map whose
//!    destination an implicit or layer mount already holds is dropped and
//!    announced.
//! 2. RESERVED: the destinations a non-identity map target may not meet.
//! 3. OVERLAYS AND MASKS: the protected host paths are laid read-only over
//!    themselves at every image of them; the sensitive set of the ctxloom
//!    home is masked wherever a mount covers the home.
//! 4. DEDUPE by destination.
//! 5. ANCHORS: a directory above a protective mount, inside a writable mount,
//!    is bound rw over itself so a container cannot rename it away with the
//!    protection.
//! 6. ORDER: ancestors before descendants.
//!
//! Paths are the daemon's own Unix-form paths; the target views of other
//! hosts map them after the plan.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::{
    git_dirs, walk, Access, DroppedMap, Ensure, HomeView, HostTree, Mask, MaskShape, MountKind,
    MountPlan, Origin, PlanInput, PlanRefusal, PlannedMount, RunShape, TreeKind, Walked,
};

const APP_DIR: &str = ".ctxloom";
const HOOKS_DIR: &str = "hooks";
/// The project's committed marker, under [`APP_DIR`]: its id, which only
/// `ctxloom project remint` changes.
const MARKER_FILE: &str = "project";

/// A host path the container must not be able to change.
struct Protected {
    host: PathBuf,
    kind: MountKind,
    /// Set when the entry is absent and a launch may make it: its parent and
    /// name.
    absent: Option<(PathBuf, String)>,
}

/// What passes 3 and 5 derive from a list of mounts.
#[derive(Default)]
struct Derived {
    overlays: Vec<PlannedMount>,
    masks: Vec<Mask>,
    ensure: Vec<Ensure>,
    anchors: Vec<PlannedMount>,
    overlaid: Vec<String>,
    absent: Vec<String>,
    sensitive: Vec<String>,
}

/// Plan the mounts of one container run.
pub fn plan(input: &PlanInput, tree: &dyn HostTree) -> Result<MountPlan, PlanRefusal> {
    let implicit = implicit_mounts(input.run);
    let layers = layer_mounts(input);
    let roots: Vec<&str> = implicit.iter().map(|m| m.src.as_str()).collect();
    let prot = protected(input, tree, &roots)?;
    refuse_layer_sources_inside_protected(&layers, &prot, input)?;

    let mut base: Vec<PlannedMount> = implicit.into_iter().chain(layers).collect();
    let reserved = reserved_destinations(input, tree, &base, &prot)?;
    let mut dropped = Vec::new();
    let maps = map_mounts(input, tree, &base, &prot, &reserved, &mut dropped)?;
    base.extend(maps);

    let derived = derive(input, tree, &base, &prot)?;
    let masks = derived.masks;
    let mounts = settle(base, derived.overlays, derived.anchors, &mut dropped)?;
    Ok(MountPlan {
        mounts,
        masks,
        ensure: derived.ensure,
        dropped,
        overlaid: derived.overlaid,
        absent: derived.absent,
        sensitive: derived.sensitive,
    })
}

fn implicit_mounts(run: RunShape) -> Vec<PlannedMount> {
    let implicit = |kind, path: &str, access| PlannedMount {
        kind,
        src: path.to_string(),
        dst: path.to_string(),
        access,
        origin: Origin::Project,
    };
    match run {
        RunShape::Project { project } => vec![implicit(MountKind::Project, project, Access::Rw)],
        RunShape::Worktree { checkout, live } => vec![
            implicit(MountKind::LiveProject, live, Access::Ro),
            implicit(MountKind::Checkout, checkout, Access::Rw),
        ],
    }
}

fn layer_mounts(input: &PlanInput) -> Vec<PlannedMount> {
    input
        .chosen
        .layers
        .iter()
        .map(|l| PlannedMount {
            kind: MountKind::Layer,
            src: l.host().to_string(),
            dst: l.target().to_string(),
            access: l.access(),
            origin: Origin::Layer(l.layer()),
        })
        .collect()
}

// ---- the protected host paths ----------------------------------------

/// The protected host paths of every root: the unversioned private state of
/// its `.ctxloom`, and `hooks` of every git directory resolved for the run.
fn protected(
    input: &PlanInput,
    tree: &dyn HostTree,
    roots: &[&str],
) -> Result<Vec<Protected>, PlanRefusal> {
    let mut all: Vec<Protected> = Vec::new();
    let mut commons: Vec<PathBuf> = Vec::new();
    for root in roots {
        private_state(input, tree, Path::new(root), &mut all)?;
        if let Some(dirs) = git_dirs(tree, Path::new(root))? {
            if !commons.contains(&dirs.common) {
                commons.push(dirs.common);
            }
        }
    }
    for common in commons {
        match walk(tree, &common, Path::new(HOOKS_DIR))? {
            Walked::Found(host, _) => all.push(Protected {
                host,
                kind: MountKind::Hooks,
                absent: None,
            }),
            Walked::Absent(host) => all.push(Protected {
                host,
                kind: MountKind::Hooks,
                absent: Some((common.clone(), HOOKS_DIR.to_string())),
            }),
        }
    }
    all.dedup_by(|a, b| a.host == b.host);
    Ok(all)
}

fn private_state(
    input: &PlanInput,
    tree: &dyn HostTree,
    root: &Path,
    out: &mut Vec<Protected>,
) -> Result<(), PlanRefusal> {
    let app = match walk(tree, root, Path::new(APP_DIR))? {
        Walked::Found(app, TreeKind::Dir) => app,
        // No `.ctxloom` directory: a leaf is never made through an absent
        // parent, and a file there is nothing a container could make a
        // directory of.
        _ => return Ok(()),
    };
    // The committed marker: protected where it exists, and never made for a
    // container to fill (a project's first mint writes it, outside).
    if let Walked::Found(marker, TreeKind::File) = walk(tree, &app, Path::new(MARKER_FILE))? {
        out.push(Protected {
            host: marker,
            kind: MountKind::Marker,
            absent: None,
        });
    }
    for pattern in input.private_state {
        if let Some(suffix) = pattern.strip_prefix('*') {
            let entries = tree
                .entries(&app)
                .map_err(|e| crate::WalkRefusal::Unreadable {
                    path: e.path,
                    error: e.error,
                })?;
            for (name, kind) in entries {
                if kind == TreeKind::File && name.to_string_lossy().ends_with(suffix) {
                    out.push(present(app.join(name)));
                }
            }
        } else if let Some(name) = pattern.strip_prefix('/') {
            match walk(tree, &app, Path::new(name))? {
                Walked::Found(host, _) => out.push(present(host)),
                Walked::Absent(host) => out.push(Protected {
                    host,
                    kind: MountKind::PrivateState,
                    absent: Some((app.clone(), name.to_string())),
                }),
            }
        }
    }
    Ok(())
}

fn present(host: PathBuf) -> Protected {
    Protected {
        host,
        kind: MountKind::PrivateState,
        absent: None,
    }
}

// ---- sources and targets of the layers and the maps ------------------

fn is_inside(path: &Path, outer: &Path) -> bool {
    path.starts_with(outer)
}

fn refuse_layer_sources_inside_protected(
    layers: &[PlannedMount],
    prot: &[Protected],
    input: &PlanInput,
) -> Result<(), PlanRefusal> {
    for layer in layers {
        let origin = match layer.origin {
            Origin::Layer(name) => format!("layer:{}", name.as_str()),
            _ => continue,
        };
        refuse_inside(&layer.src, prot, input, &origin, false)?;
    }
    Ok(())
}

/// Refuse a source equal to or inside a protected host path, or a sensitive
/// entry of the ctxloom home unless `as_is` lifts that.
fn refuse_inside(
    source: &str,
    prot: &[Protected],
    input: &PlanInput,
    origin: &str,
    as_is: bool,
) -> Result<(), PlanRefusal> {
    let src = Path::new(source);
    let sensitive = input
        .sensitive
        .files
        .iter()
        .chain(&input.sensitive.dirs)
        .map(Path::new)
        .filter(|_| !as_is);
    let paths = prot.iter().map(|p| p.host.as_path()).chain(sensitive);
    for protected in paths {
        if is_inside(src, protected) {
            return Err(PlanRefusal::SourceInsideProtected {
                source: source.to_string(),
                protected: protected.display().to_string(),
                origin: origin.to_string(),
            });
        }
    }
    Ok(())
}

/// The destinations a non-identity map target may not equal, contain or lie
/// under: what the implicit and layer mounts bring, with their overlays,
/// anchors and masks.
fn reserved_destinations(
    input: &PlanInput,
    tree: &dyn HostTree,
    base: &[PlannedMount],
    prot: &[Protected],
) -> Result<Vec<String>, PlanRefusal> {
    let derived = derive(input, tree, base, prot)?;
    Ok(base
        .iter()
        .chain(&derived.overlays)
        .chain(&derived.anchors)
        .map(|m| m.dst.clone())
        .chain(derived.masks.into_iter().map(|m| m.dst))
        .collect())
}

fn holder_of(mount: &PlannedMount) -> String {
    match mount.origin {
        Origin::Layer(name) => format!("layer:{}", name.as_str()),
        _ => "project".to_string(),
    }
}

/// Pass 1 for the user's maps: each source must be an existing directory
/// outside the protected paths; a map whose destination is held is dropped; a
/// non-identity target may not meet the reserved set; two maps may not share
/// a target.
fn map_mounts(
    input: &PlanInput,
    tree: &dyn HostTree,
    base: &[PlannedMount],
    prot: &[Protected],
    reserved: &[String],
    dropped: &mut Vec<DroppedMap>,
) -> Result<Vec<PlannedMount>, PlanRefusal> {
    let mut mounts: Vec<PlannedMount> = Vec::new();
    for (index, map) in input.chosen.maps.iter().enumerate() {
        let source = map.host();
        let as_is = map.ctxloom_home() == HomeView::AsIs;
        refuse_inside(source, prot, input, "map", as_is)?;
        match tree
            .kind(Path::new(source))
            .map_err(|e| crate::WalkRefusal::Unreadable {
                path: e.path,
                error: e.error,
            })? {
            None => {
                return Err(PlanRefusal::MapSourceMissing {
                    source: source.to_string(),
                })
            }
            Some(TreeKind::Dir) => {}
            Some(_) => {
                return Err(PlanRefusal::MapSourceNotDirectory {
                    source: source.to_string(),
                })
            }
        }
        let dst = map.to().unwrap_or(source).to_string();
        if let Some(held) = base.iter().find(|m| m.dst == dst) {
            dropped.push(DroppedMap {
                map: index,
                holder: holder_of(held),
                why: format!("{dst} is held by the {}", holder_of(held)),
            });
            continue;
        }
        if dst != source {
            refuse_reserved(&dst, reserved)?;
        }
        if mounts.iter().any(|m| m.dst == dst) {
            return Err(PlanRefusal::MapTargetDuplicate { target: dst });
        }
        mounts.push(PlannedMount {
            kind: MountKind::Mapped,
            src: source.to_string(),
            dst,
            access: map.access(),
            origin: Origin::Map(index),
        });
    }
    Ok(mounts)
}

fn refuse_reserved(target: &str, reserved: &[String]) -> Result<(), PlanRefusal> {
    let target_path = Path::new(target);
    for r in reserved {
        let r_path = Path::new(r);
        if target_path.starts_with(r_path) || r_path.starts_with(target_path) {
            return Err(PlanRefusal::MapTargetReserved {
                target: target.to_string(),
                reserved: r.clone(),
            });
        }
    }
    Ok(())
}

// ---- overlays, masks, ensure and anchors ------------------------------

/// Where `path` (inside `mount.src`) lies in the container.
fn image(mount: &PlannedMount, path: &Path) -> Option<PathBuf> {
    let rel = path.strip_prefix(&mount.src).ok()?;
    Some(Path::new(&mount.dst).join(rel))
}

fn depth(path: &str) -> usize {
    Path::new(path).components().count()
}

/// The deepest mount whose destination holds `at`.
fn nearest<'a>(mounts: &'a [PlannedMount], at: &Path) -> Option<&'a PlannedMount> {
    mounts
        .iter()
        .filter(|m| at.starts_with(&m.dst))
        .max_by_key(|m| depth(&m.dst))
}

fn derive(
    input: &PlanInput,
    tree: &dyn HostTree,
    mounts: &[PlannedMount],
    prot: &[Protected],
) -> Result<Derived, PlanRefusal> {
    let mut derived = Derived::default();
    overlays(mounts, prot, &mut derived);
    masks(input, tree, mounts, &mut derived)?;
    anchors(tree, mounts, &mut derived)?;
    Ok(derived)
}

fn overlays(mounts: &[PlannedMount], prot: &[Protected], out: &mut Derived) {
    for p in prot {
        let images: Vec<PathBuf> = mounts.iter().filter_map(|m| image(m, &p.host)).collect();
        if let Some((parent, name)) = &p.absent {
            let writable = images
                .iter()
                .any(|i| nearest(mounts, i).is_some_and(|m| m.access == Access::Rw));
            if !writable {
                out.absent.push(p.host.display().to_string());
                continue;
            }
            out.ensure.push(Ensure::Leaf {
                parent: parent.display().to_string(),
                name: name.clone(),
            });
        }
        out.overlaid.push(p.host.display().to_string());
        for dst in images {
            out.overlays.push(PlannedMount {
                kind: p.kind,
                src: p.host.display().to_string(),
                dst: dst.display().to_string(),
                access: Access::Ro,
                origin: Origin::Ctxloom,
            });
        }
    }
}

fn masks(
    input: &PlanInput,
    tree: &dyn HostTree,
    mounts: &[PlannedMount],
    out: &mut Derived,
) -> Result<(), PlanRefusal> {
    let home = Path::new(input.home);
    let entries = input
        .sensitive
        .files
        .iter()
        .chain(&input.sensitive.dirs)
        .map(Path::new);
    for entry in entries {
        for m in mounts.iter().filter(|m| home.starts_with(&m.src)) {
            let (Some(at), Ok(rel)) = (image(m, entry), entry.strip_prefix(&m.src)) else {
                continue;
            };
            let Walked::Found(_, kind) = walk(tree, Path::new(&m.src), rel)? else {
                continue;
            };
            let host = entry.display().to_string();
            if !out.sensitive.contains(&host) {
                out.sensitive.push(host);
            }
            if shows_as_is(input, nearest(mounts, &at)) {
                continue;
            }
            let dst = at.display().to_string();
            if out.masks.iter().any(|mask| mask.dst == dst) {
                continue;
            }
            out.masks.push(Mask {
                dst,
                shape: if kind == TreeKind::Dir {
                    MaskShape::Dir
                } else {
                    MaskShape::File
                },
            });
        }
    }
    Ok(())
}

/// Whether the nearest enclosing mount is a map that says `as-is`.
fn shows_as_is(input: &PlanInput, nearest: Option<&PlannedMount>) -> bool {
    match nearest.map(|m| m.origin) {
        Some(Origin::Map(i)) => input
            .chosen
            .maps
            .iter()
            .nth(i)
            .is_some_and(|map| map.ctxloom_home() == HomeView::AsIs),
        _ => false,
    }
}

/// Anchors: for every protective mount or mask N, every directory strictly
/// between the deepest writable mount W above it and N, that is not itself a
/// mount destination, is bound rw over itself.
fn anchors(
    tree: &dyn HostTree,
    mounts: &[PlannedMount],
    derived: &mut Derived,
) -> Result<(), PlanRefusal> {
    let all: Vec<PlannedMount> = mounts.iter().chain(&derived.overlays).cloned().collect();
    let protective: Vec<String> = all
        .iter()
        .filter(|n| is_protective(&all, n))
        .map(|n| n.dst.clone())
        .chain(derived.masks.iter().map(|m| m.dst.clone()))
        .collect();
    let mut seen: BTreeSet<String> = all.iter().map(|m| m.dst.clone()).collect();
    for n in protective {
        let Some(w) = deepest_above(&all, Path::new(&n)) else {
            continue;
        };
        if w.access != Access::Rw {
            continue;
        }
        let w_dst = PathBuf::from(&w.dst);
        let ancestors: Vec<&Path> = Path::new(&n)
            .ancestors()
            .skip(1)
            .take_while(|a| *a != w_dst.as_path())
            .collect();
        for a in ancestors.into_iter().rev() {
            let dst = a.display().to_string();
            if !seen.insert(dst.clone()) {
                continue;
            }
            let rel = a.strip_prefix(&w.dst).expect("an ancestor below W");
            let Walked::Found(src, TreeKind::Dir) = walk(tree, Path::new(&w.src), rel)? else {
                continue;
            };
            derived.anchors.push(PlannedMount {
                kind: MountKind::Anchor,
                src: src.display().to_string(),
                dst,
                access: Access::Rw,
                origin: Origin::Ctxloom,
            });
        }
    }
    Ok(())
}

/// The deepest mount whose destination is a strict ancestor of `at`.
fn deepest_above<'a>(mounts: &'a [PlannedMount], at: &Path) -> Option<&'a PlannedMount> {
    mounts
        .iter()
        .filter(|m| at.starts_with(&m.dst) && Path::new(&m.dst) != at)
        .max_by_key(|m| depth(&m.dst))
}

/// A mount is protective when it is there to hold content under a name: the
/// unversioned private state, and the project, checkout or live project itself
/// where a WRITABLE user map lies above it. `Hooks`, layers, maps and the rest
/// are not.
fn is_protective(all: &[PlannedMount], mount: &PlannedMount) -> bool {
    match mount.kind {
        MountKind::PrivateState | MountKind::Marker => true,
        MountKind::Project | MountKind::LiveProject | MountKind::Checkout => {
            deepest_above(all, Path::new(&mount.dst))
                .is_some_and(|w| w.kind == MountKind::Mapped && w.access == Access::Rw)
        }
        _ => false,
    }
}

// ---- dedupe and order -------------------------------------------------

/// Pass 4 and 6: one mount per destination, the higher tier standing, then
/// ancestors before descendants.
fn settle(
    base: Vec<PlannedMount>,
    overlays: Vec<PlannedMount>,
    anchors: Vec<PlannedMount>,
    dropped: &mut Vec<DroppedMap>,
) -> Result<Vec<PlannedMount>, PlanRefusal> {
    let mut kept: Vec<PlannedMount> = Vec::new();
    for m in base.into_iter().chain(overlays).chain(anchors) {
        let Some(at) = kept.iter().position(|k| k.dst == m.dst) else {
            kept.push(m);
            continue;
        };
        if kept[at].src == m.src && kept[at].kind == m.kind {
            continue;
        }
        let (high, low) = if tier(m.kind) < tier(kept[at].kind) {
            (m, kept[at].clone())
        } else {
            (kept[at].clone(), m)
        };
        if tier(high.kind) == tier(low.kind) {
            return Err(PlanRefusal::DestinationConflict { dst: high.dst });
        }
        if let Origin::Map(map) = low.origin {
            dropped.push(DroppedMap {
                map,
                holder: holder_of(&high),
                why: format!("{} is held by the {}", high.dst, holder_of(&high)),
            });
        }
        kept[at] = high;
    }
    kept.sort_by(|a, b| (depth(&a.dst), &a.dst).cmp(&(depth(&b.dst), &b.dst)));
    Ok(kept)
}

/// Lower wins: the protected kinds, then the implicit kinds, then a map.
fn tier(kind: MountKind) -> u8 {
    match kind {
        MountKind::PrivateState | MountKind::Marker | MountKind::Hooks | MountKind::Anchor => 0,
        MountKind::Project | MountKind::LiveProject | MountKind::Checkout | MountKind::Layer => 1,
        MountKind::Mapped => 2,
    }
}

#[cfg(test)]
#[path = "maps.test.rs"]
mod tests;
