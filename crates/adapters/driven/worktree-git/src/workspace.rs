//! The adapter.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Kind, Perms};
use isolation_ports::{
    Checkout, Failure, PlacedFile, Removal, Request, Safety, Scratch, Standing, Workspaces,
};
use os::Mode;
use process_env::EnvSnapshot;

use crate::error::WorktreeError;
use crate::git::{Git, GitError};

/// The header of the block of ctxloom's per-agent config patterns in the
/// repository's shared `info/exclude` (Go: `gitignore.WorktreeComment`).
pub const EXCLUDE_HEADER: &str =
    "# ctxloom per-agent worktree config (isolation; NEVER merge back)";

/// The ref namespace every per-agent branch lives under.
const BRANCH_PREFIX: &str = "ctxloom/";

/// An agent id as one path segment: anything outside `[A-Za-z0-9_.-]` becomes
/// `-`, the ends are trimmed of separators, and an empty result is `agent`.
pub fn sanitize(agent: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for c in agent.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    let trimmed = out.trim_matches(|c| matches!(c, '-' | '.' | '_'));
    if trimmed.is_empty() {
        "agent".to_string()
    } else {
        trimmed.to_string()
    }
}

/// The checkout directory's name for an agent: the agent, as one path
/// segment. It lives in its session's checkouts directory, so the session
/// is the directory above it.
pub fn checkout_name(agent: &str) -> String {
    sanitize(agent)
}

/// The branch a checkout is on: `ctxloom/<harp>/<agent>`, its session's (the
/// directory above it) and its agent's (its name), so two sessions of one
/// agent never share one (F1: git refuses a branch another worktree has
/// checked out). A pure function of the path, so whoever holds the checkout
/// can name the branch with no side table.
pub fn branch_of(checkout: &str) -> String {
    let path = Path::new(checkout);
    let segment = |p: Option<&Path>| {
        p.and_then(Path::file_name)
            .map(|n| sanitize(&n.to_string_lossy()))
            .unwrap_or_default()
    };
    let agent = segment(Some(path));
    let harp = segment(path.parent());
    format!("{BRANCH_PREFIX}{harp}/{agent}")
}

/// Workspaces of one project's sessions.
pub struct GitWorkspaces {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    project_id: String,
    worktrees: Option<PathBuf>,
    git: Git,
}

impl GitWorkspaces {
    /// The sessions of project `project_id` in the ctxloom home `home`
    /// ([`session_ports::session_dir`]), their checkouts under `worktrees` (`isolation_ports::worktrees_root`;
    /// none where there is no project, and then there are none), over the
    /// git run in `env`'s environment.
    pub fn new(
        fs: Arc<dyn Fs>,
        home: impl Into<PathBuf>,
        project_id: impl Into<String>,
        worktrees: Option<PathBuf>,
        env: Arc<EnvSnapshot>,
    ) -> GitWorkspaces {
        GitWorkspaces {
            home: home.into(),
            project_id: project_id.into(),
            worktrees,
            git: Git::on(Arc::clone(&fs), env),
            fs,
        }
    }

    /// The same workspaces over another git: a program, and how long each of
    /// its invocations has before it is killed.
    pub fn with_git(self, git: Git) -> GitWorkspaces {
        GitWorkspaces { git, ..self }
    }
}

/// One entry of `git worktree list --porcelain`.
pub(crate) struct Listed {
    pub(crate) path: PathBuf,
    /// The short branch name; none when detached.
    pub(crate) branch: Option<String>,
}

pub(crate) fn worktree_list(git: &Git, repo: &Path) -> Result<Vec<Listed>, GitError> {
    Ok(parse_worktree_list(
        &git.run(repo, &["worktree", "list", "--porcelain"])?,
    ))
}

/// How a placed file is written: one that says it is executable (a skill's
/// declared script) 0755, as an install writes it; any other as a new file
/// is, or keeping the mode of one already there.
fn perms(executable: bool) -> Perms {
    if executable {
        Perms::Exact(Mode::from_bits(0o755))
    } else {
        Perms::KeepOr(Mode::FILE)
    }
}

