//! A served write's answer read back as the view its text is drawn from
//! (step 10c U4, D10: the text is rendered from the message alone), line
//! for line as it printed the view the use case answered in process: a
//! pull, an upgrade, and the remotes' writes.

use daemon_proto::v1;
use deps_application::{
    Change, CheckReport, CheckedRef, Compat, ConstraintChangeView, Discovered, DiscoveredRepo,
    ExecDelta, ExecSpec, FailedItem, FileChange, ItemChange, Moved, PinChange, PullReport, Pushed,
    ReconcileView, RefreshFailure, SyncItem, UncheckedRemote, UncheckedRow, UpdateRow,
    UpgradeReport,
};

/// An item's kind as its view's word (`mcp`, as the pin disclosure says
/// it).
/// A wire notice back as the diagnostic it was (an absent one reads as the
/// empty notice, as proto3 decodes it).
fn report_of(notice: Option<&v1::Notice>) -> coded_diagnostic::Report {
    library_api::deps_wire::api::report_of(&notice.cloned().unwrap_or_default())
}

fn kind_word(kind: i32) -> &'static str {
    match v1::ItemKind::try_from(kind) {
        Ok(v1::ItemKind::Bundle) => "bundle",
        Ok(v1::ItemKind::Fragment) => "fragment",
        Ok(v1::ItemKind::Command) => "command",
        Ok(v1::ItemKind::Skill) => "skill",
        Ok(v1::ItemKind::McpServer) => "mcp",
        Ok(v1::ItemKind::Profile) => "profile",
        Ok(v1::ItemKind::Hook) => "hook",
        _ => "",
    }
}

fn change_of(change: i32) -> Change {
    match v1::ChangeKind::try_from(change) {
        Ok(v1::ChangeKind::Removed) => Change::Removed,
        Ok(v1::ChangeKind::Modified) => Change::Modified,
        _ => Change::Added,
    }
}

fn compat_of(compatibility: i32) -> Option<Compat> {
    use v1::pin_change::Compatibility;
    match Compatibility::try_from(compatibility) {
        Ok(Compatibility::Breaking) => Some(Compat::Breaking),
        Ok(Compatibility::Compatible) => Some(Compat::Compatible),
        Ok(Compatibility::Unknown) => Some(Compat::Unknown),
        _ => None,
    }
}

fn exec_of(spec: &v1::ExecSpec) -> ExecSpec {
    ExecSpec {
        command: spec.command.clone(),
        args: spec.args.clone(),
        env: spec.env.clone().into_iter().collect(),
        url: spec.url.clone(),
        headers: spec.headers.clone().into_iter().collect(),
    }
}

/// A pin's move (or first pin) as its view.
pub(crate) fn pin_change(change: &v1::PinChange) -> PinChange {
    PinChange {
        identity: change.reference.clone(),
        url: change.url.clone(),
        from_sha: change.old_commit.clone(),
        to_sha: change.new_commit.clone(),
        from_version: change.old_version.clone(),
        to_version: change.new_version.clone(),
        compat: compat_of(change.compatibility),
        items: change
            .items
            .iter()
            .map(|item| ItemChange {
                kind: kind_word(item.kind),
                name: item.item.clone(),
                change: change_of(item.change),
                exec: item.exec.as_ref().map(|delta| ExecDelta {
                    before: delta.old_spec.as_ref().map(exec_of),
                    after: delta.new_spec.as_ref().map(exec_of),
                }),
            })
            .collect(),
        files: change
            .files
            .iter()
            .map(|file| FileChange {
                path: file.path.clone(),
                change: change_of(file.change),
                diff: file.diff.clone(),
            })
            .collect(),
    }
}

