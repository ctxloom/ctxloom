//! The container use cases. Ported from Go's cli/container.feature rules
//! (release/0.7, f36e8dfb21): check, build's validation, prune's two
//! refusals, scaffold, and tooling collection.
//!
//! plan supersedes Go: the image is named by the `Images` port (an engine and
//! the identity of what went into it), `build` builds it unless it is there,
//! and `prune` removes the superseded ones, in both builds.

use exit_code::{Exit, ExitClass};
use std::cell::RefCell;
use std::collections::BTreeMap;

use ctxloom_ports::{Failure, Put, UserFiles};
use isolation_ports::{
    Backends, Companions, ContainerRuntimes, Devcontainer, Failure as IsolationFailure,
    ImageChoice, ImageError, Images, RuntimeFacts, Source, Tooling,
};

use isolation_axes::Runtime;

use super::{
    diagnostic_samples, ContainerError, Containers, ImageSettings, PruneOutcome, PruneStep, BASE,
    CLAUDE_CODE_LAYER, DEVCONTAINER_JSON, EN_US, OPENCODE_LAYER, TOOLING_INSTRUCTIONS,
};

struct Machine {
    markers: Vec<String>,
    runtimes: Vec<RuntimeFacts>,
    /// What the machine's one rootless selection answers.
    rootless: Option<String>,
}

impl ContainerRuntimes for Machine {
    fn known(&self) -> Vec<String> {
        vec!["alpha".to_string(), "beta".to_string()]
    }

    fn in_container(&self) -> Vec<String> {
        self.markers.clone()
    }

    fn installed(&self) -> Vec<RuntimeFacts> {
        self.runtimes.clone()
    }

    fn rootless_runtime(&self) -> Option<String> {
        self.rootless.clone()
    }

    fn shared_fs(&self, runtime: &str, image: &str) -> String {
        format!("probed {runtime} with {image}")
    }
}

/// The agent images of a fake machine: which exist under which runtime, what
/// was built, listed and removed. An engine's image is `img-<engine>`.
#[derive(Default)]
struct FakeImages {
    present: Vec<(String, String)>,
    listed: Vec<String>,
    refuse_removing: Vec<String>,
    built: RefCell<Vec<String>>,
    removed: RefCell<Vec<String>>,
    asked_age: RefCell<Vec<Option<String>>>,
}

impl Images for &FakeImages {
    fn choose(
        &self,
        engine: &str,
        base: Option<&str>,
        devcontainer: Option<&Devcontainer>,
    ) -> Result<ImageChoice, IsolationFailure> {
        let source = isolation_ports::source_of(base, devcontainer)
            .map_err(|e: ImageError| Box::new(e) as IsolationFailure)?;
        Ok(ImageChoice {
            engine: engine.to_string(),
            source,
            image: format!("img-{engine}"),
        })
    }

    fn present(&self, runtime: &str, choice: &ImageChoice) -> bool {
        self.present
            .iter()
            .any(|(r, i)| r == runtime && *i == choice.image)
    }

    fn build(
        &self,
        runtime: &str,
        choice: &ImageChoice,
        log: &mut dyn FnMut(&str),
    ) -> Result<(), IsolationFailure> {
        log(&format!("building {}", choice.image));
        self.built
            .borrow_mut()
            .push(format!("{runtime} {}", choice.image));
        Ok(())
    }

    fn agent_images(
        &self,
        _runtime: &str,
        older_than: Option<&str>,
    ) -> Result<Vec<String>, IsolationFailure> {
        self.asked_age
            .borrow_mut()
            .push(older_than.map(str::to_string));
        Ok(self.listed.clone())
    }

    fn remove(&self, _runtime: &str, image: &str) -> Result<(), IsolationFailure> {
        if self.refuse_removing.iter().any(|i| i == image) {
            return Err(Box::new(ImageError::DevcontainerMissing));
        }
        self.removed.borrow_mut().push(image.to_string());
        Ok(())
    }
}

struct Engines {
    names: Vec<&'static str>,
    default: Option<&'static str>,
}

impl Backends for Engines {
    fn names(&self) -> Vec<String> {
        self.names.iter().map(ToString::to_string).collect()
    }

