//! `InitProject`'s pieces (step 10c U6): its needs as the preview asks them,
//! its answers as the apply reads them, the checkout's harp staged with the
//! scaffold, and a retry's tree found in its intent.

use daemon_proto::v1;
use init_application::needs::{self, Given};
use library_station::writes::Shape;
use library_tree::TreeName;
use projects::ProjectState;

use crate::library_reads::ReadSite;

use super::{
    companion_answers, companion_refused, derived_id, error_notice, given_of, need_of, project_of,
    tree_of, with_checkout,
};
use daemon_api_contract::{ApiError, ApiRefusal};

/// Every need init asks is optional, and each keeps its kind (ask, choose, confirm) with its suggestion, choices and companion id.
#[test]
fn test_every_need_init_asks_is_optional_and_keeps_its_kind() {
    let asked: Vec<v1::Need> = needs::needs(&["mempalace".to_string()], true)
        .iter()
        .map(need_of)
        .collect();
    assert!(asked.iter().all(|need| need.optional), "{asked:?}");
    assert!(matches!(
        &asked[0].kind,
        Some(v1::need::Kind::Ask(ask)) if ask.suggestion == "ctxloom/" && ask.text == init_application::OUTPUT_DIR_QUESTION
    ));
    assert!(matches!(
        &asked[1].kind,
        Some(v1::need::Kind::Choose(choose)) if choose.choices == ["on-demand", "always"]
    ));
    assert!(matches!(
        &asked[2].kind,
        Some(v1::need::Kind::Confirm(confirm)) if confirm.text == "Add the mempalace companion?"
    ));
    assert_eq!(asked[2].id, "companion:mempalace");
}

/// Init's answers are read by need id and kind (text, chosen, confirmed), and an answer with no value is dropped.
#[test]
fn test_the_answers_are_read_by_their_need_and_kind() {
    let answer = |id: &str, answer: v1::answer::Answer| v1::Answer {
        need_id: id.to_string(),
        answer: Some(answer),
    };
    let given = given_of(&[
        answer("output-dir", v1::answer::Answer::Text("out/".to_string())),
        answer("premised", v1::answer::Answer::Chosen("always".to_string())),
        answer("companion:x", v1::answer::Answer::Confirmed(true)),
        v1::Answer {
            need_id: "unanswered".to_string(),
            answer: None,
        },
    ]);
    assert_eq!(
        given,
        [
            ("output-dir".to_string(), Given::Text("out/".to_string())),
            ("premised".to_string(), Given::Chosen("always".to_string())),
            ("companion:x".to_string(), Given::Confirmed(true)),
        ]
    );
}

/// The checkout's harp is staged as `state/checkout` beside the scaffold's own files.
#[test]
fn test_the_checkout_harp_is_staged_with_the_scaffold() {
    let shape = with_checkout(
        Shape::Create {
            path: String::new(),
            files: vec![ctxloom_ports::Put::file("config.yaml", "a")],
        },
        "brisk-copper-moth",
    );
    let Shape::Create { path, files } = shape else {
        panic!("{shape:?}")
    };
    assert_eq!(path, "");
    let staged: Vec<(&str, &[u8])> = files
        .iter()
        .map(|put| (put.path.as_str(), put.bytes.as_slice()))
        .collect();
    assert_eq!(
        staged,
        [
            ("config.yaml", b"a".as_slice()),
            ("state/checkout", b"brisk-copper-moth\n".as_slice()),
        ]
    );
}

/// A retried init finds its checkout tree in the create step of its recorded intent, and finds none when the intent has no steps.
#[test]
fn test_a_retry_finds_its_tree_in_its_intent() {
    let name = "projects/calm-otter/checkouts/brisk-copper-moth/library";
    let known = library_checkout::Known {
        root: Vec::new(),
        intent: intent(vec![library_tree::Step {
            create: Some(library_tree::CreateDirectory {
                name: name.to_string(),
                verb: "init".to_string(),
                path: String::new(),
                entries: Vec::new(),
                evidence: library_tree::Evidence {
                    tree_reads: true,
                    plan_rejection: None,
                    builtin: false,
                    writer: String::new(),
                },
            }),
            replace: None,
            trash: None,
            r#move: None,
            purge: None,
        }]),
        end: library_checkout::End::Pending { done: 0 },
    };
    assert_eq!(
        tree_of(&known).map(|tree| tree.to_string()).as_deref(),
        Some(name)
    );
    assert_eq!(
        tree_of(&known).as_ref().map(TreeName::checkout_harp),
        Some("brisk-copper-moth")
    );
    let none = library_checkout::Known {
        intent: intent(Vec::new()),
        ..known
    };
    assert_eq!(tree_of(&none), None);
}

