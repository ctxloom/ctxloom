//! The container lane: the protections of the mount plan, proved from inside a
//! real rootless podman container. Each scenario plans a project over a real
//! temporary tree, validates the spec, creates and runs the container with a
//! shell script, and judges what the script saw and what is left on the host.
//!
//! The lane runs only when `CTXLOOM_LANE=container`; then a missing or
//! unreachable podman, or a missing image (`CTXLOOM_LANE_IMAGE`, the pinned
//! alpine `just lane-images` pulls; never pulled by ctxloom), FAILS the test.
//! Without the variable each test says it is skipped and passes.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use container_runtime::{AgentSpec, Cli, ContainerSpec, Flavour, Ids, Network, Ownership};
use ctxloom_compose::host_tree::FsHostTree;
use ctxloom_compose::mount_selection::{MountSelection, SensitiveNames};
use file_system::{Fs, Perms, Rooted};
use isolation_ports::{Access, HomeView, ProjectMaps, RunShape, UserMap};
use os::Mode;
use process_env::EnvSnapshot;

/// podman as the user runs it. The test harness points the XDG bases at files
/// so no test writes into a real home; the engine's own storage and
/// configuration live under those bases, so they are dropped for the engine.
fn podman() -> Command {
    let mut podman = Command::new("podman");
    for base in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
    ] {
        podman.env_remove(base);
    }
    podman
}

struct Lane {
    image: String,
}

/// The lane, or `None` (said on stderr) when it is not asked for.
fn lane(test: &str) -> Option<Lane> {
    let env = EnvSnapshot::from_process();
    if env.utf8("CTXLOOM_LANE") != Some("container") {
        eprintln!("SKIP {test}: CTXLOOM_LANE is not container");
        return None;
    }
    let image = env
        .utf8("CTXLOOM_LANE_IMAGE")
        .expect("the container lane needs CTXLOOM_LANE_IMAGE: run it as `just test-container`")
        .to_string();
    let reachable = podman()
        .arg("info")
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(reachable, "the container lane needs a reachable podman");
    let present = podman()
        .args(["image", "exists", &image])
        .status()
        .is_ok_and(|s| s.success());
    assert!(
        present,
        "the container lane needs the image {image} on this machine"
    );
    Some(Lane { image })
}

/// The host's own filesystem, for real paths.
fn host_fs() -> Arc<dyn Fs> {
    let os = os::host();
    let top = os.flavor().top();
    Arc::new(file_system::Os::new(os, Path::new(top)).expect("the host filesystem"))
}

/// A temporary tree, removed when dropped, and the filesystem it is made on.
struct Root {
    _rooted: Rooted,
    base: PathBuf,
    fs: Arc<dyn Fs>,
}

impl Root {
    fn new() -> Root {
        let rooted = Rooted::temp().expect("a temporary root");
        let fs = host_fs();
        let base = fs.canonicalize(rooted.root()).expect("canonical");
        Root {
            _rooted: rooted,
            base,
            fs,
        }
    }

    fn dir(&self, rel: &str) -> PathBuf {
        let path = self.base.join(rel);
        self.fs
            .create_dir_all(&path, Mode::from_bits(0o755))
            .expect("dir");
        path
    }

    fn file(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.base.join(rel);
        self.fs
            .create_dir_all(path.parent().expect("parent"), Mode::from_bits(0o755))
            .expect("parent");
        self.fs
            .write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::from_bits(0o644)))
            .expect("file");
        path
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.base.join(rel)
    }

    fn exists(&self, path: &Path) -> bool {
        self.fs.symlink_metadata(path).is_ok()
    }

    fn read(&self, path: &Path) -> String {
        self.fs.read_to_string(path).expect("readable")
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.fs
            .symlink_metadata(path)
            .is_ok_and(|m| m.kind == file_system::Kind::Dir)
    }
}

