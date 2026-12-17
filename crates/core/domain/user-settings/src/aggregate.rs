//! The user-settings aggregate on angzarr-embedded's markup: facts in, the
//! change recorded.

use angzarr_embedded::markup::{Context, PageContext, Report};

use crate::{
    Bug, HomeWriteNarrowed, RecordHomeWriteNarrowed, RecordHomeWriteNarrowedEmits,
    RecordSettingsObserved, RecordSettingsObservedEmits, SettingsObserved, UserSettings,
};

#[derive(Clone, Debug, Default)]
pub struct SettingsAggregate {
    settings: UserSettings,
}

impl SettingsAggregate {
    /// The folded settings.
    pub fn state(&self) -> &UserSettings {
        &self.settings
    }
}

/// The settings as their anchor.
pub(crate) fn anchor_of(settings: &UserSettings) -> crate::state_layer::UserSettingsState {
    crate::state_layer::UserSettingsState {
        content_ids: Default::default(),
        files: settings
            .files
            .iter()
            .map(|(kind, file)| crate::domain::ObservedFileState {
                kind: *kind,
                sequence: file.sequence,
                path: file.path.clone(),
                present: file.present,
                content_id: file.content_id.clone(),
                content: file.content.clone(),
            })
            .collect(),
        home_writes_disabled: settings.home_writes_disabled.iter().cloned().collect(),
    }
}

/// The settings an anchor holds.
pub(crate) fn settings_of(anchor: crate::state_layer::UserSettingsState) -> UserSettings {
    UserSettings {
        files: anchor
            .files
            .into_iter()
            .map(|file| {
                (
                    file.kind,
                    crate::ObservedFile {
                        sequence: file.sequence,
                        path: file.path,
                        present: file.present,
                        content_id: file.content_id,
                        content: file.content,
                    },
                )
            })
            .collect(),
        home_writes_disabled: anchor.home_writes_disabled.into_iter().collect(),
    }
}

/// The user-settings interface the proto declares: the trait is the domain layer's, named like
/// the component, which the plain `UserSettings` of the folded settings shadows at the root.
impl crate::domain::UserSettings for SettingsAggregate {
    /// A scan of one settings file: recorded when it says something the
    /// stream does not hold (new content, the file gone or back), else
    /// nothing, so a re-read of an unchanged file adds no event.
    fn record_settings_observed(
        &self,
        fact: &RecordSettingsObserved,
        _ctx: &Context,
    ) -> Result<RecordSettingsObservedEmits, Bug> {
        let fact = fact.clone();
        Ok(self
            .settings
            .differs(fact.kind, fact.present, &fact.content_id)
            .then_some(SettingsObserved {
                kind: fact.kind,
                path: fact.path,
                present: fact.present,
                content_id: fact.content_id,
                content: fact.content,
                sealed: fact.sealed,
            })
            .map_or_else(RecordSettingsObservedEmits::none, Into::into))
    }

    /// The user narrows or restores a predefined home write entry: recorded
    /// only when it changes what the stream holds.
    fn record_home_write_narrowed(
        &self,
        fact: &RecordHomeWriteNarrowed,
        _ctx: &Context,
    ) -> Result<RecordHomeWriteNarrowedEmits, Bug> {
        let fact = fact.clone();
        Ok(self
            .settings
            .narrows(&fact.entry, fact.disabled)
            .then_some(HomeWriteNarrowed {
                entry: fact.entry,
                disabled: fact.disabled,
            })
            .map_or_else(RecordHomeWriteNarrowedEmits::none, Into::into))
    }

    fn apply_home_write_narrowed(
        state: &mut Self,
        event: &HomeWriteNarrowed,
        _page: &PageContext<'_>,
    ) {
        state.settings.narrow(&event.entry, event.disabled);
    }

    fn apply_settings_observed(state: &mut Self, event: &SettingsObserved, page: &PageContext<'_>) {
        state.settings.apply(event.clone(), page.sequence.sequence);
    }

    /// Snapshots the folded settings as their anchor, which holds every file as
    /// the stream last observed it (its sequence, path, presence, content id and
    /// bytes).
    fn snapshot(&self) -> Option<crate::state_layer::UserSettingsState> {
        Some(anchor_of(&self.settings))
    }

    fn restore(&mut self, anchor: crate::state_layer::UserSettingsState) -> Result<(), Report> {
        self.settings = settings_of(anchor);
        Ok(())
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
