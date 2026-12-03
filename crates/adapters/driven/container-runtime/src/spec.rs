//! The spec builder: every container ctxloom creates is a [`ContainerSpec`],
//! rendered by the ONE function [`ContainerSpec::argv`], and judged by
//! [`ContainerSpec::validate`] against an allow list of exact token forms.
//! No other code assembles a container argv (containment gate G10).
//!
//! A spec is a closed value. A field that is not there cannot be widened:
//! there is no `cap_add`, `device`, `pid`, `ipc`, `uts`, `network`, `volume`,
//! `sysctl`, `group_add`, `volumes_from`, `cgroupns` or free `security_opt`
//! field, and the argv parser refuses every flag outside the list below.
//!
//! The forms the parser accepts, and nothing else (a podman or docker `create`):
//! `--pull=never`, `--init`, `--name N`, `--label K=V` (keys `ctxloom.run`,
//! `ctxloom.session`, `ctxloom.home`), `-i`, `-t`, `--cap-drop=ALL`,
//! `--security-opt no-new-privileges`, `--security-opt label=disable` (only
//! when the spec was built for an SELinux-enforcing host),
//! `--security-opt mask=D1:D2:..` (podman only, its list exactly the plan's
//! masks), `--userns=keep-id` (rootless podman only), `--user U:G` (numeric),
//! `-w P`, `--mount type=bind,src=S,dst=D[,ro]`, `--mount type=tmpfs,dst=D`
//! with `notmpcopyup` on podman (its tmpfs otherwise copies the image's
//! directory up under a mask) or `readonly` on docker (each destination once),
//! `-e NAME` (no value), then the image, program and arguments.
//!
//! S2 builds the check probe's spec and the `Probe` mount kind; the agent and
//! route-probe kinds and the other mount kinds arrive with the launcher.

use std::fmt;
use std::path::{Component, Path, PathBuf};

use coded_diagnostic::{code, Arg, Diagnostic};
use isolation_ports::{Chosen, MaskShape, Protected};

/// The engine command line that renders and runs a spec.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cli {
    Podman,
    Docker,
}

/// Whose uid the engine runs as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ownership {
    Rootless,
    Rootful,
}

/// The host form an argv is rendered for. Only the Linux rows exist yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavour {
    Linux,
}

/// A numeric user and group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    pub uid: u32,
    pub gid: u32,
}

/// What a spec is for. A new kind is a new variant, never a flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecKind {
    CheckProbe,
}

/// What a mount is, as the spec's mount table names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MountKind {
    Probe,
}

/// The directory ctxloom creates under `<home>/daemon/probe/<token>` for
/// exactly one probe and removes after it. Never a project or home path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeDir(PathBuf);

impl ProbeDir {
    /// The probe directory `token` names under the ctxloom `home`: `None`
    /// unless `token` is a short lower-case alphanumeric word, so no token
    /// walks out of the probe root.
    pub fn under(home: &Path, token: &str) -> Option<ProbeDir> {
        let plain = !token.is_empty()
            && token.len() <= 64
            && token
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        plain.then(|| ProbeDir(home.join("daemon").join("probe").join(token)))
    }

    pub fn host(&self) -> &Path {
        &self.0
    }
}

/// One mount of a spec, by kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mount {
    /// The probe directory, read-write, at [`PROBE_DST`].
    Probe(ProbeDir),
}

impl Mount {
    pub fn kind(&self) -> MountKind {
        match self {
            Mount::Probe(_) => MountKind::Probe,
        }
    }

    fn host(&self) -> &Path {
        match self {
            Mount::Probe(dir) => dir.host(),
        }
    }

    fn dst(&self) -> &'static str {
        match self {
            Mount::Probe(_) => PROBE_DST,
        }
    }
}

/// Where the probe directory is mounted inside the container.
pub const PROBE_DST: &str = "/probe";

/// The file the probe's program writes in the probe directory.
pub const PROBE_MARKER: &str = "marker";

const LABEL_KEYS: [&str; 3] = ["ctxloom.run", "ctxloom.session", "ctxloom.home"];

/// What the check probe needs to be built.
#[derive(Clone, Debug)]
pub struct CheckProbe {
    pub cli: Cli,
    pub ownership: Ownership,
    pub user: Ids,
    pub selinux_enforcing: bool,
    /// The ctxloom home, labelled on the container so a sweep finds it.
    pub home: String,
    pub name: String,
    pub image: String,
    pub probe: ProbeDir,
}

