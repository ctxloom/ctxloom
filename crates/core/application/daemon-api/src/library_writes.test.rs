//! A write's landing among the trees observed, and its command id.

use library_api::writes::{Lands, Scope};
use library_api::{Observed, Site};
use library_tree::TreeName;
use sessions::ProjectName;

use library_application::fakes::CONFIG;

use super::{answered_before, export_source, landing_of, request_bytes, step_path};

fn observed(tree: TreeName) -> Observed {
    Observed {
        tree,
        notices: Vec::new(),
    }
}

fn seen(with_project: bool) -> Vec<(Site, Observed)> {
    let project = ProjectName::parse("projects/amber-quiet-heron").unwrap();
    let mut seen = Vec::new();
    if with_project {
        seen.push((
            Site::checkout(project.clone(), "/work/demo"),
            observed(TreeName::checkout(project, "brisk-copper-moth").unwrap()),
        ));
    }
    seen.push((
        Site::Home {
            tree: "/home/alice/.ctxloom".to_string(),
        },
        observed(TreeName::home("calm-otter-run").unwrap()),
    ));
    seen
}

/// A content write lands in the project checkout when one is observed and else in the home; a layer write lands in its own scope, and a project layer has no landing without a checkout.
#[test]
fn test_content_lands_in_the_checkout_else_the_home_and_a_layer_in_its_scope() {
    let both = seen(true);
    let at = |lands| landing_of(&both, lands).map(|l| l.site.tree().to_string());
    assert_eq!(at(Lands::Content).as_deref(), Some("/work/demo/.ctxloom"));
    assert_eq!(
        at(Lands::Layer(Scope::Project)).as_deref(),
        Some("/work/demo/.ctxloom")
    );
    assert_eq!(
        at(Lands::Layer(Scope::Home)).as_deref(),
        Some("/home/alice/.ctxloom")
    );
    let home = seen(false);
    assert_eq!(
        landing_of(&home, Lands::Content).map(|l| l.site.tree().to_string()),
        Some("/home/alice/.ctxloom".to_string())
    );
    assert!(landing_of(&home, Lands::Layer(Scope::Project)).is_none());
}

/// A write's command id is the request's own UUID, so a retry under the same id is a duplicate; an id that is no UUID is refused, never replaced by a minted one.
#[test]
fn test_the_command_id_is_the_requests_own_uuid() {
    let id = "0190a4c2-7d1e-7c3a-9b5f-0123456789ab";
    assert_eq!(
        uuid::Uuid::from_bytes(request_bytes(id).unwrap()).to_string(),
        id,
        "a retry under the same id is a duplicate"
    );
    assert!(
        request_bytes("not a uuid").is_err(),
        "an id that is no UUID is refused, never minted over"
    );
}

/// A step's path is the path its kind names: a trash step its path, a purge step its slot under `state/trash`.
#[test]
fn test_a_steps_path_is_its_kinds_own() {
    let step = library_tree::Step {
        replace: None,
        create: None,
        trash: Some(library_tree::TrashPath {
            name: String::new(),
            verb: String::new(),
            path: "content/bundles/v2/demo".to_string(),
            bases: Vec::new(),
            evidence: library_tree::Evidence {
                tree_reads: true,
                plan_rejection: None,
                builtin: false,
                writer: String::new(),
            },
            keep: true,
        }),
        r#move: None,
        purge: None,
    };
    assert_eq!(step_path(&step), "content/bundles/v2/demo");
    let purge = library_tree::Step {
        trash: None,
        purge: Some(library_tree::PurgeSlot {
            request_id: "r-0".to_string(),
        }),
        ..step
    };
    assert_eq!(step_path(&purge), "state/trash/r-0");
}

/// E1, extended to the writes: a write's directory is the one its caller
/// carries, set and read back through the request it is, as its environment
/// is (owner, 2026-11-18: one `Caller`).
#[test]
fn test_a_writes_directory_is_its_requests_own() {
    use daemon_proto::{Carries as _, CarriesMut as _};
    let mut request = daemon_proto::v1::UpdateConfigRequest::default();
    assert_eq!(request.caller_cwd(), "");
    request.set_caller_cwd("/work/demo".to_string());
    assert_eq!(request.caller_cwd(), "/work/demo");
    assert_eq!(request.caller.as_ref().unwrap().cwd, "/work/demo");
}

/// Every write that names an existing resource carries the etag its
/// caller sends back; a create carries none.
#[test]
fn test_an_update_or_a_removal_carries_its_etag_and_a_create_none() {
    use super::LibraryWriteRequest;
    let update = daemon_proto::v1::UpdateFragmentRequest {
        etag: "7".to_string(),
        ..Default::default()
    };
    assert_eq!(update.etag(), "7");
    let removal = daemon_proto::v1::DeleteBundleRequest {
        etag: "3".to_string(),
        ..Default::default()
    };
    assert_eq!(removal.etag(), "3");
    assert_eq!(daemon_proto::v1::CreateBundleRequest::default().etag(), "");
}

/// `bundle edit` writes the bundle its request names, against the etag it
/// carries.
#[test]
fn test_a_bundle_edit_writes_the_bundle_it_names_against_its_etag() {
    use super::LibraryWriteRequest;
    let mut edit = daemon_proto::v1::UpdateBundleRequest {
        etag: "5".to_string(),
        ..Default::default()
    };
    assert_eq!(edit.target(), "");
    edit.set_target("projects/p/bundles/demo".to_string());
    assert_eq!(edit.target(), "projects/p/bundles/demo");
    assert_eq!(edit.bundle.unwrap().name, "projects/p/bundles/demo");
    assert_eq!(edit.etag, "5");
}

