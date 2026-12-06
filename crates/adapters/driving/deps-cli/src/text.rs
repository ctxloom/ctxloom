//! The text forms: what each command prints for a person (Go's renderers,
//! line for line). What a bundle's author wrote goes through [`field`] first,
//! so it cannot drive the terminal.

use std::io::{self, Write};

use crate::pins::{new_pins_text, pin_changes_text};
use daemon_proto::v1::{
    self,
    dependency_check::{Selector, State as Check, UncheckedReason},
    pull_result::State as Pull,
    push_bundle_response::State as Push,
};
use presentation::{text, Catalog};

/// What a failed install asks of a person.
const INSTALL_FIX: &str =
    "check network/auth and retry (ctxloom deps pull), or drop the reference from its profile";

/// A value for a terminal: control characters shown as escapes.
pub fn field(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_control() {
                c.escape_default().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// A commit shortened to seven characters.
fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

/// The last segment of a resource name after `/<collection>/`, or the name.
pub fn id_in<'a>(name: &'a str, collection: &str) -> &'a str {
    name.rsplit_once(&format!("/{collection}/"))
        .map_or(name, |(_, id)| id)
}

/// `remote list`.
pub fn remote_list(out: &mut dyn Write, listing: &v1::ListRemotesResponse) -> io::Result<()> {
    if listing.remotes.is_empty() {
        writeln!(out, "No remotes configured.")?;
        writeln!(
            out,
            "Use 'ctxloom remote create <name> <url>' to add a remote."
        )?;
        return writeln!(
            out,
            "Use 'ctxloom remote discover' to find public repositories."
        );
    }
    writeln!(out, "Configured remotes:")?;
    for remote in &listing.remotes {
        let mark = if remote.default == Some(true) {
            " (default)"
        } else {
            ""
        };
        writeln!(
            out,
            "  {:<15} {}{mark}",
            id_in(&remote.name, "remotes"),
            remote.url
        )?;
    }
    Ok(())
}

/// `remote edit` of `asked`: the remote as the listing showed it `before`
/// (none: it was not listed) and as the answer names it.
pub fn remote_edit(
    out: &mut dyn Write,
    asked: &str,
    before: Option<&v1::Remote>,
    answered: &v1::UpdateRemoteResponse,
) -> io::Result<()> {
    let after = answered.remote.clone().unwrap_or_default();
    // The remote as it is named now (a rename's new name).
    let name = match id_in(&after.name, "remotes") {
        "" => asked,
        named => named,
    };
    if answered.changes.is_empty() {
        return writeln!(out, "remote {name:?} unchanged");
    }
    writeln!(
        out,
        "Edited remote {name:?} ({})",
        answered.changes.join(", ")
    )?;
    // A remote not listed has nothing to differ from.
    let before_name = if before.is_some() { asked } else { name };
    let before = before.unwrap_or(&after);
    if before_name != name {
        writeln!(out, "  name:  {before_name} \u{2192} {name}")?;
    }
    if before.url != after.url {
        writeln!(out, "  url:   {} \u{2192} {}", before.url, after.url)?;
    }
    if before.forge != after.forge {
        writeln!(
            out,
            "  forge: {} \u{2192} {}",
            forge_or_host(&before.forge),
            forge_or_host(&after.forge)
        )?;
    }
    if after.default == Some(true) {
        writeln!(out, "  the default remote followed the rename")?;
    }
    Ok(())
}

/// An empty forge as what it MEANS, so a cleared binding reads as a decision.
fn forge_or_host(label: &str) -> &str {
    if label.is_empty() {
        "(resolved from URL host)"
    } else {
        label
    }
}

/// `remote remove` of `asked`: the preview (what would go, and the command
/// that applies it) or the removal.
pub fn remote_remove(
    out: &mut dyn Write,
    asked: &str,
    answered: &v1::DeleteRemoteResponse,
) -> io::Result<()> {
    if answered.applied == Some(true) {
        let name = answered
            .remote
            .as_ref()
            .map_or(asked, |remote| id_in(&remote.name, "remotes"));
        return writeln!(out, "Removed remote '{name}'");
    }
    let target = answered.detail.first().map_or("", String::as_str);
    writeln!(out, "Would remove {target}.")?;
    writeln!(out)?;
    writeln!(out, "Nothing was removed. Re-run with --yes to apply:")?;
    writeln!(out, "  {}", answered.apply_command)
}

