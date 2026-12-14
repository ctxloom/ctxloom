//! Settings through the kernel (`Harness`): a file's change is recorded
//! once, a re-read of it nothing.

#![allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
#![allow(
    clippy::result_large_err,
    reason = "the generated `Failed` a decision answers is not ours to box"
)]

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::testing::{block_on_ready, Harness, Samples};
use angzarr_embedded::v1::{Cover, FactOrigin, ReferenceBook};
use angzarr_embedded::{Any, Handled, Kernel, OnRetryable, Payload, ReferenceBookExt, Registry};

use crate::{
    settings_root, RecordHomeWriteNarrowed, RecordSettingsObserved, SettingsAggregate,
    SettingsKind, UserSettingsEvent, SETTINGS_DOMAIN,
};

/// The settings aggregate as the kernel runs it: its generated adapter.
type Adapter = crate::adapters::UserSettings<SettingsAggregate>;

const CLAUDE: SettingsKind = SettingsKind::ClaudeSettings;
const OPENCODE: SettingsKind = SettingsKind::OpencodeConfig;

struct Settings {
    harness: Harness<Adapter>,
    /// The clock the facts are sampled from, in order.
    clock: Samples,
    /// Deliveries so far: each scan is its own fact, so the aggregate (not
    /// the kernel's duplicate check) is what drops an unchanged re-read.
    deliveries: u32,
}

impl Settings {
    fn new() -> Settings {
        let mut registry = Registry::new();
        crate::register_user_settings(&mut registry, SettingsAggregate::default).unwrap();
        let cover = Cover {
            aggregate: SETTINGS_DOMAIN.to_string(),
            root: Some(settings_root()),
            edition: None,
        };
        Settings {
            harness: Harness::new(registry, cover).with_samples(Samples::starting_at(100)),
            clock: Samples::starting_at(100),
            deliveries: 0,
        }
    }

    /// `fact` recorded under the external id `key`: the events it recorded.
    fn record(&mut self, fact: impl DomainMessage, key: String) -> Vec<UserSettingsEvent> {
        let book = ReferenceBook::fact(
            self.cover(),
            Any::from_msg(&fact.to_wire()).unwrap(),
            FactOrigin {
                external_id: key,
                description: String::new(),
            },
        );
        let sampled = self.clock.next_sample();
        let kernel = Kernel::new(self.harness.registry()).on_retryable(OnRetryable {
            max_retries: 0,
            ..OnRetryable::default()
        });
        let recorded =
            block_on_ready(kernel.record::<Adapter, _>(self.harness.store(), book, &sampled))
                .expect("a fact is never refused");
        let Handled::Applied(recorded) = recorded else {
            return Vec::new();
        };
        recorded
            .books()
            .iter()
            .filter(|book| book.cover.as_ref() == Some(&self.cover()))
            .flat_map(|book| &book.pages)
            .map(|page| match &page.body {
                Some(angzarr_embedded::v1::event_page::Body::Event(event)) => {
                    UserSettingsEvent::from_any(event).expect("an event of ours")
                }
                other => panic!("not a domain event: {other:?}"),
            })
            .collect()
    }

    fn observe(&mut self, fact: RecordSettingsObserved) -> Vec<UserSettingsEvent> {
        self.deliveries += 1;
        let key = format!(
            "settings:{:?}:{}:{}",
            fact.kind, fact.content_id, self.deliveries
        );
        self.record(fact, key)
    }

    fn cover(&self) -> Cover {
        Cover {
            aggregate: SETTINGS_DOMAIN.to_string(),
            root: Some(settings_root()),
            edition: None,
        }
    }
}

fn file(kind: SettingsKind, id: &str, bytes: &str) -> RecordSettingsObserved {
    RecordSettingsObserved {
        kind,
        path: "/home/u/.claude/settings.json".to_string(),
        present: true,
        content_id: id.to_string(),
        content: bytes.as_bytes().to_vec(),
        sealed: Vec::new(),
    }
}

fn gone(kind: SettingsKind) -> RecordSettingsObserved {
    RecordSettingsObserved {
        kind,
        path: String::new(),
        present: false,
        content_id: String::new(),
        content: Vec::new(),
        sealed: Vec::new(),
    }
}

/// The first sighting of a settings file records its content id and bytes at
/// sequence zero.
#[test]
fn a_file_seen_first_is_recorded_with_its_bytes() {
    let mut settings = Settings::new();
    let events = settings.observe(file(CLAUDE, "c1", "{}"));
    let [UserSettingsEvent::SettingsObserved(seen)] = &events[..] else {
        panic!("one SettingsObserved: {events:?}");
    };
    assert_eq!(
        (seen.content_id.as_str(), seen.content.as_slice()),
        ("c1", b"{}".as_slice())
    );
    let state = settings.harness.state();
    let held = &state.state().files[&CLAUDE];
    assert_eq!((held.sequence, held.content_id.as_str()), (0, "c1"));
}

/// Re-observing unchanged content, even from another path or delivery, records
/// nothing.
#[test]
fn the_same_content_again_records_nothing() {
    let mut settings = Settings::new();
    settings.observe(file(CLAUDE, "c1", "{}"));
    // A second delivery under another key: the aggregate still adds nothing.
    let mut again = file(CLAUDE, "c1", "{}");
    again.path = "/elsewhere".to_string();
    assert!(settings.observe(again).is_empty());
}