/// An operation that made nothing is the domain's refusal: something at the
/// path it creates is `ResourceExists` (D4, NOREPLACE), nothing at the path
/// it takes `NoSuchResource`; one that made its change is no refusal.
#[test]
fn test_an_operation_that_made_nothing_is_the_domain_s_refusal() {
    use ctxloom_ports::Operated;
    assert!(super::not_made(Operated::Done).is_none());
    let code = |operated| match super::not_made(operated) {
        Some(daemon_api_contract::ApiError::Refused(refusal)) => refusal
            .refusal
            .type_url
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        code(Operated::Exists {
            path: "content/bundles/v2/notes".to_string()
        }),
        "ResourceExists"
    );
    assert_eq!(
        code(Operated::Missing {
            path: "content/bundles/v2/demo".to_string()
        }),
        "NoSuchResource"
    );
}

/// An operation the writer refused stale (the file was not what its plan
/// read) is the domain's `PlanStale`, naming what was planned on and what
/// was found, so the request answers stale and the file is left as it is.
#[test]
fn test_an_operation_refused_stale_is_the_domains_plan_stale() {
    use ctxloom_ports::Operated;
    let Some(daemon_api_contract::ApiError::Refused(refusal)) = super::not_made(Operated::Stale {
        path: "config.yaml".to_string(),
        expected: "read".to_string(),
        found: "edited".to_string(),
    }) else {
        panic!("not refused")
    };
    assert_eq!(
        refusal,
        crate::library_refusal(&library_tree::LibraryTreeRejection::PlanStale {
            path: "config.yaml".to_string(),
            expected: "read".to_string(),
            found: "edited".to_string(),
        })
    );
}

/// Step 10b texts.md §3 (G12): a write that took a path into the trash says
/// where it is kept, both as the tree shows them (its directory's own name
/// first); any other step says nothing.
#[test]
fn test_a_trash_step_says_where_its_path_is_kept() {
    let trash = library_api::writes::Shape::Trash {
        path: "content/bundles/v2/demo".to_string(),
        bases: Vec::new(),
    };
    let [said] = &super::trashed_notice("/work/demo/.ctxloom", &trash, "r-1")[..] else {
        panic!("one notice")
    };
    assert_eq!(said.code, "library-api-notice-trashed");
    assert!(
        said.text.contains(".ctxloom/content/bundles/v2/demo")
            && said.text.contains(".ctxloom/state/trash/r-1/"),
        "{}",
        said.text
    );
    let replace = library_api::writes::Shape::Replace {
        path: "config.yaml".to_string(),
        bytes: Vec::new(),
        executable: false,
        base_oid: String::new(),
    };
    assert!(super::trashed_notice("/work/demo/.ctxloom", &replace, "r-1").is_empty());
    let windows = super::trashed_notice(r"C:\work\.ctxloom", &trash, "r-2")
        .pop()
        .unwrap();
    assert!(
        windows.text.contains(".ctxloom/state/trash/r-2/"),
        "{}",
        windows.text
    );
}

/// Step 10b U9 (G12): a sequence that keeps its trash (`clean`'s) says where
/// each path is kept; one that purges its own slot (a forced import's) says
/// nothing, as it keeps none.
#[test]
fn test_a_sequence_says_where_each_kept_path_is_and_a_purging_one_nothing() {
    use library_api::writes::Shape;
    let trash = |path: &str| Shape::Trash {
        path: path.to_string(),
        bases: Vec::new(),
    };
    let clean = Shape::Sequence(vec![trash("cache/repos"), trash("cache/context")]);
    let said = super::trashed_notice("/work/demo/.ctxloom", &clean, "r-1");
    assert_eq!(said.len(), 2);
    assert!(
        said[1].text.contains(".ctxloom/cache/context"),
        "{}",
        said[1].text
    );
    let import = Shape::Sequence(vec![trash("content/bundles/v2/demo"), Shape::Purge]);
    assert!(super::trashed_notice("/work/demo/.ctxloom", &import, "r-1").is_empty());
}

/// Step 10b (D2's EXCEPTION): a tree written outside ctxloom's trees is
/// taken aside, the write itself, no step of any tree; beside a tree's
/// change it is more than one change, refused.
#[test]
fn test_a_tree_outside_is_taken_aside_alone_and_refused_beside_a_change() {
    use library_application::write::recording::Planned;
    let outside = Planned::Outside {
        dir: "/work/exported/demo".to_string(),
        files: vec![ctxloom_ports::Put::file("bundle.yaml", "x")],
    };
    let (rest, taken) = super::outside_of(vec![outside.clone()]);
    assert!(rest.is_empty());
    let (dir, files) = taken.unwrap().expect("taken aside");
    assert_eq!(dir, "/work/exported/demo");
    assert_eq!(files.len(), 1);
    let layer = Planned::Layer {
        scope: ctxloom_ports::Scope::Project,
        text: "a: b\n".to_string(),
        base_oid: String::new(),
    };
    let (rest, taken) = super::outside_of(vec![layer.clone()]);
    assert_eq!(rest, std::slice::from_ref(&layer));
    assert_eq!(taken.unwrap(), None);
    let (_, taken) = super::outside_of(vec![outside, layer]);
    assert!(matches!(
        taken,
        Err(library_tree::LibraryTreeRejection::OneChangePerCall { .. })
    ));
}

fn evidence() -> library_tree::Evidence {
    library_tree::Evidence {
        tree_reads: true,
        plan_rejection: None,
        builtin: false,
        writer: String::new(),
    }
}

fn bare() -> library_tree::Step {
    library_tree::Step {
        replace: None,
        create: None,
        trash: None,
        r#move: None,
        purge: None,
    }
}