/// A pull's answer as its report: each row by its state, the counts read
/// from the rows.
pub(crate) fn pulled(answered: &v1::PullDependenciesResponse) -> PullReport {
    use v1::pull_result::State;
    let mut synced = Vec::new();
    let mut skipped = Vec::new();
    let mut failed = Vec::new();
    let (mut installed, mut reinstalled) = (0, 0);
    for row in &answered.results {
        let kind = match kind_word(row.kind) {
            "" => "bundle",
            word => word,
        };
        let item = |status: &'static str| SyncItem {
            reference: row.reference.clone(),
            kind,
            status,
        };
        match State::try_from(row.state) {
            Ok(State::Installed) => {
                installed += 1;
                synced.push(item("installed"));
            }
            Ok(State::Reinstalled) => {
                reinstalled += 1;
                synced.push(item("reinstalled"));
            }
            Ok(State::Failed) => failed.push(FailedItem {
                reference: row.reference.clone(),
                kind,
                status: "failed",
                error: report_of(row.error.as_ref()),
            }),
            _ => skipped.push(item("skipped")),
        }
    }
    let total = answered.results.len() as u64;
    let errors = failed.len() as u64;
    PullReport {
        status: match (total, errors) {
            (0, _) => "empty",
            (_, 0) => "completed",
            _ => "completed_with_errors",
        },
        total,
        installed,
        reinstalled,
        errors,
        message: String::new(),
        synced,
        skipped,
        failed,
        removed: answered.removed_references.clone(),
        pruned_checkouts: answered.pruned_checkouts.clone(),
        incomplete: answered.incomplete,
        unreachable: answered.unreachable_profiles.clone(),
        constraint_changes: answered
            .constraint_changes
            .iter()
            .map(|change| ConstraintChangeView {
                identity: change.reference.clone(),
                pinned: change.pinned.clone(),
                declared: change.declared.clone(),
                sha: change.commit.clone(),
            })
            .collect(),
        changes: answered.changes.iter().map(pin_change).collect(),
        reconcile: answered.reconciliation.as_ref().map(|r| ReconcileView {
            gone: r.gone_references.clone(),
            unreachable: r
                .unreachable_remotes
                .iter()
                .map(|u| UncheckedRemote {
                    url: u.url.clone(),
                    reason: report_of(u.reason.as_ref()),
                    refs: u.references.clone(),
                })
                .collect(),
        }),
    }
}

/// An upgrade's answer as its report.
pub(crate) fn upgraded(answered: &v1::UpgradeDependenciesResponse) -> UpgradeReport {
    UpgradeReport {
        applied: answered.applied == Some(true),
        changes: answered.changes.iter().map(pin_change).collect(),
        incomplete: answered.incomplete,
        nothing_declared: answered.nothing_declared,
        removed: answered.removed_references.clone(),
    }
}

/// A remote's edit as its view: `asked`, the remote it edited, as the
/// listing showed it `before` (none, its after: a remote not listed), and
/// after as the answer names it.
pub(crate) fn edited(
    asked: &str,
    before: Option<deps_application::RemoteState>,
    answered: &v1::UpdateRemoteResponse,
) -> deps_application::EditedRemote {
    let remote = answered.remote.clone().unwrap_or_default();
    let after = deps_application::RemoteState {
        name: remote_id(&remote.name).to_string(),
        url: remote.url.clone(),
        forge: remote.forge.clone(),
    };
    let before = before.unwrap_or_else(|| after.clone());
    deps_application::EditedRemote {
        status: if answered.changes.is_empty() {
            "unchanged"
        } else {
            "edited"
        },
        // The remote as it is named now (a rename's new name).
        name: if after.name.is_empty() {
            asked.to_string()
        } else {
            after.name.clone()
        },
        before,
        after,
        changed: answered.changes.clone(),
        default_pointer_updated: remote.default == Some(true),
    }
}

/// A remote's removal as its view: the preview (what would go, and the
/// command that applies it) or the removal.
pub(crate) fn removed(
    asked: &str,
    answered: &v1::DeleteRemoteResponse,
) -> deps_application::RemoveResult {
    if answered.applied == Some(true) {
        let name = answered
            .remote
            .as_ref()
            .map_or(asked, |remote| remote_id(&remote.name));
        return deps_application::RemoveResult::Removed {
            status: "removed",
            name: name.to_string(),
        };
    }
    deps_application::RemoveResult::Preview {
        status: "preview",
        applied: false,
        target: answered.detail.first().cloned().unwrap_or_default(),
        apply: answered.apply_command.clone(),
    }
}

fn refresh_failures(failures: &[v1::RefreshFailure]) -> Vec<RefreshFailure> {
    failures
        .iter()
        .map(|failure| RefreshFailure {
            url: failure.url.clone(),
            error: report_of(failure.error.as_ref()),
        })
        .collect()
}