    fn default_backend(&self) -> Option<String> {
        self.default.map(str::to_string)
    }
}

struct Registered(Vec<Tooling>);

impl Companions for Registered {
    fn tooling(&self) -> Result<Vec<Tooling>, IsolationFailure> {
        Ok(self.0.clone())
    }
}

/// A project's files, in memory.
#[derive(Default)]
struct Files(RefCell<BTreeMap<String, Vec<u8>>>);

impl Files {
    fn with(paths: &[&str]) -> Files {
        let files = Files::default();
        for path in paths {
            files
                .0
                .borrow_mut()
                .insert(path.to_string(), b"mine".to_vec());
        }
        files
    }
}

impl UserFiles for &Files {
    fn exists(&self, path: &str) -> Result<bool, Failure> {
        let files = self.0.borrow();
        Ok(files.contains_key(path) || files.keys().any(|k| k.starts_with(&format!("{path}/"))))
    }

    fn is_dir(&self, path: &str) -> Result<bool, Failure> {
        Ok(self
            .0
            .borrow()
            .keys()
            .any(|k| k.starts_with(&format!("{path}/"))))
    }

    fn read_file(&self, path: &str) -> Result<Vec<u8>, Failure> {
        Ok(self.0.borrow().get(path).cloned().unwrap_or_default())
    }

    fn read_tree(&self, _dir: &str) -> Result<ctxloom_ports::TreeFiles, Failure> {
        Ok(Default::default())
    }

    fn write_file(&self, path: &str, bytes: &[u8], overwrite: bool) -> Result<bool, Failure> {
        let mut files = self.0.borrow_mut();
        if !overwrite && files.contains_key(path) {
            return Ok(false);
        }
        files.insert(path.to_string(), bytes.to_vec());
        Ok(true)
    }

    fn write_tree(&self, _dir: &str, _files: &[Put]) -> Result<(), Failure> {
        Ok(())
    }
}

fn no_machine() -> Machine {
    Machine {
        markers: Vec::new(),
        runtimes: Vec::new(),
        rootless: None,
    }
}

fn engines() -> Engines {
    Engines {
        names: vec!["claude-code", "mock"],
        default: Some("claude-code"),
    }
}

fn containers<'a>(
    machine: Machine,
    engines: Engines,
    files: &'a Files,
) -> Containers<Machine, Engines, Registered, &'a Files, &'a FakeImages> {
    // One images fake per call, leaked: the tests that look inside it build it themselves.
    let images: &'a FakeImages = Box::leak(Box::default());
    with_images(machine, engines, files, images, ImageSettings::default())
}

fn with_images<'a>(
    machine: Machine,
    engines: Engines,
    files: &'a Files,
    images: &'a FakeImages,
    settings: ImageSettings,
) -> Containers<Machine, Engines, Registered, &'a Files, &'a FakeImages> {
    Containers::new(
        machine,
        engines,
        Registered(Vec::new()),
        files,
        images,
        settings,
    )
}

/// An unknown backend is a usage error: check is refused with exit refused and names the real
/// backends.
#[test]
fn check_of_an_unknown_backend_is_refused_naming_the_real_ones() {
    let files = Files::default();
    let error = containers(no_machine(), engines(), &files)
        .check(Some("totally-bogus-engine"))
        .unwrap_err();
    assert!(matches!(
        &error,
        ContainerError::UnknownBackend { backend, available }
            if backend == "totally-bogus-engine" && available.contains("claude-code")
    ));
    assert_eq!(error.exit(), Exit::REFUSED);
}

/// With no container runtime every axis of the check still answers and no probe outcome fails
/// the command.
#[test]
fn check_with_no_runtime_still_answers_every_axis() {
    let files = Files::default();
    let report = containers(no_machine(), engines(), &files)
        .check(Some("mock"))
        .unwrap();
    assert_eq!(report.backend, "mock");
    assert!(!report.in_container);
    assert_eq!(report.runtime, "none");
    assert!(!report.reachable);
    assert!(
        report.shared_fs.starts_with("unprobed"),
        "{}",
        report.shared_fs
    );
    assert!(
        report
            .guidance
            .iter()
            .any(|g| g.contains("no container runtime")),
        "{:?}",
        report.guidance
    );
}