fn selection(home: &Path) -> MountSelection {
    MountSelection::new(
        home,
        SensitiveNames {
            store_file: "ctxloom.db",
            keys_dir: "keys",
        },
        Arc::new(FsHostTree::over(host_fs())),
    )
}

fn run_script(
    lane: &Lane,
    test: &str,
    home: &Path,
    project: &Path,
    maps: Vec<UserMap>,
    script: &str,
) -> String {
    run_script_on(
        lane,
        test,
        (home, project),
        maps,
        script,
        Network::default(),
    )
}

fn run_script_on(
    lane: &Lane,
    test: &str,
    (home, project): (&Path, &Path),
    maps: Vec<UserMap>,
    script: &str,
    network: Network,
) -> String {
    let planned = selection(home)
        .prepare(
            RunShape::Project {
                project: project.to_str().expect("utf8"),
            },
            ProjectMaps::of(maps),
            None,
            &[],
        )
        .unwrap_or_else(|e| panic!("{test}: the plan was refused: {e}"));
    let spec = ContainerSpec::agent(AgentSpec {
        cli: Cli::Podman,
        ownership: Ownership::Rootless,
        user: Ids {
            uid: number("id", &["-u"]),
            gid: number("id", &["-g"]),
        },
        selinux_enforcing: false,
        name: format!("ctxloom-lane-{test}-{}", std::process::id()),
        run: "lane".to_string(),
        session: test.to_string(),
        home: home.display().to_string(),
        image: lane.image.clone(),
        workdir: project.display().to_string(),
        program: "/bin/sh".to_string(),
        args: vec!["-c".to_string(), script.to_string()],
        env: vec![],
        literal_env: vec![],
        plan: planned.plan.clone(),
        cover: None,
        interactive: false,
        tty: false,
        network,
        daemon_ports: vec![],
    })
    .expect("the spec");
    spec.validate(&planned.chosen, &planned.protected)
        .unwrap_or_else(|v| panic!("{test}: the spec is not contained: {v:?}"));
    let argv = spec.argv(Flavour::Linux);
    let name = argv
        .as_slice()
        .iter()
        .skip_while(|a| *a != "--name")
        .nth(1)
        .expect("the name")
        .clone();
    let created = podman()
        .args(argv.as_slice())
        .output()
        .expect("podman create");
    assert!(
        created.status.success(),
        "{test}: create failed: {}",
        String::from_utf8_lossy(&created.stderr)
    );
    let started = podman()
        .args(["start", "-a", &name])
        .output()
        .expect("start");
    let _ = podman().args(["rm", "-f", &name]).output();
    format!(
        "{}{}",
        String::from_utf8_lossy(&started.stdout),
        String::from_utf8_lossy(&started.stderr)
    )
}

fn map(host: &Path, access: Access) -> UserMap {
    UserMap::for_test_with(&host.display().to_string(), access, HomeView::Masked)
}

/// A project at `rel` with git, and the private state of its `.ctxloom`.
fn project(root: &Root, rel: &str) -> PathBuf {
    root.dir(&format!("{rel}/.git/hooks"));
    root.dir(&format!("{rel}/.ctxloom/cache"));
    root.dir(&format!("{rel}/.ctxloom/state"));
    root.file(&format!("{rel}/.ctxloom/project-id"), "calm-otter");
    root.path(rel)
}

/// A number a program prints: `id -u`, `id -g`, `stat -c %u <path>`.
fn number(program: &str, args: &[&str]) -> u32 {
    let out = Command::new(program)
        .args(args)
        .output()
        .expect("the program runs");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("a number")
}

fn flag(out: &str, key: &str) -> String {
    out.lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("{key} missing from:\n{out}"))
        .to_string()
}

// ---- the first four: every protection claim rests on them ---------------

