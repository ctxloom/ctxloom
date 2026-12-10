use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Rooted};
use isolation_ports::Images as _;
use process_env::EnvSnapshot;

use super::{ProbedHosts, ProjectImages};
use crate::container_launcher::{errmsg, ContainerHosts};
use crate::containers::{host_images, ImageSettings};

/// Settings fixed, whatever the project.
struct Fixed(Result<ImageSettings, String>);

impl ProjectImages for Fixed {
    fn settings(&self, _: &Path) -> Result<ImageSettings, String> {
        self.0.clone()
    }
}

fn fixed(settings: ImageSettings) -> Arc<dyn ProjectImages> {
    Arc::new(Fixed(Ok(settings)))
}

/// With no container engine on the PATH a child has no host, and the refusal says so.
#[test]
fn a_machine_with_no_container_engine_has_no_host_for_a_child() {
    let dir = file_system::Rooted::temp().expect("a root");
    let empty = dir.root().display().to_string();
    let env = Arc::new(EnvSnapshot::of([("PATH", empty.as_str())]));
    let hosts = ProbedHosts::over(Arc::new(dir), env, fixed(ImageSettings::default()));
    assert_eq!(
        hosts.host_for("opencode", "/w/p").unwrap_err(),
        errmsg::NO_ENGINE
    );
}

const BASE: &str = "docker.io/library/alpine:3.20";

/// A machine whose `podman` answers `info` and has exactly the image
/// `present`, and the hosts probing it with `projects`' answer.
fn machine(present: &str, projects: Arc<dyn ProjectImages>) -> (ProbedHosts, Arc<Rooted>) {
    let fs = Arc::new(Rooted::temp().expect("a root"));
    let bin = fs.root().join("bin");
    fs.create_dir_all(&bin, os::Mode::DIR).expect("bin");
    let script = format!(
        "#!/bin/sh\ncase \"$1\" in\n  info) exit 0;;\n  image) [ \"$2\" = inspect ] && [ \"$3\" = \"{present}\" ] && exit 0;;\nesac\nexit 1\n"
    );
    fixture_program::install_program(&*fs, &bin.join("podman"), &script).expect("podman");
    let path = bin.display().to_string();
    let env = Arc::new(EnvSnapshot::of([("PATH", path.as_str())]));
    (ProbedHosts::over(fs.clone(), env, projects), fs)
}

fn image_of(settings: &ImageSettings, fs: &Arc<Rooted>) -> String {
    let env = Arc::new(EnvSnapshot::of(Vec::<(&str, &str)>::new()));
    let fs: Arc<dyn Fs> = fs.clone();
    host_images(&fs, &env)
        .choose(
            "mock",
            settings.base.as_deref(),
            settings.devcontainer.as_ref(),
        )
        .expect("an image is chosen")
        .image
}

/// The image a child runs is the one its project's settings choose, which `container build` builds: a machine with only that image has a host.
#[test]
fn a_child_runs_the_image_its_projects_settings_choose() {
    if os::host().flavor() != os::Flavor::Unix {
        return;
    }
    let settings = ImageSettings {
        base: Some(BASE.to_string()),
        devcontainer: None,
    };
    let (_, fs) = machine("", fixed(settings.clone()));
    let image = image_of(&settings, &fs);
    let (hosts, _) = machine(&image, fixed(settings));
    let host = hosts.host_for("mock", "/w/p").expect("a host");
    assert_eq!(host.image, image);
}

/// A machine holding only the fallback image has no host for a project whose own base chooses another: the start refuses rather than running the fallback.
#[test]
fn a_project_whose_base_is_not_built_has_no_image_though_the_fallback_is() {
    if os::host().flavor() != os::Flavor::Unix {
        return;
    }
    let fallback = image_of(
        &ImageSettings::default(),
        &Arc::new(Rooted::temp().unwrap()),
    );
    let own = ImageSettings {
        base: Some(BASE.to_string()),
        devcontainer: None,
    };
    let (hosts, _) = machine(&fallback, fixed(own));
    assert_eq!(
        hosts.host_for("mock", "/w/p").unwrap_err(),
        errmsg::NO_IMAGE
    );
}

/// A project whose image settings do not read refuses the start and says why.
#[test]
fn a_project_whose_settings_do_not_read_has_no_host() {
    if os::host().flavor() != os::Flavor::Unix {
        return;
    }
    let (hosts, _) = machine(
        "",
        Arc::new(Fixed(Err("devcontainer is ambiguous".to_string()))),
    );
    assert_eq!(
        hosts.host_for("mock", "/w/p").unwrap_err(),
        "devcontainer is ambiguous"
    );
}
