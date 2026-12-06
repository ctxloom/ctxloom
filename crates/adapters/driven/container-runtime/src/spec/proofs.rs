//! The proofs `validate` makes on a rendered argv, so a plan bug cannot reach
//! an engine. They read the mounts as the argv lists them (in order) and the
//! data the plan protected, and refuse with the first that fails:
//! (i) every source canonical; (ii) every user map and layer mount is a
//! choice; (vi) destinations unique and ancestors first; (iii) overlays;
//! (iv) masks; (v) anchors; (vii) derivation of overlay and anchor sources.

use std::path::{Component, Path, PathBuf};

use isolation_ports::{Access, Chosen, HomeView, MountKind as Kind, Protected};

use super::{MountKind, Violation, Why};

/// One mount as the argv lists it. A tmpfs has no source.
pub(super) struct Mounted {
    pub kind: MountKind,
    pub src: Option<String>,
    pub dst: String,
    pub ro: bool,
}

impl Mounted {
    fn planned(&self) -> Option<Kind> {
        match self.kind {
            MountKind::Planned(kind) => Some(kind),
            _ => None,
        }
    }

    fn is_anchor(&self) -> bool {
        self.planned() == Some(Kind::Anchor)
    }

    fn is_mask(&self) -> bool {
        self.kind == MountKind::HomeMask
    }

    /// A mount that shows a project, a checkout, a layer or a user's map.
    fn shows_files(&self) -> bool {
        matches!(
            self.planned(),
            Some(Kind::Project | Kind::LiveProject | Kind::Checkout | Kind::Layer | Kind::Mapped)
        )
    }
}

pub(super) fn prove(
    mounted: &[Mounted],
    podman_masks: &[String],
    chosen: &Chosen,
    protected: &Protected,
) -> Result<(), Violation> {
    canonical_sources(mounted)?;
    chosen_mounts(mounted, chosen)?;
    ancestors_first(mounted)?;
    overlays(mounted, protected)?;
    masks(mounted, podman_masks, chosen, protected)?;
    anchors(mounted, podman_masks)?;
    derivation(mounted)
}

fn refuse<T>(token: &str, why: Why) -> Result<T, Violation> {
    Err(Violation::new(token, why))
}

fn strictly_under(path: &str, outer: &str) -> bool {
    path != outer && Path::new(path).starts_with(outer)
}

/// (i) A source is absolute and has no `.`, `..`, empty component or trailing
/// slash. Symlinks are not resolved here: the planner reached every path
/// component by component and refused a link.
fn canonical_sources(mounted: &[Mounted]) -> Result<(), Violation> {
    for src in mounted.iter().filter_map(|m| m.src.as_deref()) {
        let path = Path::new(src);
        let rebuilt: PathBuf = path.components().collect();
        let plain = path
            .components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
        if !path.is_absolute() || !plain || rebuilt.to_str() != Some(src) {
            return refuse(src, Why::SourceNotCanonical);
        }
    }
    Ok(())
}

/// (ii) A `Mapped` mount equals an entry of the user's maps, a `Layer` mount
/// an entry of the layers' declarations, and nothing else is either.
fn chosen_mounts(mounted: &[Mounted], chosen: &Chosen) -> Result<(), Violation> {
    for m in mounted {
        let (Some(kind), Some(src)) = (m.planned(), m.src.as_deref()) else {
            continue;
        };
        let access = if m.ro { Access::Ro } else { Access::Rw };
        let chosen_one = match kind {
            Kind::Mapped => chosen.maps.iter().any(|map| {
                map.host() == src
                    && map.to().unwrap_or(map.host()) == m.dst
                    && map.access() == access
            }),
            Kind::Layer => chosen
                .layers
                .iter()
                .any(|l| l.host() == src && l.target() == m.dst && l.access() == access),
            _ => continue,
        };
        if !chosen_one {
            return refuse(&m.dst, Why::MountNotChosen);
        }
    }
    Ok(())
}

/// (vi) Of two mounts one of whose destinations contains the other's, the
/// container is listed first. Equal destinations are refused as they are read.
fn ancestors_first(mounted: &[Mounted]) -> Result<(), Violation> {
    for (i, later) in mounted.iter().enumerate() {
        if mounted[..i]
            .iter()
            .any(|earlier| strictly_under(&earlier.dst, &later.dst))
        {
            return refuse(&later.dst, Why::AncestorAfterDescendant);
        }
    }
    Ok(())
}

/// The image of the host path `h` under a mount with a source, if it lies
/// strictly inside it.
fn image_of(m: &Mounted, h: &str) -> Option<String> {
    let src = m.src.as_deref()?;
    if !strictly_under(h, src) {
        return None;
    }
    let rel = Path::new(h).strip_prefix(src).ok()?;
    Some(Path::new(&m.dst).join(rel).display().to_string())
}

/// (iii) Every protected host path inside a mount is laid read-only over
/// itself by a later mount; one dropped as absent is shown by none.
fn overlays(mounted: &[Mounted], protected: &Protected) -> Result<(), Violation> {
    for h in &protected.overlays {
        for (i, m) in mounted.iter().enumerate() {
            let Some(image) = image_of(m, h) else {
                continue;
            };
            match mounted[i + 1..].iter().find(|later| later.dst == image) {
                None => return refuse(&image, Why::OverlayMissing),
                Some(later) if !later.ro => return refuse(&image, Why::OverlayMode),
                Some(_) => {}
            }
        }
    }
    for h in &protected.absent {
        for m in mounted {
            if let Some(image) = image_of(m, h) {
                if mounted.iter().any(|shown| shown.dst == image) {
                    return refuse(&image, Why::OverlayAtAbsent);
                }
            }
        }
    }
    Ok(())
}

