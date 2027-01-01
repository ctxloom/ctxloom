//! Bringing in what an agent in a container committed (ISO-WORK-001 to 004): a second box reads the box's repository and writes a
//! bundle on its output, which is read as a stream, looked at by its first lines, fetched with every check of git's on into a throwaway
//! repository of ctxloom's own (the quarantine), and only from there into the project. Git outside never runs in the box's repository,
//! and what does not pass leaves nothing in the project.
//!
//! The agent's own branch goes first and alone, against the last commit that was brought in (and no more than that: what the project
//! has otherwise is no measure for a branch that was moved). Then, in a second bundle, the rest: other branches that are new or moved,
//! a commit that HEAD alone is on, and the stash entry; a tag is only named.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use container_ports::{ContainerRuntime, Cut, StreamBox, LABEL_OWNER};
use file_system::{Fs, Open, Perms};
use git_cli::{Failure, Invocation, Runner};
use os::LockKind;
use os::Mode;
use tree_ports::WorkerSite;

use super::repository::{BoxRepository, REFS_AS_FILES};
use crate::tell::visible;

/// How much a second box may write, how long it has, and how long each git step of the bring-in has.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub bytes: u64,
    pub second_box: Duration,
    pub git: Duration,
    /// The count of the paths of a tree that is to be spread over the tree outside: how long it has, and how many bytes of paths it may
    /// list beyond what the request's base tree (the project's own) lists.
    pub tree_within: Duration,
    pub tree_margin: usize,
    /// The address space that each git of the bring-in that reads what the box wrote may take. Measured with git 2.47: a blob of 500 MB
    /// comes in with a project of 200 MB of packs in under 600 MB (a change of such a blob holds the old and the new one, so twice that, not measured); a delta that expands
    /// into gigabytes from a few kilobytes, which no setting of git's bounds, is ended by the hold.
    pub memory: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            bytes: 1 << 30,
            second_box: Duration::from_secs(60),
            git: Duration::from_secs(120),
            tree_within: Duration::from_secs(20),
            tree_margin: 32 << 20,
            memory: 2 << 30,
        }
    }
}

/// What came of a bring-in: what the person is told, and why the repository has to stay if it does.
#[derive(Debug, Default)]
pub(crate) struct Brought {
    pub lines: Vec<String>,
    pub stays: Option<String>,
    /// An operation of the box was left half done (a rebase): its tree is kept, whatever else it shows.
    pub half_done: bool,
}

/// What a second box does, as the shell of the image runs it (`sh -c SCRIPT sh MODE REPOSITORY BRANCH LAST`): it names where the
/// branch stands on its error output, and writes one bundle on its output, or none when nothing is new. Everything that comes from the
/// repository is data for it: a name is never put into a command line of the shell, only handed to git. `own` brings the branch, against
/// the last commit that was brought in. `others` is given the refs of the start on its input, and brings every branch that is new or
/// moved, the stash and a detached HEAD; a tag is named on the error output and not put in the bundle.
pub(crate) const SCRIPT: &str = r#"
t=$(mktemp -d) || exit 2
export GIT_DIR="$2" HOME="$t" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
mode=$1; branch=$3; last=$4
note() { printf 'ctxloom: %s\n' "$*" >&2; }
for d in rebase-merge rebase-apply; do
  if [ -e "$GIT_DIR/$d" ]; then note half rebase; break; fi
done
case "$mode" in
own)
  tip=$(git rev-parse --verify --quiet "refs/heads/$branch^{commit}") || { note no-branch; exit 0; }
  note "tip $tip"
  n=$(git rev-list --count "$tip" --not "$last") || exit 2
  [ "$n" = 0 ] && exit 0
  exec git bundle create - "refs/heads/$branch" --not "$last"
  ;;
