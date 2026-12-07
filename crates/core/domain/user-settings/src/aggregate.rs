//! The user-settings aggregate on angzarr-embedded's markup: facts in, the
//! change recorded.

use angzarr_embedded::markup::{
    pack_message, Bug, Context, FactEmit, PageContext, Report, Snapshots,
};
use angzarr_embedded_macros::{aggregate, applies, handles_fact};

use crate::{RecordSettingsObserved, SettingsEvent, SettingsObserved, UserSettings};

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

/// Snapshots the folded settings as their anchor, which holds every file as
/// the stream last observed it (its sequence, path, presence, content id and
/// bytes).
impl Snapshots for SettingsAggregate {
    type Anchor = crate::generated::UserSettingsState;

    fn snapshot(&self) -> Option<Self::Anchor> {
        Some(anchor_of(&self.settings))
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
        self.settings = settings_of(anchor);
        Ok(())
    }
}

/// The settings as their anchor.
pub(crate) fn anchor_of(settings: &UserSettings) -> crate::generated::UserSettingsState {
    crate::generated::UserSettingsState {
        content_ids: Default::default(),
        files: settings
            .files
            .iter()
            .map(|(kind, file)| crate::generated::ObservedFileState {
                kind: *kind,
                sequence: file.sequence,
                path: file.path.clone(),
                present: file.present,
                content_id: file.content_id.clone(),
                content: file.content.clone(),
            })
            .collect(),
    }
}

/// The settings an anchor holds.
pub(crate) fn settings_of(anchor: crate::generated::UserSettingsState) -> UserSettings {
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
    }
}

#[aggregate(domain = "user-settings", command = crate::UserSettingsStateCommand, event = SettingsEvent)]
impl SettingsAggregate {
    /// A scan of one settings file: recorded when it says something the
    /// stream does not hold (new content, the file gone or back), else
    /// nothing, so a re-read of an unchanged file adds no event.
    #[handles_fact(RecordSettingsObserved)]
    fn observed(&self, fact: RecordSettingsObserved, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let event = self
            .settings
            .differs(fact.kind, fact.present, &fact.content_id)
            .then_some(SettingsObserved {
                kind: fact.kind,
                path: fact.path,
                present: fact.present,
                content_id: fact.content_id,
                content: fact.content,
                sealed: fact.sealed,
            });
        Ok(FactEmit::of(event.map(|event| pack_message(&event))))
    }

    #[applies(SettingsObserved)]
    fn settings_observed(&mut self, event: SettingsObserved, page: &PageContext) {
        self.settings.apply(event, page.sequence);
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
