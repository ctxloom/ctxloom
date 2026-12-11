//! The container leg of a sweep. The engine here is a script that logs what
//! it is asked and answers as podman would.

use std::path::Path;
use std::sync::Arc;

use file_system::Rooted;
use isolation_ports::{ContainerReleased, ContainerReleases};

use super::HostContainerReleases;
use crate::runtimes_tests::{machine, runs_scripts, runtimes, script};

const HOME: &str = "/h/.ctxloom";

/// A podman that logs each call into `log`, lists `listed` for a `ps`, and
/// answers `info`; `rm` exits `rm_exit`.
fn podman(fs: &Rooted, bin: &Path, listed: &str, rm_exit: u8) {
    use file_system::Fs;
    let real = fs.real_path(bin).expect("the bin directory").join("log");
    let body = format!(
        "echo \"$@\" >> {log}\n\
         case \"$1\" in\n\
           info) exit 0;;\n\
           ps) printf '%s' '{listed}'; exit 0;;\n\
           rm) exit {rm_exit};;\n\
         esac\nexit 1",
        log = real.display()
    );
    script(fs, bin, "podman", &body);
}

fn calls(fs: &Rooted, log: &Path) -> Vec<String> {
    use file_system::Fs;
    fs.read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn releasing(fs: &Arc<Rooted>, bin: &Path) -> HostContainerReleases {
    HostContainerReleases::new(runtimes(fs, &[bin]), HOME)
}

/// A run with no leftover container reports nothing released and never issues an rm.
#[test]
fn a_run_with_no_container_left_releases_nothing_and_removes_nothing() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    let log = bin.join("log");
    podman(&fs, &bin, "", 0);
    assert_eq!(
        releasing(&fs, &bin).release("run1"),
        ContainerReleased::Nothing
    );
    assert!(!calls(&fs, &log).iter().any(|c| c.starts_with("rm")));
}

/// A run's containers are found by both its run label and this home's label, so another run
/// or home is never touched, and all found are force-removed.
#[test]
fn a_run_is_found_by_its_run_and_home_labels_and_its_containers_removed() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    let log = bin.join("log");
    podman(&fs, &bin, "abc\ndef\n", 0);
    assert_eq!(
        releasing(&fs, &bin).release("run1"),
        ContainerReleased::Removed
    );
    let calls = calls(&fs, &log);
    let ps = calls.iter().find(|c| c.starts_with("ps")).expect("a ps");
    assert!(ps.contains("label=ctxloom.run=run1"), "{ps}");
    assert!(ps.contains(&format!("label=ctxloom.home={HOME}")), "{ps}");
    assert!(calls.contains(&"rm -f abc def".to_string()), "{calls:?}");
}

/// When the engine fails to remove a container, the release reports it as left rather than as
/// removed.
#[test]
fn a_container_the_engine_cannot_remove_is_left_and_said() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    podman(&fs, &bin, "abc\n", 1);
    assert!(matches!(
        releasing(&fs, &bin).release("run1"),
        ContainerReleased::Left(_)
    ));
}

/// A machine with no container engine has nothing to release.
#[test]
fn a_machine_with_no_engine_has_no_container_to_release() {
    let (fs, bin) = machine();
    assert_eq!(
        releasing(&fs, &bin).release("run1"),
        ContainerReleased::Nothing
    );
}

/// An engine that does not answer cannot be asked, so the release reports containers possibly
/// left.
#[test]
fn an_engine_that_does_not_answer_leaves_what_it_may_hold() {
    if !runs_scripts() {
        return;
    }
    let (fs, bin) = machine();
    script(&fs, &bin, "podman", "exit 1");
    assert!(matches!(
        releasing(&fs, &bin).release("run1"),
        ContainerReleased::Left(_)
    ));
}