fn replaced(path: &str) -> library_tree::Step {
    library_tree::Step {
        replace: Some(library_tree::ReplaceFile {
            foreign: false,
            name: String::new(),
            verb: String::new(),
            path: path.to_string(),
            base_oid: String::new(),
            new_oid: String::new(),
            evidence: evidence(),
        }),
        ..bare()
    }
}

/// AIP-155 (owner 2026-11-18, night): an export made before under a request
/// id is answered from its record, applied, with the source and the
/// destination it answered then; a request id nothing recorded is planned.
#[tokio::test]
async fn test_an_export_made_before_is_answered_from_its_record() {
    use std::sync::Arc;
    let f = crate::server::tests::fixture(vec![]);
    let gits = Arc::new(crate::server::tests::Gits::default());
    let api = f
        .api
        .observing(crate::server::tests::observing(&f.world, &gits));
    let (observations, _) = api.observing.as_ref().expect("observing");
    let trees = library_api::Trees {
        seen: Vec::new(),
        notices: Vec::new(),
    };
    let mut said = Vec::new();
    let fresh = answered_before::<()>(
        (&trees, observations),
        ("r-1", None),
        "projects/p",
        &mut said,
    );
    assert!(fresh.is_none(), "nothing recorded: planned");
    let fact = library_tree::RecordBundleExported {
        request_id: "r-1".to_string(),
        bundle: "demo".to_string(),
        source: "/w/.ctxloom/content/bundles/v2/demo/bundle.yaml".to_string(),
        destination: "/w/exported/demo".to_string(),
    };
    let tree = TreeName::home("brisk-copper-moth").unwrap();
    observations
        .send(library_api::writes::step_book(&tree, &fact, "export:r-1"))
        .await
        .expect("recorded");
    let retried = answered_before::<()>(
        (&trees, observations),
        ("r-1", None),
        "projects/p",
        &mut said,
    )
    .expect("answered")
    .expect("applied");
    assert!(retried.applied);
    assert!(retried.answer.is_none());
    assert_eq!(retried.at, "/w/exported/demo");
    assert_eq!(
        retried.source,
        "/w/.ctxloom/content/bundles/v2/demo/bundle.yaml"
    );
    assert_eq!(retried.parent, "projects/p");
    assert!(answered_before::<()>(
        (&trees, observations),
        ("r-2", None),
        "projects/p",
        &mut said
    )
    .is_none());
}

/// Step 10c U13 (protos.md §1.3): a retry of a write whose intent an outside
/// change superseded is refused stale (`PlanStale`, ABORTED, exit 48),
/// naming its first step's path, the content the intent was planned on and
/// what the tree holds there now; a write still pending is planned again.
#[tokio::test]
async fn test_a_retry_of_a_superseded_write_is_refused_stale() {
    use std::sync::Arc;
    let f = crate::server::tests::fixture(vec![]);
    let gits = Arc::new(crate::server::tests::Gits::default());
    let api = f
        .api
        .observing(crate::server::tests::observing(&f.world, &gits));
    let (observations, _) = api.observing.as_ref().expect("observing");
    let seen = seen(true);
    let root = seen[0].1.tree.root().value.to_vec();
    let trees = library_api::Trees {
        seen,
        notices: Vec::new(),
    };
    let path = "content/bundles/v2/demo/fragments/example.md";
    let mut step = replaced(path);
    if let Some(replace) = step.replace.as_mut() {
        replace.base_oid = "was".to_string();
    }
    let known = |end| library_checkout::Known {
        root: root.clone(),
        intent: library_tree::Intent {
            foreign: Vec::new(),
            request_id: "r-1".to_string(),
            verb: "fragment edit".to_string(),
            steps: vec![step.clone()],
            base_cause: String::new(),
            done: 0,
            ..Default::default()
        },
        end,
    };
    // What the tree holds at the path now is the hand edit's id.
    let tree = trees.seen[0].1.tree.clone();
    let sight = |baseline: bool, base_cause: &str, changes: Vec<library_tree::Change>| {
        library_tree::RecordTreeObserved {
            name: tree.to_string(),
            kind: library_tree::TreeKind::Checkout,
            base_cause: base_cause.to_string(),
            head_before: "h-0".to_string(),
            head_after: "h-0".to_string(),
            tree_after: "t-0".to_string(),
            dirty_after: changes
                .iter()
                .map(|change| library_tree::DirtyPath {
                    path: change.path.clone(),
                    oid: change.to_oid.clone(),
                })
                .collect(),
            changes,
            baseline,
        }
    };
    observations
        .send(library_api::writes::step_book(
            &tree,
            &sight(true, "", vec![]),
            "obs-0",
        ))
        .await
        .expect("baselined");
    let edit = library_tree::Change {
        path: path.to_string(),
        status: library_tree::ChangeStatus::Modified,
        from_oid: "a".to_string(),
        to_oid: "by-hand".to_string(),
        from_path: String::new(),
    };
    observations
        .send(library_api::writes::step_book(
            &tree,
            &sight(false, "obs-0", vec![edit]),
            "obs-1",
        ))
        .await
        .expect("edited");
    let mut said = Vec::new();
    let superseded = known(library_checkout::End::Superseded);
    let refused = answered_before::<()>(
        (&trees, observations),
        ("r-1", Some(&superseded)),
        "projects/p",
        &mut said,
    )
    .expect("answered");
    let expected = crate::library_refusal(&library_tree::LibraryTreeRejection::PlanStale {
        path: path.to_string(),
        expected: "was".to_string(),
        found: "by-hand".to_string(),
    });
    match refused {
        Err(crate::ApiError::Refused(refusal)) => assert_eq!(refusal, expected),
        other => panic!("not refused stale: {:?}", other.map(|_| ())),
    }
    let pending = known(library_checkout::End::Pending { done: 0 });
    assert!(answered_before::<()>(
        (&trees, observations),
        ("r-1", Some(&pending)),
        "projects/p",
        &mut said
    )
    .is_none());
}

