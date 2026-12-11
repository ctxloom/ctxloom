//! `ListWorktrees`: a project's scratch worktrees, classified in the
//! project's own directory with the caller's environment, removing nothing.

use std::sync::{Arc, Mutex};

use daemon_proto::v1;
use isolation_application::{IsolationError, Report, Row, Verdict, WorktreeUse};

use crate::server::tests::{fixture_folding, PROJECT, ROOT};
use crate::{ApiError, Calls, Scratches};

const HARP: &str = "ended-amber-owl";
const PARENT: &str = "projects/calm-quiet-heron";

/// What the worktrees were asked: the directory, the project id, whether the
/// caller's environment came with it, and the session's harp.
type Asked = (String, String, bool, Option<String>);

/// A project whose worktrees are one reapable and one spared, and which
/// knows only [`HARP`].
#[derive(Default)]
struct Checkouts(Mutex<Vec<Asked>>);

struct Listing {
    asked: Arc<Checkouts>,
    dir: String,
    id: String,
    env: bool,
}

impl WorktreeUse for Listing {
    fn worktrees(&mut self, harp: Option<&str>, apply: bool) -> Result<Report, IsolationError> {
        assert!(!apply, "a listing removes nothing");
        self.asked.0.lock().unwrap().push((
            self.dir.clone(),
            self.id.clone(),
            self.env,
            harp.map(str::to_string),
        ));
        if let Some(harp) = harp.filter(|harp| *harp != HARP) {
            return Err(IsolationError::NoSession {
                harp: harp.to_string(),
            });
        }
        let row = |n: usize, verdict| Row {
            harp: HARP.to_string(),
            worktree: format!("ctxloom-wt-{n}"),
            path: format!("{ROOT}/.ctxloom/work/ctxloom-wt-{n}"),
            owner_state: "dead",
            verdict,
            reason: String::new(),
        };
        Ok(Report {
            worktrees: vec![row(0, Verdict::Reapable), row(1, Verdict::Spared)],
            reaped: 0,
            spared: 1,
            skipped: 0,
            applied: false,
        })
    }
}

impl Scratches for Arc<Checkouts> {
    fn worktrees(
        &self,
        project_dir: &str,
        project_id: &str,
        env: &[(String, String)],
    ) -> Box<dyn WorktreeUse + Send> {
        Box::new(Listing {
            asked: Arc::clone(self),
            dir: project_dir.to_string(),
            id: project_id.to_string(),
            env: env.iter().any(|(name, _)| name == "GIT_TRACE"),
        })
    }
}

async fn served() -> (crate::server::tests::Fixture, Arc<Checkouts>) {
    let f = fixture_folding(vec!["calm-quiet-heron"]);
    f.api
        .resolve_project(v1::ResolveProjectRequest {
            caller: Some(v1::Caller {
                cwd: ROOT.to_string(),
                ..v1::Caller::default()
            }),
            project_id: PROJECT.to_string(),
            root: ROOT.to_string(),
            ..v1::ResolveProjectRequest::default()
        })
        .await
        .unwrap();
    f.mint(HARP).await;
    f.catch_up().await;
    let checkouts = Arc::new(Checkouts::default());
    (f, checkouts)
}

fn list(parent: &str, session: &str) -> v1::ListWorktreesRequest {
    v1::ListWorktreesRequest {
        parent: parent.to_string(),
        session: session.to_string(),
        caller: Some(v1::Caller {
            env: Some(v1::EnvVars {
                vars: vec![v1::EnvVar {
                    name: "GIT_TRACE".to_string(),
                    value: "0".to_string(),
                }],
            }),
            ..v1::Caller::default()
        }),
        ..v1::ListWorktreesRequest::default()
    }
}

/// `session worktrees`: every session's scratch worktrees of the project, each
/// with its owner's state and the verdict a reap would give it, classified in
/// the project's directory with the caller's environment; nothing is removed.
#[tokio::test]
async fn a_project_lists_its_scratch_worktrees_classified() {
    let (f, checkouts) = served().await;
    let api = f
        .api
        .scratching(Arc::new(Arc::clone(&checkouts)) as Arc<dyn Scratches>);
    let listed = api.list_worktrees(list(PARENT, "")).await.unwrap();
    let verdicts: Vec<(&str, &str, &str)> = listed
        .worktrees
        .iter()
        .map(|w| (w.harp.as_str(), w.owner_state.as_str(), w.verdict.as_str()))
        .collect();
    assert_eq!(
        verdicts,
        [(HARP, "dead", "reapable"), (HARP, "dead", "spared")]
    );
    assert_eq!(
        *checkouts.0.lock().unwrap(),
        [(ROOT.to_string(), PROJECT.to_string(), true, None)]
    );
}

/// `session worktrees --session <harp>` names the session; one the project does
/// not know is refused with the isolation use case's own code.
#[tokio::test]
async fn one_session_is_listed_and_an_unknown_one_is_refused() {
    let (f, checkouts) = served().await;
    let api = f
        .api
        .scratching(Arc::new(Arc::clone(&checkouts)) as Arc<dyn Scratches>);
    api.list_worktrees(list(PARENT, HARP)).await.unwrap();
    assert_eq!(
        checkouts.0.lock().unwrap()[0].3.as_deref(),
        Some(HARP),
        "the session is the use case's filter"
    );
    let refused = api
        .list_worktrees(list(PARENT, "no-such-harp"))
        .await
        .unwrap_err();
    let ApiError::Diagnosed { code, .. } = refused else {
        panic!("{refused:?}")
    };
    assert_eq!(
        code,
        coded_diagnostic::Diagnostic::code(&IsolationError::NoSession {
            harp: String::new(),
        })
    );
}

/// A project no session was ever recorded in has no scratch worktree; no git
/// is run for it.
#[tokio::test]
async fn a_project_with_no_session_lists_nothing() {
    let (f, checkouts) = served().await;
    let api = f
        .api
        .scratching(Arc::new(Arc::clone(&checkouts)) as Arc<dyn Scratches>);
    let listed = api
        .list_worktrees(list("projects/some-other-project", ""))
        .await
        .unwrap();
    assert!(listed.worktrees.is_empty());
    assert!(checkouts.0.lock().unwrap().is_empty());
}

/// A daemon wired with no scratch worktrees fails the listing, naming why; it
/// never answers an empty one.
#[tokio::test]
async fn a_daemon_with_no_scratches_fails_the_listing() {
    let (f, _) = served().await;
    let failed = f.api.list_worktrees(list(PARENT, "")).await.unwrap_err();
    assert!(matches!(failed, ApiError::Failed { .. }), "{failed:?}");
}
