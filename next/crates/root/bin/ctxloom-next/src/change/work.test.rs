//! The commands that change the library, through the use cases of `library-application` and the real files: what each writes, what it
//! refuses, and what it leaves a file as when somebody else changed it meanwhile.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ctxloom_ports::{EditorCommand, Failure};
use file_system::{Fs, Perms};
use library_application::write::requests::{AgentRequest, ProfileCreateRequest};
use library_application::write::views::Removal;
use library_application::ItemKind;
use library_application::ProfileEdit;
use test_dir::TestDir;

use super::*;
use crate::change::apply::Quiet;
use crate::change::history::NoHistory;
use crate::change::models::Never;
use crate::change::shape::Touch;
use crate::change::tell::{Nobody, Told};

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

pub(in crate::change) fn put(path: &Path, text: &str) {
    let fs = fs();
    fs.create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs.write_atomic(path, text.as_bytes(), Perms::Exact(os::Mode::FILE))
        .unwrap();
}

pub(in crate::change) fn read(path: &Path) -> Option<String> {
    fs().read(path)
        .ok()
        .map(|bytes| String::from_utf8(bytes).unwrap())
}

/// The same project's configuration at the generation that this build writes.
pub(in crate::change) const CONFIG11: &str = "schema_version: 11\nagents:\n  scribe:\n    engine:\n      use: claude-code\n    profiles: [writing]\n    runtime:\n      use: host\n";

const CONFIG: &str = "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n";

/// What the person's editor does with the text it is handed: the new text.
struct Scripted(Box<dyn Fn(&str) -> String + Send + Sync>);

impl ctxloom_ports::Editor for Scripted {
    fn edit(&self, _: &EditorCommand, _: &str, content: &str) -> Result<String, Failure> {
        Ok((self.0)(content))
    }

    fn open(&self, _: &EditorCommand, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

pub(in crate::change) struct Rig {
    pub(in crate::change) dir: TestDir,
    pub(in crate::change) project: PathBuf,
    pub(in crate::change) app: PathBuf,
    libraries: Libraries,
}

pub(in crate::change) fn rig(name: &str) -> Rig {
    let dir = TestDir::new(name);
    let project = dir.path().join("project");
    let app = project.join(".ctxloom");
    put(&app.join("config.yaml"), CONFIG);
    let bundle = app.join("content/bundles/v2/house");
    put(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    put(&bundle.join("profiles/writing.yaml"), "bundles: [house]\n");
    put(&bundle.join("fragments/rules.md"), "RULES-OLD\n");
    put(
        &bundle.join("fragments/rules.distilled.md"),
        "RULES-DISTILLED\n",
    );
    let libraries = Libraries::new(
        fs(),
        dir.path().join("home"),
        Some(dir.path().join("user")),
        dir.path().join("tmp"),
    );
    Rig {
        dir,
        project,
        app,
        libraries,
    }
}

impl Rig {
    pub(in crate::change) fn writing<'a>(
        &'a self,
        editor: impl Fn(&str) -> String + Send + Sync + 'static,
        moments: &'a dyn Moments,
    ) -> Writing<'a> {
        self.telling(editor, moments, &Nobody)
    }

    /// As [`Rig::writing`], with the daemon that is told what is done.
    pub(in crate::change) fn telling<'a>(
        &'a self,
        editor: impl Fn(&str) -> String + Send + Sync + 'static,
        moments: &'a dyn Moments,
        told: &'a dyn Told,
    ) -> Writing<'a> {
        self.with_history(editor, (moments, told), &NoHistory)
    }

    /// As [`Rig::writing`], with a history that is kept.
    pub(in crate::change) fn with_history<'a>(
        &'a self,
        editor: impl Fn(&str) -> String + Send + Sync + 'static,
        (moments, told): (&'a dyn Moments, &'a dyn Told),
        versioned: &'a dyn crate::change::history::Versioned,
    ) -> Writing<'a> {
        self.asking(editor, (moments, told, versioned), &Never)
    }

    /// As [`Rig::writing`], with the models that may be asked.
    pub(in crate::change) fn asking<'a>(
        &'a self,
        editor: impl Fn(&str) -> String + Send + Sync + 'static,
        (moments, told, versioned): (
            &'a dyn Moments,
            &'a dyn Told,
            &'a dyn crate::change::history::Versioned,
        ),
        models: &'a dyn crate::change::models::Models,
    ) -> Writing<'a> {
        // The type of the fs is a field of the rig's caller: the writing borrows it for as long as it is used.
        Writing {
            fs: Box::leak(Box::new(fs())),
            libraries: &self.libraries,
            folder: &self.project,
            home: self.dir.path(),
            environ: vec![("EDITOR".to_string(), "true".to_string())],
            editor: Arc::new(Scripted(Box::new(editor))),
            moments,
            told,
            versioned,
            models,
        }
    }

    pub(in crate::change) fn rules(&self) -> PathBuf {
        self.app.join("content/bundles/v2/house/fragments/rules.md")
    }
}