/// `remote show`.
pub fn remote_show(out: &mut dyn Write, browsed: &v1::BrowseRemoteResponse) -> io::Result<()> {
    let remote = id_in(&browsed.remote, "remotes");
    if browsed.items.is_empty() {
        return writeln!(out, "No bundles found in {remote}");
    }
    writeln!(out, "Bundles in {remote} ({}):\n", field(&browsed.url))?;
    for item in &browsed.items {
        writeln!(out, "  {}", field(&item.pull_reference))?;
    }
    writeln!(out)?;
    writeln!(
        out,
        "Use one: add its ref to a profile (ctxloom profile create/edit), then ctxloom deps pull"
    )
}

/// `deps list`.
pub fn deps_list(out: &mut dyn Write, listing: &v1::ListDependenciesResponse) -> io::Result<()> {
    if listing.dependencies.is_empty() {
        writeln!(out, "No dependencies installed.")?;
        return writeln!(
            out,
            "A profile that names a remote bundle gets one; run 'ctxloom deps pull' to install it."
        );
    }
    writeln!(out, "Installed dependencies:")?;
    for dep in &listing.dependencies {
        // A dependency from a registered remote by its bundle's ID and the
        // remote's; any other by its bundle's text.
        let (name, origin) = if dep.remote.is_empty() {
            (dep.bundle.as_str(), "")
        } else {
            (id_in(&dep.bundle, "bundles"), id_in(&dep.remote, "remotes"))
        };
        let origin = [origin, &dep.url, &dep.reference]
            .into_iter()
            .find(|text| !text.is_empty())
            .unwrap_or("");
        let mut marks = String::new();
        if !dep.constraint.is_empty() {
            marks.push_str(&format!("  ({})", field(&dep.constraint)));
        }
        if dep.held == Some(true) {
            marks.push_str("  [held]");
        }
        writeln!(
            out,
            "  {:<20} {:<10} {}{marks}",
            field(name),
            short(&dep.commit),
            field(origin)
        )?;
    }
    Ok(())
}

/// What a pull did with its references, counted from the rows.
struct Rows<'a> {
    total: usize,
    installed: usize,
    reinstalled: usize,
    skipped: usize,
    failed: Vec<&'a v1::PullResult>,
}