/// Changed content is recorded at the next sequence of its own kind, leaving
/// the other kinds' files untouched.
#[test]
fn changed_content_is_recorded_at_its_own_sequence_per_kind() {
    let mut settings = Settings::new();
    settings.observe(file(CLAUDE, "c1", "{}"));
    settings.observe(file(OPENCODE, "o1", "{\"a\":1}"));
    let events = settings.observe(file(CLAUDE, "c2", "{\"b\":2}"));
    assert_eq!(events.len(), 1);
    let state = settings.harness.state();
    let files = &state.state().files;
    assert_eq!(files[&CLAUDE].content_id, "c2");
    assert_eq!(files[&CLAUDE].sequence, 2);
    assert_eq!(files[&OPENCODE].sequence, 1, "the other kind is untouched");
}

/// A file disappearing is recorded once; an absent file never seen before, or
/// already recorded gone, records nothing.
#[test]
fn a_file_that_goes_is_recorded_once_and_a_file_never_seen_absent_is_nothing() {
    let mut settings = Settings::new();
    assert!(settings.observe(gone(CLAUDE)).is_empty(), "never there");
    settings.observe(file(CLAUDE, "c1", "{}"));
    let events = settings.observe(gone(CLAUDE));
    let [UserSettingsEvent::SettingsObserved(seen)] = &events[..] else {
        panic!("one SettingsObserved: {events:?}");
    };
    assert!(!seen.present);
    assert!(!settings.harness.state().state().files[&CLAUDE].present);
    assert!(settings.observe(gone(CLAUDE)).is_empty(), "gone already");
}

/// The settings stream has one fixed root and the stored name
/// `users/me/settings`.
#[test]
fn the_stream_root_is_one_fixed_name() {
    assert_eq!(settings_root(), settings_root());
    assert_eq!(crate::SETTINGS_NAME, "users/me/settings");
}

/// Every file survives the anchor with its sequence, path, presence, content
/// id and bytes: a present one, and one that went.
#[test]
fn settings_with_files_present_and_gone_are_the_settings_their_anchor_restores() {
    let settings = crate::UserSettings {
        files: [
            (
                CLAUDE,
                crate::ObservedFile {
                    sequence: 4,
                    path: "/h/.claude/settings.json".to_string(),
                    present: true,
                    content_id: "c1".to_string(),
                    content: b"{\"a\":1}".to_vec(),
                },
            ),
            (
                OPENCODE,
                crate::ObservedFile {
                    sequence: 9,
                    path: "/h/opencode.json".to_string(),
                    present: false,
                    content_id: String::new(),
                    content: Vec::new(),
                },
            ),
        ]
        .into(),
        home_writes_disabled: ["distill-target".to_string()].into(),
    };
    let restored = crate::aggregate::settings_of(crate::aggregate::anchor_of(&settings));
    assert_eq!(restored, settings);
}

/// The snapshot of folded settings restores the settings the fold made.
#[test]
fn settings_restored_from_their_snapshot_are_the_settings_the_fold_made() {
    let mut settings = Settings::new();
    settings.observe(file(CLAUDE, "c1", "{}"));
    settings.observe(file(OPENCODE, "o1", "{}"));
    settings.observe(gone(CLAUDE));
    let folded = settings.harness.state();
    assert_eq!(folded.state().files.len(), 2);
    let anchor =
        crate::domain::UserSettings::snapshot(&folded.0).expect("settings offer a snapshot");
    let mut restored = SettingsAggregate::default();
    crate::domain::UserSettings::restore(&mut restored, anchor).unwrap();
    assert_eq!(restored.state(), folded.state());
}

fn narrow(settings: &mut Settings, entry: &str, disabled: bool) -> Vec<UserSettingsEvent> {
    settings.deliveries += 1;
    let fact = RecordHomeWriteNarrowed {
        entry: entry.to_string(),
        disabled,
    };
    let key = format!("home-write:{entry}:{disabled}:{}", settings.deliveries);
    settings.record(fact, key)
}

/// The user disabling a predefined home write entry is recorded and held; the same again records nothing.
#[test]
fn a_disabled_home_write_is_recorded_once() {
    let mut settings = Settings::new();
    let events = narrow(&mut settings, "distill-target", true);
    assert!(matches!(events.as_slice(), [UserSettingsEvent::HomeWriteNarrowed(n)] if n.disabled));
    assert!(narrow(&mut settings, "distill-target", true).is_empty());
    let state = settings.harness.state();
    assert!(state
        .state()
        .home_writes_disabled
        .contains("distill-target"));
}

/// Restoring an entry removes it from the disabled set; restoring one never disabled records nothing.
#[test]
fn a_restored_home_write_leaves_the_disabled_set() {
    let mut settings = Settings::new();
    assert!(narrow(&mut settings, "distill-target", false).is_empty());
    narrow(&mut settings, "distill-target", true);
    let events = narrow(&mut settings, "distill-target", false);
    assert!(matches!(events.as_slice(), [UserSettingsEvent::HomeWriteNarrowed(n)] if !n.disabled));
    let state = settings.harness.state();
    assert!(state.state().home_writes_disabled.is_empty());
}