#[test]
fn test_a_fragment_is_created_and_the_file_with_its_ids_is_named() {
    let rig = rig("change-work-create");

    let made = rig
        .writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| library.item_create(flags, ItemKind::Fragment, "house", "tone"))
        .unwrap();

    let path = rig.app.join("content/bundles/v2/house/fragments/tone.md");
    assert!(read(&path).is_some());
    assert_eq!(made.changed.len(), 1);
    assert_eq!(
        made.changed[0].file,
        "content/bundles/v2/house/fragments/tone.md"
    );
    assert_eq!(made.changed[0].before, "");
    assert_eq!(made.changed[0].after, content_id_of(&path));
}

pub(in crate::change) fn content_id_of(path: &Path) -> String {
    crate::change::shape::content_id(&fs().read(path).unwrap())
}

#[test]
fn test_an_edit_that_changes_nothing_says_so_and_writes_nothing() {
    let rig = rig("change-work-edit-same");
    let before = content_id_of(&rig.rules());

    let made = rig
        .writing(|text| text.to_string(), &Quiet)
        .change(|library, flags| {
            library.item_edit(flags, ItemKind::Fragment, "house#fragments/rules", false)
        })
        .unwrap();

    assert_eq!(made.changed, vec![]);
    assert_eq!(content_id_of(&rig.rules()), before);
}

#[test]
fn test_a_file_changed_while_the_editor_was_open_keeps_the_other_change() {
    let rig = rig("change-work-edit-stale");
    let rules = rig.rules();
    let somebody_else = rules.clone();

    let refused = rig
        .writing(
            move |_| {
                put(&somebody_else, "THEIRS\n");
                "HERS\n".to_string()
            },
            &Quiet,
        )
        .change(|library, flags| {
            library.item_edit(flags, ItemKind::Fragment, "house#fragments/rules", false)
        })
        .err()
        .unwrap();

    assert!(
        matches!(&refused, ChangeError::Stale { path } if path.ends_with("fragments/rules.md")),
        "{refused:?}"
    );
    assert_eq!(read(&rules).as_deref(), Some("THEIRS\n"));
}

#[test]
fn test_a_removal_says_first_and_removes_only_when_told_to() {
    let rig = rig("change-work-remove");
    let rules = rig.rules();
    let distilled = rig
        .app
        .join("content/bundles/v2/house/fragments/rules.distilled.md");

    let first = rig
        .writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| {
            library.item_remove(flags, ItemKind::Fragment, "house#fragments/rules", false)
        })
        .unwrap();
    assert!(matches!(first.value, Removal::Preview(_)));
    assert!(read(&rules).is_some());

    let then = rig
        .writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| {
            library.item_remove(flags, ItemKind::Fragment, "house#fragments/rules", true)
        })
        .unwrap();

    assert!(matches!(then.value, Removal::Done(_)));
    assert_eq!(read(&rules), None);
    assert_eq!(read(&distilled), None);
    assert_eq!(then.changed.len(), 2);
    assert!(
        !fs().exists(&rig.app.join("state/trash")).unwrap()
            || fs()
                .read_dir(&rig.app.join("state/trash"))
                .unwrap()
                .is_empty()
    );
}

#[test]
fn test_a_profile_is_created_edited_and_removed() {
    let rig = rig("change-work-profile");
    let profile = rig
        .app
        .join("content/bundles/v2/house/profiles/review.yaml");

    rig.writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| {
            library.profile_create(
                flags,
                &ProfileCreateRequest {
                    name: "review".into(),
                    description: "reviews".into(),
                    bundles: vec!["house".into()],
                    target: "house".into(),
                    ..ProfileCreateRequest::default()
                },
            )
        })
        .unwrap();
    assert!(read(&profile).unwrap().contains("house"));

    let edited = rig
        .writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| {
            library.profile_modify(
                flags,
                "house#profiles/review",
                &ProfileEdit {
                    description: Some("reviews all".into()),
                    ..ProfileEdit::default()
                },
            )
        })
        .unwrap();
    assert_eq!(edited.changed.len(), 1);
    assert!(read(&profile).unwrap().contains("reviews all"));

    rig.writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| library.profile_remove(flags, "house#profiles/review", true))
        .unwrap();
    assert_eq!(read(&profile), None);
}