fn intent(steps: Vec<library_tree::Step>) -> library_tree::Intent {
    library_tree::Intent {
        request_id: "r".to_string(),
        verb: "init".to_string(),
        steps,
        base_cause: String::new(),
        done: 0,
        foreign: Vec::new(),
        intended_at: Default::default(),
        writer: String::new(),
    }
}

/// Each write init makes beside the project is keyed by the init's own request
/// id, so its retry finds each as it left it; none where the init has none.
#[test]
fn test_a_write_beside_the_project_is_keyed_by_the_inits_request_id() {
    let init = "0192c3a0-7b1e-7a10-8a3e-5d2f4c6b8a90";
    let remote = derived_id(init, "remote:personal");
    assert!(uuid::Uuid::parse_str(&remote).is_ok(), "{remote}");
    assert_eq!(remote, derived_id(init, "remote:personal"), "stable");
    assert_ne!(remote, derived_id(init, "remote:personal-2"));
    assert_ne!(remote, derived_id(init, "companion:personal"));
    assert_ne!(remote, init);
    assert_ne!(
        remote,
        derived_id("0192c3a0-7b1e-7a10-8a3e-5d2f4c6b8a91", "remote:personal")
    );
    assert_eq!(derived_id("", "remote:personal"), "");
    assert_eq!(derived_id("not-a-uuid", "remote:personal"), "");
}

/// Companion answers are translated to what init-application reads (yes, no, free text, none for a non-companion) and yield the accepted companions.
#[test]
fn test_the_companion_answers_are_read_as_init_application_reads_them() {
    let answer = |id: &str, answer: Option<v1::answer::Answer>| v1::Answer {
        need_id: id.to_string(),
        answer,
    };
    let read = companion_answers(&[
        answer("companion:ltk", Some(v1::answer::Answer::Confirmed(true))),
        answer(
            "companion:reprise",
            Some(v1::answer::Answer::Confirmed(false)),
        ),
        answer(
            "companions",
            Some(v1::answer::Answer::Text("acme beta".to_string())),
        ),
        answer(
            "premised",
            Some(v1::answer::Answer::Chosen("always".to_string())),
        ),
    ]);
    let given: Vec<(&str, Option<&str>)> = read
        .iter()
        .map(|a| (a.id.as_str(), a.given.as_deref()))
        .collect();
    assert_eq!(
        given,
        [
            ("companion:ltk", Some("yes")),
            ("companion:reprise", Some("no")),
            ("companions", Some("acme beta")),
            ("premised", None),
        ]
    );
    assert_eq!(
        init_application::accepted_companions(&read),
        ["ltk", "acme", "beta"]
    );
}

/// A companion whose program is not on the caller's machine is `missing`,
/// naming the program: the write's own typed code is what init matches, not a
/// string of its own.
#[test]
fn test_a_companion_whose_program_is_missing_is_reported_missing_with_its_program() {
    use coded_diagnostic::Diagnostic as _;
    let refusal = library_application::WriteError::CompanionProgramMissing {
        program: "ctxloom-companion-x".to_string(),
        name: "x".to_string(),
        path: "/bin".to_string(),
    };
    let declined = ApiError::Refused(ApiRefusal::of(&v1::LibraryDeclined {
        cause: Some(v1::Cause {
            code: refusal.code().to_string(),
            args: run_control::client::flat_args(&refusal),
        }),
    }));
    let mut result = v1::InitCompanionResult::default();
    companion_refused(&mut result, &declined);
    assert_eq!(result.outcome, "missing");
    assert_eq!(result.program, "ctxloom-companion-x");
    assert_eq!(result.error, None);
}

/// A write that would not register is said in its own words: a declined
/// write by its cause's code and args, a failure by the daemon's.
#[test]
fn test_a_write_init_could_not_make_is_said_in_its_own_words() {
    use coded_diagnostic::Diagnostic as _;
    let refusal = library_application::WriteError::CompanionProgramMissing {
        program: "ctxloom-companion-x".to_string(),
        name: "x".to_string(),
        path: "/bin".to_string(),
    };
    let declined = ApiError::Refused(ApiRefusal::of(&v1::LibraryDeclined {
        cause: Some(v1::Cause {
            code: refusal.code().to_string(),
            args: vec![v1::NeedArg {
                name: "program".to_string(),
                value: "ctxloom-companion-x".to_string(),
            }],
        }),
    }));
    let notice = error_notice(&declined);
    assert_eq!(notice.code, refusal.code());
    assert_eq!(notice.args.len(), 1, "{notice:?}");
    assert_eq!(notice.args[0].value, "ctxloom-companion-x");
    let failed = error_notice(&ApiError::Failed {
        detail: "disk full".to_string(),
    });
    assert_eq!(failed.code, "daemon-api-contract-failed");
    assert!(failed.text.contains("disk full"), "{failed:?}");
}

