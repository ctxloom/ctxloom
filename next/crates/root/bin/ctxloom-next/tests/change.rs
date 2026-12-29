//! The commands that change the library, as the person runs the program: in a project folder, with a home and a data directory of the
//! test's own, and no daemon. What they print is read as JSON; what they write is read back from the files.
#![allow(
    clippy::disallowed_methods,
    reason = "a test of the program as a process: it starts it, and reads the files it wrote"
)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use test_dir::TestDir;

struct Rig {
    dir: TestDir,
}

/// The nats-server the daemon runs on: the pinned one, fetched by `just nats-server`.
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
        let _ = self.run(&["daemon", "stop"]);
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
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
    // An editor that is a script: it writes what the test says into the file it is given.
    let editor = dir.path().join("editor.sh");
    write(&editor, "#!/bin/sh\nprintf 'RULES-EDITED\\n' > \"$1\"\n");
    std::fs::set_permissions(&editor, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let rig = Rig { dir };
    // The daemon records what is changed: it is started as a person's first command would start it, on the test's own data directory.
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

impl Rig {
    fn project(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    fn bundle(&self) -> PathBuf {
        self.project().join(".ctxloom/content/bundles/v2/house")
    }

    /// The program run in the project, with an environment of its own and nothing of the machine's.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ctxloom-next"))
            .args(["--format", "json", "--data"])
            .arg(self.dir.path().join("data"))
            .args(args)
            .current_dir(self.project())
            .env_clear()
            .env("HOME", self.dir.path().join("home"))
            .env("EDITOR", self.dir.path().join("editor.sh"))
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("the program runs")
    }

    fn json(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !String::from_utf8_lossy(&out.stderr).contains("not told"),
            "{args:?}: the daemon was told: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }
}

#[test]
fn test_a_fragment_is_created_edited_copied_and_removed_by_command() {
    let rig = rig("change-cli-fragment");
    let tone = rig.bundle().join("fragments/tone.md");

    let created = rig.json(&["fragment", "create", "house", "tone"]);
    assert_eq!(created["done"], true);
    assert_eq!(created["changed"].as_array().unwrap().len(), 1);
    assert_eq!(created["changed"][0]["before"], "");
    assert_eq!(
        created["changed"][0]["file"],
        tone.display().to_string().as_str()
    );
    assert!(tone.exists());

    let edited = rig.json(&["fragment", "edit", "house#fragments/rules"]);
    assert_eq!(edited["changed"].as_array().unwrap().len(), 1);
    assert_eq!(
        std::fs::read_to_string(rig.bundle().join("fragments/rules.md")).unwrap(),
        "RULES-EDITED\n"
    );

    let copied = rig.json(&[
        "fragment",
        "copy",
        "house#fragments/rules",
        "house#fragments/rules-too",
    ]);
    assert_eq!(copied["done"], true);
    assert_eq!(
        std::fs::read_to_string(rig.bundle().join("fragments/rules-too.md")).unwrap(),
        "RULES-EDITED\n"
    );

    let first = rig.run(&["fragment", "remove", "house#fragments/rules-too"]);
    assert!(
        !first.status.success(),
        "a removal that is not told to go ahead is refused"
    );
    let listed: Value = serde_json::from_slice(&first.stdout).expect("the answer lists it");
    assert_eq!(listed["done"], false);
    assert!(listed["would_go"][0]
        .as_str()
        .unwrap()
        .ends_with("fragments/rules-too.md"));
    assert!(rig.bundle().join("fragments/rules-too.md").exists());
    let then = rig.json(&["fragment", "remove", "house#fragments/rules-too", "--yes"]);
    assert_eq!(then["done"], true);
    assert!(!rig.bundle().join("fragments/rules-too.md").exists());
}

#[test]
fn test_a_profile_and_a_role_are_created_edited_copied_and_removed_by_command() {
    let rig = rig("change-cli-profile-role");

    rig.json(&[
        "profile", "create", "review", "--bundle", "house", "--into", "house", "-d", "reviews",
    ]);
    let profile = rig.bundle().join("profiles/review.yaml");
    assert!(std::fs::read_to_string(&profile)
        .unwrap()
        .contains("reviews"));
    rig.json(&[
        "profile",
        "edit",
        "house#profiles/review",
        "--description",
        "reviews all",
    ]);
    assert!(std::fs::read_to_string(&profile)
        .unwrap()
        .contains("reviews all"));
    rig.json(&["profile", "remove", "house#profiles/review", "--yes"]);
    assert!(!profile.exists());

    rig.json(&[
        "role",
        "create",
        "checker",
        "--engine",
        "claude-code",
        "--profile",
        "writing",
        "--runtime",
        "host",
    ]);
    let config = rig.project().join(".ctxloom/config.yaml");
    assert!(std::fs::read_to_string(&config)
        .unwrap()
        .contains("checker:"));
    rig.json(&["role", "copy", "checker", "checker-too"]);
    assert!(std::fs::read_to_string(&config)
        .unwrap()
        .contains("checker-too:"));
    rig.json(&["role", "edit", "checker", "--description", "checks"]);
    assert!(std::fs::read_to_string(&config).unwrap().contains("checks"));
    rig.json(&["role", "remove", "checker", "--yes"]);
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(!text.contains("\n  checker:"), "{text}");
    assert!(text.contains("checker-too:") && text.contains("scribe:"));
}

#[test]
fn test_a_refusal_is_a_sentence_that_ends_in_a_code_and_changes_nothing() {
    let rig = rig("change-cli-refusal");

    let out = rig.run(&["fragment", "remove", "house#fragments/nothing", "--yes"]);

    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(said.trim_end().ends_with(']'), "{said}");
    assert!(rig.bundle().join("fragments/rules.md").exists());
}

/// What the daemon holds of the library's changes: each event of its record, as the bytes of its page, in order.
fn record_of(rig: &Rig) -> Vec<String> {
    use angzarr_store_sqlite::sqlx::{self, sqlite::SqliteConnectOptions, Row, SqlitePool};
    let file = rig.dir.path().join("data/daemon/store.db");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let pool = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&file).read_only(true))
            .await
            .expect("the daemon's store");
        let rows = sqlx::query("SELECT page FROM events WHERE domain = 'library-changes' ORDER BY recorded_at, sequence")
            .fetch_all(&pool)
            .await
            .expect("the events");
        rows.iter()
            .map(|row| String::from_utf8_lossy(&row.get::<Vec<u8>, _>(0)).into_owned())
            .collect()
    })
}

