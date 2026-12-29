//! Collect, leave out, order: what a role's profiles give, for every kind of item.
//!
//! Each profile of the role (its parents already folded into it) reaches items: by a tag, singly, or through a whole bundle. What the
//! profile leaves out is taken from what it reaches, and from that alone: another profile of the role that reaches the same item still
//! gives it. A single command or skill that a profile names limits the commands or skills of that profile's own bundles, and of no
//! other's. The result lists every item once, whatever the way it was reached, with its state and the reason.

use std::collections::{BTreeMap, BTreeSet};

use crate::input::{Ask, Besides, Bundle, Catalog, Piece, Profile};
use crate::item::{Item, Kind, Reason, State};
use crate::order::{Order, Reach, Reached};

/// What the role's profiles make of the library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loadout {
    /// The items that are given, in the order they are given, then those left out, then those that are missing.
    pub items: Vec<Item>,
    /// The references of the fragments whose distilled form is given in place of their text.
    pub distilled: BTreeSet<String>,
}

impl Loadout {
    /// The items that are given, in order.
    pub fn given(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| i.state == State::Given)
    }

    /// The items that a new worker is refused for, unless the person goes on without them (`--degraded`).
    pub fn refusals(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| i.refuses())
    }
}

type Key = (Kind, String, String);

fn key(kind: Kind, bundle: &Bundle, piece: &Piece) -> Key {
    (kind, bundle.reference.clone(), piece.name.clone())
}

fn kind_pieces(kind: Kind, bundle: &Bundle) -> &[Piece] {
    match kind {
        Kind::Fragment => &bundle.fragments,
        Kind::Command => &bundle.commands,
        Kind::Skill => &bundle.skills,
        Kind::Server => &bundle.servers,
        Kind::Hook => &bundle.hooks,
        Kind::Bundle | Kind::Profile | Kind::Tag | Kind::Denial | Kind::Companion => &[],
    }
}

fn find<'a>(catalog: &'a Catalog, kind: Kind, ask: &Ask) -> Option<(&'a Bundle, &'a Piece)> {
    let in_bundle = |bundle: &'a Bundle| {
        kind_pieces(kind, bundle)
            .iter()
            .find(|p| p.name == ask.name)
            .map(|p| (bundle, p))
    };
    match &ask.bundle {
        Some(reference) => catalog.bundle(reference).and_then(in_bundle),
        None => catalog.bundles.iter().find_map(in_bundle),
    }
}

fn missing(kind: Kind, name: &str, bundle: &str, reason: Reason) -> Item {
    Item {
        kind,
        name: name.to_owned(),
        bundle: bundle.to_owned(),
        source: String::new(),
        id: String::new(),
        state: State::Missing,
        reason,
    }
}

/// What one profile reaches, and how.
struct Reaches<'a> {
    catalog: &'a Catalog,
    mine: BTreeMap<Key, Reach>,
    said: Vec<Item>,
}

impl Reaches<'_> {
    fn reach(&mut self, key: Key, reach: Reach) {
        self.mine
            .entry(key)
            .and_modify(|held| *held = (*held).min(reach))
            .or_insert(reach);
    }

    fn whole(&mut self, bundle: &Bundle, commands: bool, skills: bool) {
        for kind in [Kind::Fragment, Kind::Server, Kind::Hook] {
            for piece in kind_pieces(kind, bundle) {
                self.reach(key(kind, bundle, piece), Reach::Bundle);
            }
        }
        for (kind, wanted) in [(Kind::Command, commands), (Kind::Skill, skills)] {
            if wanted {
                for piece in kind_pieces(kind, bundle) {
                    self.reach(key(kind, bundle, piece), Reach::Bundle);
                }
            }
        }
    }

    fn single(&mut self, kind: Kind, asks: &[Ask]) {
        for ask in asks {
            match find(self.catalog, kind, ask) {
                // Naming singly what a whole bundle of this profile (or a tag) brings names nothing new: it keeps its way of being reached.
                Some((bundle, piece)) => {
                    let key = key(kind, bundle, piece);
                    if !self.mine.contains_key(&key) {
                        self.reach(key, Reach::Single);
                    }
                }
                None => self.said.push(missing(
                    kind,
                    &ask.name,
                    ask.bundle.as_deref().unwrap_or_default(),
                    Reason::NotThere,
                )),
            }
        }
    }

    fn tagged(&mut self, tag: &str) {
        let mut carried = false;
        for bundle in &self.catalog.bundles {
            for piece in bundle
                .fragments
                .iter()
                .filter(|p| p.tags.iter().any(|t| t == tag))
            {
                carried = true;
                self.mine
                    .entry(key(Kind::Fragment, bundle, piece))
                    .and_modify(|held| *held = Reach::Tag)
                    .or_insert(Reach::Tag);
            }
        }
        if !carried {
            self.said
                .push(missing(Kind::Tag, tag, "", Reason::NoCarrier));
        }
    }

    /// Takes from what the profile reaches what it leaves out, and says which.
    fn leave_out(&mut self, kind: Kind, asks: &[Ask]) -> Vec<Key> {
        let gone: Vec<Key> = self
            .mine
            .keys()
            .filter(|(k, bundle, name)| {
                *k == kind && asks.iter().any(|ask| ask.matches(bundle, name))
            })
            .cloned()
            .collect();
        for key in &gone {
            self.mine.remove(key);
        }
        gone
    }
}

