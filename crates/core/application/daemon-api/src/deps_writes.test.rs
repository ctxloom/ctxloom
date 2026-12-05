//! A pull's sequence and its kill points.

use super::*;

fn tree() -> library_tree::TreeName {
    library_tree::TreeName::home("brisk-copper-moth").expect("a tree")
}

fn installed(sha: &str) -> DepsTree {
    DepsTree {
        path: format!("cache/bundles/example.test/r/demo/{sha}"),
        files: vec![ctxloom_ports::Put::file("bundle.yaml", "version: 1\n")],
        identity: "ctxloom+git://example.test/r//bundles/demo".to_string(),
        sha: sha.to_string(),
        tree: format!("tree-{sha}"),
    }
}

// Step 10c U4 (protos.md §1.2): a pull is a new directory per tree (no
// entries: the cache is presence and identity), then the lock on the
// token it was planned against, then each tree it no longer keeps into
// the trash and the purge of its own slot, then each engine file, foreign,
// listed in the intent; every step under the pull's verb, on its tree.
#[test]
fn a_pull_is_its_trees_then_its_lock_then_what_it_takes_away_then_other_tools_files() {
    let evidence = evidence();
    let sequence = pull_sequence(
        &tree(),
        "deps pull",
        (
            &[installed("a1"), installed("b2")],
            Some(("lock-oid".to_string(), "lock-base".to_string())),
            &[(
                "cache/bundles/example.test/r/demo/old".to_string(),
                vec![library_tree::DirtyPath {
                    path: "cache/bundles/example.test/r/demo/old/bundle.yaml".to_string(),
                    oid: "old-oid".to_string(),
                }],
            )],
        ),
        &[("CLAUDE.md".to_string(), "claude-oid".to_string())],
        &evidence,
    );
    assert_eq!(sequence.verb, "deps pull");
    assert_eq!(sequence.name, tree().to_string());
    let kinds: Vec<&str> = sequence
        .steps
        .iter()
        .map(|step| {
            if step.create.is_some() {
                "create"
            } else if step.replace.as_ref().is_some_and(|r| r.foreign) {
                "foreign"
            } else if step.replace.is_some() {
                "replace"
            } else if step.trash.is_some() {
                "trash"
            } else if step.purge.is_some() {
                "purge"
            } else {
                "none"
            }
        })
        .collect();
    assert_eq!(
        kinds,
        ["create", "create", "replace", "trash", "purge", "foreign"]
    );
    let create = sequence.steps[1].create.as_ref().expect("a create");
    assert_eq!(create.path, "cache/bundles/example.test/r/demo/b2");
    assert!(create.entries.is_empty());
    let lock = sequence.steps[2].replace.as_ref().expect("the lock");
    assert_eq!(
        (
            lock.path.as_str(),
            lock.new_oid.as_str(),
            lock.base_oid.as_str()
        ),
        ("lock.yaml", "lock-oid", "lock-base")
    );
    let trash = sequence.steps[3].trash.as_ref().expect("a trash");
    assert_eq!(trash.bases.len(), 1, "the files the plan read in the tree");
    assert!(!trash.keep, "a sequence's own trash is not kept");
    let foreign = sequence.steps[5].replace.as_ref().expect("a foreign file");
    assert_eq!(foreign.path, "CLAUDE.md");
    assert_eq!(
        sequence.foreign,
        [ForeignFile {
            path: "CLAUDE.md".to_string(),
            new_oid: "claude-oid".to_string(),
        }]
    );
    for step in &sequence.steps {
        let verb = [
            step.create.as_ref().map(|c| c.verb.as_str()),
            step.replace.as_ref().map(|r| r.verb.as_str()),
            step.trash.as_ref().map(|t| t.verb.as_str()),
        ];
        assert!(verb.iter().flatten().all(|verb| *verb == "deps pull"));
    }
}

// A pull that takes nothing away purges nothing; one that writes no lock
// has no lock step.
#[test]
fn a_pull_with_nothing_to_take_away_has_no_purge_and_one_with_no_lock_no_lock_step() {
    let sequence = pull_sequence(
        &tree(),
        "deps upgrade",
        (&[installed("a1")], None, &[]),
        &[],
        &evidence(),
    );
    assert_eq!(sequence.steps.len(), 1);
    assert!(sequence.steps[0].create.is_some());
    assert!(sequence.foreign.is_empty());
}

// The kill points after a pull's trees (atomic_writes.feature's): the
// first tree's is `tree-installed`, the last's `trees-installed` too, so
// a pull of one tree reaches both.
#[test]
fn the_first_tree_and_the_last_are_each_a_kill_point() {
    assert_eq!(tree_points(0, 2), ["tree-installed"]);
    assert_eq!(tree_points(1, 2), ["trees-installed"]);
    assert_eq!(tree_points(0, 1), ["tree-installed", "trees-installed"]);
    assert!(tree_points(1, 3).is_empty());
}

