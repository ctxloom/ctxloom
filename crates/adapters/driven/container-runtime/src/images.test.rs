//! The agent images over fake engines: scripts that log their command line
//! and answer as a runtime would, so no real runtime is run and no image is
//! pulled or built.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Perms, Rooted};
use isolation_ports::{Devcontainer, ImageChoice, Images, Source};
use os::Mode;
use process_env::EnvSnapshot;

use super::{HostImages, ImageLayers};
use crate::runtimes::HostRuntimes;
use crate::runtimes_tests::runs_scripts;

const BASE: &str = "FROM debian\n";
const CLAUDE: &str = "ARG BASE_IMAGE\nFROM ${BASE_IMAGE}\nRUN echo claude\n";

struct Lab {
    fs: Arc<Rooted>,
    bin: PathBuf,
    log: PathBuf,
}

fn lab() -> Lab {
    let fs = Arc::new(Rooted::temp().unwrap());
    let bin = os::fixture("/bin");
    fs.create_dir_all(&bin, Mode::DIR).unwrap();
    let log = os::fixture("/engine.log");
    fs.write_atomic(&log, b"", Perms::Exact(Mode::from_bits(0o644)))
        .unwrap();
    Lab { fs, bin, log }
}

impl Lab {
    /// A runtime `name` that appends its command line to the log, then runs `body`
    /// (`$1` is the subcommand).
    fn engine(&self, name: &str, body: &str) {
        let log = self.fs.real_path(&self.log).unwrap();
        let text = format!("#!/bin/sh\necho \"$*\" >> '{}'\n{body}\n", log.display());
        fixture_program::install_program(&*self.fs, &self.bin.join(name), &text).unwrap();
    }

    fn images(&self, layers: ImageLayers) -> HostImages {
        let runtimes = HostRuntimes::new(
            self.fs.clone(),
            Arc::new(EnvSnapshot::of(Vec::<(&str, &str)>::new())),
            vec![self.bin.clone()],
            Duration::from_secs(5),
        );
        HostImages::new(runtimes, self.fs.clone(), layers, os::fixture("/scratch"))
    }

    fn logged(&self) -> Vec<String> {
        String::from_utf8(self.fs.read(&self.log).unwrap())
            .unwrap()
            .lines()
            .map(ToString::to_string)
            .collect()
    }
}

fn layers() -> ImageLayers {
    ImageLayers::new(BASE, [("claude-code", CLAUDE), ("mock", "")])
}

fn choice(images: &HostImages, engine: &str) -> ImageChoice {
    images.choose(engine, None, None).expect("a choice")
}

/// The fallback image's tag is derived from the engine and the exact layer text, so changing
/// the base or the engine yields a different image.
#[test]
fn the_fallback_image_is_named_by_its_engine_and_what_went_into_it() {
    let lab = lab();
    let images = lab.images(layers());
    let claude = choice(&images, "claude-code");
    assert_eq!(claude.source, Source::Fallback);
    assert_eq!(
        claude.image,
        isolation_ports::tag(
            "claude-code",
            &isolation_ports::identity(&[BASE.as_bytes(), CLAUDE.as_bytes()])
        )
    );
    let other = lab.images(ImageLayers::new(
        "FROM debian:12\n",
        [("claude-code", CLAUDE)],
    ));
    assert_ne!(choice(&other, "claude-code").image, claude.image);
    assert_ne!(choice(&images, "mock").image, claude.image);
}

/// Asking for an engine that has no install layer is refused rather than guessed at.
#[test]
fn an_engine_with_no_layer_has_no_image() {
    let lab = lab();
    let failure = lab
        .images(layers())
        .choose("nonesuch", None, None)
        .expect_err("refused");
    assert_eq!(failure.code(), "container-runtime-image-no-engine");
}

/// A user-named local base is recorded as the image's source and enters its identity, so it
/// differs from the fallback image.
#[test]
fn a_local_base_names_the_ref_in_the_identity_and_builds_no_base() {
    let lab = lab();
    let images = lab.images(layers());
    let local = images
        .choose("claude-code", Some("my-base:1"), None)
        .unwrap();
    assert_eq!(local.source, Source::Local("my-base:1".to_string()));
    assert_ne!(local.image, choice(&images, "claude-code").image);
}

/// A devcontainer-based image is identified by its Dockerfile's contents, so editing the
/// Dockerfile produces a new image.
#[test]
fn a_devcontainer_base_is_identified_by_its_dockerfile() {
    let lab = lab();
    let dir = os::fixture("/proj/.devcontainer");
    lab.fs.create_dir_all(&dir, Mode::DIR).unwrap();
    let dockerfile = dir.join("Dockerfile");
    lab.fs
        .write_atomic(
            &dockerfile,
            b"FROM ubuntu\n",
            Perms::Exact(Mode::from_bits(0o644)),
        )
        .unwrap();
    let dc = Devcontainer {
        path: dir.join("devcontainer.json").display().to_string(),
        compose: false,
        containerfile: dockerfile.display().to_string(),
        context: dir.display().to_string(),
    };
    let images = lab.images(layers());
    let chosen = images.choose("claude-code", None, Some(&dc)).unwrap();
    assert_eq!(chosen.source, Source::Devcontainer(dc.clone()));
    lab.fs
        .write_atomic(
            &dockerfile,
            b"FROM ubuntu:24.04\n",
            Perms::Exact(Mode::from_bits(0o644)),
        )
        .unwrap();
    assert_ne!(
        images.choose("claude-code", None, Some(&dc)).unwrap().image,
        chosen.image
    );
}