/// A whole `deps check` as its view: the entries outdated and the ones not
/// checked, each with its words, and the clones that could not be refreshed.
pub(crate) fn checked(answered: &v1::CheckDependenciesResponse) -> CheckReport {
    use v1::dependency_check::{Selector, State, UncheckedReason};
    let in_state = |wanted: State| {
        answered
            .checks
            .iter()
            .filter(move |check| check.state == wanted as i32)
    };
    CheckReport {
        entries: u64::from(answered.dependency_count),
        updates: in_state(State::Outdated)
            .map(|check| UpdateRow {
                reference: check.reference.clone(),
                kind: kind_word(check.kind),
                current_sha: check.commit.clone(),
                latest_sha: check.latest_commit.clone(),
                selector: match Selector::try_from(check.selector) {
                    Ok(Selector::Sha) => "sha",
                    Ok(Selector::Tag) => "tag",
                    Ok(Selector::Version) => "version",
                    Ok(Selector::Branch) => "branch",
                    _ => "",
                }
                .to_string(),
                requested: check.constraint.clone(),
                resolved: check.resolved_version.clone(),
            })
            .collect(),
        unchecked: in_state(State::Unchecked)
            .map(|check| UncheckedRow {
                reference: check.reference.clone(),
                url: check.url.clone(),
                constraint: check.constraint.clone(),
                reason: match UncheckedReason::try_from(check.reason) {
                    Ok(UncheckedReason::Unparseable) => "unparseable",
                    Ok(UncheckedReason::Unresolvable) => "unresolvable",
                    Ok(UncheckedReason::NotRefreshed) => "not_refreshed",
                    _ => "",
                },
                error: report_of(check.error.as_ref()),
            })
            .collect(),
        refresh_failures: refresh_failures(&answered.refresh_failures),
        skipped_empty: u64::from(answered.skipped_count),
    }
}

/// A `deps check <reference>` as its view: where the reference stands. The
/// lock identity is the daemon's (a hash in the Dependency's name), so it is
/// not read back.
pub(crate) fn checked_one(answered: &v1::CheckDependenciesResponse) -> CheckedRef {
    use v1::dependency_check::State;
    let check = answered.checks.first().cloned().unwrap_or_default();
    CheckedRef {
        reference: check.reference,
        identity: String::new(),
        in_lockfile: check.state != State::NotPinned as i32,
        current_sha: check.commit,
        latest_sha: check.latest_commit,
        up_to_date: check.state == State::Current as i32,
        refresh_failures: refresh_failures(&answered.refresh_failures),
    }
}

/// A `remote discover` as its view: each repository by its owner and name.
pub(crate) fn discovered(answered: &v1::DiscoverRemotesResponse) -> Discovered {
    let repositories: Vec<DiscoveredRepo> = answered
        .repositories
        .iter()
        .map(|repo| DiscoveredRepo {
            owner: repo.owner.clone(),
            name: repo.repository.clone(),
            description: repo.description.clone(),
            stars: u64::from(repo.star_count),
            url: repo.url.clone(),
            forge: match repo.forge.as_str() {
                "github" => "github",
                _ => "git",
            },
            add_command: repo.add_command.clone(),
        })
        .collect();
    Discovered {
        count: repositories.len() as u64,
        repositories,
        errors: Vec::new(),
    }
}

/// A `bundle push` as its view: the remote by its ID, what the push was and
/// where it landed.
pub(crate) fn pushed(answered: &v1::PushBundleResponse) -> Pushed {
    let opened = answered.state == v1::push_bundle_response::State::PullRequestOpened as i32;
    Pushed {
        status: if opened { "pr-created" } else { "pushed" },
        path: answered.path.clone(),
        remote: remote_id(&answered.remote).to_string(),
        target_path: answered.target_path.clone(),
        title: answered.title.clone(),
        create_pr: opened,
        size_bytes: answered.size_bytes,
        commit_sha: answered.commit.clone(),
        pr_url: answered.pull_request_url.clone(),
    }
}

/// A `bundle move` of the bundle `name` as its view: to a remote, the bundle
/// there (its remote by its ID) and the commit it landed in; to a directory,
/// where it went.
pub(crate) fn moved(name: &str, answered: &v1::MoveBundleResponse) -> Moved {
    let (dest_kind, remote, commit_sha) = match &answered.bundle {
        Some(bundle) => (
            "remote",
            remote_id(bundle.name.split("/bundles/").next().unwrap_or_default()).to_string(),
            bundle.commit.clone(),
        ),
        None => ("path", String::new(), String::new()),
    };
    Moved {
        status: "moved",
        name: name.to_string(),
        source: answered.source.clone(),
        dest_kind,
        dest: answered.path.clone(),
        remote,
        commit_sha,
    }
}

/// The last segment of a resource name after `/remotes/`, or the name.
pub(crate) fn remote_id(name: &str) -> &str {
    name.rsplit_once("/remotes/").map_or(name, |(_, id)| id)
}

#[cfg(test)]
#[path = "written.test.rs"]
mod tests;