#[test]
fn test_a_role_is_created_edited_and_removed_in_the_configuration() {
    let rig = rig("change-work-role");
    let config = rig.app.join("config.yaml");
    put(&config, CONFIG11);

    let created = rig
        .writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| {
            library.agent_write(
                flags,
                "checker",
                &AgentRequest {
                    engine: Some("claude-code".into()),
                    profiles: Some(vec!["writing".into()]),
                    runtime: Some("host".into()),
                    ..AgentRequest::default()
                },
                false,
            )
        })
        .unwrap();
    assert_eq!(created.changed.len(), 1);
    assert_eq!(created.changed[0].file, "config.yaml");
    assert!(read(&config).unwrap().contains("checker"));

    rig.writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| library.agent_remove(flags, "checker", true))
        .unwrap();
    assert!(!read(&config).unwrap().contains("checker"));
    assert!(read(&config).unwrap().contains("scribe"));
}

#[test]
fn test_a_change_of_the_homes_configuration_lands_in_the_home_library() {
    let rig = rig("change-work-home");
    let home_config = config_files::home_library(rig.dir.path()).join("config.yaml");
    put(&home_config, "schema_version: 11\n");

    let made = rig
        .writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| {
            library.agent_write(
                flags,
                "mine",
                &AgentRequest {
                    engine: Some("claude-code".into()),
                    home: true,
                    ..AgentRequest::default()
                },
                false,
            )
        })
        .unwrap();

    assert_eq!(made.tree, config_files::home_library(rig.dir.path()));
    assert!(read(&home_config).unwrap().contains("mine"));
    assert!(!read(&rig.app.join("config.yaml")).unwrap().contains("mine"));
}

#[test]
fn test_every_change_takes_the_lock_that_todays_program_takes() {
    let rig = rig("change-work-lock");

    rig.writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| library.item_create(flags, ItemKind::Fragment, "house", "tone"))
        .unwrap();

    assert!(fs()
        .exists(&rig.app.join("state/locks/write.lock"))
        .unwrap());
}

#[test]
fn test_what_a_kill_left_is_made_good_at_the_next_command() {
    let rig = rig("change-work-settle");
    let rules = rig.rules();
    let distilled = rig
        .app
        .join("content/bundles/v2/house/fragments/rules.distilled.md");
    // The removal of both, killed after the first path went to the trash.
    struct Dies;
    impl Moments for Dies {
        fn at(&self, moment: crate::change::apply::Moment) {
            assert!(moment != crate::change::apply::Moment::Made(0), "killed");
        }
    }
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rig.writing(|t| t.to_string(), &Dies)
            .change(|library, flags| {
                library.item_remove(flags, ItemKind::Fragment, "house#fragments/rules", true)
            })
    }));
    assert!(killed.is_err());
    assert_eq!(read(&rules), None);
    assert!(read(&distilled).is_some());

    rig.writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| library.item_create(flags, ItemKind::Fragment, "house", "tone"))
        .unwrap();

    assert_eq!(read(&distilled), None, "the removal was made whole");
    assert!(
        !fs().exists(&rig.app.join("state/intents")).unwrap()
            || fs()
                .read_dir(&rig.app.join("state/intents"))
                .unwrap()
                .is_empty()
    );
}

/// What `project trust` keeps of a yes, for the project of the rig as it is now.
fn trusted_now(rig: &Rig) -> Vec<worker_config::TrustedProject> {
    let home = rig.dir.path().join("home");
    let shown = rig.libraries.shown(&rig.project, &home).unwrap().unwrap();
    vec![worker_config::TrustedProject {
        path: shown.app,
        digest: shown.digest,
        folder: String::new(),
    }]
}

#[test]
fn test_a_change_that_alters_what_the_project_would_run_keeps_the_yes() {
    let rig = rig("change-work-trust");
    put(&rig.app.join("config.yaml"), CONFIG11);
    let home = rig.dir.path().join("home");
    let trusted = trusted_now(&rig);
    assert!(rig.libraries.trusts(&rig.project, &home, &trusted));

    // A role of the project's, made by command: what a start of it runs is new to the person who said yes, and the yes holds.
    rig.writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| {
            library.agent_write(
                flags,
                "checker",
                &AgentRequest {
                    engine: Some("claude-code".into()),
                    runtime: Some("host".into()),
                    ..AgentRequest::default()
                },
                false,
            )
        })
        .unwrap();

    assert!(rig.libraries.trusts(&rig.project, &home, &trusted));
}