/// With no backend named the check reports the engine default, and "(unresolved)" only when
/// there is none at all.
#[test]
fn check_with_no_backend_resolves_the_default() {
    let files = Files::default();
    let report = containers(no_machine(), engines(), &files)
        .check(None)
        .unwrap();
    assert_eq!(report.backend, "claude-code");
    let none = Engines {
        names: Vec::new(),
        default: None,
    };
    let report = containers(no_machine(), none, &files).check(None).unwrap();
    assert_eq!(report.backend, "(unresolved)");
}

/// The check reports as found: the in-container markers, the reachable runtime, the agent image
/// and its presence, and the shared-fs probe, with no guidance needed.
#[test]
fn check_reports_the_runtime_the_markers_and_the_image() {
    let files = Files::default();
    let machine = Machine {
        markers: vec!["/.dockerenv".to_string()],
        runtimes: vec![RuntimeFacts {
            name: "beta".to_string(),
            reachable: true,
        }],
        rootless: Some("beta".to_string()),
    };
    let images = FakeImages {
        present: vec![("beta".to_string(), "img-mock".to_string())],
        ..FakeImages::default()
    };
    let report = with_images(
        machine,
        engines(),
        &files,
        &images,
        ImageSettings::default(),
    )
    .check(Some("mock"))
    .unwrap();
    assert!(report.in_container);
    assert_eq!(report.markers, vec!["/.dockerenv".to_string()]);
    assert_eq!(report.runtime, "beta");
    assert!(report.reachable);
    assert_eq!(report.image, "img-mock");
    assert!(report.image_present);
    assert_eq!(report.shared_fs, "probed beta with img-mock");
    assert!(report.guidance.is_empty(), "{:?}", report.guidance);
}

/// Build validates its backend first, so an unknown one is refused before any runtime is
/// touched.
#[test]
fn build_of_an_unknown_backend_is_refused_before_any_daemon_is_touched() {
    let files = Files::default();
    let error = containers(no_machine(), engines(), &files)
        .build(Some("totally-bogus-engine"), None, &mut |_| {})
        .unwrap_err();
    assert!(matches!(error, ContainerError::UnknownBackend { .. }));
}

/// A --runtime ctxloom does not know is refused with exit refused, naming the ones it does.
#[test]
fn prune_of_an_unknown_runtime_is_refused_naming_the_known_ones() {
    let files = Files::default();
    let error = containers(no_machine(), engines(), &files)
        .prune(Some("rkt"), false, None, &mut |_| {})
        .unwrap_err();
    assert!(matches!(
        &error,
        ContainerError::UnknownRuntime { runtime, known }
            if runtime == "rkt" && known == "alpha|beta"
    ));
    assert_eq!(error.exit(), Exit::REFUSED);
}

/// With no container runtime on the machine, prune is refused rather than reporting a clean
/// sweep, planned or applied.
#[test]
fn prune_with_no_runtime_is_refused() {
    let files = Files::default();
    for yes in [false, true] {
        let error = containers(no_machine(), engines(), &files)
            .prune(None, yes, None, &mut |_| {})
            .unwrap_err();
        assert!(matches!(error, ContainerError::NoPruneRuntime));
        assert_eq!(error.exit(), Exit::REFUSED);
    }
}

/// Scaffold writes a .devcontainer with the default base as its Dockerfile and the stock
/// devcontainer.json.
#[test]
fn scaffold_writes_a_devcontainer_seeded_from_the_default_base() {
    let files = Files::default();
    let report = containers(no_machine(), engines(), &files)
        .scaffold()
        .unwrap();
    assert_eq!(report.dir, ".devcontainer");
    let written = files.0.borrow();
    assert_eq!(
        written.get(".devcontainer/Dockerfile").map(Vec::as_slice),
        Some(BASE.as_bytes())
    );
    assert_eq!(
        written
            .get(".devcontainer/devcontainer.json")
            .map(Vec::as_slice),
        Some(DEVCONTAINER_JSON.as_bytes())
    );
    assert!(BASE.contains("FROM"));
}

