//! An item of a role's loadout (`loadout::Item`) as the record of a run holds it (`words::LoadoutItem`), and back: the same words, no
//! text and no value that could be a secret.

use loadout::{Item, Kind, Reason, State};
use words::domain::LoadoutItem;

/// The item as it is recorded.
pub fn record(item: &Item) -> LoadoutItem {
    LoadoutItem {
        kind: item.kind.word().to_owned(),
        name: item.name.clone(),
        bundle: item.bundle.clone(),
        source: item.source.clone(),
        id: item.id.clone(),
        state: item.state.word().to_owned(),
        reason: item.reason.word().to_owned(),
        reason_of: item.reason.arg().to_owned(),
    }
}

/// The item a record holds; none for a record whose kind or state this build does not know (a newer build wrote it).
pub fn item(record: &LoadoutItem) -> Option<Item> {
    Some(Item {
        kind: Kind::from_word(&record.kind)?,
        name: record.name.clone(),
        bundle: record.bundle.clone(),
        source: record.source.clone(),
        id: record.id.clone(),
        state: State::from_word(&record.state)?,
        reason: Reason::from_parts(&record.reason, &record.reason_of),
    })
}

#[cfg(test)]
#[path = "items.test.rs"]
mod tests;
