//! The commands that look at the library, as real processes of this crate's binary: they read the files in their own process and
//! start nothing and ask nothing (no daemon, no bus). Each runs in a folder of the test's own, with a home and a data directory of its
//! own and an environment that holds nothing of the person's.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use test_dir::TestDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");

/// A home, a data directory and a project folder, all under one temporary folder.
struct Place {
    dir: TestDir,
}

impl Place {
    fn new(name: &str) -> Place {
        let place = Place {
            dir: TestDir::new(name),
        };
        std::fs::create_dir_all(place.project()).expect("the project");
        std::fs::create_dir_all(place.home()).expect("the home");
        place
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn project(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    /// The program with `args`, in the project, in an environment of its own: its home, nothing else.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .args(args)
            .arg("--data")
            .arg(self.data())
            .current_dir(self.project())
            .env_clear()
            .env("HOME", self.home())
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("the program runs")
    }

    /// The JSON the program printed, and that it said it was done.
    fn json(&self, args: &[&str]) -> Value {
        let mut all = args.to_vec();
        all.extend(["--format", "json"]);
        let out = self.run(&all);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("one JSON value")
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

#[test]
fn version_names_the_program_and_the_number_of_the_form_of_its_json() {
    let place = Place::new("look-version");
    let said = place.json(&["version"]);
    assert_eq!(said["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(said["form"], 1);
    let text = place.run(&["version", "--format", "text"]);
    assert!(text.status.success());
    let text = String::from_utf8_lossy(&text.stdout).into_owned();
    assert!(
        text.contains(env!("CARGO_PKG_VERSION")) && text.contains("form 1"),
        "{text}"
    );
    // Nothing was started to say it.
    assert!(!place.data().join("daemon").exists());
}