/// Presence is asked of the named runtime about the exact image tag, so another tag or
/// runtime is not present.
#[test]
fn present_asks_the_runtime_about_the_exact_image() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine(
        "docker",
        "[ \"$1 $2\" = \"image inspect\" ] && [ \"$3\" = known:1 ] && exit 0; exit 1",
    );
    let images = lab.images(layers());
    let known = ImageChoice {
        engine: "x".to_string(),
        source: Source::Fallback,
        image: "known:1".to_string(),
    };
    let unknown = ImageChoice {
        image: "other:1".to_string(),
        ..known.clone()
    };
    assert!(images.present("docker", &known));
    assert!(!images.present("docker", &unknown));
    assert!(!images.present("podman", &known));
}

/// Building the fallback builds the base image first, then the engine layer on top of it via
/// BASE_IMAGE, and never uses --pull=never.
#[test]
fn building_the_fallback_builds_the_base_then_the_engine_layer_on_it() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine("docker", "exit 0");
    let images = lab.images(layers());
    let claude = choice(&images, "claude-code");
    images.build("docker", &claude, &mut |_| {}).unwrap();
    let base = format!(
        "ctxloom-agent-base:{}",
        isolation_ports::identity(&[BASE.as_bytes()])
    );
    let log = lab.logged();
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(
        log[0].starts_with(&format!("build -t {base} -f ")),
        "{}",
        log[0]
    );
    assert!(
        log[1].starts_with(&format!(
            "build -t {} --build-arg BASE_IMAGE={base} -f ",
            claude.image
        )),
        "{}",
        log[1]
    );
    assert!(log.iter().all(|line| !line.contains("--pull=never")));
}

/// An engine with an empty install layer builds only the base and tags it under the engine's
/// own image name.
#[test]
fn an_engine_with_no_install_layer_is_its_base_under_its_own_name() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine("docker", "exit 0");
    let images = lab.images(layers());
    let mock = choice(&images, "mock");
    images.build("docker", &mock, &mut |_| {}).unwrap();
    let log = lab.logged();
    let base = format!(
        "ctxloom-agent-base:{}",
        isolation_ports::identity(&[BASE.as_bytes()])
    );
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(log[0].starts_with(&format!("build -t {base} ")));
    assert_eq!(log[1], format!("tag {base} {}", mock.image));
}

/// A local base the runtime does not have is refused as missing, and no build runs.
#[test]
fn a_local_base_that_is_not_on_the_machine_is_refused_and_nothing_is_built() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine("docker", "[ \"$1\" = image ] && exit 1; exit 0");
    let images = lab.images(layers());
    let local = images
        .choose("claude-code", Some("my-base:1"), None)
        .unwrap();
    let failure = images
        .build("docker", &local, &mut |_| {})
        .expect_err("refused");
    assert_eq!(failure.code(), "container-runtime-image-base-missing");
    assert!(lab.logged().iter().all(|line| !line.starts_with("build")));
}

/// A build the engine fails is reported as a build failure.
#[test]
fn a_failing_build_is_reported_with_the_runtime_and_the_image() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine("docker", "[ \"$1\" = build ] && exit 3; exit 0");
    let images = lab.images(layers());
    let claude = choice(&images, "claude-code");
    let failure = images
        .build("docker", &claude, &mut |_| {})
        .expect_err("failed");
    assert_eq!(failure.code(), "container-runtime-image-build-failed");
}

/// Building under a runtime that is not installed is refused as no-runtime.
#[test]
fn building_under_a_runtime_that_is_not_installed_is_refused() {
    let lab = lab();
    let images = lab.images(layers());
    let claude = choice(&images, "claude-code");
    let failure = images
        .build("podman", &claude, &mut |_| {})
        .expect_err("refused");
    assert_eq!(failure.code(), "container-runtime-image-no-runtime");
}

/// Agent images are listed by the ctxloom-agent reference filter, optionally narrowed by an
/// age cutoff passed as an `until` filter.
#[test]
fn the_agent_images_are_listed_by_reference_and_may_be_narrowed_by_age() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine(
        "docker",
        "[ \"$1\" = images ] && printf 'ctxloom-agent-claude-code:aaa\\nctxloom-agent-base:bbb\\n'; exit 0",
    );
    let images = lab.images(layers());
    assert_eq!(
        images.agent_images("docker", None).unwrap(),
        ["ctxloom-agent-claude-code:aaa", "ctxloom-agent-base:bbb"]
    );
    images.agent_images("docker", Some("72h")).unwrap();
    let log = lab.logged();
    assert!(
        log[0].contains("--filter reference=ctxloom-agent-*"),
        "{}",
        log[0]
    );
    assert!(!log[0].contains("until="));
    assert!(log[1].contains("--filter until=72h"), "{}", log[1]);
}

