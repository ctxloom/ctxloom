//! A bundle that travels, as the person runs the program: `bundle export`, `import` and `move` in project folders, with a home and a
//! data directory of the test's own and a daemon of its own. An archive that is hostile is made here byte by byte, because the tool that
//! makes archives refuses to make one; what the program does with each is read from its exit, its words and the files of the project.
#![allow(
    clippy::disallowed_methods,
    reason = "a test of the program as a process: it starts it, and reads the files it wrote"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use test_dir::TestDir;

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
        let _ = self.run_in("project", &["daemon", "stop"]);
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn rig(name: &str) -> Rig {
    let dir = TestDir::new(name);
    for project in ["project", "other"] {
        write(
            &dir.path().join(project).join(".ctxloom/config.yaml"),
            "schema_version: 11\nagents: {}\n",
        );
    }
    let house = dir.path().join("project/.ctxloom/content/bundles/v2/house");
    write(
        &house.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    write(&house.join("fragments/rules.md"), "RULES\n");
    write(
        &house.join("skills/tidy/SKILL.md"),
        "---\nname: tidy\ndescription: tidies\n---\nBODY\n",
    );
    write(
        &house.join("skills/tidy/run.sh"),
        "#!/bin/sh\necho tidied\n",
    );
    write(
        &house.join("skills/tidy/.meta.yaml"),
        "executable:\n  - run.sh\n",
    );
    std::fs::set_permissions(
        house.join("skills/tidy/run.sh"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    write(
        &house.join("mcp/search.yaml"),
        "command: search-tool\nenv:\n  TOKEN: \"${secret:env.TOKEN}\"\n",
    );
    write(
        &dir.path()
            .join("project/.ctxloom/secrets/house/search.yaml"),
        "env:\n  TOKEN: THE-SECRET-VALUE\n",
    );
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

fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, below: &str, into: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = format!("{below}{}", entry.file_name().to_string_lossy());
            match entry.path().is_dir() {
                true => walk(&entry.path(), &format!("{name}/"), into),
                false => {
                    into.insert(name, std::fs::read(entry.path()).unwrap());
                }
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, "", &mut found);
    found
}

impl Rig {
    fn path(&self, below: &str) -> PathBuf {
        self.dir.path().join(below)
    }

    fn house(&self, project: &str) -> PathBuf {
        self.path(project).join(".ctxloom/content/bundles/v2/house")
    }

    fn run_in(&self, project: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ctxloom-next"))
            .args(["--format", "json", "--data"])
            .arg(self.dir.path().join("data"))
            .args(args)
            .current_dir(self.path(project))
            .env_clear()
            .env("HOME", self.dir.path().join("home"))
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("the program runs")
    }

    fn ok(&self, project: &str, args: &[&str]) -> Value {
        let out = self.run_in(project, args);
        assert!(
            out.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("json")
    }

    fn export(&self) -> PathBuf {
        let out = self.path("sent");
        let said = self.ok(
            "project",
            &["bundle", "export", "house", "--to", out.to_str().unwrap()],
        );
        assert_eq!(said["result"]["files"], 6, "{said}");
        out.join("house.zip")
    }
}

#[test]
fn test_a_bundle_is_exported_without_its_secret_imported_elsewhere_whole_and_moved() {
    let rig = rig("travel-cli");
    let sent = tree(&rig.house("project"));

    let archive = rig.export();
    let bytes = std::fs::read(&archive).unwrap();
    assert!(!bytes.windows(16).any(|w| w == b"THE-SECRET-VALUE"));
    let said = rig.ok(
        "project",
        &[
            "bundle",
            "export",
            "house",
            "--to",
            rig.path("sent2").to_str().unwrap(),
        ],
    );
    assert_eq!(
        said["result"]["secrets_missing"]["search"][0], "env.TOKEN",
        "{said}"
    );

    // It would run a server and a skill: not without the word, and nothing is written.
    let asked = rig.run_in("other", &["bundle", "import", archive.to_str().unwrap()]);
    assert!(!asked.status.success());
    assert!(String::from_utf8_lossy(&asked.stdout).contains("search-tool"));
    assert!(!rig.house("other").exists());
    let imported = rig.ok(
        "other",
        &["bundle", "import", archive.to_str().unwrap(), "--yes"],
    );
    assert_eq!(imported["done"], true);
    assert_eq!(tree(&rig.house("other")), sent, "every file, byte for byte");
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &std::fs::metadata(rig.house("other").join("skills/tidy/run.sh"))
            .unwrap()
            .permissions(),
    );
    assert!(mode & 0o111 != 0, "the script can be run: {mode:o}");
    assert!(
        !rig.path("other/.ctxloom/secrets").exists(),
        "no secret came with it"
    );
    assert_eq!(
        tree(&rig.house("project")),
        sent,
        "an export leaves it where it was"
    );

    // Over what is there it is refused, and with the force it says what goes first.
    let again = rig.run_in(
        "other",
        &["bundle", "import", archive.to_str().unwrap(), "--yes"],
    );
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("--force"));

    // A move: asked first, then whole in the new place before it is gone from the old.
    let asked = rig.run_in(
        "project",
        &[
            "bundle",
            "move",
            "house",
            "--to",
            rig.path("third").to_str().unwrap(),
        ],
    );
    assert!(!asked.status.success());
    write(
        &rig.path("third/.ctxloom/config.yaml"),
        "schema_version: 11\nagents: {}\n",
    );
    let asked = rig.run_in(
        "project",
        &[
            "bundle",
            "move",
            "house",
            "--to",
            rig.path("third").to_str().unwrap(),
        ],
    );
    assert!(!asked.status.success());
    assert!(rig.house("project").exists(), "not moved without the word");
    let moved = rig.ok(
        "project",
        &[
            "bundle",
            "move",
            "house",
            "--to",
            rig.path("third").to_str().unwrap(),
            "--yes",
        ],
    );
    assert_eq!(moved["done"], true);
    assert_eq!(tree(&rig.house("third")), sent);
    assert!(!rig.house("project").exists());
}

/// A zip of stored entries: `(name, bytes, unix mode)`; written by hand so that it can hold what no archiver makes.
fn zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, bytes, mode) in entries {
        let offset = out.len() as u32;
        let (crc, size) = (crc(bytes), bytes.len() as u32);
        let mut local = vec![];
        local.extend(0x0403_4b50u32.to_le_bytes());
        local.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        local.extend(crc.to_le_bytes());
        local.extend(size.to_le_bytes());
        local.extend(size.to_le_bytes());
        local.extend((name.len() as u16).to_le_bytes());
        local.extend(0u16.to_le_bytes());
        local.extend(name.as_bytes());
        local.extend(*bytes);
        out.extend(local);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend([0x14, 0x03, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        central.extend(crc.to_le_bytes());
        central.extend(size.to_le_bytes());
        central.extend(size.to_le_bytes());
        central.extend((name.len() as u16).to_le_bytes());
        central.extend([0, 0, 0, 0, 0, 0, 0, 0]);
        central.extend((mode << 16).to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let (start, count) = (out.len() as u32, entries.len() as u16);
    let size = central.len() as u32;
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0, 0, 0, 0]);
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

const FILE: u32 = 0o100_644;

#[test]
fn test_a_hostile_archive_is_refused_by_name_and_nothing_is_written() {
    let rig = rig("travel-hostile");
    let manifest: &[u8] = b"schema_version: 4\nversion: 1.0.0\n";
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        (
            "a path that leads out",
            zip(&[
                ("house/bundle.yaml", manifest, FILE),
                ("house/../../evil", b"x", FILE),
            ]),
            "evil",
        ),
        (
            "an absolute path",
            zip(&[
                ("house/bundle.yaml", manifest, FILE),
                ("/etc/evil", b"x", FILE),
            ]),
            "evil",
        ),
        (
            "a link",
            zip(&[
                ("house/bundle.yaml", manifest, FILE),
                ("house/fragments/link", b"/etc/passwd", 0o120_777),
            ]),
            "link",
        ),
        (
            "a device",
            zip(&[
                ("house/bundle.yaml", manifest, FILE),
                ("house/fragments/dev", b"", 0o060_644),
            ]),
            "dev",
        ),
        (
            "two names that differ by case",
            zip(&[
                ("house/bundle.yaml", manifest, FILE),
                ("house/fragments/A.md", b"1", FILE),
                ("house/fragments/a.md", b"2", FILE),
            ]),
            "differ only by case",
        ),
        (
            "a kept name",
            zip(&[("bin-companion-acme/bundle.yaml", manifest, FILE)]),
            "kept for companions",
        ),
        (
            "a right that the metadata does not give",
            zip(&[
                ("house/bundle.yaml", manifest, FILE),
                ("house/skills/s/run.sh", b"#!/bin/sh\n", 0o100_755),
            ]),
            "run.sh",
        ),
    ];
    for (what, bytes, named) in cases {
        let archive = rig.path("hostile.zip");
        std::fs::write(&archive, bytes).unwrap();
        let before = tree(&rig.path("other"));

        let out = rig.run_in(
            "other",
            &["bundle", "import", archive.to_str().unwrap(), "--yes"],
        );

        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!out.status.success(), "{what}: it was taken in: {said}");
        assert!(said.contains(named), "{what}: not named ({named}): {said}");
        assert_eq!(
            tree(&rig.path("other")),
            before,
            "{what}: something was written"
        );
        assert!(!rig.path("evil").exists() && !Path::new("/etc/evil").exists());
    }
}
