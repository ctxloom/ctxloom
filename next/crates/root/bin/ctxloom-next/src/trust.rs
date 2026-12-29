//! What a project would run, shown to the person before they agree to it, and whether they have agreed to it as it is now.
//!
//! The yes is kept in ctxloom-next's own settings (`trust.projects`: the project's path and the digest of what was shown). A project
//! counts as trusted only when its path is there **and** what it would run now has the digest it had then; one that changed since is
//! untrusted again until the next yes. [inferred] The design says the agreement lasts "whatever those settings say later" and wants
//! the difference shown "later"; the owner's brief for this step asks for the safe side, and that is built.
//!
//! The path that is compared is the project's `.ctxloom` directory as the system resolves it (links followed). So a link to the project
//! is the project; a moved folder, a copy and another worktree of the same repository are other paths, and are not trusted (they ask
//! again). That is the safe side.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ctxloom_ports::{ConfigFiles, Failure, LayerText, ProjectDotenvText, Scope, Source};
use library::config::evaluated::LAYER_DEFAULT;
use sha2::{Digest, Sha256};
use surface_ports::{Hook, McpServer, CTXLOOM_SERVER};
use worker_config::TrustedProject;
use worker_ports::Refusal;

use crate::companions::Asked;
use crate::library::{flags, flags_for, Libraries, View};
use client_args::RunRequest;

/// The most program files of a project that are read: a project that holds more is not read whole, says so, and is not trusted.
const MOST_PROGRAM_FILES: usize = 400;

/// What a project would run, as lines, and the digest of those lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The project's `.ctxloom` directory, resolved.
    pub app: String,
    /// What is shown, one thing to a line. Text of the project: shown to a person only through `worker_cli::plain`.
    pub lines: Vec<String>,
    pub digest: String,
    /// The folder of the project (`/`-separated, from the project's own) whose files are shown besides the project's own; empty where
    /// there are none.
    pub folder: String,
    /// How many entries of the project's program files were not read because the project holds more than is read (at least: a folder
    /// not entered counts as one). Not nought: what is shown is not all of it, and no yes covers it.
    pub unread: usize,
    /// How many files were found in all where `unread` is not nought, and the folder that holds most of them, with its count.
    pub found: usize,
    pub busiest: (String, usize),
}

/// What was left unread in the program files of the folders that are shown.
#[derive(Default)]
struct Left {
    unread: usize,
    found: usize,
    busiest: (String, usize),
}

impl Left {
    fn add(&mut self, more: Left) {
        self.unread += more.unread;
        self.found += more.found;
        if more.busiest.1 > self.busiest.1 {
            self.busiest = more.busiest;
        }
    }
}

impl Gathered {
    fn count_found(&mut self, rel: &str) {
        let top: Vec<&str> = rel.split('/').take(2).collect();
        *self.found_in.entry(top.join("/")).or_default() += 1;
    }

    /// The folder that holds most of the files found, and how many.
    fn busiest(&self) -> (String, usize) {
        self.found_in
            .iter()
            .max_by_key(|(_, n)| **n)
            .map_or((String::new(), 0), |(f, n)| (f.clone(), *n))
    }
}

/// What reading the program files of a project found and left.
#[derive(Default)]
struct Gathered {
    files: std::collections::BTreeMap<String, String>,
    /// What cannot be known, one line each.
    unknown: Vec<String>,
    /// Entries not looked at, past the most that is read.
    unread: usize,
    /// Files found, by the folder that holds them (the first two parts of their path): what a person acts on when too many are found.
    found_in: std::collections::BTreeMap<String, usize>,
    /// Folders (below the project's, each with no trailing slash) that hold other checkouts and are no program files of the project.
    checkouts: Vec<String>,
}