/// The prefix of the names of bundles that the companions own, which no other bundle may have.
const KEPT: &str = "bin-companion-";

/// What one profile reaches of the catalog, less what it leaves out, with what it left out and what it names that is not there.
fn reach_of<'a>(
    catalog: &'a Catalog,
    profile: &Profile,
    registered: &[String],
) -> (Reaches<'a>, Vec<Key>) {
    let mut reaches = Reaches {
        catalog,
        mine: BTreeMap::new(),
        said: Vec::new(),
    };
    for parent in &profile.missing_parents {
        reaches
            .said
            .push(missing(Kind::Profile, parent, "", Reason::NotThere));
    }
    // A profile that names single commands (or skills) gives those of its bundles that it names, and no others.
    let (picks_commands, picks_skills) = (!profile.commands.is_empty(), !profile.skills.is_empty());
    for reference in &profile.bundles {
        if catalog.reserved.contains(reference) {
            reaches
                .said
                .push(missing(Kind::Bundle, reference, "", Reason::NameKept));
            continue;
        }
        match catalog.bundle(reference) {
            Some(bundle) => reaches.whole(bundle, !picks_commands, !picks_skills),
            // A name that is kept for companions and that nothing brings is told as a kept name, not as a bundle that is not there: a
            // bundle of that name is refused wherever it is made, so a profile that names it names what cannot be, and says so. [inferred]
            None if reference.starts_with(KEPT) => {
                reaches
                    .said
                    .push(missing(Kind::Bundle, reference, "", Reason::NameKept))
            }
            None => reaches
                .said
                .push(missing(Kind::Bundle, reference, "", Reason::NotThere)),
        }
    }
    // What the role is given besides: reached like a bundle of the profile, but no pick of the profile limits it. One that is not in the
    // catalog was not had, and is said where it was asked for.
    for bundle in registered.iter().filter_map(|r| catalog.bundle(r)) {
        reaches.whole(bundle, true, true);
    }
    for tag in &profile.tags {
        reaches.tagged(tag);
    }
    reaches.single(Kind::Fragment, &profile.fragments);
    reaches.single(Kind::Command, &profile.commands);
    reaches.single(Kind::Skill, &profile.skills);
    let gone = [
        reaches.leave_out(Kind::Fragment, &profile.leave_out_fragments),
        reaches.leave_out(Kind::Server, &profile.leave_out_servers),
    ]
    .concat();
    (reaches, gone)
}

/// The item that `kind`'s piece `name` of `bundle_ref` is, given; none where the catalog does not hold it.
fn given_item(catalog: &Catalog, kind: Kind, bundle_ref: &str, name: &str) -> Option<Item> {
    let bundle = catalog.bundle(bundle_ref)?;
    let piece = kind_pieces(kind, bundle).iter().find(|p| p.name == name)?;
    Some(Item {
        kind,
        name: name.to_owned(),
        bundle: bundle_ref.to_owned(),
        source: bundle.source.clone(),
        id: piece.id.clone(),
        state: State::Given,
        reason: Reason::None,
    })
}

/// What the role's `profiles` give of `catalog`, in the order `order` gives.
pub fn collect(catalog: &Catalog, profiles: &[Profile], order: Order) -> Loadout {
    collect_with(catalog, profiles, &Besides::default(), order)
}