/// A checkout tree's project is the project's resource name.
#[test]
fn test_the_project_a_tree_is_of_is_its_resource_name() {
    let tree =
        TreeName::parse_checkout("projects/amber-quiet-heron/checkouts/brisk-copper-moth/library")
            .expect("a checkout tree");
    assert_eq!(project_of(&tree), "projects/amber-quiet-heron");
}

// What init offers and hints at, from what the project is and which programs
// are on the caller's machine.

fn code_of(notice: &v1::Notice) -> &str {
    &notice.code
}

fn intro_code() -> String {
    use coded_diagnostic::Diagnostic as _;
    library_application::Notice::CompanionHintsIntro
        .code()
        .to_string()
}

fn hint_code() -> String {
    use coded_diagnostic::Diagnostic as _;
    library_application::Notice::CompanionNotInstalled {
        name: String::new(),
        install: String::new(),
    }
    .code()
    .to_string()
}

fn arg<'a>(notice: &'a v1::Notice, name: &str) -> &'a str {
    notice
        .args
        .iter()
        .find(|arg| arg.name == name)
        .map(|arg| arg.value.as_str())
        .unwrap_or_default()
}

fn offers(rust: bool, installed: &[&str]) -> (Vec<String>, Vec<v1::Notice>) {
    super::companion_offers(rust, |name| installed.contains(&name))
}

/// A Rust project with every companion installed is offered all four, local-pins included, and hinted nothing.
#[test]
fn test_a_rust_project_with_local_pins_installed_is_offered_it() {
    let (offered, notices) = offers(true, &["ltk", "taskloom", "reprise", "local-pins"]);
    assert_eq!(offered, ["ltk", "taskloom", "reprise", "local-pins"]);
    assert!(notices.is_empty(), "{notices:?}");
}

/// A Rust project without local-pins installed is hinted it, with its install command, after the lead-in, and is not offered it.
#[test]
fn test_a_rust_project_without_local_pins_is_hinted_it_and_not_offered_it() {
    let (offered, notices) = offers(true, &["ltk", "taskloom", "reprise"]);
    assert_eq!(offered, ["ltk", "taskloom", "reprise"]);
    assert_eq!(notices.len(), 2, "{notices:?}");
    assert_eq!(code_of(&notices[1]), hint_code());
    assert_eq!(arg(&notices[1], "name"), "local-pins");
    assert_eq!(
        arg(&notices[1], "install"),
        library::companion::known(true)
            .last()
            .map(|known| known.install)
            .unwrap()
    );
}

/// A project that is not Rust is neither offered nor hinted local-pins.
#[test]
fn test_a_project_that_is_not_rust_neither_offers_nor_hints_local_pins() {
    let (offered, notices) = offers(false, &["local-pins"]);
    assert!(!offered.contains(&"local-pins".to_string()), "{offered:?}");
    let (_, notices_without) = offers(false, &[]);
    for notice in notices.iter().chain(&notices_without) {
        assert_ne!(arg(notice, "name"), "local-pins", "{notice:?}");
    }
}

/// Each shipped companion that is not installed is hinted exactly once with its install command and is not offered.
#[test]
fn test_each_shipped_companion_that_is_missing_is_hinted_with_its_install_command() {
    for missing in library::companion::SHIPPED {
        let present: Vec<&str> = library::companion::SHIPPED
            .into_iter()
            .filter(|name| *name != missing)
            .collect();
        let (offered, notices) = offers(false, &present);
        assert!(!offered.contains(&missing.to_string()));
        let hints: Vec<&v1::Notice> = notices
            .iter()
            .filter(|notice| code_of(notice) == hint_code())
            .collect();
        assert_eq!(hints.len(), 1, "{missing}: {notices:?}");
        assert_eq!(arg(hints[0], "name"), missing);
        assert!(!arg(hints[0], "install").is_empty(), "{missing}");
    }
}

/// The companion lead-in notice comes once, ahead of the hints, when any hint follows.
#[test]
fn test_the_lead_in_comes_once_before_the_hints_when_any_follow() {
    let (_, notices) = offers(true, &[]);
    let codes: Vec<&str> = notices.iter().map(code_of).collect();
    let intro = intro_code();
    assert_eq!(codes[0], intro);
    assert_eq!(codes.iter().filter(|code| **code == intro).count(), 1);
    assert_eq!(codes.len(), 5, "the lead-in and four hints: {codes:?}");
    assert!(codes[1..].iter().all(|code| *code == hint_code()));
}

