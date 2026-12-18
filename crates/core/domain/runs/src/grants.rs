//! A run asking for more than its footprint (D-scope, design 5): the
//! `RequestGrant` command holds the grant as an ask of the run, answered with
//! `AnswerRunAsk` as every ask is, and an allow extends the run's footprint
//! (`GrantExtended`), which the gate folds. The aggregate itself never reads a
//! grant to refuse work: the gate judges library commands against it.

use crate::options::{ALLOW_ONCE, DENY};
use crate::{
    ApprovalOption, Footprint, Grant, GrantAccess, GrantExtended, OptionKind, RequestGrant,
    RunAskSettled, RunAskSettledOutcome, RunAsked, RunRejection, RunState, TreeGrant,
};

/// How long a grant ask waits for its answer, in seconds, before its alarm
/// expires it.
pub const GRANT_ASK_SECONDS: u32 = 600;

/// The tool name a grant ask is listed under.
pub const GRANT_TOOL: &str = "ctxloom:grant";

/// `path` as a plain relative path, or none: no empty component, no `.`, no
/// `..`, no absolute path, no backslash, no NUL. A directory keeps its
/// trailing `/`. Lexical only: a symlink is the station's to refuse.
pub fn normalised(path: &str) -> Option<String> {
    if path.is_empty() || path.starts_with('/') || path.contains(['\\', '\0']) {
        return None;
    }
    let body = path.strip_suffix('/').unwrap_or(path);
    let plain = body
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..");
    plain.then(|| path.to_string())
}

/// Whether the run's runner is in a container, whose mounts were fixed at its
/// launch.
fn in_container(state: &RunState) -> bool {
    state.runner_started.as_ref().is_some_and(|started| {
        isolation_axes::Runtime::CONTAINER_WORDS.contains(&started.runtime.as_str())
    })
}

/// Why `grant` names nothing a gate could judge, if it does not.
fn malformed(grant: &TreeGrant) -> Option<&'static str> {
    if grant.tree.is_empty() {
        return Some("no tree");
    }
    let write = grant.access == GrantAccess::Write;
    if grant.paths.is_empty() {
        return Some("no path");
    }
    if grant.paths.iter().any(|path| normalised(path).is_none()) {
        return Some("a path that is not plain and relative");
    }
    (write && grant.ops.is_empty()).then_some("a write with no operation")
}

fn option(id: &str, kind: OptionKind) -> ApprovalOption {
    ApprovalOption {
        id: id.to_string(),
        kind,
        label: String::new(),
        rule: String::new(),
        engine_option_id: String::new(),
    }
}

/// The ask a request records: none when its request id is held already (a
/// resend is the same ask); refused on an ended run, for a grant no gate could
/// judge, and for a home-tree write of a container runner.
pub(crate) fn decide_request(
    state: &RunState,
    live: bool,
    request: RequestGrant,
) -> Result<Option<RunAsked>, RunRejection> {
    if !live {
        return Err(RunRejection::Ended);
    }
    let asked = request.grant.clone();
    let want = &asked.want;
    if let Some(why) = malformed(want) {
        return Err(RunRejection::GrantMalformed {
            why: why.to_string(),
        });
    }
    if state.ask(&request.request_id).is_some() {
        return Ok(None);
    }
    let home_write = want.access == GrantAccess::Write
        && library_tree::kind_of(&want.tree) == library_tree::TreeKind::Home;
    if home_write && in_container(state) {
        return Err(RunRejection::NeedsRelaunch {
            tree: want.tree.clone(),
        });
    }
    let session = crate::Requester {
        project_id: String::new(),
        session: state.session.clone(),
    };
    Ok(Some(RunAsked {
        ask_id: format!("grant-{}", request.request_id),
        request_id: request.request_id,
        engine: request.engine,
        root: session.clone(),
        tool_name: GRANT_TOOL.to_string(),
        input_excerpt: asked.reason.clone(),
        input_bytes: asked.reason.len() as u64,
        input_sha256: String::new(),
        timeout_seconds: GRANT_ASK_SECONDS,
        options: vec![
            option(ALLOW_ONCE, OptionKind::AllowOnce),
            option(DENY, OptionKind::RejectOnce),
        ],
        name: String::new(),
        child_name: String::new(),
        root_name: String::new(),
        child: session,
        grant: Some(asked),
    }))
}

/// The footprint's extension an answer makes: the ask's grant, when it was
/// answered with an allow.
pub(crate) fn extended_by(state: &RunState, settled: &RunAskSettled) -> Option<GrantExtended> {
    let RunAskSettledOutcome::Answered(answered) = &settled.outcome else {
        return None;
    };
    let grant = state.ask(&settled.request_id)?.grant.as_ref()?.want.clone();
    let allowed = matches!(
        answered.kind,
        OptionKind::AllowOnce | OptionKind::AllowSession | OptionKind::AllowAlways
    );
    allowed.then(|| GrantExtended {
        request_id: settled.request_id.clone(),
        grant: TreeGrant {
            origin: format!("ask:{}", settled.request_id),
            ..grant
        },
    })
}

/// Fold an extension into the run's footprint.
pub(crate) fn fold_extended(state: &mut RunState, extended: &GrantExtended) {
    state
        .grant
        .get_or_insert_with(Grant::default)
        .footprint
        .get_or_insert_with(Footprint::default)
        .trees
        .push(extended.grant.clone());
}

#[cfg(test)]
#[path = "grants.test.rs"]
mod tests;