/// An export's record names its source as the export's own answer named it
/// (AIP-155: a retry answers what the export answered): content-fs's
/// manifest path, the tree's directory joined segment by segment, so the
/// platform's separator throughout (`\` on Windows, never a `/` after the
/// tree's own).
#[test]
fn test_an_export_s_recorded_source_is_spelled_as_its_answer_spells_it() {
    let sep = std::path::MAIN_SEPARATOR_STR;
    let tree = ["", "w", ".ctxloom"].join(sep);
    let want = [
        "",
        "w",
        ".ctxloom",
        "content",
        "bundles",
        "v2",
        "demo",
        "bundle.yaml",
    ]
    .join(sep);
    assert_eq!(
        export_source(&tree, "content/bundles/v2/demo/bundle.yaml"),
        want
    );
    // A directory spelled with its separator at the end is joined as
    // content-fs joins it: one separator, never two.
    assert_eq!(
        export_source(
            &format!("{tree}{sep}"),
            "content/bundles/v2/demo/bundle.yaml"
        ),
        want
    );
}

/// A retry of a write done answers the token and the place of the path it
/// changed, in the tree its record names (not another observed beside it).
#[test]
fn test_a_write_done_before_answers_its_trees_etag_and_place() {
    use std::sync::Arc;
    let f = crate::server::tests::fixture(vec![]);
    let gits = Arc::new(crate::server::tests::Gits::default());
    let api = f
        .api
        .observing(crate::server::tests::observing(&f.world, &gits));
    let (observations, _) = api.observing.as_ref().expect("observing");
    let seen = seen(true);
    let home_root = seen[1].1.tree.root().value.to_vec();
    let known = library_checkout::Known {
        root: home_root,
        intent: library_tree::Intent {
            foreign: Vec::new(),
            request_id: "r-1".to_string(),
            verb: "config set".to_string(),
            steps: vec![replaced("config.yaml")],
            base_cause: String::new(),
            done: 0,
            intended_at: Default::default(),
            writer: String::new(),
        },
        end: library_checkout::End::Done,
    };
    assert_eq!(
        super::done_before(&seen, &known, observations),
        (
            library_tree::etag_of(&[]),
            "/home/alice/.ctxloom/config.yaml".to_string()
        )
    );
    let nowhere = library_checkout::Known {
        root: vec![0; 16],
        ..known
    };
    assert_eq!(
        super::done_before(&seen, &nowhere, observations),
        (String::new(), String::new())
    );
}

struct NoPlans;

impl crate::deps_writes::DepsPlans for NoPlans {
    fn plan(
        &self,
        _: (&str, &[(String, String)]),
        _: &client_args::Flags,
        _: &str,
        _: &crate::deps_writes::DepsAsk,
    ) -> Result<crate::deps_writes::DepsPlanned, crate::ApiError> {
        Err(crate::ApiError::Failed {
            detail: "none".to_string(),
        })
    }
}

struct NoForeign;

impl crate::foreign::ForeignPlans for NoForeign {
    fn plan(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &client_args::Flags,
        _: crate::foreign::ForeignAsk<'_>,
    ) -> Result<crate::foreign::ForeignPlanned, crate::ApiError> {
        Err(crate::ApiError::Failed {
            detail: "none".to_string(),
        })
    }
}

struct NoEngines;

impl crate::reactions::Deliveries for NoEngines {
    fn engine(&self, _: &str) -> Option<std::sync::Arc<dyn run_ports::Engine>> {
        None
    }
}

/// What the wiring hands the API through its builders is kept for the calls
/// that need it: the kill points of a write are told to the wiring's switch,
/// and the dependencies' plans and the deliveries' engines are held.
#[test]
fn test_the_builders_keep_what_they_are_given() {
    use std::sync::{Arc, Mutex};
    let told = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&told);
    let bare = crate::server::tests::fixture(vec![]).api;
    assert!(bare.deps.is_none() && bare.deliveries.is_none() && bare.foreign.is_none());
    let api = bare
        .writing_deps(Arc::new(NoPlans))
        .writing_foreign(Arc::new(NoForeign))
        .delivering(Arc::new(NoEngines))
        .dying_at_writes(Arc::new(move |point: &str| {
            sink.lock().unwrap().push(point.to_string());
        }));
    assert!(api.deps.is_some());
    assert!(api.deliveries.is_some());
    assert!(api.foreign.is_some());
    api.dies_at("intended");
    api.dies_at("done");
    assert_eq!(*told.lock().unwrap(), ["intended", "done"]);
}

fn config_set(
    request_id: &str,
    validate_only: bool,
    etag: &str,
) -> daemon_proto::v1::UpdateConfigRequest {
    daemon_proto::v1::UpdateConfigRequest {
        name: "projects/calm-quiet-heron/config".to_string(),
        path: "config.premised".to_string(),
        value: "always".to_string(),
        request_id: request_id.to_string(),
        validate_only,
        etag: etag.to_string(),
        caller: Some(daemon_proto::v1::Caller {
            cwd: crate::server::tests::ROOT.to_string(),
            ..daemon_proto::v1::Caller::default()
        }),
        ..daemon_proto::v1::UpdateConfigRequest::default()
    }
}