/// Nested mounts under a read-only parent apply parent first on podman, so a nested read-write mount is not shadowed and the protected paths hold.
#[test]
fn nested_mounts_apply_parent_first_on_podman() {
    let test = "nested";
    let Some(lane) = lane(test) else { return };
    let root = Root::new();
    let proj = project(&root, "home/work/proj");
    let home = root.dir("home/.ctxloom");
    let script = "\
        echo x > edit.txt && echo edit=ok || echo edit=fail; \
        echo x > .ctxloom/cache/c && echo cache=ok || echo cache=fail; \
        echo x > .ctxloom/state/s && echo state=ok || echo state=fail; \
        echo x > .ctxloom/project-id && echo marker=ok || echo marker=fail; \
        echo x > .git/hooks/h && echo hooks=ok || echo hooks=fail; \
        echo marker_text=$(cat .ctxloom/project-id)";
    let out = run_script(&lane, test, &home, &proj, vec![], script);
    assert_eq!(flag(&out, "edit"), "ok", "{out}");
    for protected in ["cache", "state", "marker", "hooks"] {
        assert_eq!(
            flag(&out, protected),
            "fail",
            "{protected} was writable:\n{out}"
        );
    }
    assert_eq!(flag(&out, "marker_text"), "calm-otter");
    assert!(root.exists(&proj.join("edit.txt")), "the repo is editable");
    assert!(!root.exists(&proj.join(".ctxloom/cache/c")));
    assert!(!root.exists(&proj.join(".git/hooks/h")));
}

/// A container cannot rename or remove an anchored ctxloom directory, so a protected path cannot be swapped for a planted tree.
#[test]
fn a_container_cannot_rename_an_anchored_ctxloom_directory() {
    let test = "anchor";
    let Some(lane) = lane(test) else { return };
    let root = Root::new();
    let proj = project(&root, "home/work/proj");
    let home = root.dir("home/.ctxloom");
    let script = "\
        mv .ctxloom .ctxloom.x 2>/dev/null && echo mv=ok || echo mv=fail; \
        rmdir .ctxloom 2>/dev/null && echo rmdir=ok || echo rmdir=fail; \
        rm -rf .ctxloom 2>/dev/null; test -d .ctxloom/cache && echo rm=fail || echo rm=ok; \
        mv .ctxloom .ctxloom.x 2>/dev/null; mkdir -p .ctxloom/cache/repos 2>/dev/null; \
        echo marker_text=$(cat .ctxloom/project-id 2>&1)";
    let out = run_script(&lane, test, &home, &proj, vec![], script);
    assert_eq!(flag(&out, "mv"), "fail", "{out}");
    assert_eq!(flag(&out, "rmdir"), "fail", "{out}");
    assert_eq!(
        flag(&out, "rm"),
        "fail",
        "rm -rf removed protected state:\n{out}"
    );
    assert_eq!(flag(&out, "marker_text"), "calm-otter");
    assert!(
        !root.exists(&proj.join(".ctxloom.x")),
        "the directory was renamed away"
    );
    assert_eq!(root.read(&proj.join(".ctxloom/project-id")), "calm-otter");
    assert!(
        !root.exists(&proj.join(".ctxloom/cache/repos")),
        "a planted tree reached the host"
    );
}

/// A read-write user map of a scratch home cannot be used to rename the project or its parents.
#[test]
fn a_rw_map_of_a_scratch_home_cannot_have_the_project_or_its_parents_renamed() {
    let test = "anchor-map";
    let Some(lane) = lane(test) else { return };
    let root = Root::new();
    let proj = project(&root, "home/work/proj");
    let home = root.dir("home/.ctxloom");
    let scratch = root.path("home");
    let script = format!(
        "cd {} && \
         mv work work2 2>/dev/null && echo parent=ok || echo parent=fail; \
         mv work/proj work/proj2 2>/dev/null && echo project=ok || echo project=fail",
        scratch.display()
    );
    let out = run_script(
        &lane,
        test,
        &home,
        &proj,
        vec![map(&scratch, Access::Rw)],
        &script,
    );
    assert_eq!(flag(&out, "parent"), "fail", "{out}");
    assert_eq!(flag(&out, "project"), "fail", "{out}");
    assert!(root.exists(&proj.join(".ctxloom/project-id")));
    assert!(!root.exists(&root.path("home/work2")));
}