/// An existing devcontainer, folder or root .devcontainer.json, is refused and left untouched.
#[test]
fn scaffold_refuses_an_existing_devcontainer_and_writes_nothing() {
    for existing in [".devcontainer/Dockerfile", ".devcontainer.json"] {
        let files = Files::with(&[existing]);
        let error = containers(no_machine(), engines(), &files)
            .scaffold()
            .unwrap_err();
        assert!(
            matches!(&error, ContainerError::DevcontainerExists { path } if path.contains(".devcontainer")),
            "{error:?}"
        );
        assert_eq!(
            files.0.borrow().len(),
            1,
            "nothing was written beside {existing}"
        );
        assert_eq!(
            files.0.borrow()[existing],
            b"mine".to_vec(),
            "{existing} survives"
        );
    }
}

/// Tooling returns the owner's instructions with each registered companion's declaration beside
/// them.
#[test]
fn tooling_carries_the_instructions_and_the_declarations() {
    let files = Files::default();
    let registered = Registered(vec![Tooling {
        source: "tooled".to_string(),
        content: "TOOLING-DECL-TOOLED".to_string(),
    }]);
    let images = FakeImages::default();
    let report = Containers::new(
        no_machine(),
        engines(),
        registered,
        &files,
        &images,
        ImageSettings::default(),
    )
    .tooling()
    .unwrap();
    assert_eq!(report.instructions, TOOLING_INSTRUCTIONS);
    assert_eq!(report.declarations.len(), 1);
    assert_eq!(report.declarations[0].source, "tooled");
    assert_eq!(report.declarations[0].content, "TOOLING-DECL-TOOLED");
}

/// With no companion declaring tooling, the report still carries the instructions and no
/// declarations.
#[test]
fn tooling_with_nothing_declared_has_no_declarations() {
    let files = Files::default();
    let report = containers(no_machine(), engines(), &files)
        .tooling()
        .unwrap();
    assert!(report.declarations.is_empty());
    assert!(!report.instructions.is_empty());
}

/// A container demand is enforced, so with no runtime the guidance says the agent is refused
/// rather than started on the host, never that it runs on the host or is not enforced yet.
#[test]
fn the_guidance_says_a_container_demand_is_refused_not_run_on_the_host() {
    let files = Files::default();
    let report = containers(no_machine(), engines(), &files)
        .check(None)
        .unwrap();
    let said = report.guidance.join(" ");
    assert!(
        said.contains("refused rather than started on the host"),
        "{said}"
    );
    for stale in ["not enforced yet", "runs on the host", "currently runs"] {
        assert!(!said.contains(stale), "{stale}: {said}");
    }
    for word in Runtime::CONTAINER_WORDS {
        assert!(said.contains(word), "{said}");
    }
}

/// When a runtime is installed but its daemon does not answer, the guidance says so and that a
/// container demand is refused, not run on the host.
#[test]
fn the_guidance_for_an_unanswering_runtime_says_the_demand_is_refused() {
    let files = Files::default();
    let silent = Machine {
        markers: Vec::new(),
        runtimes: vec![RuntimeFacts {
            name: "beta".to_string(),
            reachable: false,
        }],
        rootless: None,
    };
    let report = containers(silent, engines(), &files).check(None).unwrap();
    let said = report.guidance.join(" ");
    assert!(
        said.contains("beta is installed but its daemon did not answer"),
        "{said}"
    );
    assert!(
        said.contains("refused rather than started on the host"),
        "{said}"
    );
    for stale in ["not enforced yet", "runs on the host"] {
        assert!(!said.contains(stale), "{stale}: {said}");
    }
}

fn beta() -> Machine {
    Machine {
        markers: Vec::new(),
        runtimes: vec![RuntimeFacts {
            name: "beta".to_string(),
            reachable: true,
        }],
        rootless: Some("beta".to_string()),
    }
}