/// Plans that remember what each write asked and plan nothing to write.
#[derive(Default)]
struct Asked(std::sync::Mutex<Vec<DepsAsk>>);

impl DepsPlans for std::sync::Arc<Asked> {
    fn plan(
        &self,
        _: (&str, &[(String, String)]),
        _: &client_args::Flags,
        _: &str,
        ask: &DepsAsk,
    ) -> Result<DepsPlanned, ApiError> {
        self.0.lock().unwrap().push(ask.clone());
        let answer = match ask {
            DepsAsk::Hold { held: true, .. } => DepsAnswer::Held(Default::default()),
            DepsAsk::Hold { held: false, .. } => DepsAnswer::Released(Default::default()),
            DepsAsk::Pull { .. } => DepsAnswer::Pulled(Default::default()),
            DepsAsk::Upgrade { .. } => DepsAnswer::Upgraded(Default::default()),
            DepsAsk::CreateRemote { .. } => DepsAnswer::Created(Default::default()),
            DepsAsk::EditRemote { .. } => DepsAnswer::Edited(Default::default()),
            DepsAsk::RemoveRemote { .. } => DepsAnswer::Removed(Default::default()),
            DepsAsk::DefaultRemote { .. } => DepsAnswer::Defaulted(Default::default()),
        };
        Ok(DepsPlanned {
            answer,
            registry: None,
            registry_base: String::new(),
            lock: None,
            lock_base: String::new(),
            installs: Vec::new(),
            removed: Vec::new(),
            foreign: Vec::new(),
        })
    }
}

/// Every directory is its own project's root.
struct Rooted;