/// Removing an image issues one `image rm` of exactly that image.
#[test]
fn removing_an_image_removes_exactly_that_one() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine("docker", "exit 0");
    lab.images(layers())
        .remove("docker", "ctxloom-agent-claude-code:aaa")
        .unwrap();
    assert_eq!(lab.logged(), ["image rm ctxloom-agent-claude-code:aaa"]);
}

/// An image name that begins like a flag is refused before any engine command runs, so it
/// cannot inject an option.
#[test]
fn the_engine_command_forms_are_the_only_ones_that_run() {
    // an image name that starts like a flag is refused before any command runs
    let lab = lab();
    let failure = lab
        .images(layers())
        .remove("docker", "--force")
        .expect_err("refused");
    assert_eq!(failure.code(), "container-runtime-image-name-invalid");
}

/// A devcontainer that names only an image, with no Dockerfile, cannot be a base and is
/// refused unless an explicit base overrides it.
#[test]
fn a_devcontainer_that_names_an_image_has_no_base_to_build_from() {
    let lab = lab();
    let images = lab.images(layers());
    let image_only = Devcontainer {
        path: "/p/.devcontainer.json".to_string(),
        compose: false,
        containerfile: String::new(),
        context: String::new(),
    };
    let failure = images
        .choose("claude-code", None, Some(&image_only))
        .expect_err("refused");
    assert_eq!(
        failure.code(),
        "container-runtime-image-devcontainer-no-dockerfile"
    );
    let explicit = images.choose("claude-code", Some("ctxloom"), Some(&image_only));
    assert!(explicit.is_ok(), "an explicit base does not adopt it");
}

/// A failed build's error carries the tail of the engine's stderr, so the user sees why it
/// failed.
#[test]
fn a_failing_build_carries_the_tail_of_what_the_engine_said_on_stderr() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine(
        "docker",
        "if [ \"$1\" = build ]; then echo 'Error: short-name resolution enforced' >&2; exit 125; fi; exit 0",
    );
    let images = lab.images(layers());
    let claude = choice(&images, "claude-code");
    let failure = images
        .build("docker", &claude, &mut |_| {})
        .expect_err("failed");
    let args = failure.args();
    let tail = args
        .iter()
        .find(|(name, _)| *name == "stderr_tail")
        .map(|(_, value)| format!("{value:?}"))
        .expect("a stderr_tail arg");
    assert!(tail.contains("short-name resolution enforced"), "{tail}");
    assert!(failure
        .to_string()
        .contains("short-name resolution enforced"));
}

/// Only the last part of a long stderr is kept in the error, so a noisy build cannot flood
/// it.
#[test]
fn the_stderr_tail_is_bounded_to_the_last_lines() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine(
        "docker",
        "if [ \"$1\" = build ]; then i=0; while [ $i -lt 100 ]; do echo \"line-$i\" >&2; i=$((i+1)); done; exit 1; fi; exit 0",
    );
    let images = lab.images(layers());
    let claude = choice(&images, "claude-code");
    let failure = images
        .build("docker", &claude, &mut |_| {})
        .expect_err("failed");
    let text = failure.to_string();
    assert!(text.contains("line-99"), "{text}");
    assert!(
        !text.contains("line-0\n") && !text.contains("line-10\n"),
        "{text}"
    );
}

/// Build progress forwards each engine command's stdout and stderr lines to the caller, for
/// both the base and layer builds.
#[test]
fn a_build_reports_what_each_engine_command_said_on_both_streams() {
    if !runs_scripts() {
        return;
    }
    let lab = lab();
    lab.engine(
        "docker",
        "if [ \"$1\" = build ]; then echo \"step on stdout\"; echo \"step on stderr\" >&2; fi; exit 0",
    );
    let images = lab.images(layers());
    let claude = choice(&images, "claude-code");
    let mut lines = Vec::new();
    images
        .build("docker", &claude, &mut |line| lines.push(line.to_string()))
        .unwrap();
    // The base build then the layer build: each says both streams.
    assert_eq!(
        lines.iter().filter(|l| *l == "step on stdout").count(),
        2,
        "{lines:?}"
    );
    assert_eq!(
        lines.iter().filter(|l| *l == "step on stderr").count(),
        2,
        "{lines:?}"
    );
}

/// The stderr tail is cut from the front without splitting a multi-byte character, and short
/// text is kept whole.
#[test]
fn the_stderr_tail_is_cut_from_the_front_at_a_character_boundary() {
    // A trailing ASCII byte makes the front cut fall inside a two-byte
    // character, so it moves forward past it.
    let stderr = format!("{}z", "\u{e9}".repeat(super::STDERR_TAIL_BYTES));
    let tail = super::tail_of(&stderr);
    assert_eq!(tail.len(), super::STDERR_TAIL_BYTES - 1);
    assert!(tail.ends_with("\u{e9}z"));
    assert_eq!(super::tail_of("short"), "short");
}