/// Build with no runtime is refused as prune is, not reported as a clean build.
#[test]
fn build_with_no_runtime_is_refused() {
    let files = Files::default();
    let error = containers(no_machine(), engines(), &files)
        .build(Some("mock"), None, &mut |_| {})
        .unwrap_err();
    assert!(matches!(error, ContainerError::NoBuildRuntime));
    assert_eq!(error.exit(), Exit::REFUSED);
}

/// Build makes the engine's image under the first reachable runtime and builds nothing when the
/// image is already there.
#[test]
fn build_builds_the_missing_image_and_leaves_a_present_one_alone() {
    let files = Files::default();
    let images = FakeImages::default();
    let report = with_images(beta(), engines(), &files, &images, ImageSettings::default())
        .build(Some("mock"), None, &mut |_| {})
        .unwrap();
    assert_eq!(
        (report.image.as_str(), report.runtime.as_str(), report.built),
        ("img-mock", "beta", true)
    );
    assert_eq!(*images.built.borrow(), ["beta img-mock"]);

    let there = FakeImages {
        present: vec![("beta".to_string(), "img-mock".to_string())],
        ..FakeImages::default()
    };
    let report = with_images(beta(), engines(), &files, &there, ImageSettings::default())
        .build(Some("mock"), None, &mut |_| {})
        .unwrap();
    assert!(!report.built);
    assert!(there.built.borrow().is_empty());
}

/// The project's base settings reach the image choice: a compose devcontainer refuses the build
/// with the port's own error and builds nothing, and a local base is chosen as local.
#[test]
fn build_passes_the_projects_base_settings_to_the_choice() {
    let files = Files::default();
    let images = FakeImages::default();
    let settings = ImageSettings {
        base: None,
        devcontainer: Some(Devcontainer {
            path: ".devcontainer/devcontainer.json".to_string(),
            compose: true,
            containerfile: String::new(),
            context: String::new(),
        }),
    };
    let error = with_images(beta(), engines(), &files, &images, settings)
        .build(Some("mock"), None, &mut |_| {})
        .unwrap_err();
    assert!(matches!(&error, ContainerError::Adapter(cause)
        if cause.code() == "isolation-ports-compose-devcontainer"));
    assert!(images.built.borrow().is_empty());
    let local = ImageSettings {
        base: Some("mine:1".to_string()),
        devcontainer: None,
    };
    let c = with_images(beta(), engines(), &files, &images, local);
    assert_eq!(
        c.image_of("mock").unwrap().source,
        Source::Local("mine:1".to_string())
    );
}

/// A prune dry run lists the superseded agent images and removes none, --yes removes them, and
/// the current engines' images are never candidates.
#[test]
fn prune_plans_the_superseded_images_and_removes_them_only_when_told() {
    let files = Files::default();
    let images = FakeImages {
        listed: vec![
            "img-mock".to_string(),
            "old-a".to_string(),
            "img-claude-code".to_string(),
            "old-b".to_string(),
        ],
        ..FakeImages::default()
    };
    let plan = with_images(beta(), engines(), &files, &images, ImageSettings::default())
        .prune(None, false, Some("72h"), &mut |_| {})
        .unwrap();
    assert!(plan.dry_run);
    assert_eq!(plan.images, ["old-a", "old-b"]);
    assert!(images.removed.borrow().is_empty());
    assert_eq!(*images.asked_age.borrow(), [Some("72h".to_string())]);

    let done = with_images(beta(), engines(), &files, &images, ImageSettings::default())
        .prune(None, true, None, &mut |_| {})
        .unwrap();
    assert!(!done.dry_run);
    assert_eq!(done.images, ["old-a", "old-b"]);
    assert_eq!(*images.removed.borrow(), ["old-a", "old-b"]);
    assert!(done.failed.is_empty());
}

/// A removal the runtime refuses is named as failed and the remaining images are still removed.
#[test]
fn prune_names_an_image_it_could_not_remove_and_removes_the_rest() {
    let files = Files::default();
    let images = FakeImages {
        listed: vec!["old-a".to_string(), "old-b".to_string()],
        refuse_removing: vec!["old-a".to_string()],
        ..FakeImages::default()
    };
    let done = with_images(beta(), engines(), &files, &images, ImageSettings::default())
        .prune(None, true, None, &mut |_| {})
        .unwrap();
    assert_eq!(done.failed, ["old-a"]);
    assert_eq!(*images.removed.borrow(), ["old-b"]);
}