/// A container to create. Private fields: the only ways to make one are the
/// kind builders, so no caller assembles flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerSpec {
    kind: SpecKind,
    cli: Cli,
    ownership: Ownership,
    user: Ids,
    keep_id: bool,
    label_disable: bool,
    name: String,
    labels: Vec<(&'static str, String)>,
    mounts: Vec<Mount>,
    workdir: String,
    image: String,
    program: String,
    args: Vec<String>,
}

/// The argv `ContainerSpec::argv` rendered, without the engine's program
/// name. Its only constructor is in this module, so a process spawner that
/// takes one has been handed a rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedArgv(Vec<String>);

impl RenderedArgv {
    pub fn as_slice(&self) -> &[String] {
        &self.0
    }
}

impl ContainerSpec {
    /// The spec of the check's shared-filesystem probe: the probe directory
    /// mounted read-write, a shell that writes the marker into it.
    pub fn check_probe(probe: CheckProbe) -> ContainerSpec {
        ContainerSpec {
            kind: SpecKind::CheckProbe,
            cli: probe.cli,
            ownership: probe.ownership,
            user: probe.user,
            keep_id: probe.cli == Cli::Podman && probe.ownership == Ownership::Rootless,
            label_disable: probe.selinux_enforcing,
            name: probe.name,
            labels: vec![("ctxloom.home", probe.home)],
            mounts: vec![Mount::Probe(probe.probe)],
            workdir: PROBE_DST.to_string(),
            image: probe.image,
            program: "/bin/sh".to_string(),
            args: vec![
                "-c".to_string(),
                format!("echo ok > {PROBE_DST}/{PROBE_MARKER}"),
            ],
        }
    }

    pub fn kind(&self) -> SpecKind {
        self.kind
    }

    pub fn cli(&self) -> Cli {
        self.cli
    }

    pub fn mounts(&self) -> &[Mount] {
        &self.mounts
    }

    /// The `create` argv: the one place a container's flags are written.
    pub fn argv(&self, flavour: Flavour) -> RenderedArgv {
        let Flavour::Linux = flavour;
        let mut argv: Vec<String> = ["create", "--pull=never", "--init", "--name"]
            .map(String::from)
            .into();
        argv.push(self.name.clone());
        for (key, value) in &self.labels {
            argv.extend(["--label".to_string(), format!("{key}={value}")]);
        }
        argv.extend(["--cap-drop=ALL", "--security-opt", "no-new-privileges"].map(String::from));
        if self.label_disable {
            argv.extend(["--security-opt", "label=disable"].map(String::from));
        }
        if self.keep_id {
            argv.push("--userns=keep-id".to_string());
        }
        argv.extend([
            "--user".to_string(),
            format!("{}:{}", self.user.uid, self.user.gid),
            "-w".to_string(),
            self.workdir.clone(),
        ]);
        for mount in &self.mounts {
            argv.extend([
                "--mount".to_string(),
                format!(
                    "type=bind,src={},dst={}",
                    mount.host().display(),
                    mount.dst()
                ),
            ]);
        }
        argv.push(self.image.clone());
        argv.push(self.program.clone());
        argv.extend(self.args.iter().cloned());
        RenderedArgv(argv)
    }

    /// Judge the spec, then the argv it renders, against the allow list.
    /// `chosen` is what the user and the layers may add beyond the kind's own
    /// mounts (nothing yet); `protected` is what must stay out of reach.
    pub fn validate(&self, chosen: &Chosen, protected: &Protected) -> Result<(), Violation> {
        if self.ownership == Ownership::Rootful && (self.user.uid == 0 || self.user.gid == 0) {
            return Err(Violation::new(
                format!("{}:{}", self.user.uid, self.user.gid),
                Why::UserNotNumericNonRoot,
            ));
        }
        self.validate_argv(self.argv(Flavour::Linux).as_slice(), chosen, protected)
    }

    /// Judge `argv` as this spec's rendering: every token must be a form of
    /// the allow list, and the flags that make a container contained must all
    /// be there.
    pub fn validate_argv(
        &self,
        argv: &[String],
        _chosen: &Chosen,
        protected: &Protected,
    ) -> Result<(), Violation> {
        Parse::new(self, protected).run(argv)
    }
}

/// Why a token was refused. A stable word, told in the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    FlagNotAllowed,
    RootFlagMissing,
    UserNotNumericNonRoot,
    BindNotChosen,
    MountNotAllowed,
    TmpfsNotPlanned,
    TmpfsCopyUp,
    TmpfsWritable,
    MaskOnDocker,
    MaskNotThePlans,
    SecurityOptNotAllowed,
    DestinationTwice,
    EnvCarriesValue,
    LabelKey,
    ImageNotTheSpecs,
}