fn recorded_by(record: &[String], by: &str) -> usize {
    record
        .iter()
        // The word `by` stands in its field (the second, a string of that length) of the record: not in the names of the types.
        .filter(|page| {
            page.contains("ChangeRecorded")
                && page.contains(&format!(
                    "\u{12}{}{by}",
                    char::from(u8::try_from(by.len()).unwrap())
                ))
        })
        .count()
}

#[test]
fn test_each_change_is_on_record_once_whoever_made_it_and_never_with_its_text() {
    let rig = rig("change-cli-record");
    let rules = rig.bundle().join("fragments/rules.md");

    // By command: the library is looked at first (its first sight is the baseline), then the change is told.
    rig.json(&["fragment", "edit", "house#fragments/rules"]);
    let first = record_of(&rig);
    assert_eq!(recorded_by(&first, "ctxloom"), 1, "{first:?}");
    assert_eq!(recorded_by(&first, "other"), 0, "{first:?}");

    // By hand: found at the next look, once, as somebody else's, however often the library is looked at after.
    std::fs::write(&rules, "BY-HAND-PLUM\n").unwrap();
    rig.json(&["fragment", "create", "house", "tone"]);
    rig.json(&["fragment", "create", "house", "tone-too"]);
    let then = record_of(&rig);
    assert_eq!(recorded_by(&then, "other"), 1, "{then:?}");
    assert_eq!(recorded_by(&then, "ctxloom"), 3, "{then:?}");

    // Nothing of any text is in the record.
    for page in &then {
        assert!(
            !page.contains("PLUM") && !page.contains("RULES-EDITED") && !page.contains("RULES-OLD"),
            "{page}"
        );
    }
}