/// Each image's fate is told as it is known, so the first removal is heard before the second
/// image is touched.
#[test]
fn prune_tells_each_removal_before_the_next_image_is_touched() {
    let files = Files::default();
    let images = FakeImages {
        listed: vec!["old-a".to_string(), "old-b".to_string()],
        ..FakeImages::default()
    };
    // Each step with how many removals the runtime had done when it was told.
    let mut told: Vec<(PruneStep, usize)> = Vec::new();
    with_images(beta(), engines(), &files, &images, ImageSettings::default())
        .prune(None, true, None, &mut |step| {
            told.push((step.clone(), images.removed.borrow().len()));
        })
        .unwrap();
    let step = |image: &str, outcome| PruneStep {
        runtime: "beta".to_string(),
        image: image.to_string(),
        outcome,
    };
    assert_eq!(
        told,
        [
            (step("old-a", PruneOutcome::Removed), 1),
            (step("old-b", PruneOutcome::Removed), 2),
        ]
    );
}

/// A refused removal is told as kept, a removed one as removed, and a plan as would-remove.
#[test]
fn prune_tells_a_refused_removal_as_kept_and_a_plan_as_would_remove() {
    let files = Files::default();
    let images = FakeImages {
        listed: vec!["old-a".to_string(), "old-b".to_string()],
        refuse_removing: vec!["old-a".to_string()],
        ..FakeImages::default()
    };
    let outcomes = |yes: bool| {
        let mut told = Vec::new();
        with_images(beta(), engines(), &files, &images, ImageSettings::default())
            .prune(None, yes, None, &mut |step| told.push(step.outcome))
            .unwrap();
        told
    };
    assert_eq!(outcomes(false), [PruneOutcome::WouldRemove; 2]);
    assert_eq!(outcomes(true), [PruneOutcome::Kept, PruneOutcome::Removed]);
}

/// With no engine to build for there is nothing to build: a refusal.
#[test]
fn build_with_no_default_engine_is_refused() {
    let files = Files::default();
    let none = Engines {
        names: Vec::new(),
        default: None,
    };
    let error = containers(beta(), none, &files)
        .build(None, None, &mut |_| {})
        .unwrap_err();
    assert!(matches!(error, ContainerError::NoBackend));
    assert_eq!(error.exit(), Exit::REFUSED);
}

fn machine_of(runtimes: &[(&str, bool)]) -> Machine {
    machine_rooted(
        runtimes,
        runtimes.iter().find(|(_, up)| *up).map(|(n, _)| *n),
    )
}

/// A machine whose one rootless selection answers `rootless`.
fn machine_rooted(runtimes: &[(&str, bool)], rootless: Option<&str>) -> Machine {
    Machine {
        markers: Vec::new(),
        rootless: rootless.map(str::to_string),
        runtimes: runtimes
            .iter()
            .map(|(name, reachable)| RuntimeFacts {
                name: name.to_string(),
                reachable: *reachable,
            })
            .collect(),
    }
}

/// Only a runtime that answers can build, and --runtime narrows the choice to that one.
#[test]
fn build_considers_only_reachable_runtimes_narrowed_by_name() {
    let files = Files::default();
    let build = |runtimes: &[(&str, bool)], only: Option<&str>| {
        containers(machine_of(runtimes), engines(), &files)
            .build(Some("mock"), only, &mut |_| {})
            .map(|report| report.runtime)
    };
    let down = [("alpha", false)];
    assert!(matches!(
        build(&down, None),
        Err(ContainerError::NoBuildRuntime)
    ));
    let mixed = [("alpha", false), ("beta", true)];
    assert!(matches!(
        build(&mixed, Some("alpha")),
        Err(ContainerError::NoBuildRuntime)
    ));
    assert_eq!(build(&mixed, Some("beta")).unwrap(), "beta");
    assert_eq!(build(&mixed, None).unwrap(), "beta");
}

