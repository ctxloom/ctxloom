//! The `container` commands on a fake application. Ported from Go's
//! cli/container.feature (release/0.7, f36e8dfb21); the plan's override is
//! named where one applies.

use std::cell::RefCell;

use cli_support::Exit;
use daemon_proto::v1;
use presentation::Format;

use super::{commands, run, Call, Failure, Served};

/// The daemon, as the command asks it: what it was asked and what it
/// answers. A backend named `bogus` is refused, as the daemon refuses it.
struct Fake {
    tooling: Vec<v1::ContainerToolingDeclaration>,
    asked: RefCell<Vec<String>>,
}

/// A refusal the daemon answered, said in its own code.
#[derive(Debug)]
struct Declined(&'static str);

impl std::fmt::Display for Declined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl coded_diagnostic::Diagnostic for Declined {
    fn code(&self) -> &str {
        self.0
    }

    fn args(&self) -> Vec<(&str, coded_diagnostic::Arg)> {
        Vec::new()
    }
}

fn refused(code: &'static str) -> Failure {
    Failure::new(Declined(code), Exit::REFUSED)
}

fn report(backend: &str) -> v1::ContainerCapability {
    v1::ContainerCapability {
        backend: backend.to_string(),
        runtime: "none".to_string(),
        shared_fs: "unprobed: no runtime".to_string(),
        guidance: vec!["no container runtime is reachable".to_string()],
        ..v1::ContainerCapability::default()
    }
}

impl Served for Fake {
    fn check(
        &self,
        request: v1::CheckContainerRequest,
    ) -> Result<v1::ContainerCapability, Failure> {
        match request.backend.as_str() {
            "bogus" => Err(refused("container-application-unknown-backend")),
            "" => Ok(report("claude-code")),
            other => Ok(report(other)),
        }
    }

    fn build(
        &self,
        request: v1::BuildContainerImageRequest,
        on_event: &mut dyn FnMut(v1::ImageBuildEvent) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        self.asked
            .borrow_mut()
            .push(format!("build {}", request.runtime));
        match request.backend.as_str() {
            "bogus" => Err(refused("container-application-unknown-backend")),
            "none" => Err(refused("container-application-no-build-runtime")),
            _ => {
                on_event(v1::ImageBuildEvent {
                    event: Some(v1::image_build_event::Event::OutputLine(
                        "STEP 1/2".to_string(),
                    )),
                })?;
                on_event(v1::ImageBuildEvent {
                    event: Some(v1::image_build_event::Event::Built(v1::ImageBuilt {
                        image: "img:1".to_string(),
                        runtime: "podman".to_string(),
                        outcome: if request.backend == "present" {
                            v1::image_built::Outcome::AlreadyPresent
                        } else {
                            v1::image_built::Outcome::Built
                        } as i32,
                    })),
                })
            }
        }
    }

    fn prune(
        &self,
        request: v1::PruneContainerImagesRequest,
        on_event: &mut dyn FnMut(v1::ImagePruneEvent) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        match request.runtime.as_str() {
            "rkt" => Err(refused("container-application-unknown-runtime")),
            "docker" => {
                for (image, kept) in [("old-a", request.apply), ("old-b", false)] {
                    let event = if kept {
                        v1::image_prune_event::Event::Kept(v1::ImageKept {
                            image: image.to_string(),
                            runtime: "docker".to_string(),
                            reason: v1::image_kept::Reason::RemovalFailed as i32,
                        })
                    } else {
                        v1::image_prune_event::Event::Removed(v1::ImageRemoved {
                            image: image.to_string(),
                            runtime: "docker".to_string(),
                            applied: request.apply,
                        })
                    };
                    on_event(v1::ImagePruneEvent { event: Some(event) })?;
                }
                Ok(())
            }
            "empty" => Ok(()),
            _ => Err(refused("container-application-no-prune-runtime")),
        }
    }

    fn scaffold(
        &self,
        _: v1::ScaffoldDevcontainerRequest,
    ) -> Result<v1::ScaffoldDevcontainerResponse, Failure> {
        Ok(v1::ScaffoldDevcontainerResponse {
            dir: ".devcontainer".to_string(),
        })
    }

    fn tooling(
        &self,
        _: v1::ListContainerToolingRequest,
    ) -> Result<v1::ListContainerToolingResponse, Failure> {
        Ok(v1::ListContainerToolingResponse {
            instructions: "INSTRUCTIONS FOR THE LLM".to_string(),
            declarations: self.tooling.clone(),
        })
    }
}

fn fake() -> Fake {
    Fake {
        tooling: Vec::new(),
        asked: RefCell::default(),
    }
}

/// Run `ctxloom <args>` on `uses`: the answer, or the failure.
fn go(uses: &Fake, args: &[&str], explicit: Option<Format>) -> (Result<Exit, Failure>, String) {
    let matches = clap::Command::new("ctxloom")
        .subcommands(commands::nouns())
        .get_matches_from(std::iter::once("ctxloom").chain(args.iter().copied()));
    let call = Call::new(&matches, explicit, Format::Json);
    let mut out = Vec::new();
    let result = run(uses, &call, &mut out);
    (result, String::from_utf8(out).unwrap())
}

// "The bare noun lists what the namespace holds".
#[test]
fn the_bare_noun_prints_help_naming_what_it_holds() {
    let (result, out) = go(&fake(), &["container"], Some(Format::Text));
    assert_eq!(result.unwrap(), Exit::OK);
    for verb in ["scaffold", "tooling", "check", "build", "prune"] {
        assert!(out.contains(verb), "{verb} in {out}");
    }
}

// "A machine-readable format aimed at the namespace itself is refused".
#[test]
fn a_machine_readable_format_aimed_at_the_bare_noun_is_refused() {
    let (result, out) = go(&fake(), &["container"], Some(Format::Json));
    let failure = result.unwrap_err();
    assert_eq!(failure.cause.code(), "container-cli-help-not-payload");
    assert_eq!(failure.exit, Exit::REFUSED);
    assert!(out.is_empty(), "no help is printed: {out}");
}

// "The capability check is diagnostic-only": json carries every axis.
#[test]
fn check_in_json_reports_every_axis() {
    let (result, out) = go(&fake(), &["container", "check", "mock"], None);
    assert_eq!(result.unwrap(), Exit::OK);
    let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
    // proto3 JSON: a default (false, empty) is left out.
    assert!(doc.get("in_container").is_none(), "{doc}");
    assert_eq!(doc["runtime"], "none");
    assert!(doc["shared_fs"].as_str().unwrap().starts_with("unprobed"));
}

// "The text report labels every axis, and writes nothing".
#[test]
fn check_in_text_labels_every_axis() {
    let (result, out) = go(&fake(), &["container", "check", "mock"], Some(Format::Text));
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(
        out.contains("Container capability (backend: mock)"),
        "{out}"
    );
    assert!(out.contains("in a container:"), "{out}");
    assert!(out.contains("runtime:"), "{out}");
    assert!(out.contains("shared fs:"), "{out}");
    assert!(
        out.contains("-> no container runtime is reachable"),
        "{out}"
    );
}

#[test]
fn check_in_text_names_the_container_the_image_and_the_fault() {
    let mut full = report("mock");
    full.in_container = true;
    full.markers = vec!["/.dockerenv".to_string(), "$CODESPACES".to_string()];
    full.runtime = "docker".to_string();
    full.reachable = true;
    full.image = "ctxloom-agent-mock".to_string();
    full.image_present = true;
    let mut out = Vec::new();
    super::text::check(&full, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains("in a container:  yes (/.dockerenv, $CODESPACES)"),
        "{out}"
    );
    assert!(out.contains("runtime:         docker (reachable)"), "{out}");
    assert!(
        out.contains("agent image:     ctxloom-agent-mock (present)"),
        "{out}"
    );
}

// "An unknown backend is a usage error".
#[test]
fn an_unknown_backend_fails_check_and_build_alike() {
    for verb in ["check", "build"] {
        let (result, _) = go(&fake(), &["container", verb, "bogus"], None);
        let failure = result.unwrap_err();
        assert_eq!(
            failure.cause.code(),
            "container-application-unknown-backend"
        );
        assert_eq!(failure.exit, Exit::REFUSED);
    }
}

// The flags nothing read are not accepted: the parser names each as unknown.
#[test]
fn the_deleted_keys_and_flags_are_rejected_as_unknown() {
    for flag in [
        "--overlay-image",
        "--base",
        "--devcontainer-service",
        "--engines",
    ] {
        let refused = clap::Command::new("ctxloom")
            .subcommands(commands::nouns())
            .try_get_matches_from(["ctxloom", "container", "build", flag, "x"]);
        assert_eq!(
            refused.unwrap_err().kind(),
            clap::error::ErrorKind::UnknownArgument,
            "{flag}"
        );
    }
    let refused = clap::Command::new("ctxloom")
        .subcommands(commands::nouns())
        .try_get_matches_from(["ctxloom", "container", "build", "--keep-cache"]);
    assert_eq!(
        refused.unwrap_err().kind(),
        clap::error::ErrorKind::UnknownArgument
    );
}

// prune says what it would remove, then what it removed and what it could
// not, and exits failed when a removal did not happen.
#[test]
fn prune_prints_the_plan_then_the_removals_and_fails_on_a_kept_image() {
    let (result, out) = go(
        &fake(),
        &[
            "container",
            "prune",
            "--container-tool",
            "docker",
            "--min-age",
            "72h",
        ],
        Some(Format::Text),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(out.contains("Would remove old-a"), "{out}");
    assert!(out.contains("Would remove old-b"), "{out}");
    assert!(out.contains("--yes"), "{out}");
    let (result, out) = go(
        &fake(),
        &["container", "prune", "--container-tool", "docker", "--yes"],
        Some(Format::Text),
    );
    assert_eq!(result.unwrap(), Exit::FAILED);
    assert!(out.contains("Could not remove old-a"), "{out}");
    assert!(out.contains("Removed old-b"), "{out}");
    assert!(!out.contains("run again with --yes"), "{out}");
}

#[test]
fn prune_with_nothing_superseded_says_so() {
    let (result, out) = go(
        &fake(),
        &["container", "prune", "--container-tool", "empty"],
        Some(Format::Text),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(out.contains("No superseded agent images"), "{out}");
}

#[test]
fn prune_in_json_is_one_event_a_line() {
    let (result, out) = go(
        &fake(),
        &["container", "prune", "--container-tool", "docker"],
        Some(Format::Json),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    let lines: Vec<serde_json::Value> = out
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert_eq!(lines[0]["removed"]["image"], "old-a");
}

// "With no container runtime on this machine, prune exits 3": the daemon's
// refusal is the command's, class and all.
#[test]
fn prune_refusals_carry_their_exit_codes() {
    let (result, out) = go(&fake(), &["container", "prune"], None);
    let failure = result.unwrap_err();
    assert_eq!(
        failure.cause.code(),
        "container-application-no-prune-runtime"
    );
    assert_eq!(failure.exit, Exit::REFUSED);
    assert!(out.is_empty());
    let (result, _) = go(
        &fake(),
        &["container", "prune", "--container-tool", "rkt"],
        None,
    );
    assert_eq!(result.unwrap_err().exit, Exit::REFUSED);
}

// A build says what the runtime printed as it comes, then what it built.
#[test]
fn build_says_the_runtimes_output_then_the_image() {
    let (result, out) = go(
        &fake(),
        &["container", "build", "--container-tool", "podman"],
        Some(Format::Text),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    let output = out.find("STEP 1/2").expect("the output");
    let built = out.find("Built img:1 under podman.").expect("the result");
    assert!(output < built, "{out}");
}

#[test]
fn a_build_of_an_image_already_there_says_nothing_was_built() {
    let (result, out) = go(
        &fake(),
        &["container", "build", "present"],
        Some(Format::Text),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(
        out.contains("img:1 is already present under podman; nothing built."),
        "{out}"
    );
}

#[test]
fn a_build_in_json_is_one_event_a_line_and_asks_what_was_typed() {
    let uses = fake();
    let (result, out) = go(
        &uses,
        &["container", "build", "--container-tool", "podman"],
        Some(Format::Json),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    let lines: Vec<serde_json::Value> = out
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines[0]["output_line"], "STEP 1/2");
    assert_eq!(lines[1]["built"]["image"], "img:1");
    assert_eq!(*uses.asked.borrow(), vec!["build podman".to_string()]);
}

#[test]
fn scaffold_says_where_it_wrote_and_what_to_do_next() {
    let (result, out) = go(&fake(), &["container", "scaffold"], Some(Format::Text));
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(out.contains("Devcontainer: .devcontainer"), "{out}");
    assert!(out.contains("ctxloom container build"), "{out}");
}

// "The machine-readable form carries the instructions and the declarations".
#[test]
fn tooling_in_json_carries_the_instructions_and_the_declarations() {
    let uses = Fake {
        asked: RefCell::default(),
        tooling: vec![v1::ContainerToolingDeclaration {
            source: "tooled".to_string(),
            content: "TOOLING-DECL-TOOLED".to_string(),
        }],
    };
    let (result, out) = go(&uses, &["container", "tooling", "list"], Some(Format::Json));
    assert_eq!(result.unwrap(), Exit::OK);
    let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["instructions"], "INSTRUCTIONS FOR THE LLM");
    assert_eq!(doc["declarations"][0]["content"], "TOOLING-DECL-TOOLED");
}

// "Bare container tooling lists the declarations" (text).
#[test]
fn bare_tooling_lists_and_the_text_form_attributes_each_declaration() {
    let uses = Fake {
        asked: RefCell::default(),
        tooling: vec![v1::ContainerToolingDeclaration {
            source: "tooled".to_string(),
            content: "TOOLING-DECL-TOOLED".to_string(),
        }],
    };
    let (result, out) = go(&uses, &["container", "tooling"], Some(Format::Text));
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(out.contains("INSTRUCTIONS FOR THE LLM"), "{out}");
    assert!(out.contains("### tooled"), "{out}");
    assert!(out.contains("TOOLING-DECL-TOOLED"), "{out}");
    assert!(!out.contains("Commands:"), "{out}");
}

// "An unregistered companion contributes nothing": the empty declarations
// are an empty list in json, and a sentence in text.
#[test]
fn tooling_with_nothing_declared_says_so() {
    let (result, out) = go(
        &fake(),
        &["container", "tooling", "list"],
        Some(Format::Text),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(
        out.contains("No registered companion declares container tooling"),
        "{out}"
    );
    let (result, out) = go(
        &fake(),
        &["container", "tooling", "list"],
        Some(Format::Json),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        doc.get("declarations").is_none(),
        "an empty list is left out: {doc}"
    );
}