#[test]
fn test_a_bundle_in_use_is_listed_with_its_items_and_its_users_and_goes_with_yes() {
    let rig = rig("change-cli-bundle");
    write(
        &rig.project()
            .join(".ctxloom/content/bundles/v2/dev/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    write(
        &rig.project()
            .join(".ctxloom/content/bundles/v2/dev/profiles/dev.yaml"),
        "bundles: [house]\n",
    );

    let first = rig.run(&["bundle", "remove", "house"]);

    assert!(!first.status.success());
    let said = String::from_utf8_lossy(&first.stderr).into_owned();
    assert!(
        said.trim_end().ends_with(']') && said.contains("--yes"),
        "{said}"
    );
    let listed: Value = serde_json::from_slice(&first.stdout).expect("the answer lists it");
    let goes = listed["would_go"].to_string();
    assert!(
        goes.contains("fragments/rules.md") && goes.contains("profiles/writing.yaml"),
        "{goes}"
    );
    assert_eq!(listed["used_by"][0]["kind"], "profile");
    assert!(listed["used_by"][0]["name"]
        .as_str()
        .unwrap()
        .contains("dev"));
    assert!(rig.bundle().join("bundle.yaml").exists());

    let then = rig.json(&["bundle", "remove", "house", "--yes"]);

    assert_eq!(then["done"], true);
    assert!(!rig.bundle().exists());
}

impl Rig {
    /// The program run in the project, with `input` on its standard input.
    fn run_fed(&self, args: &[&str], input: &str) -> Output {
        use std::io::Write as _;
        use std::process::Stdio;
        let mut child = Command::new(env!("CARGO_BIN_EXE_ctxloom-next"))
            .args(["--format", "json", "--data"])
            .arg(self.dir.path().join("data"))
            .args(args)
            .current_dir(self.project())
            .env_clear()
            .env("HOME", self.dir.path().join("home"))
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the program runs");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().expect("it ends")
    }
}

#[test]
fn test_a_secret_is_taken_from_standard_input_and_kept_in_a_file_that_only_the_person_reads() {
    use std::os::unix::fs::PermissionsExt;
    let rig = rig("change-cli-secret");

    let out = rig.run_fed(
        &[
            "server",
            "set",
            "house#mcp/files",
            "--command",
            "files-server",
            "--secret-env",
            "TOKEN",
        ],
        "S3CR3T-VALUE\n",
    );

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let shown = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!shown.contains("S3CR3T"), "{shown}");
    let overlay = rig.project().join(".ctxloom/secrets/house/files.yaml");
    assert!(std::fs::read_to_string(&overlay)
        .unwrap()
        .contains("S3CR3T-VALUE"));
    assert_eq!(
        std::fs::metadata(&overlay).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let server = std::fs::read_to_string(rig.bundle().join("mcp/files.yaml")).unwrap();
    assert!(
        server.contains("${secret:env.TOKEN}") && !server.contains("S3CR3T"),
        "{server}"
    );
    // The record of the daemon does not hold it either.
    for page in record_of(&rig) {
        assert!(!page.contains("S3CR3T"), "{page}");
    }
}

#[test]
fn test_a_secret_that_is_not_given_is_a_refusal_and_nothing_is_written() {
    let rig = rig("change-cli-secret-missing");

    let out = rig.run_fed(
        &[
            "server",
            "set",
            "house#mcp/files",
            "--command",
            "files-server",
            "--secret-env",
            "TOKEN",
        ],
        "",
    );

    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        said.contains("standard input") && said.contains("never asked for at a terminal"),
        "{said}"
    );
    assert!(!rig.bundle().join("mcp/files.yaml").exists());
    assert!(!rig.project().join(".ctxloom/secrets").exists());
}

#[test]
fn test_a_bundle_named_for_a_companion_is_refused_by_the_program() {
    let rig = rig("change-cli-kept");

    let out = rig.run(&["bundle", "create", "bin-companion-acme"]);

    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        said.contains("kept for companions") && said.trim_end().ends_with(']'),
        "{said}"
    );
    assert!(!rig
        .project()
        .join(".ctxloom/content/bundles/v2/bin-companion-acme")
        .exists());
}