/// The check names an installed runtime whose daemon is down, says the probe is skipped, and
/// probes no image.
#[test]
fn check_of_a_runtime_whose_daemon_is_down_says_so_and_probes_no_image() {
    let files = Files::default();
    let report = containers(machine_of(&[("alpha", false)]), engines(), &files)
        .check(Some("mock"))
        .unwrap();
    assert_eq!(report.runtime, "alpha");
    assert!(!report.reachable);
    assert_eq!(
        report.shared_fs,
        "unprobed: the alpha daemon did not answer"
    );
    assert!(report.image.is_empty());
    assert!(!report.image_present);
    assert_eq!(report.guidance.len(), 1);
}

/// An absent agent image is guided to its build rather than left silent.
#[test]
fn check_of_a_reachable_runtime_without_the_image_says_how_to_get_it() {
    let files = Files::default();
    let report = containers(beta(), engines(), &files)
        .check(Some("mock"))
        .unwrap();
    assert!(!report.image_present);
    assert_eq!(
        report.shared_fs,
        "unprobed: the agent image is not present to probe with"
    );
    assert_eq!(report.guidance.len(), 1);
    assert!(
        report.guidance[0].contains("agent image img-mock is not present"),
        "{:?}",
        report.guidance
    );
}

/// What the runtime says while it builds reaches the caller's log line by line.
#[test]
fn build_tells_the_log_what_the_runtime_said() {
    let files = Files::default();
    let mut lines = Vec::new();
    containers(beta(), engines(), &files)
        .build(Some("mock"), None, &mut |line| lines.push(line.to_string()))
        .unwrap();
    assert_eq!(lines, vec!["building img-mock".to_string()]);
}