/// A write is intended, made by its operation, recorded done, and answered
/// with the path's new etag (the id of the file it left); the wiring's kill
/// points are reached in order.
#[tokio::test]
async fn test_a_config_write_is_intended_made_recorded_and_answered() {
    use crate::Calls;
    let w = super::harness::writing().await;
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789ab";
    let answered = w
        .api
        .update_config(config_set(id, false, ""))
        .await
        .unwrap();
    assert_eq!(answered.applied, Some(true));
    let left = w
        .operations
        .files
        .lock()
        .unwrap()
        .get("config.yaml")
        .cloned()
        .expect("the config is left");
    assert_eq!(
        answered.etag,
        library_tree::content_id(&left),
        "{answered:?}"
    );
    assert_ne!(
        answered.etag,
        library_tree::content_id(CONFIG.as_bytes()),
        "the write changed it"
    );
    let log = w.operations.log.lock().unwrap().clone();
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(
        log[0].contains(id) && log[0].contains("config.yaml"),
        "{log:?}"
    );
    assert!(w
        .operations
        .files
        .lock()
        .unwrap()
        .contains_key("config.yaml"));
    assert_eq!(
        *w.points.lock().unwrap(),
        ["intended", "staged", "renamed", "done"]
    );
    let (observations, _) = w.api.observing.as_ref().unwrap();
    let known = observations.known(id).expect("the intent is recorded");
    assert!(
        matches!(known.end, library_checkout::End::Done),
        "{:?}",
        known.end
    );
}

/// A write is keyed by its request id: the same UUID sent again is the same
/// command, answered and not made a second time.
#[tokio::test]
async fn test_a_config_write_retried_under_its_request_id_is_made_once() {
    use crate::Calls;
    let w = super::harness::writing().await;
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789d0";
    let first = w
        .api
        .update_config(config_set(id, false, ""))
        .await
        .unwrap();
    let retried = w
        .api
        .update_config(config_set(id, false, ""))
        .await
        .unwrap();
    assert_eq!(retried.applied, Some(true), "{retried:?}");
    assert_eq!(retried.etag, first.etag);
    assert_eq!(w.operations.log.lock().unwrap().len(), 1, "made once");
}

/// A request id that is no UUID is refused with its own code, as written; it
/// is not replaced by a fresh id (a retry would then be a second command), and
/// nothing is intended or made.
#[tokio::test]
async fn test_a_config_write_under_a_request_id_that_is_no_uuid_is_refused_and_makes_nothing() {
    use crate::Calls;
    let w = super::harness::writing().await;
    for id in ["r-1", "00000000-0000-0000-0000-000000000000"] {
        let (_, invalid): (_, daemon_proto::v1::RequestIdInvalid) =
            crate::server::tests::refused(w.api.update_config(config_set(id, false, "")).await);
        assert_eq!(invalid.request_id, id);
    }
    assert!(w.operations.log.lock().unwrap().is_empty(), "nothing made");
    assert!(w.points.lock().unwrap().is_empty(), "nothing intended");
}

/// No request id is "none given": the daemon mints one and the write is made.
#[tokio::test]
async fn test_a_config_write_with_no_request_id_is_made_under_a_minted_one() {
    use crate::Calls;
    let w = super::harness::writing().await;
    let answered = w
        .api
        .update_config(config_set("", false, ""))
        .await
        .unwrap();
    assert_eq!(answered.applied, Some(true));
    assert_eq!(w.operations.log.lock().unwrap().len(), 1);
}

/// A preview intends and makes nothing and answers the etag of what its plan
/// read at the path.
#[tokio::test]
async fn test_a_config_preview_makes_nothing_and_answers_the_etag_of_what_it_read() {
    use crate::Calls;
    let w = super::harness::writing().await;
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789ac";
    let previewed = w.api.update_config(config_set(id, true, "")).await.unwrap();
    assert_eq!(previewed.applied, Some(false));
    assert_eq!(previewed.etag, library_tree::content_id(CONFIG.as_bytes()));
    assert!(w.operations.log.lock().unwrap().is_empty());
    assert!(w.points.lock().unwrap().is_empty());
    let (observations, _) = w.api.observing.as_ref().unwrap();
    assert!(observations.known(id).is_none(), "nothing intended");
}

/// The refusal a write of `config.yaml` is answered when it was planned on
/// `read` and the file held `found`.
fn stale_config(read: &[u8], found: &[u8]) -> crate::ApiRefusal {
    crate::library_refusal(&library_tree::LibraryTreeRejection::PlanStale {
        path: "config.yaml".to_string(),
        expected: library_tree::content_id(read),
        found: library_tree::content_id(found),
    })
}

/// THE REPRODUCTION, at the aggregate. The file was changed by hand before
/// the write was planned on the record's older sight of it: the aggregate
/// refuses the intent `PlanStale`, nothing is made, the edit is on disk.
#[tokio::test]
async fn test_a_config_write_over_a_file_the_record_saw_changed_is_refused_and_the_edit_kept() {
    use crate::Calls;
    let w = super::harness::writing().await;
    let edited = b"schema_version: 9\nhand_edit: true\n".to_vec();
    w.operations
        .files
        .lock()
        .unwrap()
        .insert("config.yaml".to_string(), edited.clone());
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789b0";
    let refused = w
        .api
        .update_config(config_set(id, false, ""))
        .await
        .expect_err("a stale write is refused");
    let crate::ApiError::Refused(refusal) = refused else {
        panic!("not refused: {refused:?}")
    };
    assert_eq!(refusal, stale_config(CONFIG.as_bytes(), &edited));
    assert!(w.operations.log.lock().unwrap().is_empty(), "nothing made");
    assert_eq!(
        w.operations.files.lock().unwrap().get("config.yaml"),
        Some(&edited),
        "the hand edit is kept"
    );
}