/// A protected leaf that is absent is created owned by the user and mounted read-only, not left for the container to make as root.
#[test]
fn an_absent_protected_leaf_is_ensured_user_owned_and_mounted_read_only() {
    let test = "ensure";
    let Some(lane) = lane(test) else { return };
    let root = Root::new();
    let proj = root.path("home/work/proj");
    root.dir("home/work/proj/.git");
    root.dir("home/work/proj/.ctxloom");
    let home = root.dir("home/.ctxloom");
    assert!(!root.exists(&proj.join(".ctxloom/cache")));
    let script = "\
        touch .ctxloom/cache/x 2>/dev/null && echo cache=ok || echo cache=fail; \
        touch .git/hooks/h 2>/dev/null && echo hooks=ok || echo hooks=fail";
    let out = run_script(&lane, test, &home, &proj, vec![], script);
    assert_eq!(flag(&out, "cache"), "fail", "{out}");
    assert_eq!(flag(&out, "hooks"), "fail", "{out}");
    let owner = number("id", &["-u"]);
    for made in [".ctxloom/cache", ".ctxloom/state", ".git/hooks"] {
        assert!(root.exists(&proj.join(made)), "{made} was not made");
        let made_by = number(
            "stat",
            &["-c", "%u", &proj.join(made).display().to_string()],
        );
        assert!(
            root.is_dir(&proj.join(made)) && made_by == owner,
            "{made} is not the user's directory"
        );
    }
    assert!(!root.exists(&proj.join(".ctxloom/cache/x")));
}

/// On podman the masks hide the sensitive set (keys, store, config, daemon files) from the child while the rest of the home stays reachable.
#[test]
fn the_masks_hide_the_sensitive_set_on_podman() {
    let test = "masks";
    let Some(lane) = lane(test) else { return };
    let root = Root::new();
    let home_dir = root.dir("home");
    root.dir("home/.git/hooks");
    root.dir("home/.ctxloom/cache");
    root.dir("home/.ctxloom/state");
    root.file("home/.ctxloom/project-id", "calm-otter");
    root.file("home/.ctxloom/keys/abc/seal.key", "SEALSECRET");
    root.file("home/.ctxloom/daemon/daemon.discovery", "BEARERSECRET");
    root.file("home/.ctxloom/ctxloom.db", "DBSECRET");
    root.file("home/.ctxloom/ctxloom.db-wal", "WALSECRET");
    root.file("home/.ctxloom/config.yaml", "CFGSECRET");
    let home = root.path("home/.ctxloom");
    // The project at ~: the ctxloom home lies inside it.
    let script = "\
        echo seal=$(cat .ctxloom/keys/abc/seal.key 2>/dev/null); \
        echo keys=$(ls .ctxloom/keys 2>/dev/null | wc -l); \
        echo bearer=$(cat .ctxloom/daemon/daemon.discovery 2>/dev/null); \
        echo db=$(cat .ctxloom/ctxloom.db 2>/dev/null); \
        echo wal=$(cat .ctxloom/ctxloom.db-wal 2>/dev/null); \
        echo cfg=$(cat .ctxloom/config.yaml 2>/dev/null); \
        echo x > edit.txt && echo edit=ok || echo edit=fail";
    let out = run_script(&lane, test, &home, &home_dir, vec![], script);
    for secret in [
        "SEALSECRET",
        "BEARERSECRET",
        "DBSECRET",
        "WALSECRET",
        "CFGSECRET",
    ] {
        assert!(
            !out.contains(secret),
            "{secret} reached the container:\n{out}"
        );
    }
    assert_eq!(flag(&out, "keys"), "0", "{out}");
    assert_eq!(flag(&out, "edit"), "ok", "{out}");
    assert!(
        root.exists(&home_dir.join("edit.txt")),
        "the repo is editable"
    );
    assert_eq!(
        root.read(&home.join("keys/abc/seal.key")),
        "SEALSECRET",
        "the host's own file is untouched"
    );
}