impl crate::library_reads::Libraries for Rooted {
    fn root(&self, dir: &str, _: &[(String, String)]) -> Option<String> {
        Some(dir.to_string())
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

/// An API over a registered project whose deps plans are `asked`.
async fn deps_api(asked: &std::sync::Arc<Asked>) -> crate::server::tests::Fixture {
    use crate::server::tests::{observing, resolve, Gits, COMMIT};
    let mut f = crate::server::tests::fixture_folding(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    let gits = std::sync::Arc::new(Gits::default());
    let api = std::mem::replace(&mut f.api, crate::server::tests::fixture(vec![]).api);
    f.api = api
        .reading(std::sync::Arc::new(Rooted))
        .observing(observing(&f.world, &gits))
        .writing_deps(std::sync::Arc::new(std::sync::Arc::clone(asked)));
    f
}

fn the_caller() -> Option<v1::Caller> {
    Some(v1::Caller {
        cwd: crate::server::tests::ROOT.to_string(),
        ..v1::Caller::default()
    })
}

const PARENT: &str = "projects/calm-quiet-heron";

// `deps hold <ref>` and `deps hold <ref> --undo` are daemon writes: each asks
// the plan to set or clear the lock entry the person typed (a name or a
// reference, as typed), and a preview (`validate_only`) writes nothing.
#[tokio::test]
async fn a_hold_and_its_undo_ask_the_plan_for_the_typed_reference() {
    use crate::Calls;
    let asked = std::sync::Arc::new(Asked::default());
    let f = deps_api(&asked).await;
    let held = f
        .api
        .hold_dependency(v1::HoldDependencyRequest {
            parent: PARENT.to_string(),
            reference: "demo".to_string(),
            validate_only: true,
            caller: the_caller(),
            ..v1::HoldDependencyRequest::default()
        })
        .await
        .expect("a hold is served");
    let released = f
        .api
        .release_dependency(v1::ReleaseDependencyRequest {
            parent: PARENT.to_string(),
            reference: "demo".to_string(),
            validate_only: true,
            caller: the_caller(),
            ..v1::ReleaseDependencyRequest::default()
        })
        .await
        .expect("a release is served");
    assert_eq!(
        *asked.0.lock().unwrap(),
        [
            DepsAsk::Hold {
                reference: "demo".to_string(),
                held: true
            },
            DepsAsk::Hold {
                reference: "demo".to_string(),
                held: false
            },
        ]
    );
    assert_eq!((held.etag.as_str(), released.etag.as_str()), ("", ""));
}

// A remote edit writes the fields its mask names, as given (a forge
// cleared too), and with no mask each field the remote carries.
#[tokio::test]
async fn a_remote_edit_asks_the_fields_its_mask_names_or_all_it_carries() {
    use crate::Calls;
    let asked = std::sync::Arc::new(Asked::default());
    let f = deps_api(&asked).await;
    let remote = v1::Remote {
        name: format!("{PARENT}/remotes/origin"),
        url: "https://example.test/a.git".to_string(),
        forge: String::new(),
        ..<v1::Remote as Default>::default()
    };
    let masked = v1::UpdateRemoteRequest {
        remote: Some(remote.clone()),
        update_mask: Some(daemon_proto::google::protobuf::FieldMask {
            paths: vec!["forge".to_string()],
        }),
        new_remote_id: "ignored".to_string(),
        validate_only: true,
        caller: the_caller(),
        ..v1::UpdateRemoteRequest::default()
    };
    f.api.update_remote(masked).await.unwrap();
    let unmasked = v1::UpdateRemoteRequest {
        remote: Some(remote),
        new_remote_id: "renamed".to_string(),
        validate_only: true,
        caller: the_caller(),
        ..v1::UpdateRemoteRequest::default()
    };
    let answered = f.api.update_remote(unmasked).await.unwrap();
    assert_eq!(
        answered.etag,
        library_tree::etag_of(&[]),
        "the registry's etag rides the answer"
    );
    assert_eq!(
        *asked.0.lock().unwrap(),
        [
            DepsAsk::EditRemote {
                remote: "origin".to_string(),
                name: None,
                url: None,
                forge: Some(String::new()),
            },
            DepsAsk::EditRemote {
                remote: "origin".to_string(),
                name: Some("renamed".to_string()),
                url: Some("https://example.test/a.git".to_string()),
                forge: None,
            },
        ]
    );
}

// `remote default` names the remote by its id, none named clears the
// default; the registry's etag rides the answer.
#[tokio::test]
async fn a_default_remote_asks_its_id_or_none_and_answers_the_registrys_etag() {
    use crate::Calls;
    let asked = std::sync::Arc::new(Asked::default());
    let f = deps_api(&asked).await;
    let set = |remote: &str| v1::SetDefaultRemoteRequest {
        parent: PARENT.to_string(),
        remote: remote.to_string(),
        validate_only: true,
        caller: the_caller(),
        ..v1::SetDefaultRemoteRequest::default()
    };
    let named = f
        .api
        .set_default_remote(set(&format!("{PARENT}/remotes/origin")))
        .await
        .unwrap();
    assert_eq!(named.etag, library_tree::etag_of(&[]));
    f.api.set_default_remote(set("")).await.unwrap();
    assert_eq!(
        *asked.0.lock().unwrap(),
        [
            DepsAsk::DefaultRemote {
                name: Some("origin".to_string())
            },
            DepsAsk::DefaultRemote { name: None },
        ]
    );
}

// An upgrade names the dependency it moves, or none for them all, and is
// applied only when it is not a validate-only call.
#[tokio::test]
async fn an_upgrade_asks_its_reference_or_none_and_applies_unless_validating() {
    use crate::Calls;
    let asked = std::sync::Arc::new(Asked::default());
    let f = deps_api(&asked).await;
    let upgrade = |reference: &str, validate_only: bool| v1::UpgradeDependenciesRequest {
        parent: PARENT.to_string(),
        reference: reference.to_string(),
        validate_only,
        caller: the_caller(),
        ..v1::UpgradeDependenciesRequest::default()
    };
    f.api
        .upgrade_dependencies(upgrade("team/rules", true))
        .await
        .unwrap();
    f.api
        .upgrade_dependencies(upgrade("", false))
        .await
        .unwrap();
    assert_eq!(
        *asked.0.lock().unwrap(),
        [
            DepsAsk::Upgrade {
                reference: Some("team/rules".to_string()),
                apply: false
            },
            DepsAsk::Upgrade {
                reference: None,
                apply: true
            },
        ]
    );
}

// A remote removal applies unless it is a validate-only call, and answers
// the registry's etag; a pull asks its flags as given (the lock on by
// default) and yes unless validating.
#[tokio::test]
async fn a_remote_removal_and_a_pull_ask_what_their_requests_say() {
    use crate::Calls;
    let asked = std::sync::Arc::new(Asked::default());
    let f = deps_api(&asked).await;
    let removal = |validate_only: bool| v1::DeleteRemoteRequest {
        name: format!("{PARENT}/remotes/origin"),
        validate_only,
        caller: the_caller(),
        ..v1::DeleteRemoteRequest::default()
    };
    let previewed = f.api.delete_remote(removal(true)).await.unwrap();
    assert_eq!(previewed.etag, library_tree::etag_of(&[]));
    f.api.delete_remote(removal(false)).await.unwrap();
    let pull = |force: bool, lock: Option<bool>, validate_only: bool| v1::PullDependenciesRequest {
        parent: PARENT.to_string(),
        force,
        lock,
        validate_only,
        caller: the_caller(),
        ..v1::PullDependenciesRequest::default()
    };
    f.api
        .pull_dependencies(pull(true, None, true))
        .await
        .unwrap();
    f.api
        .pull_dependencies(pull(false, Some(false), false))
        .await
        .unwrap();
    assert_eq!(
        *asked.0.lock().unwrap(),
        [
            DepsAsk::RemoveRemote {
                name: "origin".to_string(),
                apply: false
            },
            DepsAsk::RemoveRemote {
                name: "origin".to_string(),
                apply: true
            },
            DepsAsk::Pull {
                force: true,
                lock: true,
                yes: false
            },
            DepsAsk::Pull {
                force: false,
                lock: false,
                yes: true
            },
        ]
    );
}