/// THE REPRODUCTION, at the writer. The file changes AFTER the write was
/// intended (the record agreed with the plan) and before the writer makes
/// it: the writer refuses, the request answers `PlanStale`, the hand edit is
/// on disk untouched, and the intent ends failed (nothing is owed).
#[tokio::test]
async fn test_a_config_write_over_a_file_changed_after_it_was_intended_is_refused_by_the_writer() {
    use crate::Calls;
    let w = super::harness::writing().await;
    let edited = b"schema_version: 9\nhand_edit: true\n".to_vec();
    w.edit_after_intent("config.yaml", &edited);
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789b5";
    let refused = w
        .api
        .update_config(config_set(id, false, ""))
        .await
        .expect_err("a stale write is refused");
    let crate::ApiError::Refused(refusal) = refused else {
        panic!("not refused: {refused:?}")
    };
    assert_eq!(refusal, stale_config(CONFIG.as_bytes(), &edited));
    assert_eq!(
        w.operations.files.lock().unwrap().get("config.yaml"),
        Some(&edited),
        "the hand edit is kept"
    );
    let (observations, _) = w.api.observing.as_ref().unwrap();
    let known = observations.known(id).expect("the intent is recorded");
    assert!(
        matches!(known.end, library_checkout::End::Failed),
        "{:?}",
        known.end
    );
}

/// Two writes of the one file planned on the same read, each on its own
/// blocking thread: whichever the writer takes first is made, the other is refused
/// stale, and the file holds exactly the first's, never a blend.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_two_concurrent_writes_of_one_file_are_serialised_and_the_second_is_refused() {
    use crate::Calls;
    let w = std::sync::Arc::new(super::harness::writing().await);
    let call = |id: &'static str| {
        let w = std::sync::Arc::clone(&w);
        let handle = tokio::runtime::Handle::current();
        // As the gRPC layer runs a use case: on the blocking side.
        held_projection::blocking_side::spawn_blocking(move || {
            handle.block_on(w.api.update_config(config_set(id, false, "")))
        })
    };
    // Both are started before either is awaited: the two run at once.
    let first = call("7a1f3c52-0d4e-4b6a-9f10-0123456789b1");
    let second = call("7a1f3c52-0d4e-4b6a-9f10-0123456789b2");
    let (a, b) = (first.await.unwrap(), second.await.unwrap());
    let applied = [&a, &b].iter().filter(|r| r.is_ok()).count();
    let stale = [&a, &b]
        .iter()
        .filter(|r| matches!(r, Err(crate::ApiError::Refused(_))))
        .count();
    assert_eq!((applied, stale), (1, 1), "{a:?} / {b:?}");
}

/// A preview's etag names what its plan read: an apply that sends it back is
/// refused `PlanStale` before anything is intended when its own plan read
/// other content, and made when the content is what the preview read.
#[tokio::test]
async fn test_an_apply_naming_a_previews_etag_is_refused_when_the_file_is_not_what_it_read() {
    use crate::Calls;
    let w = super::harness::writing().await;
    let previewed = w
        .api
        .update_config(config_set("7a1f3c52-0d4e-4b6a-9f10-0123456789b3", true, ""))
        .await
        .unwrap();
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789b4";
    let refused = w
        .api
        .update_config(config_set(id, false, "not-what-it-read"))
        .await
        .expect_err("another etag is stale");
    assert!(
        matches!(refused, crate::ApiError::Refused(_)),
        "{refused:?}"
    );
    assert!(w.operations.log.lock().unwrap().is_empty());
    let (observations, _) = w.api.observing.as_ref().unwrap();
    assert!(observations.known(id).is_none(), "nothing was intended");
    let made = w
        .api
        .update_config(config_set(id, false, &previewed.etag))
        .await
        .unwrap();
    assert_eq!(made.applied, Some(true));
}

/// A daemon killed after it intended a write: the retry finds the intent
/// pending and carries it out from its first step, without intending again.
#[tokio::test]
async fn test_a_killed_write_is_resumed_from_its_recorded_intent() {
    use crate::Calls;
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789ae";
    // The first try dies at its `intended` point.
    let killed = super::harness::writing_killed_at("intended").await;
    let died = super::harness::dying(killed.api.update_config(config_set(id, false, ""))).await;
    assert!(died.is_none(), "the write was killed");
    let (seen, _) = killed.api.observing.as_ref().unwrap();
    let known = seen.known(id).expect("intended");
    assert!(matches!(
        known.end,
        library_checkout::End::Pending { done: 0 }
    ));
    assert!(killed.operations.log.lock().unwrap().is_empty());
    // The retry, on the same record, finishes it.
    killed.revive();
    let answered = killed
        .api
        .update_config(config_set(id, false, ""))
        .await
        .unwrap();
    assert_eq!(answered.applied, Some(true));
    assert_eq!(killed.operations.log.lock().unwrap().len(), 1);
    let known = seen.known(id).unwrap();
    assert!(matches!(known.end, library_checkout::End::Done));
}

/// An export is made outside the trees and then recorded on its source tree,
/// under its request id, so the same request sent again is answered from the
/// record (what the first answered), never exported twice.
#[tokio::test]
async fn test_an_export_is_recorded_on_its_source_tree_and_answered_again_from_it() {
    use crate::Calls;
    let w = super::harness::writing().await;
    w.operations.files.lock().unwrap().insert(
        "content/bundles/v2/demo/bundle.yaml".to_string(),
        b"schema_version: 4\n".to_vec(),
    );
    let export = |id: &str| daemon_proto::v1::ExportBundleRequest {
        name: "projects/calm-quiet-heron/bundles/demo".to_string(),
        destination: "/out/demo".to_string(),
        request_id: id.to_string(),
        caller: Some(daemon_proto::v1::Caller {
            cwd: crate::server::tests::ROOT.to_string(),
            ..daemon_proto::v1::Caller::default()
        }),
        ..daemon_proto::v1::ExportBundleRequest::default()
    };
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789af";
    let first = w.api.export_bundle(export(id)).await.unwrap();
    assert_eq!(first.applied, Some(true));
    let again = w.api.export_bundle(export(id)).await.unwrap();
    assert_eq!(again.applied, Some(true));
    assert_eq!(again.destination, first.destination);
    assert!(
        again
            .source
            .ends_with("content/bundles/v2/demo/bundle.yaml"),
        "{again:?} (first: {first:?})"
    );
    assert_eq!(
        w.points
            .lock()
            .unwrap()
            .iter()
            .filter(|p| *p == "done")
            .count(),
        1
    );
    assert!(
        w.outside().iter().any(|path| path.starts_with("/out/demo")),
        "{:?}",
        w.outside()
    );
}