/// A library whose root records `id` as its project's (the marker).
struct Marked(Option<&'static str>);

impl crate::library_reads::Libraries for Marked {
    fn root(&self, dir: &str, _: &[(String, String)]) -> Option<String> {
        Some(dir.to_string())
    }

    fn recorded_project(&self, _: &str, _: &[(String, String)]) -> Option<String> {
        self.0.map(str::to_string)
    }

    fn read(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &mut dyn FnMut(&library_application::Library),
    ) -> Result<(), ApiError> {
        Ok(())
    }

    fn read_deps(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &mut dyn FnMut(&deps_application::Deps),
    ) -> Result<(), ApiError> {
        Ok(())
    }
}

/// The project `name_new` names for an init at the root whose marker is
/// `marked`, in a daemon that already knows `known` (by its id).
async fn named_for(
    marked: Option<&'static str>,
    known: Option<&'static str>,
) -> (String, ProjectState) {
    named_by(marked, known, false).await
}

/// `named_for`, the project named by `name_new` or, when `completing`, by
/// the completion of a half-made `.ctxloom` (nothing of it missing here, so
/// only the naming is exercised).
async fn named_by(
    marked: Option<&'static str>,
    known: Option<&'static str>,
    completing: bool,
) -> (String, ProjectState) {
    use crate::server::tests::{fixture, named_apart, observing, resolve, Gits, COMMIT, ROOT};
    // A known project was named before one project, one id: apart from its
    // id, so keeping its name is told from naming it anew.
    let mut f = match known {
        Some(id) => named_apart(id, "calm-quiet-heron").await,
        None => fixture(vec!["calm-quiet-heron", "far-heron"]),
    };
    if let Some(id) = known {
        let request = v1::ResolveProjectRequest {
            project_id: id.to_string(),
            ..resolve(COMMIT, "")
        };
        f.api.resolve_project(request).await.unwrap();
    }
    let gits = std::sync::Arc::new(Gits::default());
    let api = std::mem::replace(&mut f.api, fixture(vec![]).api);
    let api = api
        .reading(std::sync::Arc::new(Marked(marked)))
        .observing(observing(&f.world, &gits));
    let libraries = Marked(marked);
    let site = ReadSite {
        libraries: &libraries,
        parent: String::new(),
        at: ROOT.to_string(),
        env: Vec::new(),
        flags: crate::library_reads::flags_of(None),
        said: Vec::new(),
    };
    let request = v1::InitProjectRequest {
        caller: Some(v1::Caller {
            cwd: ROOT.to_string(),
            ..v1::Caller::default()
        }),
        ..v1::InitProjectRequest::default()
    };
    let (observations, _) = api.observing.as_ref().expect("observing");
    let id = match completing {
        false => api.name_new(observations, &site, &request).await.unwrap().1,
        true => {
            let initialized = library_application::ProjectInitialized {
                app_dir: format!("{ROOT}/.ctxloom"),
                existed: false,
                missing: Vec::new(),
            };
            let (done, _) = api
                .completed_in_place(
                    &request,
                    ("claude", &site),
                    &library::write::scaffold::Answered::default(),
                    (initialized, Vec::new()),
                )
                .await
                .unwrap();
            done.project_id
        }
    };
    let state = api.project(&id).await.unwrap();
    (id, state)
}

/// Init at a root with no project marker mints a new project id and registers it at that root.
#[tokio::test]
async fn test_init_with_no_marker_mints_a_new_project_id() {
    let (id, state) = named_for(None, None).await;
    assert_eq!(id, "brisk-copper-moth");
    assert_eq!(state.root, crate::server::tests::ROOT);
}

/// Init at a root whose marker names a project the registry knows keeps that id and the project's existing name.
#[tokio::test]
async fn test_init_keeps_the_id_its_marker_records_when_the_registry_knows_it() {
    let (id, state) = named_for(Some("calm-otter"), Some("calm-otter")).await;
    assert_eq!(id, "calm-otter");
    assert_eq!(state.harp, "calm-quiet-heron", "the project keeps its name");
}

/// Init at a root whose marker names an id the registry does not know registers that id.
#[tokio::test]
async fn test_init_registers_the_id_its_marker_records_when_the_registry_does_not_know_it() {
    let (id, state) = named_for(Some("deflected-sultry-viability"), None).await;
    assert_eq!(id, "deflected-sultry-viability");
    assert_eq!(state.root, crate::server::tests::ROOT);
}

/// Completing a half-made `.ctxloom` keeps the project id its marker records, and the project's name.
#[tokio::test]
async fn test_completing_a_half_made_ctxloom_keeps_the_id_its_marker_records() {
    let (id, state) = named_by(Some("calm-otter"), Some("calm-otter"), true).await;
    assert_eq!(id, "calm-otter");
    assert_eq!(state.harp, "calm-quiet-heron", "the project keeps its name");
}