/// A read-write map of the home still masks the sensitive set, leaves the host's own files untouched and keeps the repository editable.
#[test]
fn a_rw_map_of_the_home_masks_the_sensitive_set_and_leaves_the_repo_editable() {
    let test = "masks-map";
    let Some(lane) = lane(test) else { return };
    let root = Root::new();
    let proj = project(&root, "work/proj");
    root.file("home/.ctxloom/keys/abc/seal.key", "SEALSECRET");
    root.file("home/.ctxloom/daemon/daemon.discovery", "BEARERSECRET");
    let home = root.path("home/.ctxloom");
    let script = format!(
        "echo seal=$(cat {h}/keys/abc/seal.key 2>/dev/null); \
         echo bearer=$(cat {h}/daemon/daemon.discovery 2>/dev/null); \
         mv {h} {h}.x 2>/dev/null && echo home_mv=ok || echo home_mv=fail; \
         echo x > edit.txt && echo edit=ok || echo edit=fail",
        h = home.display()
    );
    let maps = vec![map(&root.path("home"), Access::Rw)];
    let out = run_script(&lane, test, &home, &proj, maps, &script);
    assert!(
        !out.contains("SEALSECRET") && !out.contains("BEARERSECRET"),
        "{out}"
    );
    assert_eq!(
        flag(&out, "home_mv"),
        "fail",
        "the ctxloom home was renamed away:\n{out}"
    );
    assert_eq!(flag(&out, "edit"), "ok", "{out}");
    assert!(root.exists(&home.join("keys/abc/seal.key")));
}

// ---- the network: a listed host port is open, an unlisted one is not ------

/// A live listener on the host's loopback, its port and the thread that
/// accepts on it until the test ends.
fn host_listener() -> (u16, std::net::TcpListener) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback listener");
    let port = listener.local_addr().expect("addr").port();
    (port, listener)
}

fn reach(out: &str, port: u16) -> String {
    flag(out, &format!("port{port}"))
}

fn probe_script(ports: &[u16]) -> String {
    ports
        .iter()
        .map(|p| format!("nc -z -w 2 127.0.0.1 {p} && echo port{p}=open || echo port{p}=closed; "))
        .collect()
}

/// Only a host port listed in `network.host_ports` is reachable from the container; another live host listener stays closed.
#[test]
fn a_listed_host_port_is_open_and_an_unlisted_live_listener_stays_closed() {
    let test = "hostports";
    let Some(lane) = lane(test) else { return };
    let root = Root::new();
    let proj = project(&root, "home/work/proj");
    let home = root.dir("home/.ctxloom");
    let (listed, _keep_listed) = host_listener();
    let (unlisted, _keep_unlisted) = host_listener();
    let out = run_script_on(
        &lane,
        test,
        (&home, &proj),
        Vec::new(),
        &probe_script(&[listed, unlisted]),
        Network::host_ports(vec![listed]),
    );
    assert_eq!(reach(&out, listed), "open", "{out}");
    assert_eq!(reach(&out, unlisted), "closed", "{out}");
}

/// With no host ports the host's loopback is closed to the container.
#[test]
fn with_no_host_ports_the_hosts_loopback_is_closed() {
    let test = "nohostports";
    let Some(lane) = lane(test) else { return };
    let root = Root::new();
    let proj = project(&root, "home/work/proj");
    let home = root.dir("home/.ctxloom");
    let (port, _keep) = host_listener();
    let out = run_script_on(
        &lane,
        test,
        (&home, &proj),
        Vec::new(),
        &probe_script(&[port]),
        Network::default(),
    );
    assert_eq!(reach(&out, port), "closed", "{out}");
}