/// A preview of an export under a request id exports nothing and records
/// nothing, so the apply that follows under the same id still makes it.
#[tokio::test]
async fn test_an_export_previewed_is_not_recorded_as_made() {
    use crate::Calls;
    let w = super::harness::writing().await;
    w.operations.files.lock().unwrap().insert(
        "content/bundles/v2/demo/bundle.yaml".to_string(),
        b"schema_version: 4\n".to_vec(),
    );
    let export = |validate_only: bool| daemon_proto::v1::ExportBundleRequest {
        name: "projects/calm-quiet-heron/bundles/demo".to_string(),
        destination: "/out/demo".to_string(),
        request_id: "7a1f3c52-0d4e-4b6a-9f10-0123456789b1".to_string(),
        validate_only,
        caller: Some(daemon_proto::v1::Caller {
            cwd: crate::server::tests::ROOT.to_string(),
            ..daemon_proto::v1::Caller::default()
        }),
    };
    let previewed = w.api.export_bundle(export(true)).await.unwrap();
    assert_eq!(previewed.applied, Some(false));
    assert!(w.outside().iter().all(|p| !p.starts_with("/out/demo")));
    let made = w.api.export_bundle(export(false)).await.unwrap();
    assert_eq!(made.applied, Some(true));
    assert!(w.outside().iter().any(|p| p.starts_with("/out/demo")));
}

/// An operation that finds its path taken changes nothing, is the domain's
/// refusal, and records the step failed, so no intent stays owed.
#[tokio::test]
async fn test_an_operation_that_made_nothing_fails_its_step_and_is_refused() {
    use crate::Calls;
    let w = super::harness::writing().await;
    *w.operations.exists.lock().unwrap() = true;
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789b0";
    let refused = w.api.update_config(config_set(id, false, "")).await;
    assert!(
        matches!(refused, Err(crate::ApiError::Refused(_))),
        "{refused:?}"
    );
    let (observations, _) = w.api.observing.as_ref().unwrap();
    let known = observations.known(id).expect("intended");
    assert!(
        matches!(known.end, library_checkout::End::Failed),
        "{:?}",
        known.end
    );
    assert!(!w.points.lock().unwrap().iter().any(|p| p == "done"));
}

/// The `StepApplied` events of the write `request`'s tree, read from the stream the kernel holds.
async fn applied(w: &super::harness::Writing, request: &str) -> Vec<library_tree::StepApplied> {
    use angzarr_embedded::v1::{event_page, Cover};
    let (observations, _) = w.api.observing.as_ref().unwrap();
    let root = observations.known(request).expect("the intent").root;
    let cover = Cover {
        domain: library_tree::LIBRARY_DOMAIN.to_string(),
        root: Some(angzarr_embedded::v1::Uuid::from_bytes(
            root.try_into().expect("a uuid"),
        )),
        edition: None,
    };
    w.events(&cover)
        .await
        .into_iter()
        .filter_map(|page| match page.body {
            Some(event_page::Body::Event(any)) => {
                <library_tree::LibraryEvent as angzarr_embedded::Payload>::from_any(&any).ok()
            }
            _ => None,
        })
        .filter_map(|event| match event {
            library_tree::LibraryEvent::StepApplied(applied) => Some(applied),
            _ => None,
        })
        .collect()
}

/// A step's change is recorded as a revision after its operation and before the step is recorded
/// done: the revision adds the step's own paths, names the request, and lands on `StepApplied`.
#[tokio::test]
async fn test_a_step_is_recorded_as_a_revision_after_its_operation() {
    use crate::Calls;
    let w = super::harness::writing_versioned().await;
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789ab";
    w.api
        .update_config(config_set(id, false, ""))
        .await
        .unwrap();
    let vcs = w.versioned.as_ref().expect("versioned");
    let commits = vcs.commits.lock().unwrap().clone();
    assert_eq!(commits.len(), 1, "{commits:?}");
    assert_eq!(commits[0].1.request_id, id);
    assert_eq!(commits[0].1.paths, ["config.yaml"]);
    let log = w.operations.log.lock().unwrap().clone();
    assert!(
        log[0].contains(id) && log[1].starts_with("commit|"),
        "{log:?}"
    );
    let steps = applied(&w, id).await;
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].commit, "rev-1");
}

/// A daemon whose trees are under no version control records no revision: the step is done as it
/// always was.
#[tokio::test]
async fn test_a_step_records_no_revision_without_version_control() {
    use crate::Calls;
    let w = super::harness::writing().await;
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789ac";
    w.api
        .update_config(config_set(id, false, ""))
        .await
        .unwrap();
    let steps = applied(&w, id).await;
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].commit, "");
    assert_eq!(steps[0].revision_failed, "", "none failed: there is none");
}