/// Every diagnostic sample displays its code under the crate prefix, and its catalog message
/// uses exactly its args.
#[test]
fn every_sample_displays_its_code_and_its_message_uses_exactly_its_args() {
    let samples = diagnostic_samples();
    assert!(!samples.is_empty());
    for sample in samples {
        assert!(
            sample.code().starts_with("container-application-"),
            "{}",
            sample.code()
        );
        let shown = format!("{sample}");
        assert!(shown.starts_with(sample.code()), "{shown}");
        let names: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        assert_eq!(shown.contains('='), !names.is_empty(), "{shown}");
        let line = EN_US
            .1
            .lines()
            .find(|l| l.starts_with(&format!("{} =", sample.code())))
            .unwrap_or_else(|| panic!("{} has no message", sample.code()));
        let mut used: Vec<&str> = line
            .split('$')
            .skip(1)
            .map(|r| {
                r.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        let mut names = names;
        names.sort_unstable();
        assert_eq!(names, used, "{}", sample.code());
    }
}

/// The shipped base is debian trixie-slim pinned by index digest and asks no Node of a user
/// base.
#[test]
fn the_base_is_debian_trixie_pinned_by_index_digest_without_node() {
    assert!(BASE.contains(
        "FROM docker.io/library/debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0\n"
    ));
    let words = BASE.to_lowercase();
    assert!(
        !words.contains("node:") && !words.contains("node/npm") && !words.contains("npm install")
    );
    assert!(words.contains("debian-family with apt and glibc"));
}

/// The claude layer pins the native binary by version and checksum, verifies it, and stops
/// self-updates.
#[test]
fn the_claude_layer_pins_the_native_binary_by_checksum_and_stops_updates() {
    assert!(CLAUDE_CODE_LAYER.contains("ARG CLAUDE_VERSION=2.1.334\n"));
    assert!(CLAUDE_CODE_LAYER.contains(
        "ARG CLAUDE_SHA256=38f89b5acce0c658cd0145adb53b27bcd26fa046f068d858f2df98c9f0467b05\n"
    ));
    assert!(CLAUDE_CODE_LAYER.contains("sha256sum -c -"));
    assert!(CLAUDE_CODE_LAYER.contains("ENV DISABLE_UPDATES=1\n"));
    assert!(CLAUDE_CODE_LAYER.contains("FROM ${BASE_IMAGE}\n"));
}

/// The opencode layer pins the glibc tarball by version and checksum and verifies it, with no
/// musl or baseline build.
#[test]
fn the_opencode_layer_pins_the_glibc_tarball_by_checksum() {
    assert!(OPENCODE_LAYER.contains("ARG OPENCODE_VERSION=1.19.6\n"));
    assert!(OPENCODE_LAYER.contains(
        "ARG OPENCODE_SHA256=47734e08968b30cc22a0bffb6d9feeed76ad4aa743213a12122040392d09a057\n"
    ));
    assert!(OPENCODE_LAYER.contains("opencode-linux-x64.tar.gz"));
    assert!(!OPENCODE_LAYER.contains("musl") && !OPENCODE_LAYER.contains("baseline"));
    assert!(OPENCODE_LAYER.contains("sha256sum -c -"));
    assert!(OPENCODE_LAYER.contains("FROM ${BASE_IMAGE}\n"));
}

/// With no backend there is no image to probe with, and the check says so.
#[test]
fn check_with_no_backend_names_no_image_and_probes_nothing() {
    let files = Files::default();
    let none = Engines {
        names: Vec::new(),
        default: None,
    };
    let report = containers(beta(), none, &files).check(None).unwrap();
    assert!(report.image.is_empty());
    assert_eq!(
        report.shared_fs,
        "unprobed: no backend names an image to probe with"
    );
}

/// Build with no --runtime uses the machine's rootless selection, the runtime the daemon starts
/// a rootless child under, not the first to answer; --runtime still overrides and no rootless
/// runtime builds nothing.
#[test]
fn build_with_no_runtime_builds_under_the_rootless_selection_not_the_first_to_answer() {
    let files = Files::default();
    let both = [("alpha", true), ("beta", true)];
    let build = |rootless: Option<&str>, only: Option<&str>| {
        containers(machine_rooted(&both, rootless), engines(), &files)
            .build(Some("mock"), only, &mut |_| {})
            .map(|report| report.runtime)
    };
    assert_eq!(build(Some("beta"), None).unwrap(), "beta");
    assert_eq!(build(Some("beta"), Some("alpha")).unwrap(), "alpha");
    assert!(matches!(
        build(None, None),
        Err(ContainerError::NoBuildRuntime)
    ));
}

/// When two runtimes answer, the check reports the same rootless runtime that build and launch
/// use.
#[test]
fn check_reports_the_runtime_build_uses_when_two_answer() {
    let files = Files::default();
    let machine = || Machine {
        markers: Vec::new(),
        runtimes: vec![
            RuntimeFacts {
                name: "alpha".to_string(),
                reachable: true,
            },
            RuntimeFacts {
                name: "beta".to_string(),
                reachable: true,
            },
        ],
        rootless: Some("beta".to_string()),
    };
    let images = FakeImages {
        present: vec![("beta".to_string(), "img-mock".to_string())],
        ..FakeImages::default()
    };
    let c = Containers::new(
        machine(),
        engines(),
        Registered(Vec::new()),
        &files,
        &images,
        ImageSettings::default(),
    );
    let report = c.check(Some("mock")).unwrap();
    assert_eq!(report.runtime, "beta");
    assert!(report.image_present, "{report:?}");
    let built = c.build(Some("mock"), None, &mut |_| {}).unwrap();
    assert_eq!(built.runtime, report.runtime);
}

/// When no rootless runtime answers, the check still reports the one that does and says build
/// and launch will refuse.
#[test]
fn check_says_when_no_rootless_runtime_answers_though_another_does() {
    let files = Files::default();
    let machine = Machine {
        markers: Vec::new(),
        runtimes: vec![RuntimeFacts {
            name: "alpha".to_string(),
            reachable: true,
        }],
        rootless: None,
    };
    let images = FakeImages::default();
    let report = Containers::new(
        machine,
        engines(),
        Registered(Vec::new()),
        &files,
        &images,
        ImageSettings::default(),
    )
    .check(Some("mock"))
    .unwrap();
    assert_eq!(report.runtime, "alpha");
    assert!(
        report.guidance.iter().any(|g| g.contains("rootless")),
        "{:?}",
        report.guidance
    );
}
