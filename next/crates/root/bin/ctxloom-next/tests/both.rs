//! Both programs on one library (LIB-BOTH-001): what the new program writes is read back by today's crates, which are the reader of
//! today's program, and a write of today's program (made by its own `content-fs`, under the lock that both take) that lands while the
//! new program has the file open is neither overwritten nor lost.
//!
//! Today's real binary cannot be run here against a home of the test's own: it serves one daemon for each OS user, and it refuses a
//! command whose ctxloom home is another one (`ctxloom-compose-daemon-other-home`), which is the machine's own daemon that must not be
//! touched. So the other program is today's crates, in this process; the race is forced by a named pipe, not by waiting.
#![allow(
    clippy::disallowed_methods,
    reason = "a test of the program as a process: it starts it, rendezvous with it through a pipe, and reads the files it wrote"
)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use client_args::Flags;
use config_files::{AppDir, ConfigFilesFs};
use content_fs::{ContentFs, TreeOperations};
use ctxloom_ports::{Operation, Operations, Put, Source};
use engine_ports::{Declared, Engine as _};
use file_system::Fs;
use library_application::Library;
use test_dir::TestDir;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

struct Rig {
    dir: TestDir,
}

fn real_nats() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/nats-server");
    std::fs::read_dir(&root)
        .ok()
        .and_then(|entries| {
            entries
                .flatten()
                .map(|e| e.path().join("nats-server"))
                .find(|p| p.exists())
        })
        .unwrap_or_else(|| {
            panic!(
                "no nats-server under {}: run `just nats-server`",
                root.display()
            )
        })
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.command(&["daemon", "stop"], None).output();
    }
}

impl Rig {
    fn app(&self) -> PathBuf {
        self.dir.path().join("project/.ctxloom")
    }

    fn command(&self, args: &[&str], editor: Option<&Path>) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ctxloom-next"));
        command
            .args(["--format", "json", "--data"])
            .arg(self.dir.path().join("data"))
            .args(args)
            .current_dir(self.dir.path().join("project"))
            .env_clear()
            .env("HOME", self.dir.path().join("home"))
            .env("PATH", "/usr/bin:/bin");
        if let Some(editor) = editor {
            command.env("EDITOR", editor);
        }
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        let out = self.command(args, None).output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    /// Today's library, over today's own crates, as it reads the files now.
    fn library(&self) -> Library {
        let app = self.app();
        let place = AppDir {
            path: app.clone(),
            source: Source::Project,
            ignored_root: None,
        };
        let declared = Declared {
            engines: vec![engine_claude::Claude::calling("ctxloom-next").declared()],
        };
        Library::new(
            Arc::new(ContentFs::new(fs(), &app)),
            Arc::new(ConfigFilesFs::new(
                fs(),
                place,
                &self.dir.path().join("home"),
            )),
            Vec::new(),
            declared,
        )
    }

    /// A write of today's program: the file replaced under the tree's write lock, over the id it was read at, by the same atomic
    /// operation that its daemon makes.
    fn other_writes(&self, rel: &str, text: &str) {
        let ops = TreeOperations::new(fs());
        let tree = self.app().display().to_string();
        let _hold = ops.hold(&tree).unwrap();
        let held = std::fs::read(self.app().join(rel)).unwrap_or_default();
        let id = |bytes: &[u8]| library::sha256::hex(bytes);
        let base = if held.is_empty() {
            String::new()
        } else {
            id(&held)
        };
        let done = ops
            .operate(
                &tree,
                "today",
                &Operation::Replace {
                    put: Put {
                        path: rel.to_string(),
                        bytes: text.as_bytes().to_vec(),
                        executable: false,
                    },
                    base_oid: base,
                    new_oid: id(text.as_bytes()),
                },
                &|_| {},
            )
            .unwrap();
        assert_eq!(done, ctxloom_ports::Operated::Done);
    }
}