/// As [`collect`], with what the role is given besides its profiles' and what the person leaves out of it.
pub fn collect_with(
    catalog: &Catalog,
    profiles: &[Profile],
    besides: &Besides,
    order: Order,
) -> Loadout {
    // Each given item with the way it was reached and when it was first reached (which bundle holds a server's name).
    let mut given: BTreeMap<Key, (Reach, usize)> = BTreeMap::new();
    let mut left_out: BTreeMap<Key, String> = BTreeMap::new();
    let mut said: Vec<Item> = Vec::new();
    // A role with no profile is still given what it is given besides.
    let alone = [Profile::default()];
    let profiles = match profiles.is_empty() && !besides.registered.is_empty() {
        true => &alone[..],
        false => profiles,
    };
    for profile in profiles {
        let (mut reaches, gone) = reach_of(catalog, profile, &besides.registered);
        for key in gone {
            left_out.entry(key).or_insert_with(|| profile.name.clone());
        }
        said.append(&mut reaches.said);
        for (key, reach) in reaches.mine {
            let seen = given.len();
            given
                .entry(key)
                .and_modify(|(held, _)| *held = (*held).min(reach))
                .or_insert((reach, seen));
        }
    }
    // What the person's own settings leave out comes out of everything that any profile reached; an entry that finds nothing is no error.
    let mut by_person: BTreeSet<Key> = BTreeSet::new();
    for (kind, asks) in [
        (Kind::Fragment, &besides.leave_out_fragments),
        (Kind::Server, &besides.leave_out_servers),
    ] {
        let gone: Vec<Key> = given
            .keys()
            .filter(|(k, bundle, name)| {
                *k == kind && asks.iter().any(|ask| ask.matches(bundle, name))
            })
            .cloned()
            .collect();
        for key in gone {
            given.remove(&key);
            // Said once: a profile that left it out says it already.
            if !left_out.contains_key(&key) {
                by_person.insert(key);
            }
        }
    }
    let mut out = Loadout::default();
    let mut reached: Vec<Reached> = Vec::new();
    // The first bundle that brings a server of a name holds it; the others' are said, and not given.
    let mut holders: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for ((kind, bundle, name), (_, seen)) in &given {
        if *kind == Kind::Server && holders.get(name).is_none_or(|(first, _)| seen < first) {
            holders.insert(name.clone(), (*seen, bundle.clone()));
        }
    }
    for ((kind, bundle_ref, name), (reach, _)) in &given {
        let Some(mut item) = given_item(catalog, *kind, bundle_ref, name) else {
            continue;
        };
        if let Some((_, held_by)) = holders
            .get(name)
            .filter(|(_, held)| *kind == Kind::Server && held != bundle_ref)
        {
            item.state = State::Missing;
            item.reason = Reason::Claimed {
                held_by: held_by.clone(),
            };
            said.push(item);
            continue;
        }
        distil(catalog, &mut item, &mut out.distilled);
        reached.push(Reached {
            item,
            reach: *reach,
        });
    }
    out.items = order(reached).into_iter().map(|r| r.item).collect();
    for ((kind, bundle_ref, name), profile) in left_out {
        let key = (kind, bundle_ref, name);
        if given.contains_key(&key) {
            continue;
        }
        if let Some(mut item) = given_item(catalog, key.0, &key.1, &key.2) {
            item.state = State::LeftOut;
            item.reason = Reason::LeftOutBy { profile };
            out.items.push(item);
        }
    }
    for (kind, bundle_ref, name) in by_person {
        if let Some(mut item) = given_item(catalog, kind, &bundle_ref, &name) {
            item.state = State::LeftOut;
            item.reason = Reason::LeftOutByPerson;
            out.items.push(item);
        }
    }
    let mut once = BTreeSet::new();
    for item in said {
        if once.insert((item.kind, item.name.clone(), item.bundle.clone())) {
            out.items.push(item);
        }
    }
    out
}

/// A fragment's distilled form is given only while it was made from the text as it is now; otherwise the original is, and that is said.
fn distil(catalog: &Catalog, item: &mut Item, distilled: &mut BTreeSet<String>) {
    if item.kind != Kind::Fragment || !catalog.prefer_distilled {
        return;
    }
    let form = catalog
        .bundle(&item.bundle)
        .and_then(|b| b.fragments.iter().find(|p| p.name == item.name))
        .and_then(|p| p.distilled.as_ref());
    if let Some(form) = form {
        match form.fresh {
            true => {
                distilled.insert(item.reference());
            }
            false => item.reason = Reason::DistilledOutOfDate,
        }
    }
}

#[cfg(test)]
#[path = "collect.test.rs"]
mod tests;
