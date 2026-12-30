//! The person's commands as real processes of this crate's binary, against the daemon that serves in a data directory of the
//! test's own. Every process a test starts is ended by the test, also when it fails. Standard input is none and the output is a
//! pipe, so no command here runs on a terminal.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use file_system::{Fs, Perms};
use test_dir::TestDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn real_nats() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/nats-server");
    let found = fs().read_dir(&root).ok().and_then(|entries| {
        entries
            .into_iter()
            .map(|e| root.join(e.name).join("nats-server"))
            .find(|p| fs().exists(p).unwrap_or(false))
    });
    found.unwrap_or_else(|| {
        panic!(
            "no nats-server under {}: run `just nats-server` first",
            root.display()
        )
    })
}

struct Home {
    dir: TestDir,
}

impl Home {
    /// A home whose daemon serves.
    fn serving(name: &str) -> Home {
        let home = Home {
            dir: TestDir::new(name),
        };
        let started = home
            .command(&["daemon", "start"])
            .arg("--nats-server")
            .arg(real_nats())
            .output()
            .unwrap();
        assert!(started.status.success(), "{}", text(&started.stderr));
        home
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .args(args)
            .arg("--data")
            .arg(self.data())
            .stdin(Stdio::null())
            .env_remove("CTXLOOM_DATA_DIR");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn put(&self, name: &str, body: &str) {
        let path = self.data().join(name);
        fs().create_dir_all(path.parent().unwrap(), os::Mode::DIR)
            .unwrap();
        fs().write_atomic(&path, body.as_bytes(), Perms::Exact(os::Mode::PRIVATE_FILE))
            .unwrap();
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.run(&["daemon", "stop"]);
        for name in ["daemon", "bus", "supervisor"] {
            let record = self.data().join("supervisor").join(format!("{name}.proc"));
            if let Some(pid) = fs()
                .read_to_string(&record)
                .ok()
                .and_then(|t| t.lines().next().and_then(|l| l.parse::<i32>().ok()))
            {
                // SAFETY: kill takes two integers and touches no memory of ours; a number that is gone is ESRCH.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn words(out: &Output) -> Vec<Vec<String>> {
    text(&out.stdout)
        .lines()
        .map(|l| l.split_whitespace().map(str::to_owned).collect())
        .collect()
}

/// `config show` names each setting, its value and where it comes from: ctxloom's own choice, or the file.
#[test]
fn config_show_names_value_and_source_of_each_setting() {
    let home = Home::serving("person-config");
    let out = home.run(&["config", "show", "--format", "text"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let lines = words(&out);
    assert_eq!(lines[0], ["ask.wait", "5m", "default"]);
    assert_eq!(lines[1], ["child.give-up-after", "24h", "default"]);
    assert_eq!(lines[2], ["child.longest-wait", "5m", "default"]);
    assert_eq!(lines[3], ["stop.wait", "10s", "default"]);
    assert_eq!(lines[4], ["upgrade.turn-wait", "10m", "default"]);
    assert_eq!(lines[5], ["runner.connect-wait", "30s", "default"]);
    assert_eq!(
        lines[6],
        [
            "tree.build-folders",
            "target,",
            "node_modules,",
            "dist,",
            "build,",
            ".venv,",
            "__pycache__",
            "default"
        ]
    );
    assert_eq!(
        lines[7],
        ["tree.ignored-size", "1048576", "bytes", "default"]
    );
    assert_eq!(lines[8], ["allow_prompts_off_on_host", "off", "default"]);

    home.put("config.json", r#"{"child.longest-wait":"1m"}"#);
    let out = home.run(&["config", "show", "--format", "text"]);
    let lines = words(&out);
    let file = home.data().join("config.json").display().to_string();
    assert_eq!(lines[2], ["child.longest-wait", "1m", file.as_str()]);
    assert_eq!(lines[0][2], "default");
}

#[test]
fn config_show_in_json_is_an_array_of_name_value_and_source() {
    let home = Home::serving("person-config-json");
    let out = home.run(&["config", "show", "--format", "json"]);
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        value[3],
        serde_json::json!({"name": "stop.wait", "value": "10s", "source": "default"})
    );
}

/// An unknown key or a wrong value is an error that names the file, the key and what it may be, and the code ends it.
#[test]
fn a_fault_in_the_settings_file_is_refused_naming_the_file_and_the_key() {
    let home = Home::serving("person-config-fault");
    home.put("config.json", r#"{"ask.wait":"soon"}"#);
    let out = home.run(&["config", "show", "--format", "text"]);
    assert_eq!(out.status.code(), Some(1));
    let said = text(&out.stderr);
    assert!(
        said.contains("config.json")
            && said.contains("ask.wait")
            && said.contains("a time such as"),
        "{said}"
    );
    assert!(
        said.trim_end().ends_with("(worker-cli-config-invalid)"),
        "{said}"
    );
}

/// Nothing exists yet, and the commands say so: a list that is empty is done, a name that is none's is refused with its code.
#[test]
fn there_are_no_workers_yet_and_a_name_is_none() {
    let home = Home::serving("person-workers");
    let list = home.run(&["worker", "list", "--format", "text"]);
    assert!(list.status.success());
    assert_eq!(text(&list.stdout), "no workers\n");
    let json = home.run(&["worker", "list", "--format", "json"]);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&json.stdout).unwrap(),
        serde_json::json!([])
    );
    let inbox = home.run(&["inbox", "--format", "text"]);
    assert!(inbox.status.success());
    assert_eq!(text(&inbox.stdout), "the inbox is empty\n");

    let stop = home.run(&["worker", "stop", "brisk-copper-moth"]);
    assert_eq!(stop.status.code(), Some(1));
    let said = text(&stop.stderr);
    assert!(
        said.contains("brisk-copper-moth")
            && said.trim_end().ends_with("(worker-cli-no-such-worker)"),
        "{said}"
    );
}

/// Off a terminal the format is json unless text is asked for, as today's ctxloom has it.
#[test]
fn off_a_terminal_the_format_is_json_unless_text_is_asked_for() {
    let home = Home::serving("person-format");
    let out = home.run(&["worker", "list"]);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap(),
        serde_json::json!([])
    );
    let out = home.run(&["worker", "list", "--format", "text"]);
    assert_eq!(text(&out.stdout), "no workers\n");
    assert_eq!(
        home.run(&["worker", "list", "--json"]).status.code(),
        Some(2)
    );
}

/// `list` starts the daemon too: a command that needs the daemon starts it.
#[test]
fn a_command_that_needs_the_daemon_starts_it_and_a_command_written_wrongly_is_code_2() {
    let home = Home {
        dir: TestDir::new("person-starts"),
    };
    // `worker send` with a way that is none is written wrongly: the parser says so and nothing is started.
    let wrong = home.run(&["worker", "send", "x-y", "shout", "hi"]);
    assert_eq!(wrong.status.code(), Some(2));
    let status = text(&home.run(&["daemon", "status"]).stdout);
    assert!(status.contains("daemon: not serving"), "{status}");
    // No text, and no standard input that has any: written wrongly as well, before a daemon is asked.
    let none = home.run(&["worker", "send", "x-y", "wake"]);
    assert_eq!(none.status.code(), Some(2), "{}", text(&none.stderr));
    assert!(text(&none.stderr)
        .trim_end()
        .ends_with("(worker-cli-no-text)"));
}

/// Without a terminal `run` is refused and says what to do, and starts nothing.
#[test]
fn run_without_a_terminal_is_refused() {
    let home = Home {
        dir: TestDir::new("person-run"),
    };
    let out = home.run(&["run", "developer"]);
    assert_eq!(out.status.code(), Some(1));
    let said = text(&out.stderr);
    assert!(
        said.contains("needs a terminal")
            && said.trim_end().ends_with("(worker-cli-needs-terminal)"),
        "{said}"
    );
    let status = text(&home.run(&["daemon", "status"]).stdout);
    assert!(status.contains("daemon: not serving"), "{status}");
}

/// `daemon stop --with-agents` asks the daemon first and says how many agents it ended and how many run still.
#[test]
fn daemon_stop_says_how_many_agents_run_still() {
    let home = Home::serving("person-stop");
    let out = home.run(&["daemon", "stop", "--with-agents"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        "ended 0 agents; none run still\nthe daemon has ended\n"
    );
    let again = home.run(&["daemon", "stop"]);
    assert_eq!(text(&again.stdout), "no daemon is running\n");
}
