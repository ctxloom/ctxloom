//! A project (ruling K4: its id IS its harp): registered on first sight, rechecked on every
//! access, its root the last one seen.

#![allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]

use angzarr_embedded::markup::TypedRefusal;
use angzarr_embedded::testing::{block_on_ready, Harness, Samples};
use angzarr_embedded::v1::{Cover, FactOrigin, ReferenceBook};
use angzarr_embedded::{Kernel, OnRetryable, ReferenceBookExt, Registry, Rejected};

use sessions::{project_id_root, ProjectName, SessionName};

use crate::{
    ProjectAggregate, ProjectEvent, ProjectIdentityAdopted, ProjectRegistered, ProjectRejection,
    ProjectRootChanged, RegisterProject, PROJECTS_DOMAIN,
};

const PROJECT: &str = "calm-otter";
const NAME: &str = "calm";
const ROOT: &str = "/work/calm";
const COMMON: &str = "/work/calm/.git";
const COMMIT: &str = "1111111111111111111111111111111111111111";

/// The project aggregate as the kernel runs it: its generated adapter.
type ProjectAdapter = crate::adapters::Project<ProjectAggregate>;

/// The domain's rejection a refusal is, whole, by its typed refusal's type.
fn rejection(rejected: Rejected) -> ProjectRejection {
    let typed = rejected
        .rejection::<TypedRefusal>()
        .expect("a typed refusal");
    ProjectRejection::try_from(typed).expect("a refusal of this domain")
}

fn project() -> Harness<ProjectAdapter> {
    let mut registry = Registry::new();
    crate::register_project(&mut registry, ProjectAggregate::default).unwrap();
    let cover = Cover {
        aggregate: PROJECTS_DOMAIN.to_string(),
        root: Some(project_id_root(PROJECT)),
        edition: None,
    };
    Harness::new(registry, cover).with_samples(Samples::starting_at(100))
}

fn register(commit: &str) -> RegisterProject {
    RegisterProject {
        project_id: PROJECT.to_string(),
        root: ROOT.to_string(),
        git_common_dir: COMMON.to_string(),
        root_commit: commit.to_string(),
        name: NAME.to_string(),
    }
}

/// The first sight of a project registers it: its root, its VCS identity and a display-only name.
#[test]
fn a_project_is_registered_on_first_sight() {
    let mut project = project();
    let events = project.when(register(COMMIT)).result().unwrap();
    assert_eq!(
        events,
        [ProjectEvent::ProjectRegistered(ProjectRegistered {
            project_id: PROJECT.to_string(),
            root: ROOT.to_string(),
            git_common_dir: COMMON.to_string(),
            root_commit: COMMIT.to_string(),
            name: NAME.to_string(),
        })]
    );
    let state = project.state().state().clone();
    assert_eq!(
        (state.root.as_str(), state.git_common_dir.as_str()),
        (ROOT, COMMON)
    );
    assert_eq!(state.root_commit, COMMIT);
    assert_eq!(
        (state.project_id.as_str(), state.name.as_str()),
        (PROJECT, NAME)
    );
}

/// K4: the id IS the harp, so an id that is no harp is refused, coded, and nothing is recorded.
#[test]
fn a_project_whose_id_is_no_harp_is_refused() {
    let mut project = project();
    let bad = RegisterProject {
        project_id: "a/b".to_string(),
        ..register(COMMIT)
    };
    let rejected = rejection(project.when(bad).refused());
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&rejected),
        "projects-harp-invalid"
    );
    assert!(matches!(
        rejected,
        ProjectRejection::HarpInvalid { ref harp, .. } if harp == "a/b"
    ));
    assert!(project.pages().is_empty());
}

/// The name is for display only: it is not an address, so an empty one registers as well as any.
#[test]
fn a_project_registers_with_no_display_name() {
    let mut project = project();
    let events = project
        .when(RegisterProject {
            name: String::new(),
            ..register(COMMIT)
        })
        .result()
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(project.state().state().name, "");
    assert_eq!(project.state().state().project_id, PROJECT);
}

/// A recheck with the same identity from the same root records nothing.
#[test]
fn a_recheck_that_matches_records_nothing() {
    let mut project = project();
    project.when(register(COMMIT)).result().unwrap();
    let before = project.pages().len();
    assert!(project.when(register(COMMIT)).result().unwrap().is_empty());
    assert_eq!(project.pages().len(), before);
}