#[test]
fn test_a_change_that_alters_nothing_that_would_run_keeps_the_yes() {
    let rig = rig("change-work-trust-kept");
    let home = rig.dir.path().join("home");
    let trusted = trusted_now(&rig);

    rig.writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| library.item_create(flags, ItemKind::Fragment, "house", "tone"))
        .unwrap();

    assert!(rig.libraries.trusts(&rig.project, &home, &trusted));
}

/// A daemon that is told: what it was told, in order; and whether it can be reached.
#[derive(Default)]
struct Spy {
    calls: std::sync::Mutex<Vec<String>>,
    down: std::sync::atomic::AtomicBool,
    /// How many times it was asked to record a change, answered or not.
    attempts: std::sync::atomic::AtomicUsize,
}

impl Spy {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn down(&self, down: bool) {
        self.down.store(down, std::sync::atomic::Ordering::SeqCst);
    }

    fn made(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|call| call.starts_with("made"))
            .collect()
    }
}

impl Told for Spy {
    fn looked(&self, library: &str, files: &[(String, String)]) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("looked {library} {}", files.len()));
        Ok(())
    }

    fn made(&self, _library: &str, change: &str, files: &[Touch]) -> Result<(), String> {
        self.attempts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.down.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("no daemon".to_string());
        }
        self.calls
            .lock()
            .unwrap()
            .push(format!("made {change} {files:?}"));
        Ok(())
    }
}

/// The program is killed when `moment` is reached.
struct DiesAt(crate::change::apply::Moment);

impl Moments for DiesAt {
    fn at(&self, moment: crate::change::apply::Moment) {
        assert!(moment != self.0, "killed at {moment:?}");
    }
}

fn kill_while_removing(rig: &Rig, spy: &Spy, moment: crate::change::apply::Moment) {
    let dies = DiesAt(moment);
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rig.telling(|t| t.to_string(), &dies, spy)
            .change(|library, flags| {
                library.item_remove(flags, ItemKind::Fragment, "house#fragments/rules", true)
            })
    }));
    assert!(killed.is_err(), "{moment:?}");
}

fn at_next_use(rig: &Rig, spy: &Spy) {
    rig.telling(|t| t.to_string(), &Quiet, spy)
        .change(|library, flags| library.item_create(flags, ItemKind::Fragment, "house", "tone"))
        .unwrap();
}

#[test]
fn test_a_change_is_told_once_with_the_ids_after_the_library_was_looked_at() {
    let rig = rig("change-told-once");
    let spy = Spy::default();

    rig.telling(|t| t.to_string(), &Quiet, &spy)
        .change(|library, flags| library.item_create(flags, ItemKind::Fragment, "house", "tone"))
        .unwrap();

    let calls = spy.calls();
    assert!(calls[0].starts_with("looked "), "{calls:?}");
    assert_eq!(spy.made().len(), 1, "{calls:?}");
    assert!(spy.made()[0].contains("fragments/tone.md"), "{calls:?}");
    assert!(
        !fs().exists(&rig.app.join("state/intents")).unwrap()
            || fs()
                .read_dir(&rig.app.join("state/intents"))
                .unwrap()
                .is_empty()
    );
}

#[test]
fn test_what_is_told_holds_ids_and_paths_and_no_text() {
    let rig = rig("change-told-no-text");
    let spy = Spy::default();

    rig.telling(|_| "SECRET-PLUM\n".to_string(), &Quiet, &spy)
        .change(|library, flags| {
            library.item_edit(flags, ItemKind::Fragment, "house#fragments/rules", false)
        })
        .unwrap();

    let told = spy.calls().join("\n");
    assert!(told.contains("fragments/rules.md"), "{told}");
    assert!(
        !told.contains("SECRET-PLUM") && !told.contains("RULES-OLD"),
        "{told}"
    );
}

#[test]
fn test_a_kill_between_the_write_and_the_telling_is_told_at_the_next_use_and_once() {
    use crate::change::apply::Moment;
    for moment in [Moment::Made(0), Moment::Made(1), Moment::Stepped] {
        let rig = rig("change-told-kill-before");
        let spy = Spy::default();

        kill_while_removing(&rig, &spy, moment);
        assert_eq!(spy.made(), Vec::<String>::new(), "{moment:?}");
        at_next_use(&rig, &spy);
        at_next_use_again(&rig, &spy);

        let made = spy.made();
        assert_eq!(
            made.len(),
            3,
            "{moment:?}: the removal, once, and the two new fragments: {made:?}"
        );
        assert!(
            made[0].contains("rules.md") && made[0].contains("rules.distilled.md"),
            "{moment:?}: {made:?}"
        );
    }
}