/// The digest of the lines: SHA-256 over each line and a newline, in hex.
pub fn digest_of(lines: &[String]) -> String {
    let mut hash = Sha256::new();
    for line in lines {
        hash.update(line.as_bytes());
        hash.update(b"\n");
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// What a server runs and where it reaches: its command with its arguments, its address, and the names of its environment and of its
/// headers (never a value: a value may come from a secrets file).
fn server_line(server: &McpServer) -> String {
    let command = std::iter::once(server.command.as_str())
        .chain(server.args.iter().map(String::as_str))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut parts: Vec<String> = Vec::new();
    if !command.is_empty() {
        parts.push(command);
    }
    if !server.url.is_empty() {
        parts.push(match parts.is_empty() {
            true => server.url.clone(),
            false => format!("url {}", server.url),
        });
    }
    let names = |label: &str, map: &std::collections::BTreeMap<String, String>| {
        (!map.is_empty()).then(|| {
            format!(
                "{label} {}",
                map.keys()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
    };
    parts.extend(names("env", &server.env));
    parts.extend(names("headers", &server.headers));
    format!("  server {}: {}", server.name, parts.join("; "))
}

fn hook_line(event: &str, hook: &Hook) -> String {
    let what = match (hook.command.is_empty(), hook.prompt.is_empty()) {
        (false, _) => std::iter::once(hook.command.as_str())
            .chain(hook.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" "),
        (true, false) => format!("prompt {}", hook.prompt),
        (true, true) => "(it names nothing that it runs)".to_owned(),
    };
    // A type that is not a command is said, whatever it holds.
    match hook.kind.as_str() {
        "" | "command" => format!("  hook {event}: {what}"),
        other => format!("  hook {event} [type {other}]: {what}"),
    }
}

/// The servers, hooks, commands and skills that a role brings besides ctxloom's own callbacks, as lines: what each server and hook
/// runs, and for each command and skill what its head lets it do and the lines of it that are run as a shell command (as `program`
/// reads them). Made from the lists that the launch gives the program.
pub fn brought(inputs: &surface_ports::Inputs, program: &dyn engine_ports::Engine) -> Vec<String> {
    let mut lines: Vec<String> = inputs
        .mcp
        .iter()
        .filter(|server| server.name != CTXLOOM_SERVER)
        .map(server_line)
        .collect();
    for (event, hooks) in &inputs.hooks {
        lines.extend(
            hooks
                .iter()
                .filter(|hook| !hook.is_callback())
                .map(|hook| hook_line(event, hook)),
        );
    }
    let mut texts: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for command in &inputs.commands {
        lines.push(format!("  command /{}", command.name));
        texts.insert(
            format!("commands/{}.md", command.name),
            command.body.clone(),
        );
    }
    for skill in &inputs.skills {
        lines.push(format!("  skill {}", skill.name));
        for file in &skill.files {
            // A file beside SKILL.md (a script it runs) is shown with a hash of its content: the digest of the yes holds it, so a changed
            // script asks again. Its text is not shown: it can be long, and the hash is what a person compares.
            if file.path != "SKILL.md" {
                lines.push(format!(
                    "    file {}/{} sha256 {}",
                    skill.name,
                    file.path,
                    Sha256::digest(&file.bytes)
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                ));
            }
            texts.insert(
                format!("skills/{}/{}", skill.name, file.path),
                String::from_utf8_lossy(&file.bytes).into_owned(),
            );
        }
    }
    lines.extend(
        program
            .project_runs(&texts)
            .into_iter()
            .map(|line| format!("    {line}")),
    );
    lines
}

impl Libraries {
    /// What the project of `folder` would run: for each role of its `agents:`, the permissions the project itself sets, and the
    /// servers, hooks, commands and skills it brings; then the settings that only a trusted project may make. `None` where `folder`
    /// is in no project. `home` is the directory of today's program, as for [`Libraries::admit`].
    pub fn shown(&self, folder: &Path, home: &Path) -> Result<Option<Shown>, Refusal> {
        self.shown_at(folder, home, None)
    }

    /// As [`Libraries::shown`], for an agent that works in `working` (the folder where it is started when none is named): the program's
    /// own files of that folder, and of the folders between it and the project's own, are shown with the project's. A folder that is not
    /// under the project (a worktree of a child) shows its own files as the project's: the same file is the same line.
    pub fn shown_at(
        &self,
        folder: &Path,
        home: &Path,
        working: Option<&Path>,
    ) -> Result<Option<Shown>, Refusal> {
        self.shown_with(
            folder,
            home,
            working.unwrap_or(folder),
            Some(self.program()),
        )
    }

    /// What [`Libraries::shown`] shows, with the agent's `program` named: the files of the project that it reads by itself and that run something (for
    /// Claude Code `.mcp.json` and `.claude/settings.json`), each with what it would run. They are part of what the yes is for.
    fn shown_with(
        &self,
        folder: &Path,
        home: &Path,
        working: &Path,
        program: Option<&dyn engine_ports::Engine>,
    ) -> Result<Option<Shown>, Refusal> {
        let Some((library, app)) = self.open(folder, home) else {
            return Ok(None);
        };
        let app_path = self
            .fs()
            .canonicalize(&app)
            .unwrap_or_else(|_| app.clone())
            .display()
            .to_string();
        let mut lines = vec![format!("project {app_path}")];
        for row in self.rows(folder, home)? {
            lines.push(format!(
                "role {} (engine {}, runtime {})",
                row.name,
                row.engine,
                if row.runtime.is_empty() {
                    "host"
                } else {
                    &row.runtime
                }
            ));
            let request = RunRequest {
                agent: row.name.clone(),
                ..RunRequest::default()
            };
            match library.dry_run(&flags(), &request).result {
                Err(e) => lines.push(format!("  cannot be read: {}", library.say(&e))),
                Ok(previewed) => {
                    if let Some(fatal) = previewed.fatal.first() {
                        lines.push(format!("  cannot be started: {}", fatal.text));
                    }
                    let plan = previewed.plan;
                    if let (Some(permissions), Some(_)) = (
                        &plan.permissions,
                        self.held_back_permissions(&row.name, &plan, false, folder, home),
                    ) {
                        lines.push(format!("  permissions the project sets: {permissions}"));
                    }
                }
            }
            // What the role brings is worked out by the function that the launch uses, as if the project were trusted: what a yes lets
            // run is what the launch would give.
            match self.carried_for(&library, &row.name, true, false, (&Asked::default(), &[])) {
                Some(carried) => lines.extend(brought(&carried.surfaces.0, self.program())),
                None => lines.push("  what it brings cannot be read".to_owned()),
            }
        }
        match library.trust_settings() {
            Err(e) => lines.push(format!(
                "settings held back: cannot be read: {}",
                library.say(&e)
            )),
            Ok(held) => lines.extend(
                held.iter()
                    .map(|h| format!("held back until you trust it: {} = {}", h.path, h.value)),
            ),
        }
        let mut shown_folder = String::new();
        let mut left = Left::default();
        // A companion that the project registers is a program that it would have run for every run: part of what the yes is for. One that
        // the person registered herself is hers, and the project's saying so too adds nothing.
        let (registered, _) = self.registered_companions(folder, home, true, &[]);
        for companion in registered
            .iter()
            .filter(|r| r.by == crate::companions::By::Project)
        {
            lines.push(format!(
                "project registers the companion {}: it would run the program {}",
                companion.name,
                library::companion::program(&companion.name)
            ));
        }
        if let (Some(program), Some(root)) = (program, Path::new(&app_path).parent()) {
            let (dirs, rel) = self.program_dirs(root, folder, working);
            shown_folder = rel;
            for (dir, prefix) in dirs {
                let (found, more) = self.program_files(program, &dir, &prefix);
                left.add(more);
                for line in found {
                    // The same file seen from two places is one line.
                    if !lines.contains(&line) {
                        lines.push(line);
                    }
                }
            }
        }
        if left.unread > 0 {
            lines.push(format!(
                "  program files not read: {} files found, at least {} more than the {MOST_PROGRAM_FILES} that are read; {} holds most ({}); what they would run is not shown, so this project cannot be trusted as shown",
                left.found, left.unread, left.busiest.0, left.busiest.1
            ));
        }
        let digest = digest_of(&lines);
        Ok(Some(Shown {
            app: app_path,
            lines,
            digest,
            folder: shown_folder,
            unread: left.unread,
            found: left.found,
            busiest: left.busiest,
        }))
    }

    /// What the project's own files that `program` reads by itself would have it run, one thing to a line (read now, at every call). The
    /// files are the ones that the program's switch leaves out, and the folders it leaves out with all that is in them (what it holds
    /// as skills, commands, agents and plugins); a file that is not there runs nothing. A file that is too large or cannot be read as
    /// text is named as one whose content is not known.
    fn program_files(
        &self,
        program: &dyn engine_ports::Engine,
        root: &Path,
        prefix: &str,
    ) -> (Vec<String>, Left) {
        let Some(switch) = program.without_project_settings() else {
            return (Vec::new(), Left::default());
        };
        let mut gathered = Gathered {
            checkouts: switch
                .holds_checkouts
                .iter()
                .map(|f| f.trim_end_matches('/').to_owned())
                .collect(),
            ..Gathered::default()
        };
        for rel in &switch.leaves_out {
            self.collect_program_files(
                root,
                rel.trim_end_matches('/'),
                rel.ends_with('/'),
                &mut gathered,
                0,
            );
        }
        let (folder, held) = gathered.busiest();
        let left = Left {
            unread: gathered.unread,
            found: gathered.found_in.values().sum(),
            busiest: (format!("{prefix}{folder}"), held),
        };
        let mut lines: Vec<String> = program
            .project_runs(&gathered.files)
            .into_iter()
            .map(|line| format!("  program file {prefix}{line}"))
            .collect();
        // A file that is no text for the agent and no settings (a script beside a skill) is held by its hash: the digest of the yes holds
        // it, so a changed script asks again.
        lines.extend(
            gathered
                .files
                .iter()
                .filter(|(path, _)| !path.ends_with(".md") && !path.ends_with(".json"))
                .map(|(path, text)| {
                    format!(
                        "  program file {prefix}{path}: sha256 {}",
                        Sha256::digest(text.as_bytes())
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>()
                    )
                }),
        );
        lines.extend(
            gathered
                .unknown
                .into_iter()
                .map(|line| format!("  program file {prefix}{line}")),
        );
        (lines, left)
    }

    /// The folders whose program files count for an agent that is told about `folder` and works in `working`: the project's own, each
    /// folder between it and `folder` and `working`, and where `working` is not under the project (a worktree) that folder itself, with the
    /// prefix that its lines carry. The second answer is `working`'s place under the project (empty where it is the project's own or not
    /// under it).
    fn program_dirs(
        &self,
        root: &Path,
        folder: &Path,
        working: &Path,
    ) -> (Vec<(PathBuf, String)>, String) {
        let resolved = |p: &Path| {
            self.fs()
                .canonicalize(p)
                .unwrap_or_else(|_| p.to_path_buf())
        };
        let root = resolved(root);
        let mut dirs: Vec<(PathBuf, String)> = vec![(root.clone(), String::new())];
        let mut place = String::new();
        for (index, target) in [folder, working].into_iter().enumerate() {
            let target = resolved(target);
            match target.strip_prefix(&root) {
                Ok(under) => {
                    let mut dir = root.clone();
                    let mut prefix = String::new();
                    for part in under.components() {
                        dir.push(part);
                        prefix.push_str(&format!("{}/", part.as_os_str().to_string_lossy()));
                        if !dirs.iter().any(|(d, _)| *d == dir) {
                            dirs.push((dir.clone(), prefix.clone()));
                        }
                    }
                    if index == 1 || under.as_os_str().is_empty() {
                        place = prefix.trim_end_matches('/').to_owned();
                    }
                }
                Err(_) => {
                    if !dirs.iter().any(|(d, _)| *d == target) {
                        dirs.push((target, String::new()));
                    }
                }
            }
        }
        (dirs, place)
    }

    /// The text of `rel` under `root`, or of every file in it where it is a folder; links are not followed.
    fn collect_program_files(
        &self,
        root: &Path,
        rel: &str,
        folder: bool,
        gathered: &mut Gathered,
        depth: usize,
    ) {
        /// The most that is read of one file, and how deep and how many: a project that holds more than that is not read whole, and says so.
        const LARGEST: u64 = 256 * 1024;
        const DEEPEST: usize = 8;
        if gathered.checkouts.iter().any(|c| c == rel) {
            return;
        }
        let path = root.join(rel);
        let Ok(meta) = self.fs().symlink_metadata(&path) else {
            return;
        };
        if gathered.files.len() + gathered.unknown.len() >= MOST_PROGRAM_FILES {
            self.count_unread(root, rel, gathered, depth);
            return;
        }
        match meta.kind {
            file_system::Kind::Symlink => {
                gathered.unknown.push(format!(
                    "{rel}: a link, which is not followed, so what it would run is not known"
                ));
            }
            file_system::Kind::Dir if folder || depth > 0 => {
                if depth >= DEEPEST {
                    gathered.unknown.push(format!(
                        "{rel}: too deep to be read, so what it would run is not known"
                    ));
                    return;
                }
                let mut names: Vec<String> = self
                    .fs()
                    .read_dir(&path)
                    .map(|entries| {
                        entries
                            .into_iter()
                            .filter_map(|e| match e.name.to_str() {
                                Some(name) => Some(name.to_owned()),
                                None => {
                                    gathered.unknown.push(format!(
                                        "{rel}/{}: a name that is not text, so what it would run is not known",
                                        e.name.to_string_lossy()
                                    ));
                                    None
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_else(|_| {
                        gathered.unknown.push(format!(
                            "{rel}: cannot be listed, so what it would run is not known"
                        ));
                        Vec::new()
                    });
                names.sort();
                for name in names {
                    self.collect_program_files(
                        root,
                        &format!("{rel}/{name}"),
                        true,
                        gathered,
                        depth + 1,
                    );
                }
            }
            file_system::Kind::File => {
                gathered.count_found(rel);
                if meta.len > LARGEST {
                    gathered.unknown.push(format!(
                        "{rel}: too large to be read, so what it would run is not known"
                    ));
                    return;
                }
                match self.fs().read(&path) {
                    Ok(bytes) => {
                        gathered
                            .files
                            .insert(rel.to_owned(), String::from_utf8_lossy(&bytes).into_owned());
                    }
                    Err(_) => gathered.unknown.push(format!(
                        "{rel}: cannot be read, so what it would run is not known"
                    )),
                }
            }
            _ => gathered.unknown.push(format!(
                "{rel}: neither a file nor a folder, so what it would run is not known"
            )),
        }
    }

    /// What is left past the most that is read: the files below `rel` counted, not read (a folder is entered, a link is not followed).
    fn count_unread(&self, root: &Path, rel: &str, gathered: &mut Gathered, depth: usize) {
        let path = root.join(rel);
        let Ok(meta) = self.fs().symlink_metadata(&path) else {
            return;
        };
        match meta.kind {
            file_system::Kind::Dir if depth < 8 => {
                let names: Vec<String> = self
                    .fs()
                    .read_dir(&path)
                    .map(|entries| {
                        entries
                            .into_iter()
                            .map(|e| e.name.to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                for name in names {
                    self.count_unread(root, &format!("{rel}/{name}"), gathered, depth + 1);
                }
            }
            _ => {
                gathered.unread += 1;
                gathered.count_found(rel);
            }
        }
    }

    /// Whether the person agreed to the project of `folder` as it is now: its path is among `trusted` and what it would run has the
    /// digest it had when they said yes. A project that cannot be read is not trusted.
    pub fn trusts(&self, folder: &Path, home: &Path, trusted: &[TrustedProject]) -> bool {
        self.trusts_at(folder, home, trusted, None)
    }

    /// As [`Libraries::trusts`], for an agent that works in `working` (the folder itself when none is named): what was not shown to her,
    /// the program's files of that folder and of those between it and the project's own, is not trusted. A yes counts when what is shown
    /// now is what some yes of this project was said to.
    pub fn trusts_at(
        &self,
        folder: &Path,
        home: &Path,
        trusted: &[TrustedProject],
        working: Option<&Path>,
    ) -> bool {
        let Some((_, app)) = self.open(folder, home) else {
            return false;
        };
        let app = self.fs().canonicalize(&app).unwrap_or(app);
        let Ok(Some(shown)) = self.shown_at(folder, home, working) else {
            return false;
        };
        if shown.unread > 0 {
            return false;
        }
        trusted
            .iter()
            .any(|t| Path::new(&t.path) == app.as_path() && t.digest == shown.digest)
    }
}

/// The configuration files as they are, without the project's own layer: what the person says, and the defaults, and nobody else.
/// The project's layer is left out by its exact identity (its file, as the files port names it), never by how a path ends.
pub(crate) struct WithoutProject {
    files: Arc<dyn ConfigFiles>,
    /// A role that only the project has: it is given a binding of its own, which says nothing, so that the defaults lay what a role
    /// that says no permissions runs on, and nothing of the project is read to find it.
    bare: Option<String>,
}

impl ConfigFiles for WithoutProject {
    fn source(&self) -> Source {
        self.files.source()
    }
    fn app_dir(&self) -> String {
        self.files.app_dir()
    }
    fn layers(&self) -> Result<Vec<LayerText>, Failure> {
        let project = self.files.project_layer_path();
        let mut layers: Vec<LayerText> = self
            .files
            .layers()?
            .into_iter()
            .filter(|layer| Some(&layer.path) != project.as_ref())
            .collect();
        if let Some(role) = &self.bare {
            let name = serde_json::to_string(role).unwrap_or_default();
            layers.push(LayerText {
                path: "(a role of the project, without what the project says of it)".to_owned(),
                text: format!("schema_version: 10\nagents:\n  {name}:\n    engine: claude-code\n"),
            });
        }
        Ok(layers)
    }
    fn layer(&self, scope: Scope) -> Result<Option<LayerText>, Failure> {
        self.files.layer(scope)
    }
    fn layer_path(&self, scope: Scope) -> String {
        self.files.layer_path(scope)
    }
    fn write_layer(&self, scope: Scope, text: &str) -> Result<(), Failure> {
        self.files.write_layer(scope, text)
    }
    fn project_layer_path(&self) -> Option<String> {
        self.files.project_layer_path()
    }
    fn ignored_root(&self) -> Option<String> {
        self.files.ignored_root()
    }
    fn project_dotenv(&self, read: bool) -> ProjectDotenvText {
        self.files.project_dotenv(read)
    }
    fn secret_file(&self, path: &str) -> Result<Option<String>, Failure> {
        self.files.secret_file(path)
    }
}

impl WithoutProject {
    #[allow(
        clippy::arc_with_non_send_sync,
        reason = "the library takes its files port as an Arc whatever it holds: this one holds what it was given"
    )]
    pub(crate) fn of(files: Arc<dyn ConfigFiles>, bare: Option<String>) -> Arc<dyn ConfigFiles> {
        Arc::new(WithoutProject { files, bare })
    }
}

/// Two permission documents are the same document, whatever the spacing or the order of their keys.
fn same_document(a: &str, b: &str) -> bool {
    match (
        serde_json::from_str::<serde_json::Value>(a),
        serde_json::from_str::<serde_json::Value>(b),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

impl Libraries {
    /// What the person's own words make of the permissions of `role`, from its document with the project's layer left out (so the
    /// person's own library, the environment's and the flags' layers are merged as the library merges them, key by key). A role that
    /// only the project has gets a binding that says nothing. The pair: the document that the project's would be compared with (the
    /// library lays its default document where no layer says one), and the document that counts in its place, which is none where it
    /// is the default's: the person said nothing, and the program's own defaults do.
    fn persons_permissions(
        &self,
        role: &str,
        folder: &Path,
        home: &Path,
    ) -> (Option<String>, Option<String>) {
        let request = RunRequest {
            agent: role.to_owned(),
            ..RunRequest::default()
        };
        [None, Some(role.to_owned())]
            .into_iter()
            .find_map(|bare| {
                let (library, _) = self.open_view(folder, home, View::PersonsOwn { bare })?;
                let plan = library
                    .dry_run(&flags_for(false, false), &request)
                    .result
                    .ok()?
                    .plan;
                let said_by_default = plan
                    .settings
                    .as_ref()
                    .is_none_or(|s| s.permissions.source == LAYER_DEFAULT);
                let counts = plan.permissions.clone().filter(|_| !said_by_default);
                Some((plan.permissions, counts))
            })
            .unwrap_or((None, None))
    }

    /// Whether the permissions of the role's `plan` are held back because they are, or are changed by, what the project's layer says
    /// and the person has not agreed to the project: then the document that counts instead, which is the person's own (none: the
    /// program's own defaults). `None` where nothing is held back.
    pub(crate) fn held_back_permissions(
        &self,
        role: &str,
        plan: &library_application::DryRun,
        trusted: bool,
        folder: &Path,
        home: &Path,
    ) -> Option<Option<String>> {
        let said = plan.permissions.as_deref()?;
        if trusted {
            return None;
        }
        let (compared, counts) = self.persons_permissions(role, folder, home);
        match compared {
            Some(own) if same_document(&own, said) => None,
            _ => Some(counts),
        }
    }
}

#[cfg(test)]
#[path = "trust.test.rs"]
mod tests;