impl Why {
    fn word(self) -> &'static str {
        match self {
            Why::FlagNotAllowed => "flag-not-allowed",
            Why::RootFlagMissing => "root-flag-missing",
            Why::UserNotNumericNonRoot => "user-not-numeric-non-root",
            Why::BindNotChosen => "bind-not-chosen",
            Why::MountNotAllowed => "mount-not-allowed",
            Why::TmpfsNotPlanned => "tmpfs-not-planned",
            Why::TmpfsCopyUp => "tmpfs-copy-up",
            Why::TmpfsWritable => "tmpfs-writable",
            Why::MaskOnDocker => "mask-on-docker",
            Why::MaskNotThePlans => "mask-not-the-plans",
            Why::SecurityOptNotAllowed => "security-opt-not-allowed",
            Why::DestinationTwice => "destination-twice",
            Why::EnvCarriesValue => "env-carries-value",
            Why::LabelKey => "label-key",
            Why::ImageNotTheSpecs => "image-not-the-specs",
        }
    }
}

/// A spec or argv that is not contained: the token that broke the allow list
/// and why. An environment entry's value is never in the token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub token: String,
    pub why: Why,
}

impl Violation {
    fn new(token: impl Into<String>, why: Why) -> Violation {
        Violation {
            token: token.into(),
            why,
        }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for Violation {
    fn code(&self) -> &str {
        code!("spec-not-contained")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("token", self.token.as_str().into()),
            ("why", self.why.word().into()),
        ]
    }
}

/// One value of every refusal, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(Violation::new(
        "--privileged",
        Why::FlagNotAllowed,
    ))]
}

/// The state of one pass over an argv.
struct Parse<'a> {
    spec: &'a ContainerSpec,
    protected: &'a Protected,
    pulled_never: bool,
    cap_dropped: bool,
    no_new_privs: bool,
    user_given: bool,
    destinations: Vec<String>,
}