/// Unit 3: the project's root is the LAST root seen. A recheck from another root of the same
/// repository (a second clone, a worktree) records the move, and moving back records it again.
#[test]
fn the_root_is_the_last_root_seen() {
    let mut project = project();
    project.when(register(COMMIT)).result().unwrap();
    let elsewhere = RegisterProject {
        root: "/work/calm-wt".to_string(),
        ..register(COMMIT)
    };
    assert_eq!(
        project.when(elsewhere.clone()).result().unwrap(),
        [ProjectEvent::ProjectRootChanged(ProjectRootChanged {
            root: "/work/calm-wt".to_string(),
        })]
    );
    assert_eq!(project.state().state().root, "/work/calm-wt");
    assert!(
        project.when(elsewhere).result().unwrap().is_empty(),
        "the same root again records nothing"
    );
    assert_eq!(
        project.when(register(COMMIT)).result().unwrap().len(),
        1,
        "and back again is a change again"
    );
    assert_eq!(project.state().state().root, ROOT);
}

/// A changed root commit is another repository at the project's place:
/// refused, naming the registered project, recording nothing, its root unmoved.
#[test]
fn a_recheck_whose_root_commit_changed_is_refused_naming_the_project() {
    let mut project = project();
    project.when(register(COMMIT)).result().unwrap();
    let before = project.pages().len();
    let other = "2222222222222222222222222222222222222222";
    let elsewhere = RegisterProject {
        root: "/work/other".to_string(),
        ..register(other)
    };
    assert_eq!(
        rejection(project.when(elsewhere).refused()),
        ProjectRejection::IdentityChanged {
            project: "projects/calm-otter".to_string(),
            root: "/work/other".to_string(),
            registered_commit: COMMIT.to_string(),
            found_commit: other.to_string(),
        }
    );
    assert_eq!(project.pages().len(), before);
    assert_eq!(project.state().state().root, ROOT);
}

/// Outside git (an empty VCS identity, owner question): registered with
/// empty identity fields, and a later recheck with the same empties matches.
#[test]
fn a_project_outside_git_is_registered_with_an_empty_identity() {
    let mut project = project();
    let outside = RegisterProject {
        git_common_dir: String::new(),
        ..register("")
    };
    assert_eq!(project.when(outside.clone()).result().unwrap().len(), 1);
    assert!(project.when(outside).result().unwrap().is_empty());
    assert_eq!(project.state().state().root_commit, "");
}

/// Owner, 2026-11-12 (after step 5): a project registered outside git ADOPTS
/// the first VCS identity it is seen with, recorded as an event; the root it was seen from
/// is the last root seen, and the comparison is strict from then on.
#[test]
fn a_project_registered_outside_git_adopts_its_first_identity_then_is_strict() {
    let mut project = project();
    let outside = RegisterProject {
        git_common_dir: String::new(),
        ..register("")
    };
    project.when(outside.clone()).result().unwrap();
    let inside = RegisterProject {
        root: "/work/calm-wt".to_string(),
        ..register(COMMIT)
    };
    assert_eq!(
        project.when(inside.clone()).result().unwrap(),
        [ProjectEvent::ProjectIdentityAdopted(
            ProjectIdentityAdopted {
                project_id: PROJECT.to_string(),
                git_common_dir: COMMON.to_string(),
                root_commit: COMMIT.to_string(),
                root: "/work/calm-wt".to_string(),
            }
        )]
    );
    let state = project.state().state().clone();
    assert_eq!(
        (
            state.root.as_str(),
            state.git_common_dir.as_str(),
            state.root_commit.as_str()
        ),
        ("/work/calm-wt", COMMON, COMMIT),
        "the root is the last one seen"
    );
    let before = project.pages().len();
    assert!(project.when(inside).result().unwrap().is_empty());
    let other = "2222222222222222222222222222222222222222";
    for found in [other, ""] {
        let changed = RegisterProject {
            root: "/work/calm-wt".to_string(),
            git_common_dir: String::new(),
            ..register(found)
        };
        assert_eq!(
            rejection(project.when(changed).refused()),
            ProjectRejection::IdentityChanged {
                project: "projects/calm-otter".to_string(),
                root: "/work/calm-wt".to_string(),
                registered_commit: COMMIT.to_string(),
                found_commit: found.to_string(),
            },
            "strict after the adoption: {found:?}"
        );
    }
    assert_eq!(project.pages().len(), before, "and nothing recorded");
}

/// A git common dir with no root commit (a repository with no commit yet) is
/// no identity to adopt: it matches the empty one, recording nothing.
#[test]
fn a_repository_with_no_commit_yet_is_no_identity_to_adopt() {
    let mut project = project();
    project
        .when(RegisterProject {
            git_common_dir: String::new(),
            ..register("")
        })
        .result()
        .unwrap();
    assert!(project.when(register("")).result().unwrap().is_empty());
    assert_eq!(project.state().state().git_common_dir, "");
}