impl<'a> Rows<'a> {
    fn of(answered: &'a v1::PullDependenciesResponse) -> Rows<'a> {
        let mut rows = Rows {
            total: answered.results.len(),
            installed: 0,
            reinstalled: 0,
            skipped: 0,
            failed: Vec::new(),
        };
        for row in &answered.results {
            match Pull::try_from(row.state) {
                Ok(Pull::Installed) => rows.installed += 1,
                Ok(Pull::Reinstalled) => rows.reinstalled += 1,
                Ok(Pull::Failed) => rows.failed.push(row),
                _ => rows.skipped += 1,
            }
        }
        rows
    }
}

/// The references a pull could not install, as its failure names them.
pub fn pull_failures(answered: &v1::PullDependenciesResponse) -> Vec<&str> {
    Rows::of(answered)
        .failed
        .iter()
        .map(|row| row.reference.as_str())
        .collect()
}

/// `deps pull`.
pub fn pull(
    out: &mut dyn Write,
    answered: &v1::PullDependenciesResponse,
    catalog: &Catalog,
) -> io::Result<()> {
    if answered.results.is_empty() {
        writeln!(out, "No remote dependencies to pull.")?;
    } else {
        pull_summary(out, answered, catalog)?;
    }
    if let Some(reconcile) = &answered.reconciliation {
        reconciled(out, reconcile, catalog)?;
    }
    Ok(())
}

fn pull_summary(
    out: &mut dyn Write,
    answered: &v1::PullDependenciesResponse,
    catalog: &Catalog,
) -> io::Result<()> {
    let rows = Rows::of(answered);
    writeln!(out, "\nDependencies ({}):", rows.total)?;
    if rows.installed > 0 {
        writeln!(out, "  Installed: {}", rows.installed)?;
    }
    if rows.reinstalled > 0 {
        writeln!(out, "  Reinstalled at their pin: {}", rows.reinstalled)?;
    }
    if rows.skipped > 0 {
        writeln!(
            out,
            "  Skipped (kept at their locked commit): {}",
            rows.skipped
        )?;
        writeln!(
            out,
            "    Pull never moves an existing pin and does not ask upstream whether one could move."
        )?;
        writeln!(out, "    Run 'ctxloom deps check' to find out.")?;
    }
    for identity in &answered.removed_references {
        writeln!(
            out,
            "  Removed {} from the lockfile: nothing this project composes depends on it any more.",
            field(identity)
        )?;
    }
    for dir in &answered.pruned_checkouts {
        writeln!(
            out,
            "  Pruned the checkout at {}: the lockfile no longer names its bundle.",
            field(dir)
        )?;
    }
    if !rows.failed.is_empty() {
        writeln!(out, "  Failed: {}", rows.failed.len())?;
        for item in &rows.failed {
            writeln!(
                out,
                "    - {}: {}",
                field(&item.reference),
                field(&notice_words(item.error.as_ref(), catalog))
            )?;
            writeln!(out, "      fix: {INSTALL_FIX}")?;
        }
    }
    if answered.incomplete {
        let names: Vec<String> = answered
            .unreachable_profiles
            .iter()
            .map(|n| field(n))
            .collect();
        writeln!(
            out,
            "  Lock incomplete: could not reach {}; their previous lock entries were kept.",
            names.join(", ")
        )?;
    }
    constraint_changes(out, &answered.constraint_changes)?;
    write!(out, "{}", new_pins_text(&answered.changes))
}

/// A notice (an error as its code and args) in the catalog's words; an absent
/// one reads as the empty notice, as proto3 decodes it.
fn notice_words(notice: Option<&v1::Notice>, catalog: &Catalog) -> String {
    let report = library_api::deps_wire::api::report_of(&notice.cloned().unwrap_or_default());
    catalog.message(&report)
}

/// Pins kept at their commit though the manifest now asks for something else.
fn constraint_changes(out: &mut dyn Write, changes: &[v1::ConstraintChange]) -> io::Result<()> {
    let label = |expression: &str| {
        if expression.is_empty() {
            "the default branch".to_string()
        } else {
            expression.to_string()
        }
    };
    for change in changes {
        writeln!(
            out,
            "  {}: the manifest now asks for {}; the pin stays at {} (resolved from {}).",
            change.reference,
            label(&change.declared),
            short(&change.commit),
            label(&change.pinned)
        )?;
    }
    if !changes.is_empty() {
        writeln!(
            out,
            "  Only 'ctxloom deps upgrade' moves a pin: run it to see the change, then 'ctxloom deps upgrade --yes' to apply it."
        )?;
    }
    Ok(())
}

/// What the reconcile did, and what it could not do: both halves are
/// load-bearing, and neither substitutes for the other.
fn reconciled(out: &mut dyn Write, plan: &v1::Reconciliation, catalog: &Catalog) -> io::Result<()> {
    if !plan.gone_references.is_empty() {
        writeln!(
            out,
            "\nRemoved {} dependency(ies) no longer published by their remote:",
            plan.gone_references.len()
        )?;
        for reference in &plan.gone_references {
            writeln!(out, "  - {}", field(reference))?;
        }
        writeln!(
            out,
            "  Re-adding them upstream and pulling again restores them; nothing authored here was touched."
        )?;
    }
    for unchecked in &plan.unreachable_remotes {
        let place = if unchecked.url.is_empty() {
            "an unidentifiable repository".to_string()
        } else {
            field(&unchecked.url)
        };
        writeln!(
            out,
            "\n{place} could not be reached, so its dependencies were left exactly as they are ({}).",
            field(&notice_words(unchecked.reason.as_ref(), catalog))
        )?;
        for reference in &unchecked.references {
            writeln!(out, "  - kept: {}", field(reference))?;
        }
        writeln!(
            out,
            "  Nothing is removed on the strength of a remote that could not be read."
        )?;
    }
    Ok(())
}

/// `deps check`.
pub fn check(out: &mut dyn Write, answered: &v1::CheckDependenciesResponse) -> io::Result<()> {
    let in_state = |wanted: Check| {
        answered
            .checks
            .iter()
            .filter(move |check| check.state == wanted as i32)
    };
    let updates: Vec<&v1::DependencyCheck> = in_state(Check::Outdated).collect();
    let unchecked: Vec<&v1::DependencyCheck> = in_state(Check::Unchecked).collect();
    if answered.dependency_count == 0 {
        writeln!(out, "Nothing is installed, so there is nothing to check.")?;
        return writeln!(
            out,
            "Install this project's closure with: ctxloom deps pull"
        );
    }
    for row in unchecked
        .iter()
        .filter(|row| row.reason == UncheckedReason::NotRefreshed as i32)
    {
        writeln!(
            out,
            "  {}: not checked \u{2014} {} could not be fetched (see warning above)",
            field(&row.reference),
            field(&row.url)
        )?;
    }
    if answered.skipped_count > 0 {
        writeln!(
            out,
            "Skipped {} entries with empty SHA (run 'ctxloom deps pull' to clean up)\n",
            answered.skipped_count
        )?;
    }
    if updates.is_empty() {
        return if unchecked.is_empty() {
            writeln!(out, "All items are up to date!")
        } else {
            writeln!(
                out,
                "No updates found among the entries that could be checked \u{2014} {} entry(ies) could not be checked (see warnings above).",
                unchecked.len()
            )
        };
    }
    writeln!(
        out,
        "Found {} items with updates available:\n",
        updates.len()
    )?;
    writeln!(out, "Bundles:")?;
    for update in updates {
        writeln!(
            out,
            "  {}  ({})",
            field(&update.reference),
            selector_label(update)
        )?;
        writeln!(
            out,
            "    Current: {} \u{2192} Latest: {}",
            short(&update.commit),
            short(&update.latest_commit)
        )?;
    }
    writeln!(out, "\nRun 'ctxloom deps upgrade' to advance these pins.")
}

/// What an entry tracks, for the update listing.
fn selector_label(update: &v1::DependencyCheck) -> String {
    let requested = &update.constraint;
    let resolved = &update.resolved_version;
    match Selector::try_from(update.selector) {
        Ok(Selector::Branch) if requested.is_empty() => {
            "tracking branch default branch".to_string()
        }
        Ok(Selector::Branch) => format!("tracking branch {}", field(requested)),
        Ok(Selector::Version) if resolved.is_empty() => format!("range {}", field(requested)),
        Ok(Selector::Version) => format!("range {} \u{2192} {}", field(requested), field(resolved)),
        Ok(Selector::Sha) => "sha".to_string(),
        Ok(Selector::Tag) => "tag".to_string(),
        _ => String::new(),
    }
}

/// `deps check <reference>`.
pub fn check_reference(
    out: &mut dyn Write,
    answered: &v1::CheckDependenciesResponse,
) -> io::Result<()> {
    let checked = answered.checks.first().cloned().unwrap_or_default();
    let up_to_date = checked.state == Check::Current as i32;
    if checked.commit.is_empty() {
        writeln!(
            out,
            "{} not found in lockfile, checking latest version...",
            field(&checked.reference)
        )?;
    } else if up_to_date {
        writeln!(
            out,
            "{} is up to date (SHA: {})",
            field(&checked.reference),
            short(&checked.latest_commit)
        )?;
    } else {
        writeln!(out, "{} has update available:", field(&checked.reference))?;
        writeln!(out, "  Current: {}", short(&checked.commit))?;
        writeln!(out, "  Latest:  {}", short(&checked.latest_commit))?;
    }
    if !up_to_date {
        writeln!(out, "\nRun 'ctxloom deps upgrade' to advance it.")?;
    }
    Ok(())
}

/// `deps upgrade`: removals, each pin that moves with what it brings in, and
/// what to do next.
pub fn upgrade(out: &mut dyn Write, report: &v1::UpgradeDependenciesResponse) -> io::Result<()> {
    let applied = report.applied == Some(true);
    let verb = if applied { "Removed" } else { "Would remove" };
    for identity in &report.removed_references {
        writeln!(
            out,
            "{verb} {} from the lockfile: nothing this project composes depends on it any more.",
            field(identity)
        )?;
    }
    write!(out, "{}", pin_changes_text(&report.changes))?;
    if report.changes.is_empty() {
        nothing_moves(out, report)?;
    }
    let moves = report.changes.len();
    if applied && moves > 0 {
        writeln!(out, "Applied {moves} pin(s).")
    } else if !applied && moves + report.removed_references.len() > 0 {
        writeln!(
            out,
            "{moves} pin(s) would move. Re-run with --yes to apply."
        )
    } else {
        Ok(())
    }
}

/// The line for a round in which no pin moves; which depends on WHY.
fn nothing_moves(out: &mut dyn Write, report: &v1::UpgradeDependenciesResponse) -> io::Result<()> {
    if report.incomplete {
        writeln!(
            out,
            "No pins advanced among what could be resolved \u{2014} part of the dependency closure was unreachable this round (see warning above); re-run once it's reachable to get a complete picture."
        )
    } else if report.nothing_declared {
        writeln!(
            out,
            "Nothing to upgrade: no dependencies are declared here, so there was nothing to check and no lockfile was written."
        )?;
        writeln!(
            out,
            "  If you expected some, you are probably not in the project you meant: run 'ctxloom deps upgrade' from your project root."
        )?;
        writeln!(
            out,
            "  'ctxloom profile list' shows what this directory actually resolves, and 'ctxloom init' sets a new project up."
        )
    } else {
        writeln!(out, "Everything is up to date.")
    }
}

/// `deps hold` and `deps hold --undo`, from the Dependency the daemon
/// answers; none (a local bundle) says nothing, its notice does.
pub fn hold(
    out: &mut dyn Write,
    name: &str,
    dependency: Option<&daemon_proto::v1::Dependency>,
) -> io::Result<()> {
    match dependency.map(|dependency| dependency.held) {
        Some(Some(true)) => writeln!(out, "Held {name:?} at its locked SHA."),
        Some(_) => writeln!(
            out,
            "Released hold on {name:?}; the next 'ctxloom deps upgrade' may advance it."
        ),
        None => Ok(()),
    }
}

/// `remote discover`: the repositories as a table, and how to register one.
pub fn discovered(
    out: &mut dyn Write,
    found: &v1::DiscoverRemotesResponse,
    query: &str,
) -> io::Result<()> {
    if found.repositories.is_empty() {
        writeln!(out, "No ctxloom repositories found.")?;
        if !query.is_empty() {
            writeln!(out, "Try a different search term or remove the filter.")?;
        }
        return Ok(());
    }
    let names: Vec<String> = found
        .repositories
        .iter()
        .map(|repo| field(&format!("{}/{}", repo.owner, repo.repository)))
        .collect();
    let width = names
        .iter()
        .map(|name| text::width(name))
        .fold(text::width("Repository"), usize::max);
    let rule = |n: usize| "\u{2500}".repeat(n);
    writeln!(
        out,
        "  # \u{2502} Forge  \u{2502} {} \u{2502} Stars \u{2502} Description",
        text::pad("Repository", width)
    )?;
    writeln!(
        out,
        "{}\u{253c}{}\u{253c}{}\u{253c}{}\u{253c}{}",
        rule(4),
        rule(8),
        rule(width + 2),
        rule(7),
        rule(DESCRIPTION_CAP + 2)
    )?;
    for (at, (repo, name)) in found.repositories.iter().zip(&names).enumerate() {
        writeln!(
            out,
            "{:>3} \u{2502} {:<6} \u{2502} {} \u{2502} {:>5} \u{2502} {}",
            at + 1,
            "GitHub",
            text::pad(name, width),
            repo.star_count,
            field(&ellipsize(&repo.description, DESCRIPTION_CAP))
        )?;
    }
    writeln!(out)?;
    writeln!(out, "Add one with: ctxloom remote create <name> <url>")
}

/// The most bytes of a description the table shows.
const DESCRIPTION_CAP: usize = 35;

/// `text` within `max` bytes: cut at a character, with an ellipsis, where it
/// is longer (Go's `textutil.Ellipsize`). A limit too small for the ellipsis
/// cuts without one.
fn ellipsize(text: &str, max: usize) -> String {
    const MARK: &str = "\u{2026}";
    if text.len() <= max {
        return text.to_string();
    }
    if max <= MARK.len() {
        return text[..text.floor_char_boundary(max)].to_string();
    }
    let end = text.floor_char_boundary(max - MARK.len());
    format!("{}{MARK}", &text[..end])
}

/// `bundle push`.
pub fn pushed(out: &mut dyn Write, pushed: &v1::PushBundleResponse) -> io::Result<()> {
    if pushed.state == Push::PullRequestOpened as i32 {
        return writeln!(
            out,
            "Created pull request: {}",
            field(&pushed.pull_request_url)
        );
    }
    writeln!(
        out,
        "Pushed {} to {}",
        pushed.target_path,
        id_in(&pushed.remote, "remotes")
    )?;
    writeln!(out, "Commit: {}", short(&pushed.commit))
}

/// `bundle move`: to a remote, the bundle there (its remote by its ID) and
/// the commit it landed in; to a directory, where it went.
pub fn moved(out: &mut dyn Write, moved: &v1::MoveBundleResponse) -> io::Result<()> {
    match &moved.bundle {
        Some(bundle) => writeln!(
            out,
            "Moved {} -> {} (remote {}, commit {})",
            moved.source,
            moved.path,
            id_in(
                bundle.name.split("/bundles/").next().unwrap_or_default(),
                "remotes"
            ),
            short(&bundle.commit)
        ),
        None => writeln!(out, "Moved {} -> {}", moved.source, moved.path),
    }
}

#[cfg(test)]
#[path = "text.test.rs"]
mod tests;