/// The deepest mount that shows files whose destination holds `at`.
fn nearest<'a>(mounted: &'a [Mounted], at: &str) -> Option<&'a Mounted> {
    mounted
        .iter()
        .filter(|m| m.shows_files() && Path::new(at).starts_with(&m.dst))
        .max_by_key(|m| Path::new(&m.dst).components().count())
}

fn as_is(nearest: Option<&Mounted>, chosen: &Chosen) -> bool {
    let Some(m) = nearest.filter(|m| m.planned() == Some(Kind::Mapped)) else {
        return false;
    };
    chosen.maps.iter().any(|map| {
        map.host() == m.src.as_deref().unwrap_or_default()
            && map.to().unwrap_or(map.host()) == m.dst
            && map.ctxloom_home() == HomeView::AsIs
    })
}

/// (iv) Every existing sensitive entry under a mount that covers the ctxloom
/// home is masked at its image, unless the nearest mount is a map saying
/// `as-is`; no mask lies over a mount's destination, since podman applies its
/// masks after every mount.
fn masks(
    mounted: &[Mounted],
    podman_masks: &[String],
    chosen: &Chosen,
    protected: &Protected,
) -> Result<(), Violation> {
    let masked: Vec<&str> = podman_masks
        .iter()
        .map(String::as_str)
        .chain(
            mounted
                .iter()
                .filter(|m| m.is_mask())
                .map(|m| m.dst.as_str()),
        )
        .collect();
    for m in mounted.iter().filter(|m| m.shows_files()) {
        let Some(src) = m.src.as_deref() else {
            continue;
        };
        if !Path::new(&protected.home).starts_with(src) {
            continue;
        }
        for s in &protected.sensitive {
            let Ok(rel) = Path::new(s).strip_prefix(src) else {
                continue;
            };
            let image = Path::new(&m.dst).join(rel).display().to_string();
            if !masked.contains(&image.as_str()) && !as_is(nearest(mounted, &image), chosen) {
                return refuse(&image, Why::MaskMissing);
            }
        }
    }
    for mask in &masked {
        if mounted
            .iter()
            .filter(|m| !m.is_mask())
            .any(|m| Path::new(&m.dst).starts_with(mask))
        {
            return refuse(mask, Why::MaskOverMount);
        }
    }
    Ok(())
}

/// A mount is protective when it is there to hold content under a name:
/// private state, a mask, and a project, checkout or live project below a
/// writable user map.
fn protective_dsts<'a>(mounted: &'a [Mounted], podman_masks: &'a [String]) -> Vec<&'a str> {
    let mut all: Vec<&str> = podman_masks.iter().map(String::as_str).collect();
    for m in mounted {
        let held = match m.planned() {
            Some(Kind::PrivateState) => true,
            Some(Kind::Project | Kind::LiveProject | Kind::Checkout) => {
                under_writable_map(mounted, &m.dst)
            }
            _ => m.is_mask(),
        };
        if held {
            all.push(&m.dst);
        }
    }
    all
}

fn under_writable_map(mounted: &[Mounted], dst: &str) -> bool {
    mounted
        .iter()
        .filter(|m| !m.is_anchor() && !m.is_mask() && strictly_under(dst, &m.dst))
        .max_by_key(|m| Path::new(&m.dst).components().count())
        .is_some_and(|w| w.planned() == Some(Kind::Mapped) && !w.ro)
}

/// (v) Every strict ancestor of a protective mount or mask whose nearest
/// enclosing mount is writable is itself a mount destination, so a container
/// cannot rename it away with the protection.
fn anchors(mounted: &[Mounted], podman_masks: &[String]) -> Result<(), Violation> {
    for n in protective_dsts(mounted, podman_masks) {
        for a in Path::new(n).ancestors().skip(1) {
            let a_str = a.display().to_string();
            if a_str == "/" || mounted.iter().any(|m| m.dst == a_str) {
                continue;
            }
            let enclosing = mounted
                .iter()
                .filter(|m| strictly_under(&a_str, &m.dst))
                .max_by_key(|m| Path::new(&m.dst).components().count());
            if enclosing.is_some_and(|e| !e.ro) {
                return refuse(&a_str, Why::AnchorMissing);
            }
        }
    }
    Ok(())
}

/// (vii) An overlay or an anchor shows the host path its destination has in
/// the deepest mount that holds it.
fn derivation(mounted: &[Mounted]) -> Result<(), Violation> {
    for m in mounted {
        let derived = matches!(
            m.planned(),
            Some(Kind::Hooks | Kind::PrivateState | Kind::Anchor)
        );
        let (true, Some(src)) = (derived, m.src.as_deref()) else {
            continue;
        };
        let holder = mounted
            .iter()
            .filter(|b| b.src.is_some() && strictly_under(&m.dst, &b.dst))
            .max_by_key(|b| Path::new(&b.dst).components().count());
        let expected = holder.and_then(|b| {
            let rel = Path::new(&m.dst).strip_prefix(&b.dst).ok()?;
            Some(Path::new(b.src.as_deref()?).join(rel).display().to_string())
        });
        if expected.as_deref() != Some(src) {
            return refuse(&m.dst, Why::SourceNotDerived);
        }
    }
    Ok(())
}
