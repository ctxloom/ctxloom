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

/// What the opening recorded as given (of any kind, fragments too) and is not given now, one line for each, with the state it is in.
pub fn lost_since(opened: &[LoadoutItem], now: &[Item]) -> Vec<String> {
    opened
        .iter()
        .filter(|old| {
            old.state == "given" && !matches!(old.kind.as_str(), "bundle" | "profile" | "tag")
        })
        .filter_map(|old| {
            let here = now.iter().find(|i| {
                i.kind.word() == old.kind && i.name == old.name && i.bundle == old.bundle
            });
            let state = here.map_or("gone", |i| i.state.word());
            (state != "given").then(|| {
                format!(
                    "the {} {} of the bundle {} ({state})",
                    old.kind, old.name, old.bundle
                )
            })
        })
        .collect()
}

/// What a worker is given now of what its role brings (commands, skills, servers and hooks), against what its opening recorded, one
/// line for each that is not the same: no longer given, now given, or changed (its content is another). The fragments are the guidance's
/// to say. A worker opened before items were recorded has nothing to compare: nothing is said.
pub fn changed_since(opened: &[LoadoutItem], now: &[Item]) -> Vec<String> {
    let brings = |kind: &str| matches!(kind, "command" | "skill" | "server" | "hook");
    let given = |state: &str| state == "given";
    let mut said = Vec::new();
    let was: Vec<&LoadoutItem> = opened.iter().filter(|r| brings(&r.kind)).collect();
    for old in &was {
        let here = now
            .iter()
            .find(|i| i.kind.word() == old.kind && i.name == old.name && i.bundle == old.bundle);
        let what = format!("the {} {} of the bundle {}", old.kind, old.name, old.bundle);
        match here {
            Some(i) if given(&old.state) && given(i.state.word()) && i.id != old.id => {
                said.push(format!("{what} has changed since this worker was opened"));
            }
            Some(i) if given(&old.state) && !given(i.state.word()) => {
                said.push(format!("{what} is no longer given ({})", i.state.word()));
            }
            Some(i) if !given(&old.state) && given(i.state.word()) => {
                said.push(format!("{what} is now given"));
            }
            None if given(&old.state) => said.push(format!("{what} is no longer given (gone)")),
            _ => {}
        }
    }
    if was.is_empty() {
        return said;
    }
    for i in now
        .iter()
        .filter(|i| brings(i.kind.word()) && given(i.state.word()))
    {
        let known = was
            .iter()
            .any(|r| r.kind == i.kind.word() && r.name == i.name && r.bundle == i.bundle);
        if !known {
            said.push(format!(
                "the {} {} of the bundle {} is now given",
                i.kind.word(),
                i.name,
                i.bundle
            ));
        }
    }
    said
}

#[cfg(test)]
#[path = "items.test.rs"]
mod tests;