/// A write that failed settles its intent: its request is failed, so a write of the same path
/// right after is not held back by it.
#[tokio::test]
async fn test_a_write_that_failed_does_not_hold_its_path_against_a_retry() {
    use crate::Calls;
    let w = super::harness::writing().await;
    let edited = b"schema_version: 9\nhand_edit: true\n".to_vec();
    w.edit_after_intent("config.yaml", &edited);
    let first = "7a1f3c52-0d4e-4b6a-9f10-0123456789c1";
    w.api
        .update_config(config_set(first, false, ""))
        .await
        .expect_err("the writer refuses it stale");
    // Judged on the content it reads, the retry may be stale; held back by the
    // failed intent it is not.
    let retried = w
        .api
        .update_config(config_set(
            "7a1f3c52-0d4e-4b6a-9f10-0123456789c2",
            false,
            "",
        ))
        .await;
    if let Err(crate::ApiError::Refused(refusal)) = retried {
        assert!(
            !refusal.refusal.type_url.ends_with("PathPending"),
            "{refusal:?}"
        );
    }
    let (observations, _) = w.api.observing.as_ref().unwrap();
    assert!(matches!(
        observations.known(first).unwrap().end,
        library_checkout::End::Failed
    ));
}

/// A write a daemon that is gone left pending (killed after its intent) does not hold its path:
/// the next daemon's write of it finds the intent held by another generation, has it superseded,
/// and goes on.
#[tokio::test]
async fn test_an_intent_a_gone_daemon_left_pending_is_superseded_by_the_next_write() {
    use crate::Calls;
    let mut w = super::harness::writing_killed_at("intended").await;
    let left = "7a1f3c52-0d4e-4b6a-9f10-0123456789d1";
    assert!(
        super::harness::dying(w.api.update_config(config_set(left, false, "")))
            .await
            .is_none(),
        "killed after the intent"
    );
    w.kill_at("");
    w.restart("generation-2").await;
    let answered = w
        .api
        .update_config(config_set(
            "7a1f3c52-0d4e-4b6a-9f10-0123456789d2",
            false,
            "",
        ))
        .await
        .expect("not held back by the intent a gone daemon left");
    assert_eq!(answered.applied, Some(true));
    let (observations, _) = w.api.observing.as_ref().unwrap();
    assert!(matches!(
        observations.known(left).unwrap().end,
        library_checkout::End::Superseded
    ));
}

/// The same request, retried after the daemon was killed, resumes its own intent: abandonment is
/// only for another request's.
#[tokio::test]
async fn test_a_retry_of_the_killed_request_itself_resumes_it() {
    use crate::Calls;
    let mut w = super::harness::writing_killed_at("intended").await;
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789d3";
    assert!(
        super::harness::dying(w.api.update_config(config_set(id, false, "")))
            .await
            .is_none()
    );
    w.kill_at("");
    w.restart("generation-2").await;
    let answered = w
        .api
        .update_config(config_set(id, false, ""))
        .await
        .expect("resumed");
    assert_eq!(answered.applied, Some(true));
}

/// A failure of the version control (a stale `index.lock`, a rebase under way, the tree's lock held)
/// is no failure of the write: its file was made, so the step is recorded done with no revision,
/// the write answers, and the daemon's log says what git could not do.
#[tokio::test]
async fn test_a_version_control_failure_does_not_fail_the_write() {
    use crate::Calls;
    let w = super::harness::writing_versioned_failing().await;
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789e1";
    let answered = w
        .api
        .update_config(config_set(id, false, ""))
        .await
        .expect("the write succeeds");
    assert_eq!(answered.applied, Some(true));
    let steps = applied(&w, id).await;
    assert_eq!(steps.len(), 1, "the step is recorded done");
    assert_eq!(steps[0].commit, "", "with no revision");
    assert_eq!(
        steps[0].revision_failed, "library-tree-no-such-resource",
        "and the code git failed with, which no tree under no version control has"
    );
    let said = w.said.lock().unwrap().clone();
    assert!(
        said.iter()
            .any(|line| line.contains(id) && line.contains("revision")),
        "{said:?}"
    );
    let (observations, _) = w.api.observing.as_ref().unwrap();
    assert!(matches!(
        observations.known(id).unwrap().end,
        library_checkout::End::Done
    ));
}

/// FORCED: the killed request's retry is resumed by the next daemon and is live there. Another
/// request of that daemon that meets it is refused `PathPending`, not handed the path by a decision
/// that its writer is gone, and the resumed request completes.
#[tokio::test]
async fn test_a_request_another_meets_while_it_is_resumed_is_refused_and_completes() {
    use crate::Calls;
    let mut w = super::harness::writing_killed_at("intended").await;
    let a = "7a1f3c52-0d4e-4b6a-9f10-0123456789f1";
    assert!(
        super::harness::dying(w.api.update_config(config_set(a, false, "")))
            .await
            .is_none()
    );
    w.restart("generation-2").await;
    // The retry is resumed, and the daemon dies again, its file staged and not yet renamed in.
    w.kill_at("staged");
    assert!(
        super::harness::dying(w.api.update_config(config_set(a, false, "")))
            .await
            .is_none()
    );
    w.kill_at("");
    let b = "7a1f3c52-0d4e-4b6a-9f10-0123456789f2";
    let refused = w
        .api
        .update_config(config_set(b, false, ""))
        .await
        .expect_err("a resumed request holds its path");
    let crate::ApiError::Refused(refusal) = refused else {
        panic!("not refused: {refused:?}")
    };
    assert!(
        refusal.refusal.type_url.ends_with("PathPending"),
        "{refusal:?}"
    );
    let (observations, _) = w.api.observing.as_ref().unwrap();
    assert!(matches!(
        observations.known(a).unwrap().end,
        library_checkout::End::Pending { .. }
    ));
    let answered = w
        .api
        .update_config(config_set(a, false, ""))
        .await
        .expect("the resumed request completes");
    assert_eq!(answered.applied, Some(true));
    let (observations, _) = w.api.observing.as_ref().unwrap();
    assert!(matches!(
        observations.known(a).unwrap().end,
        library_checkout::End::Done
    ));
}
