//! The order in which what a role gives is given: one sorting function, handed in where the texts are put together, so that another can
//! take its place. It is a function and not an interface; the default is [`by_tag_single_bundle`].

use crate::item::Item;

/// How an item was reached: by a tag a profile selects by, by being named singly, or as part of a whole bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reach {
    Tag,
    Single,
    Bundle,
}

/// An item that is to be given, and how it was reached (the strongest way, where it was reached in several).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reached {
    pub item: Item,
    pub reach: Reach,
}

/// The sorting function: the items in the order they are given.
pub type Order = fn(Vec<Reached>) -> Vec<Reached>;

/// Those reached by a tag, then single ones, then those of bundles, each group by name (then by bundle, where two have one name); the
/// kinds apart, in the order fragment, command, skill, server, hook. No priority counts. `[inferred]`
pub fn by_tag_single_bundle(mut items: Vec<Reached>) -> Vec<Reached> {
    items.sort_by(|a, b| {
        (a.item.kind, a.reach, &a.item.name, &a.item.bundle).cmp(&(
            b.item.kind,
            b.reach,
            &b.item.name,
            &b.item.bundle,
        ))
    });
    items
}