/// The entries of `git worktree list --porcelain`'s output. Each path is
/// git's spelling (on Windows `C:/a/b`, forward slashes), so it is only ever
/// compared as a [`Path`], which on Windows reads `/` and `\` alike, never
/// as text.
fn parse_worktree_list(out: &str) -> Vec<Listed> {
    let mut listed = Vec::new();
    for block in out.split("\n\n") {
        let mut path = None;
        let mut branch = None;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(PathBuf::from(p));
            } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                branch = Some(b.to_string());
            }
        }
        if let Some(path) = path {
            listed.push(Listed { path, branch });
        }
    }
    listed
}

/// Whether two paths name the same directory: equal, or both resolvable and
/// equal once resolved (a symlinked temp dir or home).
pub(crate) fn same_path(fs: &dyn Fs, a: &Path, b: &Path) -> bool {
    a == b || matches!((fs.canonicalize(a), fs.canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// Whether `dir` is in a repository a worktree can be added to: inside a work
/// tree, or in a bare repository (git answers `false` to the first question
/// there, yet `worktree add` works from it, and a bare `.git` beside its
/// linked worktrees is a common layout). A git that hangs says nothing either
/// way, so a timeout is an error and not "no".
pub(crate) fn is_repo(git: &Git, dir: &Path) -> Result<bool, WorktreeError> {
    match git.run(
        dir,
        &["rev-parse", "--is-inside-work-tree", "--is-bare-repository"],
    ) {
        Ok(out) => Ok(out.lines().any(|answer| answer.trim() == "true")),
        Err(e) => e.diagnostic().map_or(Ok(false), Err),
    }
}

/// The repository's common git directory, absolute.
fn common_dir(fs: &dyn Fs, git: &Git, dir: &Path) -> Result<PathBuf, GitError> {
    let out = git.run(dir, &["rev-parse", "--git-common-dir"])?;
    let path = PathBuf::from(out.trim());
    let path = if path.is_absolute() {
        path
    } else {
        dir.join(path)
    };
    Ok(fs.canonicalize(&path).unwrap_or(path))
}

/// Go's `unsafeToRemove`: uncommitted changes, ignored files, or a state git
/// would not answer for. An unreadable state is never read as safe.
fn unsafe_to_remove(git: &Git, dir: &Path) -> Safety {
    match git.run(dir, &["--no-optional-locks", "status", "--porcelain"]) {
        Ok(out) if out.trim().is_empty() => {}
        _ => {
            return Safety::Unsafe("has uncommitted changes (or unknown state)".to_string());
        }
    }
    match git.run(dir, &["status", "--porcelain", "--ignored=matching"]) {
        Ok(out) if !out.lines().any(|l| l.starts_with("!!")) => Safety::Clean,
        _ => Safety::Unsafe("holds gitignored/excluded files (or unknown state)".to_string()),
    }
}

fn branch_exists(git: &Git, repo: &Path, branch: &str) -> bool {
    git.run(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_ok()
}

/// Create the checkout: re-enter the branch an earlier run left, or carve it
/// from the project's HEAD.
fn add_checkout(git: &Git, project: &Path, path: &Path, branch: &str) -> Result<(), GitError> {
    let shown = path.display().to_string();
    if branch_exists(git, project, branch) {
        git.run(project, &["worktree", "add", &shown, branch])
    } else {
        git.run(project, &["worktree", "add", "-b", branch, &shown, "HEAD"])
    }
    .map(drop)
}

/// Go's `reuseExistingCheckout`: whether the agent's path is its own earlier
/// checkout (registered on the agent's branch), to be re-entered; anything
/// else there is a refusal.
fn reuse(
    fs: &dyn Fs,
    git: &Git,
    project: &Path,
    path: &Path,
    branch: &str,
) -> Result<bool, WorktreeError> {
    if !fs.exists(path).unwrap_or(false) {
        return Ok(false);
    }
    let refuse = |why: String| WorktreeError::Unadoptable {
        path: path.display().to_string(),
        branch: branch.to_string(),
        why,
    };
    let listed = worktree_list(git, project).map_err(|e| {
        e.diagnostic()
            .unwrap_or_else(|| refuse(format!("git worktree list failed: {e}")))
    })?;
    match listed.iter().find(|w| same_path(fs, &w.path, path)) {
        Some(w) if w.branch.as_deref() == Some(branch) => Ok(true),
        Some(w) => Err(refuse(format!(
            "it is registered on branch {}",
            w.branch.as_deref().unwrap_or("(detached)")
        ))),
        None => Err(refuse(
            "it is not a registered git worktree of the project".to_string(),
        )),
    }
}

/// Hide the per-agent config from the project's git status: the block of
/// patterns in the shared common-dir `info/exclude`, appended where missing
/// (idempotent, and shared-safe among concurrent agents). Best-effort.
fn exclude_config(fs: &dyn Fs, git: &Git, project: &Path, patterns: &[String]) {
    let Ok(common) = common_dir(fs, git, project) else {
        return;
    };
    let info = common.join("info");
    let file = info.join("exclude");
    let existing = fs.read_to_string(&file).unwrap_or_default();
    let held: Vec<&str> = existing.lines().map(str::trim).collect();
    let missing: Vec<&String> = patterns
        .iter()
        .filter(|p| !held.contains(&p.as_str()))
        .collect();
    if missing.is_empty() {
        return;
    }
    let mut text = existing.clone();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    if !held.contains(&EXCLUDE_HEADER) {
        text.push_str(EXCLUDE_HEADER);
        text.push('\n');
    }
    for pattern in missing {
        text.push_str(pattern);
        text.push('\n');
    }
    if fs.create_dir_all(&info, Mode::from_bits(0o755)).is_ok() {
        let _ = fs.write_atomic(&file, text.as_bytes(), Perms::KeepOr(Mode::FILE));
    }
}

/// Where the repository TRACKS a config path the run will overwrite, set the
/// skip-worktree bit, so it cannot merge back. Best-effort.
fn skip_tracked(git: &Git, checkout: &Path, patterns: &[String]) {
    if patterns.is_empty() {
        return;
    }
    let mut args = vec!["ls-files", "-z", "--"];
    args.extend(patterns.iter().map(String::as_str));
    let Ok(out) = git.run(checkout, &args) else {
        return;
    };
    for file in out.split('\0').filter(|f| !f.is_empty()) {
        // A git that hangs once would hang on every file.
        if let Err(GitError::TimedOut { .. }) =
            git.run(checkout, &["update-index", "--skip-worktree", file])
        {
            return;
        }
    }
}

/// The checkouts directly under a session's checkouts directory (every
/// directory there: the tree is ctxloom's). A missing one is none; any other
/// failure to read it is an error.
fn checkouts_in(fs: &dyn Fs, work: &Path, harp: &str) -> Result<Vec<Scratch>, Failure> {
    let entries = match fs.read_dir(work) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(Box::new(WorktreeError::Unreadable {
                path: work.display().to_string(),
                why: e.to_string(),
            }))
        }
    };
    let mut found: Vec<Scratch> = entries
        .into_iter()
        .filter(|e| e.kind == Kind::Dir)
        .map(|e| Scratch {
            harp: harp.to_string(),
            path: work.join(&e.name).display().to_string(),
        })
        .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

/// Whether `rel` is a path inside a directory: relative, and climbing
/// nowhere.
fn plainly_inside(rel: &str) -> bool {
    let path = Path::new(rel);
    !rel.is_empty()
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Whether `harp` is one path segment that could name a session.
fn is_name(harp: &str) -> bool {
    !harp.is_empty() && harp != "." && harp != ".." && !harp.contains(['/', '\\'])
}

/// Remove a nested or target worktree through git, never forced.
fn remove_one(git: &Git, repo: &Path, path: &Path) -> Result<(), GitError> {
    git.run(repo, &["worktree", "remove", &path.display().to_string()])
        .map(drop)
}

/// A merged branch holds nothing the repository does not, and left behind
/// every agent run adds one; an unmerged one holds commits nothing else has
/// and is kept. Any doubt keeps it.
// `git branch -d` itself refuses an unmerged branch, so the listing check is a
// second guard whose removal changes nothing observable.
#[cfg_attr(test, mutants::skip)]
fn delete_merged_branch(git: &Git, repo: &Path, branch: &str) {
    let merged = git.run(
        repo,
        &["branch", "--merged", "HEAD", "--format=%(refname:short)"],
    );
    if merged.is_ok_and(|out| out.lines().any(|l| l.trim() == branch)) {
        let _ = git.run(repo, &["branch", "-d", branch]);
    }
}

/// The worktrees strictly under `target`, deepest first.
fn nested_under(fs: &dyn Fs, listed: &[Listed], target: &Path) -> Vec<PathBuf> {
    let mut prefixes = vec![target.to_path_buf()];
    if let Ok(resolved) = fs.canonicalize(target) {
        if resolved != target {
            prefixes.push(resolved);
        }
    }
    let mut nested: Vec<PathBuf> = listed
        .iter()
        .map(|w| w.path.clone())
        .filter(|p| {
            prefixes
                .iter()
                .any(|prefix| p != prefix && p.starts_with(prefix))
        })
        .collect();
    nested.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    nested
}

fn unavailable(request: &Request, why: String) -> Failure {
    Box::new(isolation_ports::WorktreeUnavailable {
        project: request.project_dir.clone(),
        why,
    })
}

impl Workspaces for GitWorkspaces {
    fn prepare(&self, request: &Request) -> Result<Checkout, Failure> {
        let git = &self.git;
        let project = Path::new(&request.project_dir);
        if !is_repo(git, project).map_err(|e| Box::new(e) as Failure)? {
            return Err(unavailable(
                request,
                "it is not a git repository".to_string(),
            ));
        }
        let path = Path::new(&request.work_dir).join(checkout_name(&request.agent));
        let branch = branch_of(&path.display().to_string());
        let path = path.as_path();
        let reused =
            reuse(&*self.fs, git, project, path, &branch).map_err(|e| Box::new(e) as Failure)?;
        if !reused {
            if let Err(why) = add_checkout(git, project, path, &branch) {
                if let Some(timed_out) = why.diagnostic() {
                    return Err(Box::new(timed_out));
                }
                return Err(unavailable(request, format!("worktree add: {why}")));
            }
        }
        exclude_config(&*self.fs, git, project, &request.artifact_patterns);
        skip_tracked(git, path, &request.artifact_patterns);
        // The resolved path, as the engine will know its working directory
        // (macOS's `/var` is `/private/var`; claude keys its trust by it).
        let path = self
            .fs
            .canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf());
        Ok(Checkout {
            path: path.display().to_string(),
            branch,
            repo_dir: request.project_dir.clone(),
            reused,
        })
    }

    fn place_files(&self, checkout: &str, files: &[PlacedFile]) -> Result<(), Failure> {
        let root = Path::new(checkout);
        for PlacedFile { rel, .. } in files {
            if !plainly_inside(rel) {
                return Err(Box::new(WorktreeError::Unreadable {
                    path: root.join(rel).display().to_string(),
                    why: "not a path inside the checkout".to_string(),
                }));
            }
        }
        for PlacedFile {
            rel,
            bytes,
            executable,
        } in files
        {
            let path = root.join(rel);
            let failed = |e: std::io::Error| -> Failure {
                Box::new(WorktreeError::Unreadable {
                    path: path.display().to_string(),
                    why: e.to_string(),
                })
            };
            if let Some(parent) = path.parent() {
                self.fs
                    .create_dir_all(parent, Mode::from_bits(0o755))
                    .map_err(failed)?;
            }
            self.fs
                .write_atomic(&path, bytes, perms(*executable))
                .map_err(failed)?;
        }
        Ok(())
    }

    fn remove_files(&self, checkout: &str, rels: &[String]) {
        let root = Path::new(checkout);
        for rel in rels.iter().filter(|rel| plainly_inside(rel)) {
            let _ = self.fs.remove_file(&root.join(rel));
            // A directory left empty is gone too: git lists an empty one an
            // exclude matches as ignored, which would keep the checkout.
            let mut dir = Path::new(rel).parent();
            while let Some(at) = dir.filter(|d| !d.as_os_str().is_empty()) {
                let path = root.join(at);
                // `remove_dir` takes only a directory that is empty at the
                // instant of the removal (a listing before it could be stale);
                // a missing or refilled one is left, and so is everything
                // above it.
                if self.fs.remove_dir(&path).is_err() {
                    break;
                }
                dir = at.parent();
            }
        }
    }

    fn session_known(&self, harp: &str) -> Result<bool, Failure> {
        if !is_name(harp) {
            return Ok(false);
        }
        let is =
            |path: &Path, kind: Kind| self.fs.metadata(path).is_ok_and(|meta| meta.kind == kind);
        Ok(is(
            &session_ports::session_dir(&self.home, &self.project_id, harp),
            Kind::Dir,
        ) || self
            .worktrees
            .as_ref()
            .is_some_and(|root| is(&root.join(harp), Kind::Dir)))
    }

    fn scratch(&self, harp: Option<&str>) -> Result<Vec<Scratch>, Failure> {
        let Some(root) = &self.worktrees else {
            return Ok(Vec::new());
        };
        if let Some(harp) = harp {
            if !is_name(harp) {
                return Ok(Vec::new());
            }
            return checkouts_in(&*self.fs, &root.join(harp), harp);
        }
        let Ok(entries) = self.fs.read_dir(root) else {
            return Ok(Vec::new());
        };
        let mut all = Vec::new();
        for entry in entries {
            if entry.kind != Kind::Dir {
                continue;
            }
            let name = entry.name.to_string_lossy().into_owned();
            // A session whose checkouts directory cannot be read has nothing
            // to sweep; only a single-session question reports it.
            if let Ok(found) = checkouts_in(&*self.fs, &root.join(&name), &name) {
                all.extend(found);
            }
        }
        all.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(all)
    }

    fn inspect(&self, path: &str) -> Standing {
        let (git, dir) = (&self.git, Path::new(path));
        match common_dir(&*self.fs, git, dir) {
            Err(why) => Standing::Unresolved(why.to_string()),
            Ok(common) => Standing::Resolved {
                repo_dir: common
                    .parent()
                    .map_or_else(|| common.clone(), Path::to_path_buf)
                    .display()
                    .to_string(),
                safety: unsafe_to_remove(git, dir),
            },
        }
    }

    fn remove(&self, repo_dir: &str, path: &str) -> Removal {
        let (git, repo, target) = (&self.git, Path::new(repo_dir), Path::new(path));
        let listed = match worktree_list(git, repo) {
            Ok(listed) => listed,
            Err(why) => {
                return Removal::Left(format!(
                    "cannot list worktrees; left in place to avoid destroying nested work: {why}"
                ))
            }
        };
        for inner in nested_under(&*self.fs, &listed, target) {
            if let Safety::Unsafe(why) = unsafe_to_remove(git, &inner) {
                return Removal::Left(format!(
                    "nested worktree {} {why}; left in place to preserve it",
                    inner.display()
                ));
            }
            if let Err(why) = remove_one(git, repo, &inner) {
                return Removal::Left(format!(
                    "cannot remove nested worktree {}: {why}",
                    inner.display()
                ));
            }
        }
        if let Safety::Unsafe(why) = unsafe_to_remove(git, target) {
            return Removal::Left(format!("it {why}; left in place to preserve WIP"));
        }
        if let Err(why) = remove_one(git, repo, target) {
            return Removal::Left(format!("cannot remove it: {why}"));
        }
        // `git worktree remove` dropped this checkout's own record. Never a
        // `git worktree prune`: it judges every worktree of the repository and
        // deletes the record of each whose directory this process cannot see
        // (a container that mounts only the project), the user's other work
        // cut off from the repository.
        delete_merged_branch(git, repo, &branch_of(path));
        if self.fs.exists(target).unwrap_or(false) {
            Removal::Left("it is still on disk after git removed it".to_string())
        } else {
            Removal::Removed
        }
    }
}

#[cfg(test)]
#[path = "workspace.test.rs"]
mod tests;

#[cfg(test)]
#[path = "workspace_refill.test.rs"]
mod refill_tests;