impl<'a> Parse<'a> {
    fn new(spec: &'a ContainerSpec, protected: &'a Protected) -> Parse<'a> {
        Parse {
            spec,
            protected,
            pulled_never: false,
            cap_dropped: false,
            no_new_privs: false,
            user_given: false,
            destinations: Vec::new(),
        }
    }

    fn run(mut self, argv: &[String]) -> Result<(), Violation> {
        let mut words = argv.iter();
        match words.next() {
            Some(first) if first == "create" => {}
            other => {
                return Err(Violation::new(
                    other.map_or("", String::as_str),
                    Why::FlagNotAllowed,
                ))
            }
        }
        let mut image = None;
        while let Some(word) = words.next() {
            if !word.starts_with('-') {
                image = Some(word);
                break;
            }
            match word.as_str() {
                "--pull=never" => self.pulled_never = true,
                "--init" | "-i" | "-t" => {}
                "--cap-drop=ALL" => self.cap_dropped = true,
                "--userns=keep-id" if self.spec.keep_id => {}
                "--name" | "--label" | "--security-opt" | "--user" | "-w" | "--mount" | "-e" => {
                    let value = words
                        .next()
                        .ok_or_else(|| Violation::new(word.as_str(), Why::FlagNotAllowed))?;
                    self.valued(word, value)?;
                }
                _ => return Err(Violation::new(word.as_str(), Why::FlagNotAllowed)),
            }
        }
        match image {
            Some(image) if *image == self.spec.image => {}
            Some(image) => return Err(Violation::new(image.as_str(), Why::ImageNotTheSpecs)),
            None => return Err(Violation::new("image", Why::ImageNotTheSpecs)),
        }
        self.require_root_flags()
    }

    fn require_root_flags(&self) -> Result<(), Violation> {
        let missing = [
            (self.pulled_never, "--pull=never"),
            (self.cap_dropped, "--cap-drop=ALL"),
            (self.no_new_privs, "no-new-privileges"),
            (self.user_given, "--user"),
        ]
        .into_iter()
        .find(|(present, _)| !present);
        match missing {
            Some((_, token)) => Err(Violation::new(token, Why::RootFlagMissing)),
            None => Ok(()),
        }
    }

    fn valued(&mut self, flag: &str, value: &str) -> Result<(), Violation> {
        match flag {
            "--name" if plain_name(value) => Ok(()),
            "-w" if absolute(value) => Ok(()),
            "--label" => label(value),
            "--user" => self.user(value),
            "--security-opt" => self.security_opt(value),
            "--mount" => self.mount(value),
            "-e" => env_name(value),
            _ => Err(Violation::new(value, Why::FlagNotAllowed)),
        }
    }

    fn user(&mut self, value: &str) -> Result<(), Violation> {
        let numeric = value
            .split_once(':')
            .and_then(|(uid, gid)| Some((uid.parse::<u32>().ok()?, gid.parse::<u32>().ok()?)));
        let ok = match (numeric, self.spec.ownership) {
            (Some((uid, gid)), Ownership::Rootful) => uid != 0 && gid != 0,
            (Some(_), Ownership::Rootless) => true,
            (None, _) => false,
        };
        if !ok {
            return Err(Violation::new(value, Why::UserNotNumericNonRoot));
        }
        self.user_given = true;
        Ok(())
    }

    fn security_opt(&mut self, value: &str) -> Result<(), Violation> {
        match value {
            "no-new-privileges" => self.no_new_privs = true,
            "label=disable" if self.spec.label_disable => {}
            _ => match value.strip_prefix("mask=") {
                Some(_) if self.spec.cli == Cli::Docker => {
                    return Err(Violation::new(value, Why::MaskOnDocker))
                }
                Some(list) if list == self.planned_masks() && !list.is_empty() => {}
                Some(_) => return Err(Violation::new(value, Why::MaskNotThePlans)),
                None => return Err(Violation::new(value, Why::SecurityOptNotAllowed)),
            },
        }
        Ok(())
    }

    fn planned_masks(&self) -> String {
        let dsts: Vec<&str> = self
            .protected
            .masks
            .iter()
            .map(|m| m.dst.as_str())
            .collect();
        dsts.join(":")
    }

    fn mount(&mut self, value: &str) -> Result<(), Violation> {
        let fields: Vec<&str> = value.split(',').collect();
        let refuse = |why| Err(Violation::new(value, why));
        match fields.as_slice() {
            ["type=bind", src, dst] | ["type=bind", src, dst, "ro"] => {
                let (Some(src), Some(dst)) = (src.strip_prefix("src="), dst.strip_prefix("dst="))
                else {
                    return refuse(Why::MountNotAllowed);
                };
                if !self.spec.mounts.iter().any(|m| m.host() == Path::new(src)) {
                    return refuse(Why::BindNotChosen);
                }
                self.destination(dst, value)
            }
            ["type=tmpfs", dst, options @ ..] => {
                let Some(dst) = dst.strip_prefix("dst=") else {
                    return refuse(Why::MountNotAllowed);
                };
                self.tmpfs(dst, options, value)
            }
            _ => refuse(Why::MountNotAllowed),
        }
    }

    fn tmpfs(&mut self, dst: &str, options: &[&str], value: &str) -> Result<(), Violation> {
        let planned = self
            .protected
            .masks
            .iter()
            .any(|m| m.dst == dst && m.shape == MaskShape::Dir);
        if !planned {
            return Err(Violation::new(value, Why::TmpfsNotPlanned));
        }
        let (required, why) = match self.spec.cli {
            Cli::Podman => ("notmpcopyup", Why::TmpfsCopyUp),
            Cli::Docker => ("readonly", Why::TmpfsWritable),
        };
        if options != [required] {
            return Err(Violation::new(value, why));
        }
        self.destination(dst, value)
    }

    fn destination(&mut self, dst: &str, value: &str) -> Result<(), Violation> {
        if !absolute(dst) {
            return Err(Violation::new(value, Why::MountNotAllowed));
        }
        if self.destinations.iter().any(|seen| seen == dst) {
            return Err(Violation::new(value, Why::DestinationTwice));
        }
        self.destinations.push(dst.to_string());
        Ok(())
    }
}

fn plain_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn absolute(path: &str) -> bool {
    let path = Path::new(path);
    path.is_absolute()
        && path
            .components()
            .all(|c| !matches!(c, Component::ParentDir))
}

fn label(value: &str) -> Result<(), Violation> {
    match value.split_once('=') {
        Some((key, _)) if LABEL_KEYS.contains(&key) => Ok(()),
        _ => Err(Violation::new(value, Why::LabelKey)),
    }
}

/// The name only: a value never enters a violation.
fn env_name(entry: &str) -> Result<(), Violation> {
    match entry.split_once('=') {
        Some((name, _)) => Err(Violation::new(name, Why::EnvCarriesValue)),
        None if entry.is_empty()
            || !entry.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
        {
            Err(Violation::new(entry, Why::FlagNotAllowed))
        }
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "spec.test.rs"]
mod tests;