fn at_next_use_again(rig: &Rig, spy: &Spy) {
    rig.telling(|t| t.to_string(), &Quiet, spy)
        .change(|library, flags| {
            library.item_create(flags, ItemKind::Fragment, "house", "tone-too")
        })
        .unwrap();
}

#[test]
fn test_a_kill_after_the_telling_tells_the_same_change_again_under_its_name() {
    let rig = rig("change-told-kill-after");
    let spy = Spy::default();

    // Killed when the daemon has the change and the intent is not yet taken away: the next use cannot know, and tells it again.
    let dies = DiesAt(crate::change::apply::Moment::Told);
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rig.telling(|t| t.to_string(), &dies, &spy)
            .change(|library, flags| {
                library.item_create(flags, ItemKind::Fragment, "house", "tone")
            })
    }));
    assert!(killed.is_err());
    at_next_use_again(&rig, &spy);

    let made = spy.made();
    let name = |call: &str| call.split(' ').nth(1).unwrap().to_string();
    assert_eq!(made.len(), 3, "{made:?}");
    assert_eq!(
        name(&made[0]),
        name(&made[1]),
        "the same name, so the daemon has one record"
    );
}

#[test]
fn test_a_daemon_that_cannot_be_reached_leaves_the_change_made_and_told_at_the_next_use() {
    let rig = rig("change-told-down");
    let spy = Spy::default();
    spy.down(true);

    let made = rig
        .telling(|t| t.to_string(), &Quiet, &spy)
        .change(|library, flags| library.item_create(flags, ItemKind::Fragment, "house", "tone"))
        .unwrap();

    assert_eq!(made.changed.len(), 1);
    assert!(
        made.notices.iter().any(|n| n.contains("not told")),
        "{:?}",
        made.notices
    );
    spy.down(false);
    at_next_use_again(&rig, &spy);
    assert_eq!(spy.made().len(), 2, "{:?}", spy.calls());
}

#[test]
fn test_a_daemon_that_cannot_be_reached_is_asked_once_for_the_changes_that_wait_not_once_for_each()
{
    use crate::change::apply::Moment;
    let rig = rig("change-told-down-many");
    let spy = Spy::default();
    // Two changes made and not told: killed after the last step of each.
    spy.down(true);
    kill_while_removing(&rig, &spy, Moment::Stepped);
    let dies = DiesAt(Moment::Stepped);
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rig.telling(|t| t.to_string(), &dies, &spy)
            .change(|library, flags| {
                library.item_create(flags, ItemKind::Fragment, "house", "tone")
            })
    }));
    assert!(killed.is_err());
    spy.attempts.store(0, std::sync::atomic::Ordering::SeqCst);

    at_next_use_again(&rig, &spy);

    // One try for what waits, which fails, and one for the change itself: a daemon that does not answer is not asked again for each.
    assert_eq!(
        spy.attempts.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "{:?}",
        spy.calls()
    );
}

#[test]
fn test_a_change_that_was_refused_is_not_told() {
    let rig = rig("change-told-refused");
    let spy = Spy::default();
    let somebody_else = rig.rules();

    let refused = rig
        .telling(
            move |_| {
                put(&somebody_else, "THEIRS\n");
                "HERS\n".to_string()
            },
            &Quiet,
            &spy,
        )
        .change(|library, flags| {
            library.item_edit(flags, ItemKind::Fragment, "house#fragments/rules", false)
        });

    assert!(refused.is_err());
    assert_eq!(spy.made(), Vec::<String>::new());
}

#[test]
fn test_a_file_of_an_older_version_keeps_its_version_and_what_it_cannot_hold_is_refused_with_the_reason(
) {
    let rig = rig("change-work-version");
    let config = rig.app.join("config.yaml");
    let before = read(&config).unwrap();
    assert!(before.contains("schema_version: 10"));

    let refused = rig
        .writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| {
            library.agent_write(
                flags,
                "checker",
                &AgentRequest {
                    engine: Some("claude-code".into()),
                    ..AgentRequest::default()
                },
                false,
            )
        })
        .err()
        .unwrap();

    assert!(
        matches!(&refused, ChangeError::Refused { why } if why.contains("format version 10") && why.contains("needs version 11")),
        "{refused:?}"
    );
    assert_eq!(read(&config).unwrap(), before, "the file is as it was");

    // What the older form holds is written, and the version stays.
    rig.writing(|t| t.to_string(), &Quiet)
        .change(|library, flags| library.agent_remove(flags, "scribe", true))
        .unwrap();
    let after = read(&config).unwrap();
    assert!(
        after.contains("schema_version: 10") && !after.contains("scribe"),
        "{after}"
    );
}