others)
  cat > "$t/start"
  git for-each-ref --format='%(objectname) %(refname)' refs/heads refs/tags refs/stash > "$t/now" || exit 2
  grep -vxFf "$t/start" "$t/now" > "$t/changed"
  # What is to be brought is named anew in a repository of its own that only borrows: a branch, a stash entry or HEAD by what it
  # peels to, so that the bundle holds commits and no other kind of object, whatever the box made its refs point at.
  o="$t/o"
  GIT_DEFAULT_REF_FORMAT=files git init -q --bare --template= --object-format="$(git rev-parse --show-object-format)" "$o" || exit 2
  printf '%s\n' "$GIT_DIR/objects" > "$o/objects/info/alternates"
  refs=""
  add() {
    c=$(git rev-parse --verify --quiet "$2^{commit}") || { note "skip $1"; return; }
    git --git-dir="$o" update-ref "$1" "$c" && refs="$refs $1"
  }
  while read -r id name; do
    case "$name" in
      "refs/heads/$branch") ;;
      refs/heads/*) add "refs/b/${name#refs/heads/}" "$id" ;;
      refs/tags/*) note "tag ${name#refs/tags/}" ;;
    esac
  done < "$t/changed"
  n=0
  seen=" "
  for id in $(git rev-list -g refs/stash 2>/dev/null | tac); do
    add "refs/s/$(printf %04d "$n")" "$id"
    seen="$seen$id "
    n=$((n + 1))
  done
  # The ref itself is the newest entry, whatever its log names (the box can take the log away or write another one).
  if git rev-parse --verify --quiet refs/stash >/dev/null; then
    top=$(git rev-parse --verify --quiet "refs/stash^{commit}") || top=""
    case "$seen" in *" $top "*) ;; *) add "refs/s/$(printf %04d "$n")" refs/stash ;; esac
  fi
  git symbolic-ref --quiet HEAD >/dev/null || add refs/h "$(git rev-parse HEAD)"
  [ -n "$refs" ] || exit 0
  cut -d' ' -f1 "$t/start" > "$t/not"
  n=$(git --git-dir="$o" rev-list --count $refs --not "$last" $(cat "$t/not")) || exit 2
  [ "$n" = 0 ] && exit 0
  exec git --git-dir="$o" bundle create - $refs --not "$last" $(cat "$t/not")
  ;;
*) exit 2 ;;
esac
"#;

/// How much of a bundle is read to look at its head.
const HEAD_MAX: usize = 1 << 20;
/// How many names of the box's own are told, at most.
const NAMES_MAX: usize = 50;
/// How many other branches are brought in, at most.
const OTHERS_MAX: usize = 100;
/// How long after it wrote the word that it was moving a bring-in of ours makes the lock of the index: a moment. A lock that is much
/// later than that was made by another.
const LOCK_AFTER_MARK: Duration = Duration::from_secs(120);
/// How many bytes of names of the request's base tree are read to measure it, at most.
const BASE_TREE_MAX: usize = 256 << 20;
/// How long one name of the box's own may be in a line.
const NAME_MAX: usize = 200;

/// One bring-in: what it needs of the machine and of the request.
pub(crate) struct Bring<'a> {
    pub fs: &'a Arc<dyn Fs>,
    /// The runner of the machine's git: it is made contained here, and limited.
    pub git: &'a Runner,
    pub runtime: &'a dyn ContainerRuntime,
    /// The id of the image of the agent's box, which the second box is made from.
    pub image: &'a str,
    pub owner: &'a str,
    pub site: &'a WorkerSite,
    pub repository: &'a BoxRepository,
    /// The tree's top: what was not committed lies there.
    pub folder: &'a Path,
    pub branch: &'a str,
    pub base: &'a str,
    pub limits: Limits,
}

/// What a second box said on its error output, as far as it is understood.
#[derive(Debug, Default)]
struct Report {
    tip: Option<String>,
    tags: Vec<String>,
    /// What the box named that is no commit: skipped in the box.
    skipped: Vec<String>,
    half_done: bool,
}

/// The head of a bundle: what it names, read by eye before git is asked.
#[derive(Debug)]
struct Head {
    refs: Vec<(String, String)>,
}

impl Bring<'_> {
    /// What the end of a request and the next start do: under the repository's lock (one bring-in of a repository at a time), bring in
    /// what the box committed, and when all of it came in, let the repository and the ref of ours go. Nothing where there is no
    /// repository. The ref goes first: a kill between the two leaves a repository that the next start brings in again, and nothing is
    /// lost by that.
    pub(crate) fn bring_and_settle(&self) -> Brought {
        // What an earlier start began to take away is only taken away: all that it held was in the project before that began, and what
        // is left of it is no repository to read.
        let deleting = self
            .fs
            .symlink_metadata(&self.repository.delete_mark())
            .is_ok();
        if deleting || !self.repository.exists(self.fs) {
            // What an earlier start could not take away is tried again: the record is there, and nothing is left to bring in.
            let mut brought = Brought::default();
            if deleting
                || self
                    .fs
                    .symlink_metadata(&self.repository.dir().join("record.json"))
                    .is_ok()
            {
                self.take_away(&mut brought);
            }
            return brought;
        }
        let lock = match self.lock() {
            Ok(lock) => lock,
            Err(why) => {
                return Brought {
                    stays: Some(why),
                    ..Brought::default()
                }
            }
        };
        let mut brought = self.run();
        if brought.stays.is_none() {
            self.take_away(&mut brought);
        }
        drop(lock);
        brought
    }

    /// The repository goes. What is in the project is in it whatever comes of that: a deleting that failed is said as that, with the
    /// directory named, and the record stays so that the next start tries it again.
    fn take_away(&self, brought: &mut Brought) {
        if let Some(why) = self.settle() {
            brought.lines.push(visible(
                &format!(
                    "all that it committed is in the project; only its repository could not be taken away, and stays in {}: {why}; the next start tries again",
                    self.repository.dir().display()
                ),
                2000,
            ));
        }
    }

    /// The lock of this repository, taken without waiting.
    fn lock(&self) -> Result<std::fs::File, String> {
        let at = self.repository.dir().join("bring.lock");
        let file = self
            .fs
            .open(&at, Open::Create(Mode::PRIVATE_FILE))
            .map_err(|e| format!("{}: {e}", at.display()))?;
        match self.fs.os().try_lock(&file, LockKind::Exclusive) {
            Ok(true) => Ok(file),
            Ok(false) => Err("another command is bringing it in".to_owned()),
            Err(e) => Err(format!("{}: {e}", at.display())),
        }
    }

    /// The refs of ours go, and the repository with them: what was brought in is on the branch. The word is why the repository could not be
    /// taken away, if it could not; its record is then made again, for the next start.
    fn settle(&self) -> Option<String> {
        for name in [
            BoxRepository::in_ref(self.site),
            BoxRepository::at_ref(self.site),
        ] {
            let _ = self.git_text(&self.site.orchestrator_dir, &["update-ref", "-d", &name]);
        }
        let mark = self.repository.delete_mark();
        // Where the word cannot be written (the directory of the boxes cannot be written to) the taking away cannot be done either, and
        // says so in its own error below.
        let _ = self.fs.write_atomic(&mark, b"", Perms::Exact(Mode::FILE));
        let gone = self
            .fs
            .real_path(self.repository.dir())
            .and_then(|real| super::remove_tree::remove_tree(&real));
        let Err(e) = gone else {
            let _ = self.fs.remove_file(&mark);
            return None;
        };
        // Whatever is left is not a repository to bring in: the record is there for the deleting alone.
        let record = super::repository::Record {
            owner: self.owner.to_owned(),
            image: self.image.to_owned(),
            project: self.site.orchestrator_dir.clone(),
            worker: self.site.worker.clone(),
            branch: self.branch.to_owned(),
            base: self.base.to_owned(),
            folder: self.folder.to_path_buf(),
            common: self.repository.common().to_path_buf(),
            trees_dir: self.site.trees_dir.clone(),
        };
        let _ = self.repository.write_record(self.fs, &record);
        Some(e.to_string())
    }

    /// Brings in what the box committed. What the person is told is in the lines, and a reason that the repository has to stay in
    /// `stays`: nothing of the project was changed then, but what was fetched and checked before the step that failed.
    pub(crate) fn run(&self) -> Brought {
        let mut brought = Brought::default();
        if let Err(why) = self.all(&mut brought) {
            brought.stays = Some(why);
        }
        // What the box wrote is told through one function, whatever way the bring-in took.
        brought.lines = brought.lines.iter().map(|l| visible(l, 2000)).collect();
        brought.stays = brought.stays.map(|s| visible(&s, 2000));
        self.clear_scratch();
        self.clear_theirs();
        brought
    }

    fn all(&self, brought: &mut Brought) -> Result<(), String> {
        // A lock of the index that appears after this, or that a git of ours could not have made, is not ours.
        let started = SystemTime::now();
        let format = self.git_text(
            &self.site.orchestrator_dir,
            &["rev-parse", "--show-object-format"],
        )?;
        let in_ref = BoxRepository::in_ref(self.site);
        let last = self
            .git_text(
                &self.site.orchestrator_dir,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("{in_ref}^{{commit}}"),
                ],
            )
            .unwrap_or_else(|_| self.base.to_owned());
        let scratch = self.repository.dir().join("in");
        self.fs
            .create_dir_all(&scratch, Mode::DIR)
            .map_err(|e| format!("{}: {e}", scratch.display()))?;
        // The agent's own branch, first and alone.
        let (report, bundle) = self.second_box("own", &last, b"", &scratch)?;
        if report.half_done {
            brought.half_done = true;
            brought.lines.push(
                "a rebase was half done in its repository; its files and commits are there"
                    .to_owned(),
            );
        }
        let now = match bundle {
            Some(path) => {
                let head = self.head_of(&path, &format)?;
                let want = format!("refs/heads/{}", self.branch);
                // Only the one ref that was asked for is fetched, whatever else the bundle names.
                if !head.refs.iter().any(|(_, name)| *name == want) {
                    return Err(format!("the bundle of its branch does not name {want}"));
                }
                self.take_in(&path, &format, "own", &[(&want, &in_ref)])?;
                Some(self.git_text(
                    &self.site.orchestrator_dir,
                    &["rev-parse", "--verify", &format!("{in_ref}^{{commit}}")],
                )?)
            }
            // Nothing is new in its range: where the branch stands is the box's word, and it is taken only where it is a commit that
            // the last one was brought in on or is.
            None => match report.tip {
                Some(tip) if self.is_ancestor(&tip, &last)? => Some(tip),
                Some(_) | None => None,
            },
        };
        if let Some(tip) = &now {
            self.move_branch(tip, &last, started, brought)?;
        }
        // The rest, in a bundle of its own: damage there does not hold up what came in above.
        let after = self
            .git_text(
                &self.site.orchestrator_dir,
                &["rev-parse", "--verify", &format!("{in_ref}^{{commit}}")],
            )
            .unwrap_or(last);
        let start = self
            .fs
            .read(&self.repository.start_refs())
            .map_err(|e| format!("{}: {e}", self.repository.start_refs().display()))?;
        let (others, bundle) = self.second_box("others", &after, &start, &scratch)?;
        if !others.tags.is_empty() {
            brought.lines.push(format!(
                "its tags are not brought in: {}",
                names(&others.tags)
            ));
        }
        for name in &others.skipped {
            let shown = name
                .strip_prefix("refs/b/")
                .map_or_else(|| name.clone(), |b| format!("its branch {b}"));
            brought
                .lines
                .push(format!("{shown} names no commit, and was skipped"));
        }
        if let Some(path) = bundle {
            self.others_in(&path, &format, brought)?;
        }
        Ok(())
    }

    /// Runs the second box in the mode and writes its output to a file of ctxloom's own. A stream that is empty is none.
    fn second_box(
        &self,
        mode: &str,
        last: &str,
        input: &[u8],
        scratch: &Path,
    ) -> Result<(Report, Option<PathBuf>), String> {
        let file = scratch.join(format!("{mode}.bundle"));
        let _ = self.fs.remove_file(&file);
        let mut sink = self
            .fs
            .open(&file, Open::CreateNew(Mode::PRIVATE_FILE))
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let read_only = self.repository.mounts_read_only(self.fs)?;
        let run = StreamBox {
            name: format!("ctxloom-next-{}-second-{mode}", self.owner),
            image: self.image.to_owned(),
            labels: vec![(LABEL_OWNER.to_owned(), self.owner.to_owned())],
            read_only,
            command: [
                "sh",
                "-c",
                SCRIPT,
                "sh",
                mode,
                &self.repository.path().display().to_string(),
                self.branch,
                last,
            ]
            .iter()
            .map(|a| (*a).to_owned())
            .collect(),
            input: input.to_vec(),
            max_bytes: self.limits.bytes,
            within: self.limits.second_box,
        };
        let outcome = self.runtime.run_stream(&run, &mut sink).map_err(|e| {
            format!("the runtime could not run the box that reads its repository: {e}")
        })?;
        match outcome.cut {
            Some(Cut::TooLong) => {
                return Err(format!(
                    "its repository gave more than {} bytes, and the box that reads it was ended",
                    self.limits.bytes
                ))
            }
            Some(Cut::TimedOut) => {
                return Err(format!(
                    "the box that reads its repository did not end within its time ({} s) and was ended",
                    self.limits.second_box.as_secs()
                ))
            }
            None => {}
        }
        if outcome.exit != Some(0) {
            let said: String = outcome
                .stderr
                .lines()
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .join(" / ");
            return Err(format!(
                "the box that reads its repository ended with exit code {}: {said}",
                outcome
                    .exit
                    .map_or_else(|| "none".to_owned(), |c| c.to_string())
            ));
        }
        Ok((
            report_of(&outcome.stderr),
            (outcome.bytes > 0).then_some(file),
        ))
    }

    /// The head of the bundle in `file`: its first line, what it needs and what it names. Only a plain bundle of the project's kind of
    /// names is taken.
    fn head_of(&self, file: &Path, format: &str) -> Result<Head, String> {
        let mut bytes = Vec::new();
        self.fs
            .open(file, Open::Read)
            .and_then(|f| f.take(HEAD_MAX as u64).read_to_end(&mut bytes))
            .map_err(|e| format!("{}: {e}", file.display()))?;
        parse_head(&bytes, format)
    }

    /// Fetches the refs named into a quarantine, with every check on, and from there into the project. Nothing is in the project
    /// until the checks have passed.
    fn take_in(
        &self,
        bundle: &Path,
        format: &str,
        name: &str,
        refs: &[(&str, &str)],
    ) -> Result<(), String> {
        let quarantine = self.quarantine(name, format)?;
        let checks = [
            "-c",
            "fetch.fsckObjects=true",
            "-c",
            "transfer.fsckObjects=true",
            "-c",
            "fetch.writeCommitGraph=false",
            "fetch",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
        ];
        let bundle_arg = bundle.display().to_string();
        let specs: Vec<String> = refs
            .iter()
            .map(|(from, to)| format!("+{from}:{to}"))
            .collect();
        let mut args: Vec<&str> = checks.to_vec();
        args.push(&bundle_arg);
        args.extend(specs.iter().map(String::as_str));
        self.git_text(&quarantine, &args).map_err(|e| {
            format!(
                "git refused what its repository gave (it is held to {} MiB of memory): {e}",
                self.limits.memory >> 20
            )
        })?;
        // A tree of the agent's own branch is spread over the tree outside; what it holds is counted while it is still in the quarantine.
        if name == "own" {
            for (_, to) in refs {
                self.count_paths(&quarantine, to)?;
            }
        }
        // Only from there, and only the refs of ours that were made.
        let quarantine_arg = quarantine.display().to_string();
        let local: Vec<String> = refs.iter().map(|(_, to)| format!("+{to}:{to}")).collect();
        let mut args: Vec<&str> = checks.to_vec();
        args.push(&quarantine_arg);
        args.extend(local.iter().map(String::as_str));
        self.git_text(&self.site.orchestrator_dir, &args)
            .map_err(|e| {
                format!(
                    "what its repository gave could not be fetched into the project (git is held to {} MiB of memory): {e}",
                    self.limits.memory >> 20
                )
            })?;
        Ok(())
    }

    /// The paths of the tree of `reference` in the quarantine, counted by a read that is bounded in bytes and in time: a few objects can
    /// name a billion paths (one tree below a thousand entries, three deep), and `read-tree` would write them all. The bound is what the
    /// request's base tree lists (it is the project's own, and the box started from it) and the margin on top of it. Above it the bring-in
    /// is refused.
    fn count_paths(&self, quarantine: &Path, reference: &str) -> Result<(), String> {
        let too_many = || {
            format!(
                "its tree holds more paths than are taken (more than the project's own tree at its start and {} MiB of names, or what is read in {} s); its repository stays",
                self.limits.tree_margin >> 20,
                self.limits.tree_within.as_secs()
            )
        };
        let list = |dir: &Path, reference: &str, cap: usize| {
            self.git()
                .output_capped(cap)
                .limited(self.limits.tree_within)
                .run(&Invocation::new(
                    Some(dir),
                    &bounded(&["ls-tree", "-r", "-t", "-z", "--name-only", reference]),
                ))
        };
        // The base is measured with a cap of its own: a project with more names than that is measured as that.
        let base = match list(&self.site.orchestrator_dir, self.base, BASE_TREE_MAX) {
            Ok(ran) => ran.stdout.len(),
            Err(Failure::TimedOut(_)) => return Err(too_many()),
            Err(e) => return Err(failure(&e, self.limits.tree_within)),
        };
        match list(
            quarantine,
            reference,
            base.saturating_add(self.limits.tree_margin),
        ) {
            Ok(ran) if ran.truncated => Err(too_many()),
            Ok(_) => Ok(()),
            Err(Failure::TimedOut(_)) => Err(too_many()),
            Err(e) => Err(failure(&e, self.limits.tree_within)),
        }
    }

    /// A repository of ctxloom's own that is empty but for the project's refs and its borrowed objects, made to be fetched into: with
    /// the refs, git's check does not walk the whole history.
    fn quarantine(&self, name: &str, format: &str) -> Result<PathBuf, String> {
        let dir = self
            .repository
            .dir()
            .join("in")
            .join(format!("quarantine-{name}"));
        let _ = self.fs.remove_dir_all(&dir);
        let parent = self.repository.dir().join("in");
        let files = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        let dir_arg = dir.display().to_string();
        self.git_text(
            &parent,
            &[
                "init",
                "--quiet",
                "--bare",
                "--template=",
                &format!("--object-format={format}"),
                &dir_arg,
            ],
        )?;
        let project = &self.site.orchestrator_dir;
        let objects = self.git_text(
            project,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "objects",
            ],
        )?;
        let alternates = dir.join("objects/info/alternates");
        self.fs
            .write_atomic(
                &alternates,
                format!("{objects}\n").as_bytes(),
                Perms::Exact(Mode::FILE),
            )
            .map_err(|e| files(&alternates, e))?;
        let refs = self.git_text(
            project,
            &["for-each-ref", "--format=%(objectname) %(refname)"],
        )?;
        // The project's list of commits whose parents it does not have: without it the check looks for history that it never had.
        let shallow = self.git_text(
            project,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "shallow",
            ],
        )?;
        if let Ok(bytes) = self.fs.read(Path::new(&shallow)) {
            let to = dir.join("shallow");
            self.fs
                .write_atomic(&to, &bytes, Perms::Exact(Mode::FILE))
                .map_err(|e| files(&to, e))?;
        }
        let packed = dir.join("packed-refs");
        self.fs
            .write_atomic(
                &packed,
                format!("# pack-refs with: \n{refs}\n").as_bytes(),
                Perms::Exact(Mode::FILE),
            )
            .map_err(|e| files(&packed, e))?;
        Ok(dir)
    }

    /// The request's branch is moved to `tip`, from where it stands, and the index of the tree outside is made to agree with it: what
    /// the worktree then shows is what is not committed.
    fn move_branch(
        &self,
        tip: &str,
        last: &str,
        started: SystemTime,
        brought: &mut Brought,
    ) -> Result<(), String> {
        let project = &self.site.orchestrator_dir;
        let full = format!("refs/heads/{}", self.branch);
        let now = self
            .git_text(project, &["rev-parse", "--verify", "--quiet", &full])
            .unwrap_or_default();
        // The branch stands neither where the last bring-in left it nor where the box's work ends: the person committed on it meanwhile.
        // If the agent's tip is in her history, nothing is to be done; if not, hers stays and the agent's work comes in beside it.
        let at = self
            .git_text(
                project,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("{}^{{commit}}", BoxRepository::at_ref(self.site)),
                ],
            )
            .unwrap_or_else(|_| last.to_owned());
        if !now.is_empty() && now != tip && now != at && self.is_ancestor(tip, &now)? {
            // Her commits are on top of the agent's tip: all of its work is on the branch already, and there is nothing to do.
            if at != tip {
                self.git_text(
                    project,
                    &["update-ref", &BoxRepository::at_ref(self.site), tip],
                )?;
            }
            return Ok(());
        }
        if !now.is_empty() && now != tip && now != at && !self.is_ancestor(&now, tip)? {
            let taken = self
                .git_text(
                    project,
                    &[
                        "for-each-ref",
                        "--format=%(objectname)",
                        &format!("refs/heads/{}-*", self.branch),
                    ],
                )
                .unwrap_or_default();
            if !taken.lines().any(|id| id == tip) {
                self.numbered(
                    tip,
                    &format!(
                        "what the agent committed on {} (the branch has commits of hers, which stay)",
                        self.branch
                    ),
                    &mut 1,
                    brought,
                )?;
            }
            return Ok(());
        }
        // A mark is there from before the branch is moved until the index of the tree agrees with it: a kill between the two is made
        // good by the next bring-in, which finds the branch where it should be and the mark still there.
        let mark = self.repository.dir().join("moving");
        let marked = self.fs.symlink_metadata(&mark).ok().map(|m| m.modified);
        let unfinished = marked.is_some();
        if (now != tip || unfinished) && self.fs.symlink_metadata(self.folder).is_ok() {
            self.index_lock(marked.map(|at| (at, started)), brought)?;
        }
        if now != tip || unfinished {
            self.fs
                .write_atomic(&mark, b"", Perms::Exact(Mode::FILE))
                .map_err(|e| format!("{}: {e}", mark.display()))?;
            if now != tip {
                self.git_text(project, &["update-ref", &full, tip, &now])
                    .map_err(|e| format!("its branch could not be moved: {e}"))?;
            }
            if self.fs.symlink_metadata(self.folder).is_ok() {
                self.git_text(self.folder, &["read-tree", "HEAD"])
                    .map_err(|e| {
                        format!("the tree could not be made to agree with its branch: {e}")
                    })?;
            }
            let _ = self.fs.remove_file(&mark);
        }
        if at != tip {
            self.git_text(
                project,
                &["update-ref", &BoxRepository::at_ref(self.site), tip],
            )?;
        }
        if !self.is_ancestor(self.base, tip)? {
            brought.lines.push(format!(
                "its branch {} does not come from the commit at which it started ({}); look at it before you merge",
                self.branch,
                self.base.chars().take(8).collect::<String>()
            ));
        }
        Ok(())
    }

    /// A lock on the index of the tree outside. One is ours, left by an earlier bring-in that was ended, only if the word that it was
    /// moving is there (`ours`: when that was written, and when this bring-in began) and the lock was made as that bring-in would have
    /// made it: not before the word, within [`LOCK_AFTER_MARK`] of it, and before this one began. It is taken away and said. Any other
    /// may be the person's git at work, and is left and said. No git of ours is running: the lock of the bring-in is held.
    fn index_lock(
        &self,
        ours: Option<(SystemTime, SystemTime)>,
        brought: &mut Brought,
    ) -> Result<(), String> {
        let lock = self.git_text(
            self.folder,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "index.lock",
            ],
        )?;
        let lock = PathBuf::from(lock);
        let Ok(made) = self.fs.symlink_metadata(&lock).map(|m| m.modified) else {
            return Ok(());
        };
        let is_ours = ours.is_some_and(|(mark, started)| {
            made >= mark
                && made
                    .duration_since(mark)
                    .is_ok_and(|d| d <= LOCK_AFTER_MARK)
                && made < started
        });
        if !is_ours {
            return Err(format!(
                "{} is there, and a git of hers may be at work in the tree; take it away if none is, and the next start goes on; its repository stays",
                lock.display()
            ));
        }
        self.fs
            .remove_file(&lock)
            .map_err(|e| format!("{}: {e}", lock.display()))?;
        brought.lines.push(format!(
            "{} was left by an earlier bring-in that was ended, and is taken away",
            lock.display()
        ));
        Ok(())
    }

    /// Whether `ancestor` is `of` or lies in its history.
    fn is_ancestor(&self, ancestor: &str, of: &str) -> Result<bool, String> {
        match self.git().run(&Invocation::new(
            Some(&self.site.orchestrator_dir),
            &bounded(&["merge-base", "--is-ancestor", ancestor, of]),
        )) {
            Ok(_) => Ok(true),
            Err(Failure::Exited { status, .. }) if status.code() == Some(1) => Ok(false),
            Err(e) => Err(failure(&e, self.limits.git)),
        }
    }

    /// The refs of ours that hold what the box gave, for this request alone: a name space of its own, so that requests that end together
    /// take nothing of each other's.
    fn theirs(&self) -> String {
        format!("refs/ctxloom/theirs/{}", self.site.worker)
    }

    /// Everything in the name space of this request goes: before its bring-in, and after it, whatever came of it.
    fn clear_theirs(&self) {
        let project = &self.site.orchestrator_dir;
        let Ok(listed) = self.git_text(
            project,
            &[
                "for-each-ref",
                "--format=%(refname)",
                &format!("{}/", self.theirs()),
            ],
        ) else {
            return;
        };
        for name in listed.lines() {
            let _ = self.git_text(project, &["update-ref", "-d", name]);
        }
    }

    /// The next branch of ours, numbered beside the request's own, that no branch has yet: made at `id`, and said as `what`.
    fn numbered(
        &self,
        id: &str,
        what: &str,
        number: &mut usize,
        brought: &mut Brought,
    ) -> Result<(), String> {
        let project = &self.site.orchestrator_dir;
        let ours = loop {
            *number += 1;
            let candidate = format!("{}-{number}", self.branch);
            let exists = self
                .git()
                .run(&Invocation::new(
                    Some(project),
                    &bounded(&[
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{candidate}"),
                    ]),
                ))
                .is_ok();
            if !exists {
                break candidate;
            }
        };
        self.git_text(
            project,
            &["update-ref", &format!("refs/heads/{ours}"), id, ""],
        )
        .map_err(|e| format!("{what} could not be made a branch: {e}"))?;
        brought
            .lines
            .push(format!("{what} came in as the branch {ours}"));
        Ok(())
    }

    /// The other branches, every stash entry (oldest first) and a detached HEAD: as branches beside its own, numbered.
    fn others_in(&self, bundle: &Path, format: &str, brought: &mut Brought) -> Result<(), String> {
        let head = self.head_of(bundle, format)?;
        let taken: Vec<&(String, String)> = head
            .refs
            .iter()
            .filter(|(_, n)| n == "refs/h" || n.starts_with("refs/s/") || n.starts_with("refs/b/"))
            .collect();
        if taken.is_empty() {
            return Ok(());
        }
        let theirs = self.theirs();
        self.clear_theirs();
        let mut specs: Vec<(String, String)> = Vec::new();
        if taken.iter().any(|(_, n)| n == "refs/h") {
            specs.push(("refs/h".to_owned(), format!("{theirs}/h")));
        }
        if taken.iter().any(|(_, n)| n.starts_with("refs/s/")) {
            specs.push(("refs/s/*".to_owned(), format!("{theirs}/s/*")));
        }
        if taken.iter().any(|(_, n)| n.starts_with("refs/b/")) {
            specs.push(("refs/b/*".to_owned(), format!("{theirs}/b/*")));
        }
        let refs: Vec<(&str, &str)> = specs
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let called: Vec<String> = taken
            .iter()
            .map(|(_, n)| n.trim_start_matches("refs/b/").to_owned())
            .collect();
        if let Err(why) = self.take_in(bundle, format, "others", &refs) {
            brought.lines.push(format!(
                "these of its repository could not be brought in: {}",
                names(&called)
            ));
            return Err(format!("{} ({why})", names(&called)));
        }
        let project = &self.site.orchestrator_dir;
        let listed = self.git_text(
            project,
            &["for-each-ref", "--format=%(refname)", &format!("{theirs}/")],
        )?;
        // Branches first, then the stash (oldest first, as the box numbered it), then the commit that HEAD alone is on.
        let mut all: Vec<(u8, &str)> = listed
            .lines()
            .filter_map(|line| {
                let rest = line.strip_prefix(&format!("{theirs}/"))?;
                let kind = match rest.split('/').next()? {
                    "b" => 0,
                    "s" => 1,
                    _ => 2,
                };
                Some((kind, line))
            })
            .collect();
        all.sort();
        // What a bring-in that was killed and is made again has brought in already is not brought in twice.
        let known = self
            .git_text(
                project,
                &[
                    "for-each-ref",
                    "--format=%(objectname)",
                    &format!("refs/heads/{}-*", self.branch),
                ],
            )
            .unwrap_or_default();
        let known: Vec<&str> = known.lines().collect();
        // What is to be brought: a ref that names no commit is named and skipped, and it blocks none of the others; what is in already is
        // no work, and does not count against the limit of one start.
        let mut pending: Vec<(String, String)> = Vec::new();
        for (_, name) in all {
            let rest = name.strip_prefix(&format!("{theirs}/")).unwrap_or(name);
            let what = match rest.split_once('/') {
                Some(("b", branch)) => format!("its branch {branch}"),
                Some(("s", n)) => {
                    format!("its stash entry {}", n.parse::<u32>().map_or(0, |n| n + 1))
                }
                _ => "the commit that its HEAD was on".to_owned(),
            };
            let Ok(id) = self.git_text(
                project,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("{name}^{{commit}}"),
                ],
            ) else {
                brought
                    .lines
                    .push(format!("{what} names no commit, and was skipped"));
                continue;
            };
            if !known.contains(&id.as_str()) {
                pending.push((what, id));
            }
        }
        let total = pending.len();
        let mut number = 1usize;
        for (index, (what, id)) in pending.into_iter().enumerate() {
            if index >= OTHERS_MAX {
                return Err(format!(
                    "{} more of its branches and stash entries were not brought in: {OTHERS_MAX} at most come in at once; the next start goes on with them",
                    total - OTHERS_MAX
                ));
            }
            self.numbered(&id, &what, &mut number, brought)?;
        }
        Ok(())
    }

    /// The scratch place of a bring-in goes, whatever came of it: the bundles and the quarantines are read and made again next time.
    fn clear_scratch(&self) {
        let _ = self.fs.remove_dir_all(&self.repository.dir().join("in"));
    }

    fn git(&self) -> Runner {
        self.git
            .clone()
            .contained()
            .limited(self.limits.git)
            .memory_limited(self.limits.memory)
    }

    /// What git said on its output, or why it did not succeed.
    fn git_text(&self, dir: &Path, args: &[&str]) -> Result<String, String> {
        let extra = [(REFS_AS_FILES.0.into(), REFS_AS_FILES.1.into())];
        self.git()
            .run(&Invocation {
                extra_env: &extra,
                ..Invocation::new(Some(dir), &bounded(args))
            })
            .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_owned())
            .map_err(|e| failure(&e, self.limits.git))
    }
}

/// What bounds a git of the bring-in that works on data that the box wrote, besides the hold on its memory: one thread (each thread of
/// `index-pack` holds the objects it resolves, so the hold would have to be as many times larger), and the windows in which a pack is
/// read are small, so that a project with packs of gigabytes does not take the address space that the hold leaves. Measured: no other
/// setting of git's (`core.bigFileThreshold`, `core.deltaBaseCacheLimit`) bounds the objects a delta expands into.
const BOUND: [&str; 6] = [
    "-c",
    "pack.threads=1",
    "-c",
    "core.packedGitWindowSize=64m",
    "-c",
    "core.packedGitLimit=512m",
];

/// `args` with the settings of [`BOUND`] in front.
fn bounded<'a>(args: &[&'a str]) -> Vec<&'a str> {
    BOUND.iter().copied().chain(args.iter().copied()).collect()
}

/// What a failure of git says, in a few words.
fn failure(failure: &Failure, limit: Duration) -> String {
    match failure {
        Failure::TimedOut(_) => format!(
            "git did not end within its time ({} s) and was ended",
            limit.as_secs()
        ),
        Failure::Spawn(e) => format!("git could not be started: {e}"),
        Failure::Exited { stderr, .. } => {
            let said = String::from_utf8_lossy(stderr);
            said.lines()
                .filter(|l| !l.trim().is_empty())
                .take(4)
                .collect::<Vec<_>>()
                .join(" / ")
        }
    }
}

/// `names` as one line, at most [`NAMES_MAX`] of them.
fn names(list: &[String]) -> String {
    let mut shown: Vec<String> = list
        .iter()
        .take(NAMES_MAX)
        .map(|n| visible(n, NAME_MAX))
        .collect();
    if list.len() > NAMES_MAX {
        shown.push(format!("and {} more", list.len() - NAMES_MAX));
    }
    shown.join(", ")
}

/// What the second box said on its error output: the lines that start with `ctxloom: `, and the rest is not looked at.
fn report_of(stderr: &str) -> Report {
    let mut report = Report::default();
    for line in stderr.lines() {
        let Some(said) = line.strip_prefix("ctxloom: ") else {
            continue;
        };
        if let Some(tip) = said.strip_prefix("tip ") {
            if is_id(tip) {
                report.tip = Some(tip.to_owned());
            }
        } else if said == "half rebase" {
            report.half_done = true;
        } else if let Some(tag) = said.strip_prefix("tag ") {
            report.tags.push(tag.to_owned());
        } else if let Some(name) = said.strip_prefix("skip ") {
            report.skipped.push(name.to_owned());
        }
    }
    report
}

/// Whether `text` is an object name of either kind: forty or sixty-four hexadecimal digits.
fn is_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// The head of a bundle: the first line (`# v2 git bundle`, or `# v3 git bundle` with the capability of SHA-256 names and no other),
/// what it needs, and what it names, up to the empty line. Anything else is refused.
fn parse_head(bytes: &[u8], format: &str) -> Result<Head, String> {
    let text = match bytes.iter().position(|b| *b == b'\n') {
        Some(_) => bytes,
        None => {
            return Err("what its repository gave is no bundle (it has no first line)".to_owned())
        }
    };
    let mut lines = text.split(|b| *b == b'\n');
    let first = String::from_utf8_lossy(lines.next().unwrap_or_default()).into_owned();
    let (want, id_len) = match format {
        "sha256" => ("# v3 git bundle", 64),
        _ => ("# v2 git bundle", 40),
    };
    if first != want {
        return Err(format!(
            "what its repository gave is not a bundle of this project's kind: the first line is not \"{want}\" but {}",
            visible(&first, 40)
        ));
    }
    let mut refs = Vec::new();
    let mut ended = false;
    let mut capability_seen = false;
    for line in lines {
        let line = String::from_utf8_lossy(line).into_owned();
        if line.is_empty() {
            ended = true;
            break;
        }
        if let Some(capability) = line.strip_prefix('@') {
            if format != "sha256" || capability != "object-format=sha256" || capability_seen {
                return Err(format!(
                    "the bundle asks for something that is not taken: @{}",
                    visible(capability, 40)
                ));
            }
            capability_seen = true;
            continue;
        }
        if let Some(needs) = line.strip_prefix('-') {
            let id = needs.split(' ').next().unwrap_or_default();
            if id.len() != id_len || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("the bundle needs something that is no object name".to_owned());
            }
            continue;
        }
        match line.split_once(' ') {
            Some((id, name)) if id.len() == id_len && id.bytes().all(|b| b.is_ascii_hexdigit()) => {
                refs.push((id.to_owned(), name.to_owned()));
            }
            _ => {
                return Err(
                    "the head of the bundle has a line that is none of its kinds".to_owned(),
                )
            }
        }
    }
    if !ended {
        return Err("the bundle has no end of its head within what is read".to_owned());
    }
    if format == "sha256" && !capability_seen {
        return Err("a bundle of SHA-256 names must say so, and this one does not".to_owned());
    }
    Ok(Head { refs })
}

#[cfg(test)]
#[path = "bring.test.rs"]
mod tests;