/// The roots (ruling K4): a project's stream is keyed by the root of its resource name, which
/// is not a session's.
#[test]
fn the_root_is_the_projects_name() {
    let id = uuid::Uuid::new_v5(
        &sessions::NAMESPACE,
        format!("projects/{PROJECT}").as_bytes(),
    );
    assert_eq!(project_id_root(PROJECT).value, id.as_bytes().to_vec());
    assert_eq!(
        project_id_root(PROJECT),
        ProjectName::new(PROJECT).unwrap().root()
    );
    assert_ne!(project_id_root(PROJECT), project_id_root("far-heron"));
    assert_ne!(
        project_id_root(PROJECT),
        SessionName::new(PROJECT, PROJECT).unwrap().root()
    );
}

/// The state round-trips through its wire message.
#[test]
fn the_project_state_round_trips_through_the_wire() {
    use crate::ProjectState;
    let project = ProjectState {
        project_id: PROJECT.to_string(),
        name: NAME.to_string(),
        root: ROOT.to_string(),
        git_common_dir: COMMON.to_string(),
        root_commit: COMMIT.to_string(),
        ..ProjectState::default()
    };
    let wire = projects_proto::state::v1::ProjectState::from(project.clone());
    assert_eq!(wire.project_id, PROJECT);
    assert_eq!(wire.name, NAME);
    assert_eq!(
        (
            wire.root.as_str(),
            wire.git_common_dir.as_str(),
            wire.root_commit.as_str()
        ),
        (ROOT, COMMON, COMMIT)
    );
    assert_eq!(ProjectState::try_from(wire).unwrap(), project);
}

/// Record `fact` on the project under the external id `id`, as the
/// application does. What it recorded.
fn record<F: angzarr_embedded::markup::DomainMessage>(
    project: &mut Harness<ProjectAdapter>,
    fact: &F,
    id: &str,
) -> usize {
    let book = ReferenceBook::fact(
        project.cover().clone(),
        angzarr_embedded::Any::from_msg(&fact.to_wire()).unwrap(),
        FactOrigin {
            external_id: id.to_string(),
            description: String::new(),
        },
    );
    let sampled = Samples::starting_at(100_000).next_sample();
    let kernel = Kernel::new(project.registry()).on_retryable(OnRetryable {
        max_retries: 0,
        ..OnRetryable::default()
    });
    match block_on_ready(kernel.record::<ProjectAdapter, _>(project.store(), book, &sampled))
        .expect("a fact is never refused")
    {
        angzarr_embedded::Handled::Applied(recorded) => {
            recorded.books().iter().map(|book| book.pages.len()).sum()
        }
        _ => 0,
    }
}

/// Record a seal key seen, as the application does: a fact keyed by project,
/// key and whether it is current. What it recorded.
fn key_seen(project: &mut Harness<ProjectAdapter>, key_id: &str, current: bool) -> usize {
    let fact = crate::RecordSealKeySeen {
        key_id: key_id.to_string(),
        fingerprint: format!("fp-{key_id}"),
        current,
    };
    record(
        project,
        &fact,
        &format!("sealkey:{PROJECT}:{key_id}:{current}"),
    )
}

/// Owner 2026-11-27: the project's stream holds the ids of its seal keys and
/// which is current, never a key; a key seen again, or the current one told
/// again, records nothing.
#[test]
fn a_seal_key_seen_is_recorded_once_and_moves_the_current_one() {
    let mut project = project();
    assert_eq!(key_seen(&mut project, "k-1", true), 1, "a first key");
    assert_eq!(key_seen(&mut project, "k-1", true), 0, "told again");
    assert_eq!(key_seen(&mut project, "k-0", false), 1, "an earlier key");
    assert_eq!(key_seen(&mut project, "k-0", false), 0, "told again");
    assert_eq!(key_seen(&mut project, "k-0", true), 1, "made current");
    let held = project.state();
    let state = held.state();
    assert_eq!(state.current_seal_key, "k-0");
    assert_eq!(state.seal_keys.len(), 2);
    assert_eq!(state.seal_keys["k-1"], "fp-k-1");
}

/// A snapshot of the project resumes as the project the fold made.
#[test]
fn a_project_restored_from_its_snapshot_is_the_project_the_fold_made() {
    let mut project = project();
    project.when(register(COMMIT)).result().unwrap();
    let folded = project.state();
    assert_eq!(folded.state().project_id, PROJECT);
    let anchor = crate::domain::Project::snapshot(&folded.0)
        .expect("a registered project offers a snapshot");
    let mut restored = ProjectAggregate::default();
    crate::domain::Project::restore(&mut restored, anchor).unwrap();
    assert_eq!(restored.state(), folded.state());
}