fn rig(name: &str) -> Rig {
    let dir = TestDir::new(name);
    let app = dir.path().join("project/.ctxloom");
    write(
        &app.join("config.yaml"),
        "schema_version: 11\nagents:\n  scribe:\n    engine:\n      use: claude-code\n    profiles: [writing]\n    runtime:\n      use: host\n",
    );
    let bundle = app.join("content/bundles/v2/house");
    write(
        &bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    write(&bundle.join("profiles/writing.yaml"), "bundles: [house]\n");
    write(&bundle.join("fragments/rules.md"), "RULES-OLD\n");
    let rig = Rig { dir };
    let started = Command::new(env!("CARGO_BIN_EXE_ctxloom-next"))
        .args(["daemon", "start", "--nats-server"])
        .arg(real_nats())
        .arg("--data")
        .arg(rig.dir.path().join("data"))
        .output()
        .expect("the daemon starts");
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    rig
}

#[test]
fn test_what_the_new_program_wrote_is_read_back_by_todays_crates_without_a_warning() {
    let rig = rig("both-new-writes");

    rig.run(&["fragment", "create", "house", "tone"]);
    rig.run(&[
        "profile", "create", "review", "--bundle", "house", "--into", "house", "-d", "reviews",
    ]);
    rig.run(&[
        "role",
        "create",
        "checker",
        "--engine",
        "claude-code",
        "--profile",
        "house#profiles/review",
        "--runtime",
        "host",
    ]);

    let library = rig.library();
    let roles = library.agent_list(&Flags::default());
    assert!(roles.notices.is_empty(), "{:?}", roles.notices);
    let names: Vec<String> = roles.result.unwrap().into_iter().map(|r| r.name).collect();
    assert!(
        names.contains(&"checker".to_string()) && names.contains(&"scribe".to_string()),
        "{names:?}"
    );
    let profiles = library.profile_list(&Flags::default());
    assert!(profiles.notices.is_empty(), "{:?}", profiles.notices);
    // The format version of the files is the one that today's program writes (its own code brings an older file to it when it writes),
    // and the file has no key that today's reader refuses.
    let config = std::fs::read_to_string(rig.app().join("config.yaml")).unwrap();
    assert!(
        config.contains(&format!("schema_version: {}", library::config::CURRENT)),
        "{config}"
    );
    let planned = library
        .dry_run(
            &Flags::default(),
            &client_args::RunRequest {
                agent: "checker".to_string(),
                ..client_args::RunRequest::default()
            },
        )
        .result
        .expect("the role that the new program made is planned by today's");
    assert!(
        planned
            .plan
            .profiles
            .iter()
            .any(|p| p.ends_with("profiles/review")),
        "{:?}",
        planned.plan.profiles
    );
}

/// An editor that stops at a named pipe until the test says go, and then writes `HERS`.
fn held_editor(rig: &Rig) -> (PathBuf, PathBuf) {
    let pipe = rig.dir.path().join("go");
    let status = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(status.success());
    let script = rig.dir.path().join("editor.sh");
    write(
        &script,
        &format!(
            "#!/bin/sh\nread go < '{}'\nprintf 'HERS\\n' > \"$1\"\n",
            pipe.display()
        ),
    );
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    (script, pipe)
}

/// The new program's edit, with its editor held open while `meanwhile` is made by the other program: the answer of the edit.
fn edit_while(rig: &Rig, reference: &str, meanwhile: impl FnOnce()) -> Output {
    let (script, pipe) = held_editor(rig);
    let child = rig
        .command(&["fragment", "edit", reference], Some(&script))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Opening the pipe for writing returns when the editor opens it to read: the program has read the file, and waits.
    let mut go = std::fs::OpenOptions::new().write(true).open(&pipe).unwrap();
    meanwhile();
    go.write_all(b"go\n").unwrap();
    drop(go);
    child.wait_with_output().unwrap()
}

#[test]
fn test_a_write_of_todays_program_to_the_file_that_the_new_one_has_open_is_kept_and_the_new_one_is_refused(
) {
    let rig = rig("both-same-file");

    let out = edit_while(&rig, "house#fragments/rules", || {
        rig.other_writes("content/bundles/v2/house/fragments/rules.md", "TODAYS\n");
    });

    assert!(
        !out.status.success(),
        "the new program overwrote the other's change"
    );
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        said.contains("has changed since it was read") && said.trim_end().ends_with(']'),
        "{said}"
    );
    assert_eq!(
        std::fs::read_to_string(
            rig.app()
                .join("content/bundles/v2/house/fragments/rules.md")
        )
        .unwrap(),
        "TODAYS\n"
    );
}

#[test]
fn test_a_write_of_todays_program_to_another_file_is_there_with_the_new_ones() {
    let rig = rig("both-other-file");

    let out = edit_while(&rig, "house#fragments/rules", || {
        rig.other_writes(
            "content/bundles/v2/house/profiles/writing.yaml",
            "bundles: [house]\ndescription: today's\n",
        );
    });

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let app = rig.app();
    assert_eq!(
        std::fs::read_to_string(app.join("content/bundles/v2/house/fragments/rules.md")).unwrap(),
        "HERS\n"
    );
    assert!(
        std::fs::read_to_string(app.join("content/bundles/v2/house/profiles/writing.yaml"))
            .unwrap()
            .contains("today's")
    );
}
